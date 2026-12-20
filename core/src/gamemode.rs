use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::bentobox::BentoBox;
use crate::commands::{CommandCall, CommandSpec, Fail, Root};
use crate::effects::Effect;
use crate::island::Island;
use crate::panels::{Click, Panel};
use crate::platform::{Platform, PlayerHandle};
use crate::platform::{PlatformError, WorldAccess};
use crate::resets::PlayerReset;
use crate::status::IslandStatus;
use crate::storage::Storage;
use crate::types::{BlockPos, Environment, PlayerId};

/// The world settings every game mode has. Names follow Java BentoBox's config.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, crate::config::ConfigComments)]
#[serde(rename_all = "kebab-case", default)]
pub struct WorldSettings {
    /// Friendly name for this world. Used in admin commands. Must be a single word
    pub friendly_name: String,
    /// Name of the world - if it does not exist then it will be generated.
    /// It acts like a prefix for nether and end (e.g. bskyblock_world, bskyblock_world_nether, bskyblock_world_end)
    pub world_name: String,
    /// Radius of island in blocks. (So distance between islands is twice this)
    /// It is the same for every dimension : Overworld, Nether and End.
    /// This value cannot be changed mid-game and the plugin will not start if it is different.
    pub distance_between_islands: i32,
    /// Default protection range radius in blocks. Cannot be larger than distance.
    /// Admins can change protection sizes for players individually using /[admin] range set <player> <new range>
    /// or set this permission: [gamemode].island.range.<number>
    pub protection_range: i32,
    /// Start islands at these coordinates. This is where new islands will start in the
    /// world. These must be a factor of your island distance, but the plugin will auto
    /// calculate the closest location on the grid. Islands develop around this location
    /// both positively and negatively in a square grid.
    /// If none of this makes sense, leave it at 0,0.
    pub start_x: i32,
    pub start_z: i32,
    /// Island height - Lowest is 5.
    /// It is the y coordinate of the bedrock block in the schem.
    pub island_height: i32,
    /// Island Command. What command users will run to access their island.
    /// The first is the command and the rest are its aliases.
    pub player_command_aliases: Vec<String>,
    /// The island admin command.
    /// The first is the command and the rest are its aliases.
    pub admin_command_aliases: Vec<String>,
    /// Default max team size
    /// Permission size cannot be less than the default below.
    pub max_team_size: usize,
    /// Default maximum number of coop rank members per island
    /// Players can have the [gamemode].coop.maxsize.<number> permission to be bigger but
    /// permission size cannot be less than the default below.
    pub max_coop_size: usize,
    /// Default maximum number of trusted rank members per island
    /// Players can have the [gamemode].trust.maxsize.<number> permission to be bigger but
    /// permission size cannot be less than the default below.
    pub max_trusted_size: usize,
    /// Default maximum number of homes a player can have. Min = 1
    /// Accessed via /[island] sethome <number> or /[island] go <number>
    pub max_homes: usize,
    /// Allow setting home in the nether. Only available on nether islands, not vanilla nether.
    pub allow_set_home_in_nether: bool,
    pub require_confirmation_to_set_home_in_nether: bool,
    /// Allow setting home in the end. Only available on end islands, not vanilla end.
    pub allow_set_home_in_the_end: bool,
    pub require_confirmation_to_set_home_in_the_end: bool,
    /// Generate Nether - if this is false, the nether world will not be made and access to
    /// the nether will not occur. Other plugins may still enable portal usage.
    /// Note: Some default challenges will not be possible if there is no nether.
    /// Note that with a standard nether all players arrive at the same portal and entering a
    /// portal will return them back to their islands.
    pub nether_generate: bool,
    /// Islands in Nether. Change to false for standard vanilla nether.
    pub nether_islands: bool,
    /// End Nether - if this is false, the end world will not be made and access to
    /// the end will not occur. Other plugins may still enable portal usage.
    pub end_generate: bool,
    /// Islands in The End. Change to false for standard vanilla end.
    pub end_islands: bool,
    /// How many resets a player is allowed (manage with /[admin] reset add/remove/reset/set command)
    /// Value of -1 means unlimited, 0 means hardcore - no resets.
    /// Example, 2 resets means they get 2 resets or 3 islands lifetime
    pub reset_limit: i32,
    /// Kicked or leaving players lose resets
    /// Players who leave a team will lose an island reset chance
    /// If a player has zero resets left and leaves a team, they cannot make a new
    /// island by themselves and can only join a team.
    /// Leave this true to avoid players exploiting free islands
    pub leavers_lose_reset: bool,
    /// Allow kicked players to keep their inventory.
    /// Overrides the on-leave inventory reset for kicked players.
    pub kicked_keep_inventory: bool,
    /// What the addon should reset when the player joins or creates an island
    pub on_join_reset: PlayerReset,
    /// What the plugin should reset when the player leaves or is kicked from an island,
    /// or resets it
    pub on_leave_reset: PlayerReset,
    /// List of commands to run when a player joins an island or creates one.
    /// These commands are run by the console, unless otherwise stated using the [SUDO] prefix,
    /// in which case they are executed by the player.
    ///
    /// Available placeholders for the commands are the following:
    ///    * [player]: name of the player
    ///    * [owner]: name of the owner of the island
    ///
    /// Here is an example of a valid command to execute: "bsbadmin deaths set [player] 0"
    pub on_join_commands: Vec<String>,
    /// List of commands to run when a player leaves an island, resets his island or gets kicked from it.
    /// These commands are run by the console, unless otherwise stated using the [SUDO] prefix,
    /// in which case they are executed by the player.
    ///
    /// Available placeholders for the commands are the following:
    ///    * [player]: name of the player
    ///    * [owner]: name of the owner of the island
    ///
    /// Note that player-executed commands might not work, as these commands can be run with said player being offline.
    pub on_leave_commands: Vec<String>,
    /// List of commands that should be executed when the player respawns after death if the ISLAND_RESPAWN flag is true.
    /// These commands are run by the console, unless otherwise stated using the [SUDO] prefix,
    /// in which case they are executed by the player.
    ///
    /// Available placeholders for the commands are the following:
    ///    * [player]: name of the player
    ///    * [owner]: name of the owner of the island
    pub on_respawn_commands: Vec<String>,
    /// Whether deaths are counted or not.
    /// If false, BentoBox does not count deaths and the Level addon does not record deaths against islands.
    pub deaths_counted: bool,
    /// Maximum number of deaths to count. The death count can be used by add-ons.
    /// Since Level 2.29.0 this also caps how many deaths each member can contribute to an island's death penalty.
    pub deaths_max: u32,
    /// When a player joins a team, reset their death count.
    /// This only affects BentoBox's own per-player death count, used by the %[gamemode]_deaths% placeholder.
    /// Since Level 2.29.0, island levels use per-island death tracking and are not affected by this setting.
    pub deaths_team_join_reset: bool,
    /// Reset player death count when they start a new island or reset an island.
    /// This only affects BentoBox's own per-player death count.
    /// Since Level 2.29.0 the Level addon clears an island's own death record automatically when it is reset or deleted.
    pub deaths_reset_on_new_island: bool,
    /// Sets the minimum length an island custom name is required to have.
    pub name_min_length: usize,
    /// Sets the maximum length an island custom name cannot exceed.
    pub name_max_length: usize,
    /// Requires island custom names to be unique in the gamemode the island is in.
    /// As a result, only one island per gamemode are allowed to share the same name.
    /// Note that island names are purely cosmetics and are not used as a way to programmatically identify islands.
    pub name_uniqueness: bool,
    /// Disable teams entirely in this world. If true, players cannot invite others to their island
    /// team; they can still use trust and coop. Existing teams stay until they are disbanded with
    /// the admin team disbandall command.
    pub teams_disabled: bool,
    /// How long a team, trust or coop invite stays open, in hours.
    /// An invite that is not accepted or declined in this time is withdrawn automatically.
    /// Set to 0 for invites that never expire.
    pub invite_expiry_hours: u64,
    /// Ask the recipient to confirm trust or coop invites.
    /// Team invites will always require confirmation, for safety concerns.
    pub invite_confirmation: bool,
    /// Time in seconds that players have to confirm sensitive commands, e.g. island reset.
    pub confirmation_time: u64,
    /// Ask the player to confirm the kick command by typing it again.
    pub kick_confirmation: bool,
    /// Ask the player to confirm the leave command by typing it again.
    pub leave_confirmation: bool,
    /// Ask the player to confirm the reset command by typing it again.
    pub reset_confirmation: bool,
    /// How long a player must wait until they can rejoin a team island after being kicked in minutes.
    /// This slows the effectiveness of players repeating challenges
    /// by repetitively being invited to a team island.
    pub invite_cooldown: u64,
    /// How long a player must wait until they can coop a player in minutes.
    pub coop_cooldown: u64,
    /// How long a player must wait until they can trust a player in minutes.
    pub trust_cooldown: u64,
    /// How long a player must wait until they can ban a player after unbanning them. In minutes.
    pub ban_cooldown: u64,
    /// The radius (in blocks) around an obsidian block to check for other obsidian blocks
    /// when a player tries to scoop it up with an empty bucket (OBSIDIAN_SCOOPING flag).
    /// If any obsidian is found within this radius, the scooping is denied.
    /// Set to 0 to disable the check and allow any lone obsidian block to be scooped.
    /// Range: 0 to 15. Default is 2.
    pub obsidian_scooping_radius: i32,
    /// The duration of the cooldown (in minutes) applied after a player scoops an obsidian block
    /// into a lava bucket using the OBSIDIAN_SCOOPING flag. During this cooldown, the player
    /// cannot scoop another obsidian block. This prevents lava bucket duplication exploits
    /// caused by rapidly scooping obsidian near water.
    /// Ops and players with the [gamemode].mod.bypasscooldowns permission are exempt.
    /// Minimum value is 1 minute. Default is 1 minute.
    pub obsidian_scooping_cooldown: u64,
    /// How long a player must wait before they can reset their island again in seconds.
    pub reset_cooldown: u64,
    /// Whether the reset cooldown should be applied when the player creates an island for the first time or not.
    pub reset_cooldown_on_create: bool,
    /// Time in seconds that players have to stand still before teleport commands activate, e.g. island go.
    pub delay_time: u64,
    /// The default game mode for this world. Players will be set to this mode when they create
    /// a new island for example. Options are SURVIVAL, CREATIVE, ADVENTURE, SPECTATOR
    pub default_game_mode: String,
    /// Modal dialog options. Dialogs are the 'menu they can't click away' shown to
    /// players for high-friction flows.
    pub dialogs: crate::dialogs::DialogSettings,
    /// Invincible visitors. List of damages that will not affect visitors.
    /// Make list blank if visitors should receive all damages
    pub invincible_visitors: Vec<String>,
    /// Mobs that are removed if they leave the protected area of the island they came to
    /// life on, such as ghast, bat and blaze.
    pub geo_limit_settings: Vec<String>,
    /// By default, if the destination is not safe, the plugin will try to search for a safe spot around the destination.
    /// This allows to change the distance for searching this spot. Larger value will mean longer position search.
    pub safe_spot_search_range: i32,
    /// If the destination is not safe, the search also goes up and down from the destination.
    /// This setting limits how far.
    /// If set to 0, the search stays at the destination's height.
    pub safe_spot_search_vertical_range: i32,
    /// Remove hostile mob on teleport box radius
    /// If hostile mobs are cleared on player teleport, then this sized box will be cleared
    /// around the player. e.g. 5 means a 10 x 10 x 10 box around the player
    /// Be careful not to make this too big. Does not cover standard nether or end teleports.
    pub clear_radius: f64,
    /// Flingback power. How far hostile mobs will be flung back when a player teleports into them.
    pub flingback: f64,
    /// Remove mobs on teleport.
    pub teleport_remove_mobs: bool,
    /// Mob white list - these mobs will NOT be removed when logging in or doing /island
    pub remove_mobs_whitelist: Vec<String>,
    /// World flags. These are boolean settings for various flags for this world
    pub flags: std::collections::BTreeMap<String, bool>,
    /// These are the default protection settings for new islands.
    /// The value is the minimum island rank required allowed to do the action
    /// Ranks are the following:
    ///   VISITOR   = 0
    ///   COOP      = 200
    ///   TRUSTED   = 400
    ///   MEMBER    = 500
    ///   SUB-OWNER = 900
    ///   OWNER     = 1000
    pub default_island_flags: std::collections::BTreeMap<String, i32>,
    /// These are the default settings for new islands
    pub default_island_settings: std::collections::BTreeMap<String, bool>,
    /// These settings/flags are hidden from users
    /// Ops can toggle hiding in-game using SHIFT-LEFT-CLICK on flags in settings
    pub hidden_flags: Vec<String>,
    /// Visitor banned commands - Visitors to islands cannot use these commands in this world
    pub visitor_banned_commands: Vec<String>,
    /// Falling banned commands - players cannot use these commands when falling
    /// if the PREVENT_TELEPORT_WHEN_FALLING world setting flag is active
    pub falling_banned_commands: Vec<String>,
    /// Sea height (don't changes this mid-game unless you delete the world)
    /// Minimum is 0, which means you are playing Skyblock!
    /// If sea height is less than about 10, then players will drop right through it
    /// if it exists. Makes for an interesting variation on skyblock.
    pub sea_height: i32,
    /// Water block. This should usually stay as WATER, but may be LAVA for fun
    pub water_block: String,
    /// Ocean Floor
    /// This creates an ocean floor environment, with vanilla elements.
    pub ocean_floor: bool,
    /// Make the nether roof, if false, there is nothing up there
    /// Change to false if lag is a problem from the generation
    /// Only applies to islands Nether
    pub nether_roof: bool,
    /// Sea height in Nether. Only operates if nether islands is true.
    /// Changing mid-game will cause problems!
    pub nether_sea_height: i32,
    /// Water block. This should usually stay as WATER, but may be LAVA for fun
    pub nether_water_block: String,
    /// Sea height in The End. Only operates if end islands is true.
    /// Changing mid-game will cause problems!
    pub end_sea_height: i32,
    /// Water block. This should usually stay as WATER, but may be LAVA for fun
    pub end_water_block: String,
    /// The default biome for the overworld
    pub default_biome: String,
    /// The default biome for the nether world (this may affect what mobs can spawn)
    pub default_nether_biome: String,
    /// The default biome for the end world (this may affect what mobs can spawn)
    pub default_end_biome: String,
    /// Sulfur vents
    /// Chance (0-100) per chunk of a sulfur vent generating just below the sea surface.
    /// Vents are made of potent sulfur over a magma block and bubble, gas, and erupt as geysers.
    /// Changing this only affects newly generated chunks.
    /// Requires Minecraft 26.2 or later - ignored on older servers.
    pub sulfur_vent_chance: u32,
}

/// The sea of one of a game mode's worlds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sea {
    /// The highest layer of the sea.
    pub height: i32,
    /// The block it is made of, e.g. `minecraft:water`.
    pub block: String,
    pub floor: bool,
    /// The biome of the sea, e.g. `minecraft:sulfur_caves`.
    pub biome: String,
    /// Percentage chance (0-100) that a chunk has a sulfur vent (overworld only).
    pub vent_chance: u32,
}

impl Default for WorldSettings {
    fn default() -> Self {
        Self {
            friendly_name: "BentoBox".into(),
            world_name: "bentobox_world".into(),
            distance_between_islands: 400,
            protection_range: 50,
            start_x: 0,
            start_z: 0,
            island_height: 120,
            player_command_aliases: vec!["island".into()],
            admin_command_aliases: vec!["bbox".into()],
            max_team_size: 4,
            max_coop_size: 4,
            max_trusted_size: 4,
            max_homes: 1,
            allow_set_home_in_nether: true,
            require_confirmation_to_set_home_in_nether: true,
            allow_set_home_in_the_end: true,
            require_confirmation_to_set_home_in_the_end: true,
            nether_roof: true,
            nether_generate: false,
            nether_islands: false,
            end_generate: false,
            end_islands: false,
            reset_limit: -1,
            leavers_lose_reset: false,
            kicked_keep_inventory: false,
            on_join_reset: PlayerReset { health: true, hunger: true, ..PlayerReset::default() },
            on_leave_reset: PlayerReset::default(),
            on_join_commands: Vec::new(),
            on_leave_commands: Vec::new(),
            on_respawn_commands: Vec::new(),
            deaths_counted: true,
            deaths_max: 10,
            deaths_team_join_reset: true,
            deaths_reset_on_new_island: true,
            name_min_length: 4,
            name_max_length: 20,
            name_uniqueness: false,
            obsidian_scooping_radius: 2,
            obsidian_scooping_cooldown: 1,
            teams_disabled: false,
            invite_expiry_hours: 24,
            invite_confirmation: false,
            confirmation_time: 10,
            kick_confirmation: true,
            leave_confirmation: true,
            reset_confirmation: true,
            invite_cooldown: 60,
            coop_cooldown: 5,
            trust_cooldown: 5,
            ban_cooldown: 10,
            reset_cooldown: 300,
            reset_cooldown_on_create: true,
            delay_time: 0,
            default_game_mode: "SURVIVAL".into(),
            dialogs: Default::default(),
            invincible_visitors: crate::visitors::INVINCIBLE_VISITORS.map(String::from).to_vec(),
            geo_limit_settings: ["ghast", "bat", "blaze"].map(String::from).to_vec(),
            safe_spot_search_range: 16,
            safe_spot_search_vertical_range: 400,
            clear_radius: 5.0,
            flingback: 5.0,
            teleport_remove_mobs: false,
            remove_mobs_whitelist: ["enderman", "wither", "zombie_villager"].map(String::from).to_vec(),
            flags: crate::flags::world_defaults(),
            // Every flag is named, so that admins find them all in the file.
            default_island_flags: crate::flags::protection_defaults(),
            default_island_settings: crate::flags::setting_defaults(),
            hidden_flags: Vec::new(),
            visitor_banned_commands: ["spawner", "spawnmob"].map(String::from).to_vec(),
            falling_banned_commands: ["warp", "spawn"].map(String::from).to_vec(),
            sea_height: 0,
            water_block: "minecraft:water".into(),
            ocean_floor: false,
            nether_sea_height: 0,
            nether_water_block: "minecraft:water".into(),
            end_sea_height: 0,
            end_water_block: "minecraft:water".into(),
            default_biome: "minecraft:warm_ocean".into(),
            default_nether_biome: "minecraft:nether_wastes".into(),
            default_end_biome: "minecraft:the_end".into(),
            sulfur_vent_chance: 0,
        }
    }
}

impl WorldSettings {
    /// The name of the game mode's world of a kind, if it has one: the game world itself,
    /// or its nether or end where islands have a part there.
    pub fn world_for(&self, environment: Environment) -> Option<String> {
        match environment {
            Environment::Normal => Some(self.world_name.clone()),
            Environment::Nether => (self.nether_generate && self.nether_islands).then(|| format!("{}_nether", self.world_name)),
            Environment::TheEnd => (self.end_generate && self.end_islands).then(|| format!("{}_the_end", self.world_name)),
        }
    }

    /// Which of the game mode's worlds `world` is, if it is one of them.
    pub fn environment_of(&self, world: &str) -> Option<Environment> {
        Environment::ALL.into_iter().find(|environment| self.world_for(*environment).as_deref() == Some(world))
    }

    /// True if an island centred here would reach the middle of the end, where the server
    /// runs the dragon fight: it builds the exit portal there and brings the dragon when
    /// a player comes near, and nothing lets a plugin stop it. No island is made there
    /// in a game mode whose islands have a part in the end.
    pub fn in_the_dragons_arena(&self, x: i32, z: i32) -> bool {
        /// The fight is for players within 192 blocks of the middle. A chunk more is left.
        const ARENA: i32 = 208;
        self.end_generate && self.end_islands && x.abs().max(z.abs()) - self.distance_between_islands < ARENA
    }

    /// The sea of the game mode's world of a kind, if it has one. A block may be named as
    /// Java BentoBox's configs name it (`WATER`).
    pub fn sea(&self, environment: Environment) -> Option<Sea> {
        let (height, block, biome, vent_chance) = match environment {
            Environment::Normal => (self.sea_height, &self.water_block, &self.default_biome, self.sulfur_vent_chance),
            Environment::Nether => (self.nether_sea_height, &self.nether_water_block, &self.default_nether_biome, 0),
            Environment::TheEnd => (self.end_sea_height, &self.end_water_block, &self.default_end_biome, 0),
        };
        let block = if block.contains(':') { block.to_lowercase() } else { format!("minecraft:{}", block.to_lowercase()) };
        let biome = if biome.contains(':') { biome.to_lowercase() } else { format!("minecraft:{}", biome.to_lowercase()) };
        (height > 0).then_some(Sea { height, block, floor: self.ocean_floor, biome, vent_chance })
    }

    /// True if `world` is the game world or its nether or end.
    pub fn has_world(&self, world: &str) -> bool {
        self.environment_of(world).is_some()
    }
}

/// What a game mode is given when it loads.
#[derive(Clone)]
pub struct Env {
    /// The plugin's data folder.
    pub data_dir: PathBuf,
    pub storage: Arc<dyn Storage>,
    /// The server's Minecraft version, e.g. `26.4`.
    pub minecraft_version: String,
    /// The name of every block the server has but air, without `minecraft:`. Empty if
    /// the platform cannot tell.
    pub blocks: Arc<Vec<String>>,
}

/// One stack of items in a container.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChestItem {
    pub slot: u32,
    /// Item id, e.g. `minecraft:oak_fence`.
    pub item: String,
    pub count: u8,
    /// Enchantments on the item, as `(id, level)`, e.g. `("minecraft:smite", 2)`.
    pub enchantments: Vec<(String, u32)>,
    /// Enchantments held by an enchanted book.
    pub stored_enchantments: Vec<(String, u32)>,
    /// Potion id for potions and tipped arrows, e.g. `minecraft:long_weakness`.
    pub potion: Option<String>,
    /// Custom name: plain text, or text with legacy `§` codes for its colours and styles.
    pub name: Option<String>,
    /// The lines of description under the name, each as the name is written.
    pub lore: Vec<String>,
    /// How worn a tool or piece of armour is: 0 for new.
    pub damage: u32,
    /// Whether the item never wears out.
    pub unbreakable: bool,
}

/// A block that takes the place of a broken one, and what comes with it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Replacement {
    /// Block id, e.g. `minecraft:stone`.
    pub block: String,
    /// Put the old block's drops on top of the new block.
    pub lift_drops: bool,
    /// Items to put in the new block, when it is a container.
    pub contents: Vec<ChestItem>,
    /// Title to show the player who broke the block. `&` colour codes are allowed.
    pub title: Option<String>,
    /// Anything else to do in the world once the block is in place.
    pub effects: Vec<Effect>,
}

/// What should happen to a block break.
#[derive(Clone, Debug, PartialEq)]
pub enum BreakOutcome {
    /// Let the break happen as normal.
    Allow,
    /// Stop the break.
    Cancel,
    /// Put a new block in its place in the same tick, so a player standing on it does
    /// not fall.
    Replace(Replacement),
    /// Stop the break, but do this instead.
    Keep(Vec<Effect>),
}

/// A game mode: it owns a world and decides what an island is.
#[allow(async_fn_in_trait)]
pub trait GameMode: Send + Sync + Sized + 'static {
    /// The addons that run with this game mode: `()` for none. See [`crate::addons`].
    type Addons: crate::addons::AddonSet;

    /// The game mode's name, e.g. `OneBlock`. Used in island ids, permissions and the
    /// names of its folders.
    const NAME: &'static str;

    fn name(&self) -> &str {
        Self::NAME
    }

    fn settings(&self) -> &WorldSettings;

    /// Loads config and saved state.
    fn load(env: &Env) -> Result<Self, String>;

    /// Builds a new island's blocks. The island's centre chunk is loaded. Not called for
    /// a game mode with [`blueprints`](Self::blueprints), whose islands are pasted.
    async fn create_island<W: WorldAccess>(&self, world: &W, island: &Island) -> Result<(), PlatformError>;

    /// Reads the game mode's own files again: the `reload` admin command. An error
    /// leaves what was loaded before in use. Keep what can change in a
    /// [`Reloadable`](crate::Reloadable).
    fn reload(&self, _env: &Env) -> Result<(), String> {
        Ok(())
    }

    /// The game mode's own blueprint and bundle files, as `(file name, contents)`:
    /// Java BentoBox's `.blu` and `.json` files. See [`crate::blueprints`]. A game mode
    /// with any builds its islands from them.
    fn blueprints(&self) -> Vec<(&'static str, &'static [u8])> {
        Vec::new()
    }

    /// Where a player lands when they go to the island and it has no home set.
    fn spawn_point(&self, island: &Island) -> [f64; 3] {
        let c = island.center;
        [f64::from(c.x) + 0.5, f64::from(c.y) + 1.0, f64::from(c.z) + 0.5]
    }

    /// True if players are harmed by the water in this game's worlds, so that they must
    /// not be put in it.
    fn water_unsafe(&self) -> bool {
        false
    }

    /// Called when an island is deleted: clear what can be cleared of its blocks, and the
    /// game mode's own data for it. Chunks that are not loaded are left as they are.
    async fn remove_island<W: WorldAccess>(&self, _world: &W, _island: &Island) {}

    /// Asked when fluids meeting are about to make a block, as lava running down into
    /// water makes stone. `replaced` is the block there now and `above` the one over it.
    /// To stop it, return the sound to play there (it may be empty).
    fn refuses_block_forming(&self, _world: &str, _replaced: &str, _above: &str) -> Option<&'static str> {
        None
    }

    /// True if the block at `pos` must never move or change by itself: it must not fall,
    /// be pushed by a piston or be blown up.
    fn is_fixed_block(&self, _island: &Island, _pos: BlockPos) -> bool {
        false
    }

    /// The flag that says who may break the block at `pos`, where that is not
    /// `BREAK_BLOCKS`. It is then the only one asked: whoever it lets break the block may,
    /// whatever the island says about other blocks.
    fn break_flag(&self, _island: &Island, _pos: BlockPos) -> Option<crate::Flag> {
        None
    }

    /// The mobs named in the game mode's files, each with where it is named. The adapter
    /// reports those the server does not know when it starts.
    fn mobs_named(&self) -> Vec<(String, String)> {
        Vec::new()
    }

    /// Commands this game mode adds under the player or admin command. Build them with
    /// [`CommandSpec::game_mode`]; they get permissions, help and usage messages like every
    /// other command.
    fn commands(&self, _root: Root) -> Vec<CommandSpec> {
        Vec::new()
    }

    /// Runs one of the commands from [`commands`](Self::commands).
    async fn command<P: Platform, U: PlayerHandle>(&self, _name: &'static str, _bentobox: &BentoBox<Self>, _call: &CommandCall<'_, P, U>) -> Result<(), Fail> {
        Err(Fail::Usage)
    }

    /// The game mode's own locale files as `(language, YAML)`, e.g. `("en-US", "...")`, in
    /// the same form as BentoBox's locale files.
    /// What to offer when a player tab-completes argument `index` (from 0) of the game
    /// mode's command `name`, for arguments marked [`Completes::GameMode`](crate::Completes).
    fn complete(&self, _name: &'static str, _index: usize) -> Vec<String> {
        Vec::new()
    }

    fn locales(&self) -> Vec<(&'static str, &'static str)> {
        Vec::new()
    }

    /// The game mode's panel templates, as `(name, YAML)`: see [`crate::templates`].
    fn panels(&self) -> Vec<(&'static str, &'static str)> {
        Vec::new()
    }

    /// Problems found while loading that an admin should see in the log.
    fn load_warnings(&self) -> Vec<String> {
        Vec::new()
    }

    /// Called when a block is broken on one of this game mode's islands.
    /// Called when a new island has been built, while its centre chunk is still loaded.
    /// `language` is the owner's. Returns what else to do there.
    fn on_island_created(&self, _bentobox: &BentoBox<Self>, _island: &Island, _language: &str) -> Vec<Effect> {
        Vec::new()
    }

    /// Called before [`on_block_break`](Self::on_block_break), with whoever is breaking
    /// the block if it is a player. Return `Err` with a message for the player, already in
    /// their language, to stop the break; the message may be empty.
    async fn may_break<P: Platform, U: PlayerHandle>(
        &self,
        _bentobox: &Arc<BentoBox<Self>>,
        _platform: &P,
        _island: &Island,
        _pos: BlockPos,
        _player: Option<&U>,
    ) -> Result<(), String> {
        Ok(())
    }

    /// Called when a player clicks an item with an `id` in a panel this game mode opened
    /// with [`BentoBox::open_panel`].
    async fn on_panel_click<P: Platform>(&self, _bentobox: &Arc<BentoBox<Self>>, _platform: &P, _player: &P::Player, _panel: &Panel, _id: &str, _click: Click) {
    }

    /// Called when the boss of a fight started with [`BentoBox::start_boss`] has been
    /// killed. `tag` is the fight's [`BossSpec::tag`](crate::BossSpec::tag) and `killer`
    /// the player who last hit the boss. The effects are carried out for the killer, or
    /// the island's owner when there is none.
    fn on_boss_defeated(&self, _bentobox: &BentoBox<Self>, _island: &Island, _tag: &str, _killer: Option<&PlayerId>) -> Vec<Effect> {
        Vec::new()
    }

    /// Called when a boss has left without being beaten, because nobody was left to fight
    /// it or it disappeared. `player_died` is true if it killed someone first.
    fn on_boss_retreated(&self, _island: &Island, _tag: &str, _player_died: bool) {}

    /// Called when a player starts to break a block on an island. Returns what to show.
    fn on_block_damage(&self, _island: &Island, _pos: BlockPos) -> Vec<Effect> {
        Vec::new()
    }

    /// What to show the players on an island: see [`crate::status`]. `language` is the
    /// language to write it in.
    fn island_status(&self, _bentobox: &BentoBox<Self>, _island: &Island, _language: &str) -> IslandStatus {
        IslandStatus::default()
    }

    /// The flags of the game mode's own, which are then in the settings panel, the config and the admin
    /// commands like BentoBox's own. Look at one with `Flag::Own(&THE_FLAG)`.
    fn flags(&self) -> Vec<&'static crate::flags::OwnFlag> {
        Vec::new()
    }

    /// Permissions of the game mode's own that belong to no command, as `(node,
    /// description, allowed by default)`. The node is written like a command's:
    /// `mod.noburn`. One that is not allowed by default is for operators.
    fn permissions(&self) -> Vec<(&'static str, &'static str, bool)> {
        Vec::new()
    }

    /// Called once a second, for what a game mode does all the time (acid water, for
    /// one). It must not wait on anything but the platform.
    async fn every_second<P: Platform>(&self, _bentobox: &Arc<BentoBox<Self>>, _platform: &P) {}

    /// Called every couple of seconds for each island that has a player on it and its
    /// centre loaded. Returns what to show there: a place for standing decoration.
    fn on_island_ambient(&self, _island: &Island) -> Vec<Effect> {
        Vec::new()
    }

    fn on_block_break(&self, _island: &Island, _pos: BlockPos) -> BreakOutcome {
        BreakOutcome::Allow
    }
}

pub use crate::config::{load_config, parse_config};
