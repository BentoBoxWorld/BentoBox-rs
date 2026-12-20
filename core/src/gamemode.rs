use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::bentobox::BentoBox;
use crate::commands::{CommandCall, CommandSpec, Fail, Root};
use crate::effects::Effect;
use crate::island::Island;
use crate::panels::{Click, Panel};
use crate::platform::{Platform, PlayerHandle};
use crate::platform::{PlatformError, WorldAccess};
use crate::status::IslandStatus;
use crate::storage::Storage;
use crate::types::{BlockPos, Environment, PlayerId};

/// The world settings every game mode has. Names follow Java BentoBox's config.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", default)]
pub struct WorldSettings {
    pub friendly_name: String,
    pub world_name: String,
    /// Half the gap between island centres; centres are twice this apart.
    pub distance_between_islands: i32,
    pub protection_range: i32,
    pub start_x: i32,
    pub start_z: i32,
    pub island_height: i32,
    /// Player command and its aliases, e.g. `["ob", "oneblock"]`.
    pub player_command_aliases: Vec<String>,
    pub admin_command_aliases: Vec<String>,
    /// The most players an island can have, the owner included.
    pub max_team_size: usize,
    /// The most coop players an island can have, and the most trusted ones.
    pub max_coop_size: usize,
    pub max_trusted_size: usize,
    /// The most homes an island can have, the default one included. At least 1.
    pub max_homes: usize,
    /// Whether a home may be set in an island's part of the nether, and whether the
    /// player is asked to confirm it first; and the same for the end.
    pub allow_set_home_in_nether: bool,
    pub require_confirmation_to_set_home_in_nether: bool,
    pub allow_set_home_in_the_end: bool,
    pub require_confirmation_to_set_home_in_the_end: bool,
    /// Whether the game mode has a nether of its own, named after the world with
    /// `_nether` on the end, and whether islands have a part in it.
    pub nether_generate: bool,
    pub nether_islands: bool,
    /// The same for the end, whose world ends in `_the_end`.
    pub end_generate: bool,
    pub end_islands: bool,
    /// How many times a player may reset their island. -1 is no limit; 0 is none at all.
    pub reset_limit: i32,
    /// Whether leaving a team uses up one of the player's resets.
    pub leavers_lose_reset: bool,
    /// Whether deaths in the game world are counted.
    pub deaths_counted: bool,
    /// The most deaths counted for a player.
    pub deaths_max: u32,
    /// Whether a player's deaths go back to none when they join a team.
    pub deaths_team_join_reset: bool,
    /// Whether a player's deaths go back to none when they start a new island.
    pub deaths_reset_on_new_island: bool,
    /// The shortest and longest name an island may be given.
    pub name_min_length: usize,
    pub name_max_length: usize,
    /// Whether every island's name must be different.
    pub name_uniqueness: bool,
    /// Minutes before a player who left or was kicked from a team can be invited to it
    /// again. 0 for no wait.
    pub invite_cooldown: u64,
    /// Minutes before a player whose coop rank was taken away can be given it again on the
    /// same island, and the same for the trusted rank.
    pub coop_cooldown: u64,
    pub trust_cooldown: u64,
    /// Minutes before a player who was unbanned from an island can be banned from it again.
    pub ban_cooldown: u64,
    /// Seconds a player waits before they can reset their island again.
    /// Obsidian with other obsidian within this many blocks cannot be scooped back into
    /// lava: it may be a portal. 0 for no check.
    pub obsidian_scooping_radius: i32,
    /// Minutes a player waits between scooping obsidian.
    pub obsidian_scooping_cooldown: u64,
    pub reset_cooldown: u64,
    /// Whether making an island starts the reset cool down as well.
    pub reset_cooldown_on_create: bool,
    /// Seconds a player has to stand still before a teleport command takes them away,
    /// e.g. `go`. 0 for no delay.
    pub delay_time: u64,
    /// The game mode players are put in when they start an island or join a team:
    /// SURVIVAL, CREATIVE, ADVENTURE or SPECTATOR.
    pub default_game_mode: String,
    /// Which dialogs players are shown.
    pub dialogs: crate::dialogs::DialogSettings,
    /// World settings by flag id, such as `ISLAND_RESPAWN = true`, and the protection
    /// flags allowed outside islands. Flags left out keep their usual value.
    pub flags: std::collections::BTreeMap<String, bool>,
    /// The lowest rank allowed by a protection flag on islands that have not set their
    /// own, by flag id: 0 visitor, 200 coop, 400 trusted, 500 member, 900 sub-owner, 1000
    /// owner.
    pub default_island_flags: std::collections::BTreeMap<String, i32>,
    /// Whether a setting is on for islands that have not set their own, by flag id.
    pub default_island_settings: std::collections::BTreeMap<String, bool>,
    /// The flags players are not shown in the settings panel. Admins see them, and hide
    /// and show flags with a shift-click there.
    pub hidden_flags: Vec<String>,
    /// The height of the sea that fills the game world, and what it is made of. 0 for no
    /// sea: the world is a void.
    pub sea_height: i32,
    pub water_block: String,
    /// Whether the sea has a floor. Without one it goes down to the bottom of the world.
    pub ocean_floor: bool,
    /// The same for the game mode's nether and end.
    pub nether_sea_height: i32,
    pub nether_water_block: String,
    pub end_sea_height: i32,
    pub end_water_block: String,
    /// The default biome for the sea in the overworld, nether, and end.
    /// Falls back to warm_ocean (overworld), nether_wastes (nether), or the_end (end)
    /// if unknown or unset.
    pub default_biome: String,
    pub default_nether_biome: String,
    pub default_end_biome: String,
    /// Percentage chance (0-100) that a chunk in the overworld sea will have a sulfur vent.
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
            nether_generate: false,
            nether_islands: false,
            end_generate: false,
            end_islands: false,
            reset_limit: -1,
            leavers_lose_reset: false,
            deaths_counted: true,
            deaths_max: 10,
            deaths_team_join_reset: true,
            deaths_reset_on_new_island: true,
            name_min_length: 4,
            name_max_length: 20,
            name_uniqueness: false,
            obsidian_scooping_radius: 2,
            obsidian_scooping_cooldown: 1,
            invite_cooldown: 60,
            coop_cooldown: 5,
            trust_cooldown: 5,
            ban_cooldown: 10,
            reset_cooldown: 300,
            reset_cooldown_on_create: true,
            delay_time: 0,
            default_game_mode: "SURVIVAL".into(),
            dialogs: Default::default(),
            flags: Default::default(),
            default_island_flags: Default::default(),
            default_island_settings: Default::default(),
            hidden_flags: Vec::new(),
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
    /// Entity id to spawn on top of the new block.
    pub spawn: Option<String>,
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

fn overlay(base: &mut toml::Value, over: toml::Value) {
    match (base, over) {
        (toml::Value::Table(base), toml::Value::Table(over)) => {
            for (key, value) in over {
                match base.get_mut(&key) {
                    Some(slot) => overlay(slot, value),
                    None => {
                        base.insert(key, value);
                    }
                }
            }
        }
        (slot, value) => *slot = value,
    }
}

/// Parses TOML config text on top of `T::default()`, so a file may leave settings out.
pub fn parse_config<T: Serialize + DeserializeOwned + Default>(text: &str) -> Result<T, String> {
    let mut merged = toml::Value::try_from(T::default()).map_err(|e| e.to_string())?;
    overlay(&mut merged, toml::from_str(text).map_err(|e| e.to_string())?);
    merged.try_into().map_err(|e| e.to_string())
}

/// Loads a TOML config file. If the file does not exist it is written with the defaults,
/// so admins have something to edit.
pub fn load_config<T: Serialize + DeserializeOwned + Default>(path: &Path) -> Result<T, String> {
    let in_file = |e: String| format!("{}: {e}", path.display());
    match std::fs::read_to_string(path) {
        Ok(text) => parse_config(&text).map_err(in_file),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let config = T::default();
            let text = toml::to_string_pretty(&config).map_err(|e| in_file(e.to_string()))?;
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir).map_err(|e| in_file(e.to_string()))?;
            }
            std::fs::write(path, text).map_err(|e| in_file(e.to_string()))?;
            Ok(config)
        }
        Err(e) => Err(in_file(e.to_string())),
    }
}
