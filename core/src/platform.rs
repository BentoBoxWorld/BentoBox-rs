//! What the core needs from the server. The adapter implements these; tests use fakes.
//!
//! Methods that take server time are `async`. Their futures are not `Send`: a plugin runs
//! on one thread. Never hold a lock across an `.await`, because callbacks can overlap.
//! Never wait for a later tick inside a callback: use [`Platform::run_later`].

use std::future::Future;
use std::pin::Pin;

use crate::bosses::{MobId, MobSpec, MobState};
use crate::nbt::Nbt;
use crate::panels::Panel;
use crate::player_state::{PlayerState, StateParts};
use crate::types::{BlockPos, PlayerId};

/// An error reported by the server side.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlatformError(pub String);

impl std::fmt::Display for PlatformError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for PlatformError {}

/// What is written on a sign: four lines a side as plain text, and whether each side glows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SignText {
    pub front: Vec<String>,
    pub back: Vec<String>,
    pub glowing: (bool, bool),
}

/// What a block holds besides its state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BlockContents {
    /// A sign's text.
    pub sign: Option<SignText>,
    /// A container's items, each in its slot. Empty for an empty container.
    pub items: Option<Vec<crate::gamemode::ChestItem>>,
    /// The mob a spawner makes, by entity id, e.g. `minecraft:zombie`.
    pub spawner: Option<String>,
}

/// What is known of a mob or other entity besides its kind and name: what Java BentoBox
/// keeps of one in a blueprint. `None` is "not said", which leaves the entity as the
/// game makes it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EntityDetail {
    /// False for a baby.
    pub adult: Option<bool>,
    /// The dye colour of a sheep or a shulker, e.g. `light_blue`.
    pub color: Option<String>,
    /// Whether a wolf or a cat is tame.
    pub tamed: Option<bool>,
    /// A villager's work, e.g. `farmer`, with its level and experience.
    pub profession: Option<String>,
    pub level: Option<u32>,
    pub experience: Option<u32>,
    pub glowing: Option<bool>,
    pub gravity: Option<bool>,
    pub visual_fire: Option<bool>,
    pub silent: Option<bool>,
    pub invulnerable: Option<bool>,
    pub fire_ticks: i32,
    /// The way an item frame or a painting faces, e.g. `north` or `up`.
    pub facing: Option<String>,
}

/// A mob or other entity in a world: where it is, its id, e.g. `minecraft:cow`, its
/// name if it was given one, as text with legacy `§` codes, and the rest that is known.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EntityAt {
    pub at: [f64; 3],
    pub kind: String,
    pub name: Option<String>,
    pub detail: EntityDetail,
}

/// An entity found by [`WorldAccess::find_entities_in`].
#[derive(Clone, Debug, PartialEq)]
pub struct FoundEntity {
    /// For [`WorldAccess::remove_mob`] and the like.
    pub id: MobId,
    /// E.g. `minecraft:cow`.
    pub kind: String,
    pub at: [f64; 3],
}

/// A box in a world, from its lowest corner to its highest.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

impl Bounds {
    /// The whole of one block.
    pub fn block(pos: BlockPos) -> Self {
        let min = [f64::from(pos.x), f64::from(pos.y), f64::from(pos.z)];
        Self { min, max: min.map(|n| n + 1.0) }
    }

    /// True if the boxes share some space. Touching is not enough.
    pub fn overlaps(&self, other: &Bounds) -> bool {
        (0..3).all(|i| self.min[i] < other.max[i] && self.max[i] > other.min[i])
    }
}

/// Access to one world.
#[allow(async_fn_in_trait)]
pub trait WorldAccess {
    /// Asks the server to load (generating if needed) every chunk from `min` to `max`
    /// inclusive, in chunk coordinates, and to keep them loaded until
    /// [`release_chunks`](Self::release_chunks). This only asks: the chunks arrive on a
    /// later tick, after the current callback has returned.
    fn request_chunks(&self, min: (i32, i32), max: (i32, i32));

    /// True when every chunk in the range is loaded. Block writes to chunks that are not
    /// loaded are lost, so check this before building.
    fn chunks_loaded(&self, min: (i32, i32), max: (i32, i32)) -> bool;

    /// Lets chunks held by [`request_chunks`](Self::request_chunks) unload again.
    fn release_chunks(&self, min: (i32, i32), max: (i32, i32));

    /// Sets a block by name, e.g. `minecraft:grass_block`, in its default state, or in the
    /// state its properties give, e.g. `minecraft:bee_nest[honey_level=5]`. See
    /// [`BlockSpec`](crate::BlockSpec).
    async fn set_block(&self, pos: BlockPos, block: &str) -> Result<(), PlatformError>;

    /// Sets a block as [`set_block`](Self::set_block) does, and shows it to players again
    /// even if the same block was there. For a block that players see as broken.
    async fn replace_block(&self, pos: BlockPos, block: &str) -> Result<(), PlatformError> {
        self.set_block(pos, block).await
    }

    /// Breaks a block as if it had been mined, dropping what it gives.
    async fn break_naturally(&self, pos: BlockPos) {
        let _ = self.set_block(pos, "minecraft:air").await;
    }

    /// The space the block at `pos` takes up: none for air and fluids.
    fn block_bounds(&self, pos: BlockPos) -> Option<Bounds> {
        let block = self.get_block(pos);
        let name = block.split('[').next().unwrap_or(&block);
        let empty = matches!(name, "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air" | "minecraft:water" | "minecraft:lava");
        (!empty).then(|| Bounds::block(pos))
    }

    /// True if a player cannot be inside the block at `pos`.
    fn blocks_motion(&self, pos: BlockPos) -> bool {
        let block = self.get_block(pos);
        !block.ends_with("water") && !block.ends_with("lava") && !crate::safety::is_passable(&block)
    }

    /// The height of the highest block at `x`, `z` that is not air, or below
    /// [`bottom`](Self::bottom) if there is none. The chunk must be loaded.
    fn top_block(&self, _x: i32, _z: i32) -> i32 {
        319
    }

    /// The lowest height a block can have in this world.
    fn bottom(&self) -> i32 {
        -64
    }

    /// True if one side of the block at `pos` is whole and solid, so that a plant can
    /// cling to it. `side` points out of the block, e.g. `[0, 1, 0]` for its top.
    fn side_is_solid(&self, pos: BlockPos, _side: [i32; 3]) -> bool {
        self.block_bounds(pos).is_some()
    }

    /// Sets a block as [`set_block`](Self::set_block) does, but without telling its
    /// neighbours: nothing falls, pops off or flows because of it. For building a whole
    /// structure block by block.
    async fn place_block(&self, pos: BlockPos, block: &str) -> Result<(), PlatformError> {
        self.set_block(pos, block).await
    }

    /// Writes on the sign at `pos`: its front and back lines, and whether each side glows.
    fn set_sign(&self, _pos: BlockPos, _front: &[String], _back: &[String], _glowing: (bool, bool)) {}

    /// Puts items in the container block at `pos`, each in its slot.
    async fn fill_container(&self, _pos: BlockPos, _items: &[crate::gamemode::ChestItem]) {}

    /// Sets what the mob spawner at `pos` makes, by entity id.
    fn set_spawner(&self, _pos: BlockPos, _entity: &str) {}

    /// Makes an ordinary mob or other entity by id, e.g. `minecraft:cow`, with a name if
    /// one is given. Returns false if it could not be made.
    async fn spawn_entity(&self, _at: [f64; 3], _entity: &str, _name: Option<&str>) -> bool {
        false
    }

    /// Makes an ordinary mob and returns the space it takes up, or `None` if it could not
    /// be made.
    async fn spawn_creature(&self, at: [f64; 3], entity: &str) -> Option<Bounds> {
        let body = Bounds { min: [at[0] - 0.3, at[1], at[2] - 0.3], max: [at[0] + 0.3, at[1] + 1.8, at[2] + 0.3] };
        self.spawn_entity(at, entity, None).await.then_some(body)
    }

    /// Makes an entity as [`spawn_entity`](Self::spawn_entity) does and then makes it
    /// what `detail` says, as far as the server can.
    async fn spawn_entity_with(&self, at: [f64; 3], entity: &str, name: Option<&str>, _detail: &EntityDetail) -> bool {
        self.spawn_entity(at, entity, name).await
    }

    /// The name of the block at `pos`.
    fn get_block(&self, pos: BlockPos) -> String;

    /// The state of the block at `pos` as its properties, e.g. `facing` and `north`.
    fn block_properties(&self, pos: BlockPos) -> Vec<(String, String)> {
        crate::BlockSpec::parse(&self.get_block(pos)).properties
    }

    /// What the block at `pos` holds: a sign's text, a container's items, a spawner's
    /// mob. The opposite of [`set_sign`](Self::set_sign),
    /// [`fill_container`](Self::fill_container) and [`set_spawner`](Self::set_spawner).
    async fn block_contents(&self, _pos: BlockPos) -> BlockContents {
        BlockContents::default()
    }

    /// The mobs and other entities in the box from `min` to `max`: everything a blueprint
    /// can keep. Players are left out, and so are things that only pass through, such as
    /// dropped items.
    fn mobs_in(&self, _min: [f64; 3], _max: [f64; 3]) -> Vec<EntityAt> {
        Vec::new()
    }

    /// How many of each block there are in the columns from `(min_x, min_z)` to
    /// `(max_x, max_z)`, air left out, by block name. The chunks must be loaded. This
    /// reads every block under the highest one in each column, so ask for a chunk's worth
    /// at a time.
    fn count_blocks(&self, _min: (i32, i32), _max: (i32, i32)) -> std::collections::HashMap<String, u64> {
        std::collections::HashMap::new()
    }

    /// How many of each block there are in the box from `min` to `max`, air left out, by
    /// block name. For small boxes: every block in it is read.
    fn count_blocks_in(&self, _min: BlockPos, _max: BlockPos) -> std::collections::HashMap<String, u64> {
        std::collections::HashMap::new()
    }

    /// Where the blocks of these names are in the box from `min` to `max`, each with its
    /// name. For small boxes: every block in it is read.
    fn find_blocks_in(&self, _min: BlockPos, _max: BlockPos, _names: &[&str]) -> Vec<(BlockPos, String)> {
        Vec::new()
    }

    /// The entities of these kinds in the box from `min` to `max`. Never players.
    fn find_entities_in(&self, _min: [f64; 3], _max: [f64; 3], _kinds: &[&str]) -> Vec<FoundEntity> {
        Vec::new()
    }

    /// How many of each kind of entity there are in the box from `min` to `max`, by id,
    /// e.g. `minecraft:cow`. Players are left out.
    fn count_entities(&self, _min: [f64; 3], _max: [f64; 3]) -> std::collections::HashMap<String, u32> {
        std::collections::HashMap::new()
    }

    /// Deletes a chunk's saved contents so that it is generated afresh when next needed.
    /// Returns false if that cannot be done now because the chunk is in use; a chunk that
    /// was never generated counts as deleted. Platforms without it do nothing.
    async fn delete_chunk(&self, _x: i32, _z: i32) -> bool {
        true
    }

    /// Puts floating text at a spot: MiniMessage or legacy colour codes, centred and
    /// always facing the viewer. Platforms without it do nothing.
    async fn show_text(&self, _at: [f64; 3], _text: &str) -> Result<(), PlatformError> {
        Ok(())
    }

    /// Removes floating text put within a block of a spot by [`show_text`](Self::show_text).
    fn remove_text(&self, _at: [f64; 3]) {}

    /// Plays a sound by id, e.g. `minecraft:entity.zombie.ambient`, to everyone near a spot.
    fn play_sound(&self, _at: [f64; 3], _sound: &str, _volume: f32, _pitch: f32) {}

    /// Shows particles by id, e.g. `minecraft:enchant`, around a spot.
    fn spawn_particles(&self, _at: [f64; 3], _particle: &str, _count: u32, _spread: [f64; 3], _speed: f32) {}

    /// Sets the biome where `pos` is, e.g. `minecraft:plains`. The server may apply it to
    /// a small cell of blocks around it. Returns false if it cannot or the biome is unknown.
    fn set_biome(&self, _pos: BlockPos, _biome: &str) -> bool {
        false
    }

    /// Sets the time of day in ticks (1000 is morning). Platforms without it do nothing.
    fn set_time_of_day(&self, _ticks: u64) {}

    /// True if the world's difficulty is peaceful, where hostile mobs cannot exist.
    fn is_peaceful(&self) -> bool {
        false
    }

    /// Sets how much health a mob has left.
    fn set_mob_health(&self, _id: MobId, _health: f32) {}

    /// Makes a mob and returns the server's number for it, or `None` if it could not be
    /// made. `boss` marks the one a fight is about.
    async fn spawn_mob(&self, _at: [f64; 3], _spec: &MobSpec, _boss: bool) -> Option<MobId> {
        None
    }

    /// Where a mob made with [`spawn_mob`](Self::spawn_mob) is and how it is doing. `None`
    /// once it is dead or gone.
    fn mob(&self, _id: MobId) -> Option<MobState> {
        None
    }

    async fn move_mob(&self, _id: MobId, _to: [f64; 3]) {}

    fn remove_mob(&self, _id: MobId) {}
    /// Gives a mob a push, in blocks a tick.
    fn fling_mob(&self, _id: MobId, _velocity: [f64; 3]) {}
    /// True if someone has named the mob.
    fn mob_is_named(&self, _id: MobId) -> bool {
        false
    }

    /// Sets a mob on a player, unless it is already after someone.
    fn aim_mob(&self, _id: MobId, _at: &PlayerId) {}

    /// Removes mobs made with [`spawn_mob`](Self::spawn_mob) that are still around
    /// `center`, within `radius` blocks on x and z at any height.
    fn clear_spawned_mobs(&self, _center: BlockPos, _radius: i32) {}

    /// Drops `count` of an item on the ground, in as many stacks as it takes.
    async fn drop_item(&self, _at: [f64; 3], _item: &str, _count: u32) {}

    /// Shows a lightning flash that harms nothing.
    async fn strike_lightning(&self, _at: [f64; 3]) {}

    /// True while it rains (or snows) in the world.
    fn is_raining(&self) -> bool {
        false
    }

    /// The height of the highest block in a column that stops rain, if the platform
    /// knows it. Above it there is only sky.
    fn top_block_y(&self, _x: i32, _z: i32) -> Option<i32> {
        None
    }

    /// Every mob and dropped item in the loaded part of the world. Players are left out.
    fn creatures(&self) -> Vec<Creature> {
        Vec::new()
    }

    /// Hurts a mob by `amount` health points (2 to a heart).
    async fn hurt_mob(&self, _id: MobId, _amount: f32) {}
}

/// A mob or a dropped item, as [`WorldAccess::creatures`] lists them.
#[derive(Clone, Debug, PartialEq)]
pub struct Creature {
    pub id: MobId,
    /// The entity type, e.g. `minecraft:zombie`, or `minecraft:item` for a dropped item.
    pub kind: String,
    pub at: [f64; 3],
}

/// The places armour is worn, in the order [`PlayerHandle::armor`] gives them.
pub const ARMOR_SLOTS: [&str; 4] = ["helmet", "chestplate", "leggings", "boots"];

/// Whoever sent a command or is being talked to: usually an online player, sometimes the
/// console (Java BentoBox's `User`).
#[allow(async_fn_in_trait)]
pub trait PlayerHandle {
    /// False for the console.
    fn is_player(&self) -> bool {
        true
    }
    /// Their client language, e.g. `en_us` or `fr_fr`.
    fn locale(&self) -> String {
        crate::locale::DEFAULT_LANGUAGE.to_string()
    }
    /// True if they hold the permission node, e.g. `oneblock.island.team.invite`.
    async fn has_permission(&self, node: &str) -> bool;
    /// Puts the player in a game mode: `SURVIVAL`, `CREATIVE`, `ADVENTURE` or `SPECTATOR`.
    /// Does nothing for the console or on platforms without it.
    async fn set_game_mode(&self, _mode: &str) {}
    /// The player's game mode: SURVIVAL, CREATIVE, ADVENTURE or SPECTATOR.
    fn game_mode(&self) -> String {
        "SURVIVAL".into()
    }
    fn is_dead(&self) -> bool {
        false
    }
    fn id(&self) -> PlayerId;
    fn name(&self) -> String;
    /// Sends a chat message, written in MiniMessage (see [`crate::text`]).
    fn send_message(&self, message: &str);
    /// Shows a line above the hotbar for a moment.
    fn send_action_bar(&self, _message: &str) {}
    /// How many of the items asked for the player carries.
    async fn count_item(&self, _wanted: &crate::items::ItemMatch) -> u32 {
        0
    }
    /// Takes up to `count` of the items asked for from the player. Returns how many were
    /// taken.
    async fn take_item(&self, _wanted: &crate::items::ItemMatch, _count: u32) -> u32 {
        0
    }
    /// Gives the player an item. What does not fit is dropped at their feet. The slot is
    /// not used.
    async fn give_item(&self, _item: &crate::gamemode::ChestItem) {}
    /// The player's experience, in points.
    fn experience(&self) -> i32 {
        0
    }
    /// Adds experience points; takes them if `points` is negative.
    async fn add_experience(&self, _points: i32) {}
    /// One of the player's statistics by its Bukkit name, e.g. `MOB_KILLS`. `None` if
    /// the server does not keep it.
    fn statistic(&self, _name: &str) -> Option<i64> {
        None
    }
    /// True if the player's client can show dialogs.
    fn supports_dialogs(&self) -> bool {
        false
    }
    /// Shows a title and subtitle in the middle of the player's screen for `stay` ticks.
    fn show_title(&self, _title: &str, _subtitle: &str, _stay: u32) {}
    /// The id of the item in the player's main hand, e.g. `minecraft:stone`.
    async fn held_item(&self) -> Option<String> {
        None
    }
    /// If the player's main hand holds exactly one `from`, puts a `to` there in its
    /// place: an empty bucket filling. Returns whether it did.
    async fn swap_held_item(&self, _from: &str, _to: &str) -> bool {
        false
    }
    /// The block the player is looking at, if there is one within `reach` blocks.
    fn looked_at_block(&self, _reach: f64) -> Option<BlockPos> {
        None
    }
    /// True for a server operator.
    fn is_op(&self) -> bool {
        false
    }
    /// Whether the player has fallen some way and not landed yet.
    fn is_falling(&self) -> bool {
        false
    }
    /// The kind of thing the player rides, e.g. `minecraft:oak_boat`, if any.
    fn vehicle(&self) -> Option<String> {
        None
    }
    /// The item worn in each of [`ARMOR_SLOTS`], e.g. `minecraft:iron_helmet`.
    async fn armor(&self) -> [Option<String>; 4] {
        [None, None, None, None]
    }
    /// The player's armour points: 20 for a full set of diamond.
    fn armor_points(&self) -> f64 {
        0.0
    }
    /// Wears each piece of armour the player has on by `amount`, breaking what wears out.
    async fn wear_armor(&self, _amount: u32) {}
    /// Hurts the player by `amount` health points (2 to a heart).
    async fn hurt(&self, _amount: f32) {}
    /// The player's health points.
    fn health(&self) -> f32 {
        20.0
    }
    /// Gives the player a status effect, e.g. `minecraft:blindness`, for some seconds.
    /// `amplifier` 0 is level I.
    async fn add_effect(&self, _effect: &str, _seconds: u32, _amplifier: u8) {}
    /// True while the player has the status effect.
    fn has_effect(&self, _effect: &str) -> bool {
        false
    }
    /// Everything about the player that `parts` names, e.g. to give it back later with
    /// [`restore_state`](Self::restore_state). An error, naming the reason, if anything
    /// the player has cannot be saved exactly; nothing about the player changes.
    async fn save_state(&self, _parts: &StateParts) -> Result<PlayerState, String> {
        Err("this platform cannot save a player's state".into())
    }
    /// The items of a saved state that the server can no longer make.
    async fn unreadable_items(&self, _state: &PlayerState) -> Vec<Nbt> {
        Vec::new()
    }
    /// Makes the player what `state` says, in all that `parts` names. What the state does
    /// not have is as for a new player: no items, full health and food, no experience.
    async fn restore_state(&self, _state: &PlayerState, _parts: &StateParts) {}
    /// A note kept on the player under a name. The server saves it together with what the
    /// player carries, so the two always belong together, even after a crash.
    async fn note(&self, _name: &str) -> Option<String> {
        None
    }
    async fn set_note(&self, _name: &str, _value: &str) {}
    /// Closes a container the player has open, which puts what they were moving with the
    /// mouse back.
    async fn close_container(&self) {}
    /// Where the player is standing.
    fn position(&self) -> [f64; 3];
    /// The name of the world the player is in.
    fn world(&self) -> String;
}

/// Work to run later in a callback of its own. It is given a fresh platform.
pub type Task<P> = Box<dyn FnOnce(P) -> Pin<Box<dyn Future<Output = ()>>> + Send>;

/// The server as a whole.
#[allow(async_fn_in_trait)]
pub trait Platform: Sized + 'static {
    type World: WorldAccess;
    type Player: PlayerHandle;

    fn world(&self, name: &str) -> Option<Self::World>;

    /// The player, if they are online.
    fn player(&self, id: &PlayerId) -> Option<Self::Player>;

    /// The online player with this name, ignoring case.
    fn player_by_name(&self, name: &str) -> Option<Self::Player>;

    async fn teleport(&self, player: &Self::Player, world: &str, pos: [f64; 3]) -> Result<(), PlatformError>;

    /// Teleports a player and turns them to look a given way: `yaw` and `pitch` in
    /// degrees, as the game counts them (yaw 0 is south, 90 west; pitch 90 is down).
    async fn teleport_facing(&self, player: &Self::Player, world: &str, pos: [f64; 3], _yaw: f32, _pitch: f32) -> Result<(), PlatformError> {
        self.teleport(player, world, pos).await
    }

    /// Writes to the server log, as an error or as information.
    /// Sends a player to where new players arrive on the server.
    async fn send_to_spawn(&self, _player: &Self::Player) -> Result<(), PlatformError> {
        Ok(())
    }

    fn log(&self, _error: bool, _message: &str) {}

    /// Whether a player can see another, both online: not if that one is hidden from them.
    fn can_see(&self, _who: &PlayerId, _other: &PlayerId) -> bool {
        true
    }

    /// Shows a player a dialog. A click on one of its buttons comes back through
    /// [`crate::BentoBox::dialog_click`].
    async fn show_dialog(&self, player: &Self::Player, dialog: &crate::dialogs::Dialog);

    /// Runs a server command, as the console or as a player. Returns false if it could
    /// not be run.
    async fn run_command(&self, by: Option<&Self::Player>, command: &str) -> bool;

    /// The players who are online.
    fn online_players(&self) -> Vec<Self::Player>;

    /// Shows a bar across the top of the screen to `viewers` and nobody else, making it if
    /// need be. `key` names the bar, `title` is MiniMessage and `progress` runs 0 to 1.
    /// `color` is RED, WHITE, PINK, BLUE, GREEN, YELLOW or PURPLE and `style` SOLID or
    /// SEGMENTED_6, _10, _12 or _20; anything else gives a solid red bar.
    async fn show_bar(&self, _key: &str, _title: &str, _progress: f32, _color: &str, _style: &str, _viewers: &[PlayerId]) {}

    async fn remove_bar(&self, _key: &str) {}

    /// Shows a panel to a player as a chest menu whose items cannot be taken. If the
    /// player is looking at a menu with the same title and size, only its items change.
    async fn show_panel(&self, _player: &Self::Player, _panel: &Panel) {}

    /// Closes the menu a player has open.
    async fn close_panel(&self, _player: &Self::Player) {}

    /// Whether the game has an item of this name. True if the platform cannot tell.
    async fn item_exists(&self, _item: &str) -> bool {
        true
    }

    /// Milliseconds since the Unix epoch.
    fn now_ms(&self) -> u64;

    /// Runs `task` after `ticks` server ticks, in a new callback.
    ///
    /// Anything that must wait for the server (a chunk to load, a block to finish
    /// breaking) has to be done this way. The server cannot call back into the plugin
    /// while one of the plugin's callbacks is still waiting, so waiting inside a callback
    /// locks the plugin up.
    fn run_later(&self, ticks: u64, task: Task<Self>);
}
