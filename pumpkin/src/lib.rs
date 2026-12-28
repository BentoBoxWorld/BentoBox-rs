//! The Pumpkin adapter. This is the only crate that may name Pumpkin plugin API types.
//!
//! A plugin crate calls [`export_plugin!`] with a game mode type; everything else happens
//! here: loading, the void world, commands and events.

use std::sync::Arc;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use bentobox_core::effects::AMBIENT_TICKS;
use bentobox_core::items::ItemMatch;
use bentobox_core::locale::DEFAULT_LANGUAGE;
use bentobox_core::{
    BOSS_TICKS, BentoBox, BlockPos, Bounds, BreakOutcome, ChestItem, Click, CommandSpec, Completes, Env, Flag, FoundEntity, GameMode, Hurt, JsonFileStorage,
    MobId, MobSpec, MobState, Panel, PanelItem, Platform, PlatformError, PlayerHandle, PlayerId, PlayerState, Replacement, Root, StateParts, Task, WorldAccess,
};
use pumpkin_plugin_api::command::{
    Arg, ArgumentType, Command, CommandError, CommandNode, CommandSender, CommandSuggestion, CommandSuggestions, ConsumedArgs, StringType, SuggestionRequest,
};
use pumpkin_plugin_api::commands::{CommandHandler, CommandSuggestionHandler};
use pumpkin_plugin_api::events::{
    AreaEffectCloudApplyEvent, BlockBreakEvent, BlockBrushEvent, BlockBurnEvent, BlockDamageEvent, BlockExplodeEvent, BlockFormEvent, BlockPhysicsEvent,
    BlockPistonExtendEvent, BlockPistonRetractEvent, BlockPlaceEvent, BlockSpreadEvent, DialogClickActionEvent, EntityChangeBlockEvent, EntityCombustEvent,
    EntityDamageByEntityEvent, EntityDamageEvent, EntityDeathEvent, EntityExplodeEvent, EntityPickupItemEvent, EntityPortalEvent, EntityPotionEffectEvent,
    EntitySpawnEvent, EntityTargetEvent, EventHandler, EventPriority, EventRef, InventoryClickEvent, InventoryCloseEvent, LingeringPotionSplashEvent,
    PlayerBucketEmptyEvent, PlayerBucketFillEvent, PlayerChangedWorldEvent, PlayerChatEvent, PlayerCommandPreprocessEvent, PlayerDeathEvent,
    PlayerDropItemEvent, PlayerInteractEntityEvent, PlayerInteractEvent, PlayerJoinEvent, PlayerLeaveEvent, PlayerMoveEvent, PlayerSpawnLocationEvent,
    PlayerTeleportEvent, PotionSplashEvent, ProjectileHitEvent, ProjectileLaunchEvent, SignChangeEvent, TntPrimeEvent,
};
use pumpkin_plugin_api::host::boss_bar::{BossBar, BossBarColor, BossBarDivision};
use pumpkin_plugin_api::host::common::ClickType;
use pumpkin_plugin_api::host::common::{BlockPos as HostPos, GameMode as GameModeKind, Hand, NbtEntry, NbtTag, NbtTree};
use pumpkin_plugin_api::host::event::{EntityInteractionAction, InteractAction};
use pumpkin_plugin_api::host::game_rules::GameRule;
use pumpkin_plugin_api::host::gui::Gui;
use pumpkin_plugin_api::host::inventory::Inventory;
use pumpkin_plugin_api::host::permission::PermissionLevel;
use pumpkin_plugin_api::host::permission::{Permission, PermissionDefault};
use pumpkin_plugin_api::host::screens::Screen;
use pumpkin_plugin_api::host::server::CommandSender as ServerCommandSender;
use pumpkin_plugin_api::host::sounds::SoundCategory;
use pumpkin_plugin_api::host::status_effect::{StatusEffectInstance, StatusEffectType};
use pumpkin_plugin_api::host::world::{BlockFlags, EquipmentSlot};
use pumpkin_plugin_api::host::world::{WorldDifficulty, resolve_block_state};
use pumpkin_plugin_api::worldgen::{ChunkGenerator, register_chunk_generator};
use pumpkin_plugin_api::{Attribute, DamageType, PersistentDataHolder};
use pumpkin_plugin_api::{BillboardMode, TextAlignment, TextDisplayEntity};
use pumpkin_plugin_api::{Context, Dimension, Player, PluginMetadata, Server, World, scheduler, text::TextComponent};
use tracing::{error, info, warn};

mod biomes;
mod entity_types;
mod particles;
mod player_state;

/// Re-export for [`export_plugin!`]. Not for use elsewhere.
#[doc(hidden)]
pub use bentobox_core as core;
#[doc(hidden)]
pub use pumpkin_plugin_api as api;

/// Exports the Pumpkin plugin for one or more game mode types.
///
/// ```ignore
/// bentobox_pumpkin::export_plugin!(bentobox_oneblock::OneBlock, bentobox_bskyblock::BSkyBlock);
/// ```
///
/// A game mode may be left out by an attribute, which is how the plugin crate builds
/// with only the ones whose cargo feature is on:
///
/// ```ignore
/// bentobox_pumpkin::export_plugin!(#[cfg(feature = "oneblock")] bentobox_oneblock::OneBlock);
/// ```
#[macro_export]
macro_rules! export_plugin {
    ($($(#[$only:meta])* $game_mode:ty),+ $(,)?) => {
        struct BentoBoxPlugin;

        impl $crate::api::Plugin for BentoBoxPlugin {
            fn new() -> Self {
                BentoBoxPlugin
            }

            fn metadata(&self) -> $crate::api::PluginMetadata {
                $crate::metadata()
            }

            async fn on_load(&self, context: $crate::api::Context) -> $crate::api::Result<()> {
                let mut game_modes = Vec::new();
                $(
                    $(#[$only])*
                    game_modes.push(<$game_mode as $crate::core::GameMode>::NAME);
                )+
                $(
                    $(#[$only])*
                    $crate::on_load::<$game_mode>(&context, &game_modes).await?;
                )+
                Ok(())
            }

            async fn on_unload(&self, _context: $crate::api::Context) -> $crate::api::Result<()> {
                Ok(())
            }
        }

        $crate::api::register_plugin!(BentoBoxPlugin);
    };
}

#[doc(hidden)]
pub fn metadata() -> PluginMetadata {
    PluginMetadata {
        name: "bentobox".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        authors: vec!["tastybento".into()],
        description: "BentoBox island framework".into(),
        dependencies: vec![],
        // Island data and config live in the plugin's data folder.
        permissions: vec![pumpkin_plugin_api::permissions::FS_WRITE_DATA.into()],
    }
}

/// Rich text from a MiniMessage string.
fn text(message: &str) -> TextComponent {
    TextComponent::from_json(&bentobox_core::text::to_json(message)).unwrap_or_else(|_| TextComponent::text(&bentobox_core::text::to_plain(message)))
}

fn host_pos(p: BlockPos) -> HostPos {
    HostPos { x: p.x, y: p.y, z: p.z }
}

/// A void world: every generation phase leaves the chunk empty.
///
/// Known problem: on Pumpkin 0.3.0 clients draw blocks in these chunks dark although the
/// server's own light values are right. The cause is not pinned down; a layer of structure
/// void at the bottom of each chunk was tried and made no difference.
struct VoidGenerator;
impl ChunkGenerator for VoidGenerator {}

/// A world that is a sea: water from just above the bottom of the world up to the sea's
/// height, over a rolling floor if the game mode has one.
struct SeaGenerator {
    environment: bentobox_core::Environment,
    sea: bentobox_core::Sea,
    /// The nether's roof, as [`roof_states`] gives it. Empty for none.
    roof: Vec<(u8, i32, u8, u16)>,
}

/// The blocks of the nether's roof in any chunk: column, how far below the top of the
/// world, and block state.
fn roof_states() -> Vec<(u8, i32, u8, u16)> {
    let state = |block: &str| resolve_block_state(block, &[]);
    bentobox_core::roof::nether_roof().into_iter().filter_map(|([x, down, z], block)| Some((x as u8, down, z as u8, state(block)?))).collect()
}

fn put_roof(chunk: &pumpkin_plugin_api::host::world::ChunkBuffer, roof: &[(u8, i32, u8, u16)]) {
    let above = chunk.min_y() + chunk.height() as i32;
    for (x, down, z, state) in roof {
        chunk.set_block(*x, above - down, *z, *state);
    }
}

/// An empty nether with a roof.
struct RoofGenerator {
    roof: Vec<(u8, i32, u8, u16)>,
}

impl ChunkGenerator for RoofGenerator {
    async fn generate_noise(&self, chunk: pumpkin_plugin_api::host::world::ChunkBuffer) {
        put_roof(&chunk, &self.roof);
    }
}

impl SeaGenerator {
    fn state(block: &str) -> Option<u16> {
        resolve_block_state(block, &[])
    }
}

impl ChunkGenerator for SeaGenerator {
    async fn generate_biomes(&self, chunk: pumpkin_plugin_api::host::world::ChunkBuffer) {
        // One biome for the whole world. A name this server does not know leaves the
        // overworld a warm ocean, as in Java.
        let fallback = match self.environment {
            bentobox_core::Environment::Normal => "minecraft:warm_ocean",
            bentobox_core::Environment::Nether => "minecraft:nether_wastes",
            bentobox_core::Environment::TheEnd => "minecraft:the_end",
        };
        if let Some(biome) = biomes::biome(&self.sea.biome).or_else(|| biomes::biome(fallback)) {
            chunk.fill_biome(biome);
        }
    }

    async fn generate_noise(&self, chunk: pumpkin_plugin_api::host::world::ChunkBuffer) {
        use bentobox_core::sea::{FLOOR_TOP_DEPTH, floor_blocks, floor_surface, floor_top};
        put_roof(&chunk, &self.roof);
        let (bottom, top) = (chunk.min_y(), self.sea.height);
        let Some(water) = Self::state(&self.sea.block) else { return };
        if top <= bottom {
            return;
        }
        chunk.fill_cuboid(0, bottom + 1, 0, 15, top, 15, water);
        if !self.sea.floor {
            return;
        }
        // Bedrock under everything, so that sand does not fall into the void.
        if let Some(bedrock) = Self::state("minecraft:bedrock") {
            chunk.fill_layer(bottom, bedrock);
        }
        let overworld = self.environment == bentobox_core::Environment::Normal;
        let (lower, upper) = floor_blocks(self.environment);
        let (Some(lower), Some(upper)) = (Self::state(lower), Self::state(upper)) else { return };
        // The few kinds of block on top of a floor are looked up once for the chunk.
        let mut states: HashMap<&'static str, Option<u16>> = HashMap::new();
        let mut state = |block: &'static str| *states.entry(block).or_insert_with(|| Self::state(block));
        let (start_x, start_z) = (chunk.x() << 4, chunk.z() << 4);
        for x in 0..16u8 {
            for z in 0..16u8 {
                let (wx, wz) = (start_x + i32::from(x), start_z + i32::from(z));
                // The highest block of the floor, which stays under the sea.
                let floor = floor_top(wx, wz).min(top) - 1;
                if floor <= bottom {
                    continue;
                }
                let split = (floor - FLOOR_TOP_DEPTH).max(bottom);
                if split > bottom {
                    chunk.fill_cuboid(x, bottom + 1, z, x, split, z, lower);
                }
                chunk.fill_cuboid(x, split + 1, z, x, floor, z, upper);
                if overworld && let Some(block) = state(floor_surface(wx, wz)) {
                    chunk.set_block(x, floor, z, block);
                }
            }
        }
    }

    async fn generate_features(&self, chunk: pumpkin_plugin_api::host::world::ChunkBuffer) {
        // Sulfur vents, where the sea has them. They lie within their chunk.
        let (start_x, start_z) = (chunk.x() << 4, chunk.z() << 4);
        for (pos, block) in bentobox_core::vents::vent_blocks(chunk.x(), chunk.z(), &self.sea) {
            let spec = bentobox_core::BlockSpec::parse(block);
            let properties: Vec<(String, String)> = spec.properties.iter().map(|(key, value)| (key.clone(), value.clone())).collect();
            if let Some(state) = resolve_block_state(&spec.name, &properties) {
                chunk.set_block((pos.x - start_x) as u8, pos.y, (pos.z - start_z) as u8, state);
            }
        }
    }
}

/// Each game mode keeps its data in a folder of its own, `database/<game mode>`. Data
/// saved before there could be more than one game mode lies in `database` itself, and is
/// moved to the folder of the game mode whose islands it holds.
fn database_of(data_dir: &std::path::Path, game_mode: &str, game_modes: &[&str]) -> std::path::PathBuf {
    let (database, own) = (data_dir.join("database"), data_dir.join("database").join(game_mode));
    let is_ours = |name: &std::ffi::OsStr| name.to_str().is_some_and(|name| name.starts_with(&format!("{game_mode}_")));
    let old_islands = std::fs::read_dir(database.join("Island")).map(|files| files.flatten().any(|file| is_ours(&file.file_name())));
    if !own.exists() && old_islands.unwrap_or(false) && std::fs::create_dir_all(&own).is_ok() {
        for table in std::fs::read_dir(&database).into_iter().flatten().flatten() {
            let name = table.file_name();
            if !game_modes.iter().any(|game_mode| name == *game_mode) && std::fs::rename(table.path(), own.join(&name)).is_err() {
                warn!("{game_mode}: could not move {} to {}", table.path().display(), own.display());
            }
        }
        info!("{game_mode}: moved its saved data to {}", own.display());
    }
    own
}

/// The game modes that are running, for `/bentobox`.
static GAMES: Shared<Vec<bentobox_core::GameInfo>> = Shared::new();
/// Every game mode's worlds, which are never the server's main world.
static GAME_WORLDS: Shared<Vec<String>> = Shared::new();
/// Worlds whose weather is flipped just now: see [`WeatherSync`].
static WEATHER_FLIPS: Shared<Vec<String>> = Shared::new();
/// Mobs spawned as babies that clients have yet to be told are babies, by UUID.
static NEW_BABIES: Shared<Vec<String>> = Shared::new();

#[doc(hidden)]
pub async fn on_load<G: GameMode>(context: &Context, game_modes: &[&str]) -> Result<(), String> {
    let data_dir = std::path::PathBuf::from(context.get_data_folder());
    std::fs::create_dir_all(&data_dir).map_err(|e| format!("cannot use the data folder ({e}). Approve the fs.write.data permission for bentobox."))?;
    let server = context.get_server();
    let storage = Arc::new(JsonFileStorage::new(database_of(&data_dir, G::NAME, game_modes)));
    let blocks = pumpkin_plugin_api::world::get_all_block_names().into_iter().map(|name| name.trim_start_matches("minecraft:").to_string());
    let blocks = Arc::new(blocks.filter(|name| name != "air" && !name.ends_with("_air")).collect());
    let env = Env { storage, data_dir, minecraft_version: server.get_minecraft_version(), blocks };
    let bentobox = Arc::new(BentoBox::<G>::load(&env)?);
    let own_worlds: Vec<String> = bentobox.game_mode.settings().all_worlds();
    GAME_WORLDS.with(|worlds| worlds.borrow_mut().extend(own_worlds));
    bentobox.resume_deletions(&PumpkinPlatform { server: context.get_server() });
    // Pumpkin shows players in a plugin world the main world's time of day while the
    // plugin world keeps its own, which starts again at every restart. Mobs then burn in
    // what players see as night. Until that is fixed, the two clocks are kept together:
    // when someone sets the time in either world, the other follows.
    let game_world = bentobox.game_mode.settings().world_name.clone();
    let last_seen = Arc::new(std::sync::Mutex::new(None::<(i64, i64)>));
    scheduler::schedule_repeating_task(TIME_SYNC_TICKS, TIME_SYNC_TICKS, move |server| {
        let (game_world, last_seen) = (game_world.clone(), last_seen.clone());
        async move {
            let (Some(game), Some(main)) = (server.get_world_by_name(&game_world), main_world(&server, &game_world)) else { return };
            let now = (game.get_time_of_day() as i64, main.get_time_of_day() as i64);
            let before = last_seen.lock().unwrap().replace(now);
            let agreed = match clock_to_follow(before, now, TIME_SYNC_TICKS as i64) {
                None => return,
                Some(Clock::Game) => {
                    main.set_time_of_day(now.0 as u64);
                    now.0
                }
                Some(Clock::Main) => {
                    game.set_time_of_day(now.1 as u64);
                    now.1
                }
            };
            *last_seen.lock().unwrap() = Some((agreed, agreed));
        }
    });
    let gm = bentobox.game_mode.name().to_string();
    let settings = bentobox.game_mode.settings().clone();

    // The world and its generator must be set up on every start, before any chunk loads.
    let dimensions = [Dimension::Overworld, Dimension::Nether, Dimension::End];
    for (environment, dimension) in bentobox_core::Environment::ALL.into_iter().zip(dimensions) {
        if let Some(name) = settings.standard_world(environment) {
            // The server's own terrain.
            server.create_world(name, dimension).await;
        } else if let Some(name) = settings.world_for(environment) {
            let world = server.create_world(name, dimension).await;
            let roof = settings.nether_roof && environment == bentobox_core::Environment::Nether;
            let generator = match settings.sea(environment) {
                Some(sea) => register_chunk_generator(SeaGenerator { environment, sea, roof: if roof { roof_states() } else { Vec::new() } }),
                None if roof => register_chunk_generator(RoofGenerator { roof: roof_states() }),
                None => register_chunk_generator(VoidGenerator),
            };
            world.set_chunk_generator(generator);
        }
    }

    for (permission, description, allowed) in bentobox.extra_permissions() {
        let node = host_node(&bentobox.permission_node(&permission));
        let default = if allowed { PermissionDefault::Allow } else { PermissionDefault::Op(PermissionLevel::Two) };
        if let Err(e) = context.register_permission(&Permission { node: node.clone(), description, default, children: vec![] }) {
            warn!("could not register permission {node}: {e}");
        }
    }
    // The framework's own command, once. Any game mode can answer it.
    GAMES.with(|games| games.borrow_mut().push(bentobox.game_info()));
    if game_modes.last() == Some(&G::NAME) {
        let node = host_node("version");
        let tr = |key: &str| bentobox_core::text::to_plain(&bentobox.tr(DEFAULT_LANGUAGE, key, &[]));
        let description = tr("commands.bentobox.version.description");
        let default = PermissionDefault::Op(PermissionLevel::Two);
        if let Err(e) = context.register_permission(&Permission { node: node.clone(), description, default, children: vec![] }) {
            warn!("could not register permission {node}: {e}");
        }
        let names: Vec<String> = bentobox_core::ABOUT_COMMAND.map(String::from).to_vec();
        let mut command = Command::new(&names, &tr("commands.bentobox.description")).execute(AboutRunner { bentobox: bentobox.clone(), words: &[] });
        command = command.then(CommandNode::literal(bentobox_core::ABOUT_HELP).execute(AboutRunner { bentobox: bentobox.clone(), words: &[] }));
        for word in bentobox_core::ABOUT_VERSION {
            let words = &bentobox_core::ABOUT_VERSION[..1];
            command = command.then(CommandNode::literal(word).execute(AboutRunner { bentobox: bentobox.clone(), words }));
        }
        context.register_command(command, node).await;
    }
    // Both command trees are registered the same way, straight from the core's specs.
    // Commands can share a permission, which is registered once.
    let mut registered = std::collections::HashSet::new();
    for (root, default) in [(Root::Player, PermissionDefault::Allow), (Root::Admin, PermissionDefault::Op(PermissionLevel::Two))] {
        let tree = bentobox.command_tree(root);
        for spec in tree.all() {
            let node = host_node(&bentobox.permission_node(spec.permission));
            if !registered.insert(node.clone()) {
                continue;
            }
            let default = if spec.ops_only { PermissionDefault::Op(PermissionLevel::Two) } else { default };
            let description = bentobox_core::text::to_plain(&bentobox.tr(DEFAULT_LANGUAGE, &format!("{}.description", spec.locale_key()), &[]));
            if let Err(e) = context.register_permission(&Permission { node: node.clone(), description, default, children: vec![] }) {
                warn!("could not register permission {node}: {e}");
            }
        }
        let aliases = match root {
            Root::Player => &settings.player_command_aliases,
            Root::Admin => &settings.admin_command_aliases,
        };
        let handler = || CommandRunner { bentobox: bentobox.clone(), root, path: Vec::new(), params: vec![ARGS.to_string()] };
        let mut command =
            Command::new(aliases, &bentobox_core::text::to_plain(&bentobox.tr(DEFAULT_LANGUAGE, &format!("{}.description", tree.locale_key()), &[])))
                .execute(handler());
        for child in &tree.children {
            for word in std::iter::once(child.label).chain(child.aliases.iter().copied()) {
                command = command.then(command_node(&bentobox, root, child, word, &[]));
            }
        }
        // Words after the root that are not a subcommand still reach the core, which
        // answers with the help line.
        command = command.then(CommandNode::argument(ARGS, &ArgumentType::String(StringType::Greedy)).execute(handler()));
        context.register_command(command, host_node(&bentobox.permission_node(tree.permission))).await;
    }

    context.register_event_handler(BreakHandler { bentobox: bentobox.clone() }, EventPriority::Normal, true);
    context.register_event_handler(PhysicsHandler { bentobox: bentobox.clone() }, EventPriority::Normal, true);
    context.register_event_handler(FormHandler { bentobox: bentobox.clone() }, EventPriority::Normal, true);
    context.register_event_handler(ChangeBlockHandler { bentobox: bentobox.clone() }, EventPriority::Normal, true);
    context.register_event_handler(DamageHandler { bentobox: bentobox.clone() }, EventPriority::Normal, true);
    context.register_event_handler(SignHandler { bentobox: bentobox.clone() }, EventPriority::Normal, true);
    let ambient = bentobox.clone();
    scheduler::schedule_repeating_task(AMBIENT_TICKS, AMBIENT_TICKS, move |server| {
        let bentobox = ambient.clone();
        async move {
            show_babies(&server).await;
            bentobox.ambient(&PumpkinPlatform { server }).await
        }
    });
    context.register_event_handler::<InventoryClickEvent, _>(Menus { bentobox: bentobox.clone() }, EventPriority::Normal, true);
    context.register_event_handler::<InventoryCloseEvent, _>(Menus { bentobox: bentobox.clone() }, EventPriority::Normal, true);
    context.register_event_handler::<DialogClickActionEvent, _>(Menus { bentobox: bentobox.clone() }, EventPriority::Normal, true);
    context.register_event_handler::<PlayerChatEvent, _>(Menus { bentobox: bentobox.clone() }, EventPriority::Lowest, true);
    let arrivals = Arc::new(std::sync::Mutex::new(Arrivals::default()));
    let (seconds, lately) = (bentobox.clone(), arrivals.clone());
    scheduler::schedule_repeating_task(20, 20, move |server| {
        let (bentobox, arrivals) = (seconds.clone(), lately.clone());
        async move {
            let platform = PumpkinPlatform { server };
            let newborn = std::mem::take(&mut arrivals.lock().unwrap().newborn);
            for (world, id, at) in newborn {
                if let Some(mob) = platform.server.get_world_by_name(&world).and_then(|world| world.get_entity_by_id(id)) {
                    bentobox.mob_spawned(&world, id, &kind_of(&mob), at);
                }
            }
            bentobox.keep_mobs_home(&platform);
            bentobox.game_mode.every_second(&bentobox, &platform).await;
            bentobox_core::AddonSet::every_second(&bentobox.addons, &bentobox, &platform).await;
        }
    });
    let bosses = bentobox.clone();
    scheduler::schedule_repeating_task(BOSS_TICKS, BOSS_TICKS, move |server| {
        let bentobox = bosses.clone();
        async move { bentobox.tick_bosses(&PumpkinPlatform { server }).await }
    });
    context.register_event_handler::<EntityDamageEvent, _>(BossGuard { bentobox: bentobox.clone() }, EventPriority::Normal, true);
    context.register_event_handler::<EntityDamageByEntityEvent, _>(BossGuard { bentobox: bentobox.clone() }, EventPriority::Normal, true);
    context.register_event_handler::<EntityCombustEvent, _>(BossGuard { bentobox: bentobox.clone() }, EventPriority::Normal, true);
    context.register_event_handler::<EntityDeathEvent, _>(BossGuard { bentobox: bentobox.clone() }, EventPriority::Normal, true);
    context.register_event_handler::<PlayerDeathEvent, _>(BossGuard { bentobox: bentobox.clone() }, EventPriority::Normal, true);
    context.register_event_handler(RespawnHandler { bentobox: bentobox.clone() }, EventPriority::Normal, true);
    context.register_event_handler(Portals { bentobox: bentobox.clone() }, EventPriority::Normal, true);
    context.register_event_handler(WeatherSync { bentobox: bentobox.clone() }, EventPriority::Normal, true);
    context.register_event_handler::<PlayerJoinEvent, _>(Presence { bentobox: bentobox.clone() }, EventPriority::Normal, true);
    context.register_event_handler::<PlayerLeaveEvent, _>(Presence { bentobox: bentobox.clone() }, EventPriority::Normal, true);
    context.register_event_handler::<PlayerChangedWorldEvent, _>(Presence { bentobox: bentobox.clone() }, EventPriority::Normal, true);
    // Protection runs first, so nothing else acts on an event that is going to be refused.
    let shots = Arc::new(std::sync::Mutex::new(HashMap::new()));
    macro_rules! protect {
        ($($event:ty),*) => {$(
            context.register_event_handler::<$event, _>(Protection { bentobox: bentobox.clone(), shots: shots.clone(), arrivals: arrivals.clone() }, EventPriority::Lowest, true);
        )*};
    }
    protect!(
        EntityDamageByEntityEvent,
        PlayerDropItemEvent,
        BlockPlaceEvent,
        PlayerBucketEmptyEvent,
        PlayerBucketFillEvent,
        PlayerInteractEvent,
        PlayerInteractEntityEvent,
        EntityPickupItemEvent,
        PlayerTeleportEvent,
        PlayerCommandPreprocessEvent,
        PlayerMoveEvent,
        EntityDamageEvent,
        EntityTargetEvent,
        BlockSpreadEvent,
        BlockBurnEvent,
        BlockExplodeEvent,
        EntityExplodeEvent,
        BlockPistonExtendEvent,
        BlockPistonRetractEvent,
        BlockBrushEvent,
        ProjectileLaunchEvent,
        ProjectileHitEvent,
        TntPrimeEvent,
        EntitySpawnEvent,
        EntityPotionEffectEvent,
        PotionSplashEvent,
        LingeringPotionSplashEvent,
        AreaEffectCloudApplyEvent
    );

    // Spawn protection covers the middle of every overworld, the game world included,
    // and nothing a plugin can call turns it off.
    let protected = context.get_server().get_spawn_protection_radius();
    if protected > 0 {
        warn!(
            "{gm}: spawn_protection is {protected} in pumpkin.toml. Players who are not ops cannot build within {protected} blocks of the middle of {}, where the first island is. Set spawn_protection = 0.",
            settings.world_name
        );
    }

    for warning in bentobox_core::AddonSet::load_warnings(&bentobox.addons) {
        warn!("{gm}: {warning}");
    }
    for warning in bentobox.panel_warnings() {
        warn!("{gm}: {warning}");
    }
    for warning in bentobox.game_mode.load_warnings() {
        warn!("{gm}: {warning}");
    }
    for warning in &bentobox.blueprints.warnings {
        warn!("{gm}: {warning}");
    }
    let mut unknown: Vec<(String, String)> = bentobox.game_mode.mobs_named();
    unknown.retain(|(_, mob)| entity_types::entity_type(mob).is_none());
    unknown.sort();
    unknown.dedup();
    for (place, mob) in unknown {
        warn!("{gm}: {place}: this server has no mob called {mob}; it will not appear");
    }

    info!(
        "BentoBox loaded {gm}: world {}, {} islands, command /{}",
        settings.world_name,
        bentobox.islands.lock().unwrap().len(),
        settings.player_command_aliases.first().map_or("?", String::as_str)
    );
    Ok(())
}

// ---------------------------------------------------------------------------------------
// Platform traits
// ---------------------------------------------------------------------------------------

struct PumpkinPlatform {
    server: Server,
}

impl PumpkinPlatform {
    async fn teleport_looking(&self, player: &PumpkinPlayer, world: &str, pos: [f64; 3], facing: Option<(f32, f32)>) -> Result<(), PlatformError> {
        let Some(world) = self.server.get_world_by_name(world) else {
            return Err(PlatformError(format!("world {world} is not loaded")));
        };
        // Someone who is falling keeps their speed through a teleport and would land hard.
        player.player.set_velocity((0.0, 0.0, 0.0));
        soften_landing(&player.player);
        let (yaw, pitch) = (facing.map(|f| f.0), facing.map(|f| f.1));
        // A short way within a world, a plain teleport. Pumpkin's teleport to another world
        // also works within one, but sends the player there as if from another dimension, and
        // other players can be left seeing them where they were, or only their name. A plain
        // teleport sends no land with it, though, so further away the player would arrive
        // before the ground under them and fall, or be hurt by blocks they cannot see.
        let (x, _, z) = player.player.get_position();
        let near = (pos[0] - x).hypot(pos[2] - z) <= NEAR_TELEPORT;
        if near && player.player.get_world().get_name() == world.get_name() {
            player.player.teleport((pos[0], pos[1], pos[2]), yaw, pitch, world).await;
        } else {
            player.player.teleport_world(world, (pos[0], pos[1], pos[2]), yaw, pitch).await;
        }
        Ok(())
    }
}

impl Platform for PumpkinPlatform {
    type World = PumpkinWorld;
    type Player = PumpkinPlayer;

    fn world(&self, name: &str) -> Option<PumpkinWorld> {
        self.server.get_world_by_name(name).map(|world| PumpkinWorld { main: main_world(&self.server, name), world })
    }

    fn player(&self, id: &PlayerId) -> Option<PumpkinPlayer> {
        let uuid = pumpkin_plugin_api::uuid::parse(&id.0)?;
        self.server.get_player_by_uuid(uuid).map(|player| PumpkinPlayer { player })
    }

    /// Pumpkin's own call for showing a dialog sends nothing (it cannot yet turn the
    /// dialog it is given into what the client reads), so the dialog is written out the
    /// way the game's /dialog command takes it and shown with that command.
    async fn show_dialog(&self, player: &PumpkinPlayer, dialog: &bentobox_core::Dialog) {
        if player.player.as_java().is_none() {
            return;
        }
        let component = |message: &str| serde_json::from_str::<serde_json::Value>(&bentobox_core::text::to_json(message)).unwrap_or_default();
        let button = |(label, id): &(String, String)| serde_json::json!({ "label": component(label), "action": { "type": "minecraft:custom", "id": id } });
        let mut shown = serde_json::json!({
            "title": component(&dialog.title),
            "body": dialog.body.iter().map(|line| serde_json::json!({ "type": "minecraft:plain_message", "contents": component(line) })).collect::<Vec<_>>(),
            "can_close_with_escape": dialog.closable,
        });
        // Two buttons are a yes and a no; more are a list to pick from.
        if let [yes, no] = dialog.buttons.as_slice() {
            shown["type"] = "minecraft:confirmation".into();
            shown["yes"] = button(yes);
            shown["no"] = button(no);
        } else {
            shown["type"] = "minecraft:multi_action".into();
            shown["columns"] = 1.into();
            shown["actions"] = dialog.buttons.iter().map(button).collect::<Vec<_>>().into();
        }
        // What is written is JSON, which the command reads as it does its own notation.
        let command = format!("dialog show {} {shown}", player.player.get_name());
        self.server.execute_command(command, ServerCommandSender::Console).await;
    }

    async fn item_exists(&self, item: &str) -> bool {
        // The server makes air of a name it does not know.
        !pumpkin_plugin_api::ItemStack::new(item, 1).get_registry_key().await.ends_with("air")
    }

    async fn run_command(&self, by: Option<&PumpkinPlayer>, command: &str) -> bool {
        match by {
            Some(player) => player.player.perform_command(command.to_string()).await,
            None => {
                self.server.execute_command(command.to_string(), ServerCommandSender::Console).await;
                true
            }
        }
    }

    async fn send_to_spawn(&self, player: &PumpkinPlayer) -> Result<(), PlatformError> {
        let game_world = player.player.get_world().get_name();
        let Some(world) = main_world(&self.server, &game_world) else {
            return Err(PlatformError("the server has no other world to send them to".into()));
        };
        let spawn = world.get_spawn_location().pos;
        let at = (f64::from(spawn.x) + 0.5, f64::from(spawn.y), f64::from(spawn.z) + 0.5);
        // The world's spawn point can be above the ground.
        soften_landing(&player.player);
        player.player.teleport_world(world, at, None, None).await;
        Ok(())
    }

    fn can_see(&self, who: &PlayerId, other: &PlayerId) -> bool {
        let (Some(who), Some(other)) = (self.player(who), self.player(other)) else { return true };
        who.player.can_see(other.player)
    }

    fn log(&self, is_error: bool, message: &str) {
        if is_error {
            error!("{message}");
        } else {
            info!("{message}");
        }
    }

    async fn show_bar(&self, key: &str, title: &str, progress: f32, color: &str, style: &str, viewers: &[PlayerId]) {
        let color = match color.trim().to_ascii_uppercase().as_str() {
            "WHITE" => BossBarColor::White,
            "PINK" => BossBarColor::Pink,
            "BLUE" => BossBarColor::Blue,
            "GREEN" => BossBarColor::Green,
            "YELLOW" => BossBarColor::Yellow,
            "PURPLE" => BossBarColor::Purple,
            _ => BossBarColor::Red,
        };
        let division = match style.trim().to_ascii_uppercase().as_str() {
            "SEGMENTED_6" => BossBarDivision::Notches6,
            "SEGMENTED_10" => BossBarDivision::Notches10,
            "SEGMENTED_12" => BossBarDivision::Notches12,
            "SEGMENTED_20" => BossBarDivision::Notches20,
            _ => BossBarDivision::NoDivision,
        };
        let known = BARS.with(|bars| bars.borrow().get(key).cloned());
        let (bar, seen) = match known {
            Some((bar, seen, shown)) => {
                // Only say what changed: the title is the one thing that often does.
                if shown != title {
                    bar.set_title(text(title)).await;
                }
                (bar, seen)
            }
            None => (Rc::new(BossBar::new(text(title), color, division)), Vec::new()),
        };
        bar.set_health(progress).await;
        for viewer in viewers.iter().filter(|v| !seen.contains(v)) {
            if let Some(player) = self.player(viewer) {
                bar.add_player(player.player).await;
            }
        }
        for gone in seen.iter().filter(|s| !viewers.contains(s)) {
            if let Some(player) = self.player(gone) {
                bar.remove_player(player.player).await;
            }
        }
        BARS.with(|bars| bars.borrow_mut().insert(key.to_string(), (bar, viewers.to_vec(), title.to_string())));
    }

    async fn show_panel(&self, player: &PumpkinPlayer, panel: &Panel) {
        let rows = panel.rows.clamp(1, 6);
        let slots = u32::from(rows) * 9;
        let id = player.id();
        // Change the items of a menu that is already up; open one otherwise.
        let open = MENUS.with(|menus| menus.borrow().get(&id).cloned());
        let open = open.filter(|(_, title, size, _)| *title == panel.title && *size == rows && player.player.has_open_inventory());
        if let Some((inventory, _, _, shown)) = open {
            // Only the items that differ, so that what the player points at is left alone
            // unless it is what changed.
            for slot in 0..slots {
                let item = panel.items.iter().find(|item| item.slot == slot);
                if item == shown.iter().find(|item| item.slot == slot) {
                    continue;
                }
                let stack = match item {
                    Some(item) => Some(panel_stack(item).await),
                    None => None,
                };
                inventory.set_item(slot, stack).await;
            }
            MENUS.with(|menus| menus.borrow_mut().insert(id, (inventory, panel.title.clone(), rows, panel.items.clone())));
            return;
        }
        let gui = Gui::new(screen(rows), text(&panel.title));
        gui.set_allow_grab_items(false).await;
        gui.set_allow_put_items(false).await;
        for item in panel.items.iter().filter(|item| item.slot < slots) {
            gui.set_item(item.slot, panel_stack(item).await).await;
        }
        let inventory = Rc::new(gui.get_inventory().await);
        // Opening closes whatever menu was up, which forgets it; remember this one after.
        player.player.open_gui(gui).await;
        MENUS.with(|menus| menus.borrow_mut().insert(id, (inventory, panel.title.clone(), rows, panel.items.clone())));
    }

    async fn close_panel(&self, player: &PumpkinPlayer) {
        player.player.close_inventory().await;
    }

    async fn remove_bar(&self, key: &str) {
        if let Some((bar, ..)) = BARS.with(|bars| bars.borrow_mut().remove(key)) {
            bar.remove_all().await;
        }
    }

    fn online_players(&self) -> Vec<PumpkinPlayer> {
        self.server.get_all_players().into_iter().map(|player| PumpkinPlayer { player }).collect()
    }

    fn player_by_name(&self, name: &str) -> Option<PumpkinPlayer> {
        let all = self.server.get_all_players();
        all.into_iter().find(|p| p.get_name().eq_ignore_ascii_case(name)).map(|player| PumpkinPlayer { player })
    }

    async fn teleport(&self, player: &PumpkinPlayer, world: &str, pos: [f64; 3]) -> Result<(), PlatformError> {
        self.teleport_looking(player, world, pos, None).await
    }

    async fn teleport_facing(&self, player: &PumpkinPlayer, world: &str, pos: [f64; 3], yaw: f32, pitch: f32) -> Result<(), PlatformError> {
        self.teleport_looking(player, world, pos, Some((yaw, pitch))).await
    }

    fn now_ms(&self) -> u64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
    }

    fn run_later(&self, ticks: u64, task: Task<Self>) {
        scheduler::schedule_delayed_task(ticks.max(1), move |server| task(PumpkinPlatform { server }));
    }
}

/// State the adapter keeps between calls from the server. The plugin runs on one thread,
/// but each call from the server may be a task of its own, so this is a plain static
/// rather than a thread-local.
struct Shared<T>(std::sync::LazyLock<SharedCell<T>>);
struct SharedCell<T>(RefCell<T>);
// SAFETY: a WASM plugin has a single thread, and no borrow is held across an await.
unsafe impl<T> Send for SharedCell<T> {}
unsafe impl<T> Sync for SharedCell<T> {}

impl<T: Default> Shared<T> {
    const fn new() -> Self {
        Self(std::sync::LazyLock::new(|| SharedCell(RefCell::new(T::default()))))
    }

    fn with<R>(&self, f: impl FnOnce(&RefCell<T>) -> R) -> R {
        f(&self.0.0)
    }
}

/// How long after a teleport a player's fall does no harm.
const SOFT_LANDING_MS: u64 = 5000;
/// How far, in blocks across, a teleport within a world goes without sending the land
/// again: well inside the smallest view a client keeps around itself.
const NEAR_TELEPORT: f64 = 32.0;
/// Players just teleported, by entity number, with when their fall starts to hurt again.
static SOFT_LANDINGS: Shared<HashMap<i32, u64>> = Shared::new();

/// The players who have died, by id, with when the death stops counting: never while
/// they have not respawned, then a few seconds more. The server can respawn a player
/// twice when two requests arrive together, and the second finds them alive.
static DIED: Shared<HashMap<String, u64>> = Shared::new();
const RESPAWN_AGAIN_MS: u64 = 3000;

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// True if the player died and is respawning now.
fn respawning_after_death(id: &str) -> bool {
    let now = now_ms();
    DIED.with(|died| {
        let mut died = died.borrow_mut();
        died.retain(|_, until| *until >= now);
        died.get_mut(id).map(|until| *until = (*until).min(now + RESPAWN_AGAIN_MS)).is_some()
    })
}

/// Makes the next landing of a player who is about to be teleported harmless. The server
/// keeps how far they have fallen through a teleport, and nothing a plugin can call
/// clears it.
fn soften_landing(player: &Player) {
    let id = player.as_entity().get_id() as i32;
    SOFT_LANDINGS.with(|landings| landings.borrow_mut().insert(id, now_ms() + SOFT_LANDING_MS));
}

/// The bars on show, by key, with who sees each and its title.
static BARS: Shared<HashMap<String, (Rc<BossBar>, Vec<PlayerId>, String)>> = Shared::new();
/// The menu each player has open: its inventory, title, rows and the items shown.
static MENUS: Shared<HashMap<PlayerId, (Rc<Inventory>, String, u8, Vec<PanelItem>)>> = Shared::new();

/// The chest menu with this many rows.
fn screen(rows: u8) -> Screen {
    match rows {
        0 | 1 => Screen::Generic9x1,
        2 => Screen::Generic9x2,
        3 => Screen::Generic9x3,
        4 => Screen::Generic9x4,
        5 => Screen::Generic9x5,
        _ => Screen::Generic9x6,
    }
}

/// The item a panel shows in a slot.
async fn panel_stack(item: &PanelItem) -> pumpkin_plugin_api::ItemStack {
    let line = |message: &String| {
        TextComponent::from_json(&bentobox_core::text::to_item_json(message)).unwrap_or_else(|_| TextComponent::text(&bentobox_core::text::to_plain(message)))
    };
    let stack = pumpkin_plugin_api::ItemStack::new(&item.icon, item.count.max(1));
    stack.set_custom_name(Some(line(&item.name))).await;
    if !item.lore.is_empty() {
        stack.set_lore(item.lore.iter().map(line).collect()).await;
    }
    if item.glow {
        stack.set_enchantment_glint_override(Some(true)).await;
    }
    stack
}

/// Marks the mobs this plugin made for a fight, so that leftovers can be found.
const MOB_TAG: &str = "bentobox_mob";

/// Marks the text displays this plugin made, so that only those are ever removed.
const HOLOGRAM_TAG: &str = "bentobox_hologram";

struct PumpkinWorld {
    world: World,
    /// The server's main world, whose clock the game world follows.
    main: Option<World>,
}

/// How often the game world's clock is checked against the main world's.
const TIME_SYNC_TICKS: u64 = 100;

/// One of the two clocks that are kept together.
#[derive(Debug, PartialEq, Eq)]
enum Clock {
    Game,
    Main,
}

/// Which clock the other should be set to, if they have drifted apart. `before` and `now`
/// are (game world, main world) times one check apart. The clock that jumped since the
/// last check was set by someone, so it leads; otherwise the main world's does, since it
/// is the one that is saved.
fn clock_to_follow(before: Option<(i64, i64)>, now: (i64, i64), period: i64) -> Option<Clock> {
    if (now.0 - now.1).abs() <= period / 2 {
        return None;
    }
    let Some(before) = before else { return Some(Clock::Main) };
    let jump = |then: i64, now: i64| (now - then - period).abs();
    Some(if jump(before.0, now.0) > jump(before.1, now.1) { Clock::Game } else { Clock::Main })
}

/// The server's main overworld: the first overworld that is not the game world.
fn main_world(server: &Server, game_world: &str) -> Option<World> {
    let ours = |name: &String| name == game_world || GAME_WORLDS.with(|worlds| worlds.borrow().contains(name));
    server.get_all_worlds().into_iter().find(|w| w.get_dimension() == "minecraft:overworld" && !ours(&w.get_name()))
}

/// Sets a block by name, in the state its `[key=value]` properties give if it has any.
/// False if there is no such block or state.
async fn place_block(world: &World, pos: HostPos, block: &str, flags: BlockFlags) -> bool {
    if !block.contains('[') {
        return world.set_block_by_name(pos, block.to_string(), flags).await;
    }
    let spec = bentobox_core::BlockSpec::parse(block);
    match resolve_block_state(&spec.name, &spec.properties) {
        Some(state) => {
            world.set_block_state(pos, state, flags).await;
            true
        }
        None => false,
    }
}

fn chunk_range(min: (i32, i32), max: (i32, i32)) -> impl Iterator<Item = (i32, i32)> {
    (min.0..=max.0).flat_map(move |x| (min.1..=max.1).map(move |z| (x, z)))
}

impl WorldAccess for PumpkinWorld {
    fn request_chunks(&self, min: (i32, i32), max: (i32, i32)) {
        // Never await world.load_chunk here: it deadlocks against our own generator, which
        // Pumpkin cannot call while this callback is unfinished. Force-loading is a plain
        // request; the caller checks for the chunk on a later tick.
        for (x, z) in chunk_range(min, max) {
            self.world.set_chunk_force_loaded(x, z, true);
        }
    }

    fn chunks_loaded(&self, min: (i32, i32), max: (i32, i32)) -> bool {
        chunk_range(min, max).all(|(x, z)| self.world.is_chunk_loaded(x, z))
    }

    fn release_chunks(&self, min: (i32, i32), max: (i32, i32)) {
        for (x, z) in chunk_range(min, max) {
            self.world.set_chunk_force_loaded(x, z, false);
        }
    }

    async fn set_block(&self, pos: BlockPos, block: &str) -> Result<(), PlatformError> {
        let flags = BlockFlags::NOTIFY_NEIGHBORS | BlockFlags::NOTIFY_LISTENERS;
        if place_block(&self.world, host_pos(pos), block, flags).await { Ok(()) } else { Err(PlatformError(format!("unknown block {block}"))) }
    }

    async fn replace_block(&self, pos: BlockPos, block: &str) -> Result<(), PlatformError> {
        let flags = BlockFlags::NOTIFY_NEIGHBORS | BlockFlags::NOTIFY_LISTENERS | BlockFlags::FORCE_STATE;
        if place_block(&self.world, host_pos(pos), block, flags).await { Ok(()) } else { Err(PlatformError(format!("unknown block {block}"))) }
    }

    async fn break_naturally(&self, pos: BlockPos) {
        self.world.break_block(host_pos(pos), true, BlockFlags::NOTIFY_NEIGHBORS | BlockFlags::NOTIFY_LISTENERS).await;
    }

    fn block_bounds(&self, pos: BlockPos) -> Option<Bounds> {
        let corner = [f64::from(pos.x), f64::from(pos.y), f64::from(pos.z)];
        let state = self.world.get_block_state(host_pos(pos));
        // One box round every part of its shape.
        let parts = state.outline_shapes.into_iter().map(|part| ([part.min.0, part.min.1, part.min.2], [part.max.0, part.max.1, part.max.2]));
        let whole = parts.reduce(|a, b| (std::array::from_fn(|i| a.0[i].min(b.0[i])), std::array::from_fn(|i| a.1[i].max(b.1[i]))));
        whole.map(|(min, max)| Bounds { min: std::array::from_fn(|i| corner[i] + min[i]), max: std::array::from_fn(|i| corner[i] + max[i]) })
    }

    fn blocks_motion(&self, pos: BlockPos) -> bool {
        !self.world.get_block_state(host_pos(pos)).collision_shapes.is_empty()
    }

    fn top_block(&self, x: i32, z: i32) -> i32 {
        self.world.get_top_block_y(x, z)
    }

    fn bottom(&self) -> i32 {
        self.world.get_min_y()
    }

    fn side_is_solid(&self, pos: BlockPos, side: [i32; 3]) -> bool {
        let state = self.world.get_block_state(host_pos(pos));
        match side {
            [0, 1, 0] => state.up_side_solid,
            [0, -1, 0] => state.down_side_solid,
            [0, 0, -1] => state.north_side_solid,
            [0, 0, 1] => state.south_side_solid,
            [-1, 0, 0] => state.west_side_solid,
            _ => state.east_side_solid,
        }
    }

    async fn spawn_creature(&self, at: [f64; 3], entity: &str) -> Option<Bounds> {
        let kind = entity_types::entity_type(entity)?;
        let body = self.world.spawn_entity(kind, (at[0], at[1], at[2])).await.get_bounding_box();
        Some(Bounds { min: [body.min.0, body.min.1, body.min.2], max: [body.max.0, body.max.1, body.max.2] })
    }

    fn set_mob_health(&self, id: MobId, health: f32) {
        if let Some(living) = self.world.get_entity_by_id(id).and_then(|entity| entity.as_living()) {
            living.set_health(health);
        }
    }

    async fn place_block(&self, pos: BlockPos, block: &str) -> Result<(), PlatformError> {
        let flags = BlockFlags::NOTIFY_LISTENERS | BlockFlags::SKIP_DROPS;
        if place_block(&self.world, host_pos(pos), block, flags).await { Ok(()) } else { Err(PlatformError(format!("unknown block {block}"))) }
    }

    fn set_sign(&self, pos: BlockPos, front: &[String], back: &[String], glowing: (bool, bool)) {
        let sides = (sign_side(&sign_lines(front), "black", glowing.0), sign_side(&sign_lines(back), "black", glowing.1));
        write_sign(&self.world, host_pos(pos), sides, false);
    }

    fn block_properties(&self, pos: BlockPos) -> Vec<(String, String)> {
        self.world.get_block_state(host_pos(pos)).properties
    }

    async fn fill_container(&self, pos: BlockPos, items: &[ChestItem]) {
        fill_container(&self.world, host_pos(pos), items).await;
    }

    async fn block_contents(&self, pos: BlockPos) -> bentobox_core::BlockContents {
        block_contents(&self.world, host_pos(pos)).await
    }

    fn mobs_in(&self, min: [f64; 3], max: [f64; 3]) -> Vec<bentobox_core::EntityAt> {
        let mut mobs = Vec::new();
        for entity in self.world.get_entities_in_box((min[0], min[1], min[2]), (max[0], max[1], max[2])) {
            let kind = snake_case(&format!("{:?}", entity.get_type()));
            // Not players, nor what only passes through, nor the text this plugin shows.
            if matches!(kind.as_str(), "player" | "item" | "experience_orb") || entity.has_scoreboard_tag(HOLOGRAM_TAG) {
                continue;
            }
            let (x, y, z) = entity.get_position();
            let name = entity.get_custom_name().map(|name| legacy_line(&name.to_json())).filter(|name| !name.is_empty());
            mobs.push(bentobox_core::EntityAt { at: [x, y, z], detail: entity_detail(&entity, &kind), kind: format!("minecraft:{kind}"), name });
        }
        mobs
    }

    fn set_spawner(&self, pos: BlockPos, entity: &str) {
        let id = if entity.contains(':') { entity.to_string() } else { format!("minecraft:{entity}") };
        if let Err(e) = self.world.set_block_entity_nbt(host_pos(pos), &spawner_nbt(&id)) {
            warn!("could not set the spawner at {},{},{}: {e}", pos.x, pos.y, pos.z);
        }
    }

    async fn spawn_entity(&self, at: [f64; 3], entity: &str, name: Option<&str>) -> bool {
        let Some(kind) = entity_types::entity_type(entity) else { return false };
        let entity = self.world.spawn_entity(kind, (at[0], at[1], at[2])).await;
        if let Some(name) = name.filter(|name| !name.trim().is_empty()) {
            entity.set_custom_name(text(name));
        }
        true
    }

    async fn spawn_entity_with(&self, at: [f64; 3], entity: &str, name: Option<&str>, detail: &bentobox_core::EntityDetail) -> bool {
        let Some(kind) = entity_types::entity_type(entity) else { return false };
        let entity = self.world.spawn_entity(kind, (at[0], at[1], at[2])).await;
        if let Some(name) = name.filter(|name| !name.trim().is_empty()) {
            entity.set_custom_name(text(name));
        }
        apply_entity_detail(&entity, detail);
        true
    }

    async fn show_text(&self, at: [f64; 3], message: &str) -> Result<(), PlatformError> {
        let kind = entity_types::entity_type("text_display").ok_or_else(|| PlatformError("no text displays".into()))?;
        let entity = self.world.spawn_entity(kind, (at[0], at[1], at[2])).await;
        entity.add_scoreboard_tag(HOLOGRAM_TAG);
        let display = TextDisplayEntity::from_entity(&entity).ok_or_else(|| PlatformError("not a text display".into()))?;
        display.set_text(text(message));
        display.set_alignment(TextAlignment::Center);
        display.get_display().set_billboard(BillboardMode::Center);
        Ok(())
    }

    fn remove_text(&self, at: [f64; 3]) {
        let (min, max) = ((at[0] - 1.0, at[1] - 1.0, at[2] - 1.0), (at[0] + 1.0, at[1] + 1.0, at[2] + 1.0));
        for entity in self.world.get_entities_in_box(min, max) {
            if entity.has_scoreboard_tag(HOLOGRAM_TAG) {
                entity.remove();
            }
        }
    }

    fn spawn_particles(&self, at: [f64; 3], particle: &str, count: u32, spread: [f64; 3], speed: f32) {
        if let Some(particle) = particles::particle(particle) {
            let count = i32::try_from(count).unwrap_or(i32::MAX);
            self.world.spawn_particle(particle, (at[0], at[1], at[2]), (spread[0], spread[1], spread[2]), speed, count);
        }
    }

    fn play_sound(&self, at: [f64; 3], sound: &str, volume: f32, pitch: f32) {
        self.world.play_custom_sound(sound, SoundCategory::Master, (at[0], at[1], at[2]), volume, pitch);
    }

    fn set_biome(&self, pos: BlockPos, biome: &str) -> bool {
        let Some(biome) = biomes::biome(biome) else { return false };
        self.world.set_biome(host_pos(pos), biome);
        true
    }

    async fn delete_chunk(&self, x: i32, z: i32) -> bool {
        if self.world.is_chunk_loaded(x, z) {
            return false;
        }
        !self.world.is_chunk_generated(x, z).await || self.world.delete_chunk(x, z).await
    }

    fn get_block(&self, pos: BlockPos) -> String {
        // The server leaves `minecraft:` out, which everything else has.
        let name = self.world.get_block(host_pos(pos)).name;
        if name.contains(':') { name } else { format!("minecraft:{name}") }
    }

    fn count_blocks(&self, min: (i32, i32), max: (i32, i32)) -> HashMap<String, u64> {
        // Counted by number first: looking a block's name up is the slow part, and is
        // needed once for each kind of block.
        let mut by_id: HashMap<u16, (u64, HostPos)> = HashMap::new();
        let bottom = self.world.get_min_y();
        for x in min.0..=max.0 {
            for z in min.1..=max.1 {
                let top = self.world.get_top_block_y(x, z);
                for y in bottom..=top.saturating_add(1) {
                    let pos = HostPos { x, y, z };
                    let id = self.world.get_block_id(pos);
                    by_id.entry(id).or_insert((0, pos)).0 += 1;
                }
            }
        }
        let mut counts = HashMap::new();
        for (count, pos) in by_id.into_values() {
            let name = self.world.get_block(pos).name;
            let bare = name.rsplit(':').next().unwrap_or(&name);
            if bare != "air" && !bare.ends_with("_air") {
                *counts.entry(name).or_default() += count;
            }
        }
        counts
    }

    fn count_blocks_in(&self, min: BlockPos, max: BlockPos) -> HashMap<String, u64> {
        let mut by_id: HashMap<u16, (u64, HostPos)> = HashMap::new();
        for x in min.x..=max.x {
            for z in min.z..=max.z {
                for y in min.y..=max.y {
                    let pos = HostPos { x, y, z };
                    by_id.entry(self.world.get_block_id(pos)).or_insert((0, pos)).0 += 1;
                }
            }
        }
        let mut counts = HashMap::new();
        for (count, pos) in by_id.into_values() {
            let name = self.world.get_block(pos).name;
            let bare = name.rsplit(':').next().unwrap_or(&name);
            if bare != "air" && !bare.ends_with("_air") {
                *counts.entry(name).or_default() += count;
            }
        }
        counts
    }

    fn find_blocks_in(&self, min: BlockPos, max: BlockPos, names: &[&str]) -> Vec<(BlockPos, String)> {
        // Most blocks are of few kinds, so each kind's name is asked for once.
        let mut wanted: HashMap<u16, Option<String>> = HashMap::new();
        let mut found = Vec::new();
        for x in min.x..=max.x {
            for z in min.z..=max.z {
                for y in min.y..=max.y {
                    let pos = HostPos { x, y, z };
                    let name = wanted.entry(self.world.get_block_id(pos)).or_insert_with(|| {
                        let name = self.world.get_block(pos).name;
                        let name = if name.contains(':') { name } else { format!("minecraft:{name}") };
                        names.contains(&name.as_str()).then_some(name)
                    });
                    if let Some(name) = name {
                        found.push((BlockPos::new(x, y, z), name.clone()));
                    }
                }
            }
        }
        found
    }

    fn find_entities_in(&self, min: [f64; 3], max: [f64; 3], kinds: &[&str]) -> Vec<FoundEntity> {
        let mut found = Vec::new();
        for entity in self.world.get_entities_in_box((min[0], min[1], min[2]), (max[0], max[1], max[2])) {
            let kind = format!("minecraft:{}", snake_case(&format!("{:?}", entity.get_type())));
            let Ok(id) = MobId::try_from(entity.get_id()) else { continue };
            if kind != "minecraft:player" && kinds.contains(&kind.as_str()) {
                let (x, y, z) = entity.get_position();
                found.push(FoundEntity { id, kind, at: [x, y, z] });
            }
        }
        found
    }

    fn count_entities(&self, min: [f64; 3], max: [f64; 3]) -> HashMap<String, u32> {
        let mut counts = HashMap::new();
        for entity in self.world.get_entities_in_box((min[0], min[1], min[2]), (max[0], max[1], max[2])) {
            let kind = snake_case(&format!("{:?}", entity.get_type()));
            if kind != "player" {
                *counts.entry(format!("minecraft:{kind}")).or_default() += 1;
            }
        }
        counts
    }

    fn is_peaceful(&self) -> bool {
        matches!(self.world.get_difficulty(), WorldDifficulty::Peaceful)
    }

    async fn spawn_mob(&self, at: [f64; 3], spec: &MobSpec, _boss: bool) -> Option<MobId> {
        let kind = entity_types::entity_type(&spec.kind)?;
        let entity = self.world.spawn_entity(kind, (at[0], at[1], at[2])).await;
        let Some(living) = entity.as_living() else {
            entity.remove();
            return None;
        };
        entity.add_scoreboard_tag(MOB_TAG);
        if !spec.name.trim().is_empty() {
            entity.set_custom_name(text(&spec.name));
            entity.set_custom_name_visible(true);
        }
        if spec.scale > 0.0 {
            living.set_attribute_base(Attribute::Scale, spec.scale);
        }
        let factor = if spec.health_factor > 0.0 { spec.health_factor } else { 1.0 };
        if spec.health > 0.0 || factor != 1.0 {
            let base = if spec.health > 0.0 { spec.health } else { f64::from(living.get_max_health()) };
            let health = (base * factor) as f32;
            living.set_max_health(health);
            living.set_health(health);
        }
        if spec.damage > 0.0 {
            living.set_attribute_base(Attribute::AttackDamage, spec.damage);
        }
        if spec.speed > 0.0 {
            living.set_attribute_base(Attribute::MovementSpeed, spec.speed);
        }
        MobId::try_from(entity.get_id()).ok()
    }

    fn mob(&self, id: MobId) -> Option<MobState> {
        let entity = self.world.get_entity_by_id(id).filter(|e| e.is_valid() && !e.is_dead())?;
        let living = entity.as_living()?;
        let (x, y, z) = entity.get_position();
        Some(MobState { pos: [x, y, z], health: living.get_health(), max_health: living.get_max_health() })
    }

    async fn move_mob(&self, id: MobId, to: [f64; 3]) {
        if let Some(entity) = self.world.get_entity_by_id(id) {
            entity.set_fall_distance(0.0);
            entity.teleport((to[0], to[1], to[2]), entity.get_world()).await;
        }
    }

    fn remove_mob(&self, id: MobId) {
        if let Some(entity) = self.world.get_entity_by_id(id) {
            entity.remove();
        }
    }

    fn fling_mob(&self, id: MobId, velocity: [f64; 3]) {
        if let Some(entity) = self.world.get_entity_by_id(id) {
            entity.set_velocity((velocity[0], velocity[1], velocity[2]));
        }
    }

    fn mob_is_named(&self, id: MobId) -> bool {
        self.world.get_entity_by_id(id).is_some_and(|entity| entity.get_custom_name().is_some())
    }

    fn aim_mob(&self, id: MobId, at: &PlayerId) {
        let mob = self.world.get_entity_by_id(id).and_then(|e| e.as_mob());
        let Some(mob) = mob.filter(|m| m.get_target().is_none()) else { return };
        let target = pumpkin_plugin_api::uuid::parse(&at.0).and_then(|uuid| self.world.get_entity_by_uuid(uuid));
        if target.is_some() {
            mob.set_target(target);
        }
    }

    fn clear_spawned_mobs(&self, center: BlockPos, radius: i32) {
        let (x, z, r) = (f64::from(center.x), f64::from(center.z), f64::from(radius));
        for entity in self.world.get_entities_in_box((x - r, -64.0, z - r), (x + r + 1.0, 320.0, z + r + 1.0)) {
            if entity.has_scoreboard_tag(MOB_TAG) {
                entity.remove();
            }
        }
    }

    async fn drop_item(&self, at: [f64; 3], item: &str, count: u32) {
        let mut left = count;
        while left > 0 {
            let size = left.min(64);
            let stack = pumpkin_plugin_api::ItemStack::new(item, size as u8);
            self.world.drop_item_naturally((at[0], at[1], at[2]), stack).await;
            left -= size;
        }
    }

    async fn strike_lightning(&self, at: [f64; 3]) {
        self.world.strike_lightning((at[0], at[1], at[2]), true).await;
    }

    fn is_raining(&self) -> bool {
        self.world.is_raining()
    }

    fn top_block_y(&self, x: i32, z: i32) -> Option<i32> {
        // The height map gives the first free block over the highest one that stops rain.
        Some(self.world.get_motion_blocking_height(x, z) - 1)
    }

    fn creatures(&self) -> Vec<bentobox_core::Creature> {
        let mut creatures = Vec::new();
        for entity in self.world.get_entities() {
            let kind = snake_case(&format!("{:?}", entity.get_type()));
            let wanted = kind == "item" || entity.as_living().is_some();
            if kind == "player" || !wanted || !entity.is_valid() || entity.is_dead() || entity.has_scoreboard_tag(HOLOGRAM_TAG) {
                continue;
            }
            let (x, y, z) = entity.get_position();
            creatures.push(bentobox_core::Creature { id: entity.get_id() as MobId, kind: format!("minecraft:{kind}"), at: [x, y, z] });
        }
        creatures
    }

    async fn hurt_mob(&self, id: MobId, amount: f32) {
        if let Some(living) = self.world.get_entity_by_id(id).and_then(|entity| entity.as_living()) {
            living.damage(amount, DamageType::Generic).await;
        }
    }

    fn set_time_of_day(&self, ticks: u64) {
        // The two worlds' clocks are kept together (see `on_load`), so set both.
        if let Some(main) = &self.main {
            main.set_time_of_day(ticks);
        }
        self.world.set_time_of_day(ticks);
    }
}

/// Pumpkin's game mode for a name as Java BentoBox's config writes it.
fn game_mode(name: &str) -> GameModeKind {
    match name.to_ascii_uppercase().as_str() {
        "CREATIVE" => GameModeKind::Creative,
        "ADVENTURE" => GameModeKind::Adventure,
        "SPECTATOR" => GameModeKind::Spectator,
        _ => GameModeKind::Survival,
    }
}

/// The opposite of [`game_mode`].
fn game_mode_name(mode: GameModeKind) -> &'static str {
    match mode {
        GameModeKind::Creative => "CREATIVE",
        GameModeKind::Adventure => "ADVENTURE",
        GameModeKind::Spectator => "SPECTATOR",
        _ => "SURVIVAL",
    }
}

struct PumpkinPlayer {
    player: Player,
}

impl PumpkinPlayer {
    /// The slots of the player's inventory with the items asked for, and how many are in
    /// each.
    async fn slots_with(&self, wanted: &ItemMatch) -> Vec<(u32, u8)> {
        let mut slots = Vec::new();
        for (slot, stack) in (0u32..).zip(self.player.get_inventory().as_inventory().get_all_items()) {
            let Some(stack) = stack else { continue };
            // Reading all there is to an item takes a while, so only for the right kind.
            if bare_id(&stack.get_registry_key().await) != bare_id(&wanted.item.item) {
                continue;
            }
            if let Some((item, more)) = read_item(&stack, slot).await
                && wanted.matches(&item, more)
            {
                slots.push((slot, item.count));
            }
        }
        slots
    }
}

impl PlayerHandle for PumpkinPlayer {
    async fn set_game_mode(&self, mode: &str) {
        self.player.set_gamemode(game_mode(mode)).await;
    }

    fn game_mode(&self) -> String {
        game_mode_name(self.player.get_gamemode()).into()
    }

    fn is_dead(&self) -> bool {
        self.player.get_health() <= 0.0
    }

    fn locale(&self) -> String {
        self.player.get_locale()
    }

    async fn has_permission(&self, node: &str) -> bool {
        self.player.has_permission(host_node(node)).await
    }

    fn id(&self) -> PlayerId {
        PlayerId(self.player.get_id().to_string())
    }

    fn name(&self) -> String {
        self.player.get_name()
    }

    fn send_message(&self, message: &str) {
        self.player.send_system_message(text(message), false);
    }

    fn send_action_bar(&self, message: &str) {
        self.player.show_actionbar(text(message));
    }

    async fn count_item(&self, wanted: &ItemMatch) -> u32 {
        self.slots_with(wanted).await.iter().map(|(_, count)| u32::from(*count)).sum()
    }

    async fn take_item(&self, wanted: &ItemMatch, count: u32) -> u32 {
        let inventory = self.player.get_inventory().as_inventory();
        let mut left = count;
        for (slot, have) in self.slots_with(wanted).await {
            if left == 0 {
                break;
            }
            let take = left.min(u32::from(have)) as u8;
            let rest = match inventory.get_item(slot) {
                Some(stack) if take < have => Some(stack.with_count(have - take).await),
                _ => None,
            };
            inventory.set_item(slot, rest).await;
            left -= u32::from(take);
        }
        count - left
    }

    async fn give_item(&self, item: &ChestItem) {
        // Left-over items are dropped at the player's feet.
        let _ = self.player.get_inventory().give_item(item_stack(item), true).await;
    }

    fn experience(&self) -> i32 {
        self.player.get_experience_points()
    }

    async fn add_experience(&self, points: i32) {
        if points >= 0 {
            self.player.add_experience_points(points).await;
        } else {
            self.player.set_experience_points((self.player.get_experience_points() + points).max(0)).await;
        }
    }

    fn statistic(&self, name: &str) -> Option<i64> {
        custom_statistic(name).map(|stat| i64::from(self.player.get_custom_statistic(stat)))
    }

    /// Java Edition has dialogs; Bedrock players get the chat messages.
    fn supports_dialogs(&self) -> bool {
        self.player.as_java().is_some()
    }

    fn show_title(&self, title: &str, subtitle: &str, stay: u32) {
        self.player.send_title_animation(10, i32::try_from(stay).unwrap_or(70), 20);
        self.player.show_subtitle(text(subtitle));
        self.player.show_title(text(title));
    }

    async fn held_item(&self) -> Option<String> {
        let stack = self.player.get_item_in_hand(Hand::Right)?;
        Some(stack.get_registry_key().await)
            .filter(|key| !key.is_empty() && bare_id(key) != "air")
            .map(|key| if key.contains(':') { key } else { format!("minecraft:{key}") })
    }

    async fn swap_held_item(&self, from: &str, to: &str) -> bool {
        let Some(stack) = self.player.get_item_in_hand(Hand::Right) else { return false };
        if bare_id(&stack.get_registry_key().await) != bare_id(from) || stack.get_count().await != 1 {
            return false;
        }
        self.player.set_item_in_hand(Hand::Right, Some(pumpkin_plugin_api::ItemStack::new(to, 1))).await;
        true
    }

    fn looked_at_block(&self, reach: f64) -> Option<BlockPos> {
        // Along the line from the player's eyes; water and lava are looked through.
        let hit = self.player.as_entity().raycast(reach, false)?;
        Some(BlockPos::new(hit.pos.x, hit.pos.y, hit.pos.z))
    }

    fn is_op(&self) -> bool {
        !matches!(self.player.get_permission_level(), PermissionLevel::Zero)
    }

    fn is_falling(&self) -> bool {
        self.player.as_entity().get_fall_distance() > 0.0
    }

    fn vehicle(&self) -> Option<String> {
        let vehicle = self.player.as_entity().get_vehicle()?;
        Some(format!("minecraft:{}", snake_case(&format!("{:?}", vehicle.get_type()))))
    }

    async fn armor(&self) -> [Option<String>; 4] {
        let mut worn = [None, None, None, None];
        let Some(living) = self.player.as_entity().as_living() else { return worn };
        for (place, slot) in worn.iter_mut().zip(ARMOR_SLOTS) {
            if let Some(stack) = living.get_equipment(slot) {
                *place = Some(stack.get_registry_key().await)
                    .filter(|key| !key.is_empty() && bare_id(key) != "air")
                    .map(|key| if key.contains(':') { key } else { format!("minecraft:{key}") });
            }
        }
        worn
    }

    fn armor_points(&self) -> f64 {
        self.player.as_entity().as_living().map_or(0.0, |living| living.get_attribute_value(Attribute::Armor))
    }

    async fn wear_armor(&self, amount: u32) {
        let Some(living) = self.player.as_entity().as_living() else { return };
        for slot in ARMOR_SLOTS {
            if living.get_equipment(slot).is_some() {
                self.player.damage_item_in_slot(slot, amount as i32).await;
            }
        }
    }

    async fn hurt(&self, amount: f32) {
        self.player.damage(amount, DamageType::Generic).await;
    }

    fn health(&self) -> f32 {
        self.player.get_health()
    }

    async fn add_effect(&self, effect: &str, seconds: u32, amplifier: u8) {
        let Some(effect_type) = status_effect(effect) else { return };
        let effect = StatusEffectInstance { effect_type, duration: seconds * 20, amplifier, ambient: false, show_particles: true, show_icon: true };
        self.player.add_effect(effect).await;
    }

    fn has_effect(&self, effect: &str) -> bool {
        status_effect(effect).is_some_and(|effect| self.player.has_effect(effect))
    }

    fn position(&self) -> [f64; 3] {
        let (x, y, z) = self.player.get_position();
        [x, y, z]
    }

    fn world(&self) -> String {
        self.player.get_world().get_name()
    }

    async fn save_state(&self, parts: &StateParts) -> Result<PlayerState, String> {
        player_state::save(&self.player, parts).await
    }

    async fn unreadable_items(&self, state: &PlayerState) -> Vec<bentobox_core::Nbt> {
        state.items().filter(|item| player_state::item_stack(item).is_none()).cloned().collect()
    }

    async fn restore_state(&self, state: &PlayerState, parts: &StateParts) {
        player_state::restore(&self.player, state, parts).await;
    }

    async fn note(&self, name: &str) -> Option<String> {
        self.player.get_string(NOTES, name).await
    }

    async fn set_note(&self, name: &str, value: &str) {
        self.player.set_string(NOTES, name, value).await;
    }

    async fn close_container(&self) {
        self.player.close_inventory().await;
    }
}

/// The namespace of the notes kept on players.
const NOTES: &str = "bentobox";

// ---------------------------------------------------------------------------------------
// Commands and events
// ---------------------------------------------------------------------------------------

/// Name of the argument that holds words after a root command that are not a subcommand.
const ARGS: &str = "args";

/// Pumpkin wants permission nodes under the plugin's name.
fn host_node(node: &str) -> String {
    format!("bentobox:{node}")
}

/// Builds the node for one command and, under it, its subcommands and arguments. Each
/// subcommand is a literal and each argument a named word, so clients show and
/// tab-complete them. Every node runs the command: the core decides whether the words
/// are right and answers with the help line if not.
/// `label` is the word typed for it: the command's own, or one of its aliases.
fn command_node<G: GameMode>(bentobox: &Arc<BentoBox<G>>, root: Root, spec: &CommandSpec, label: &'static str, parents: &[&'static str]) -> CommandNode {
    let path: Vec<&'static str> = parents.iter().copied().chain([spec.label]).collect();
    // Argument names must differ and are shown to the player as they are.
    let mut params: Vec<String> = Vec::new();
    for name in bentobox.parameters(spec) {
        let name = name.replace(' ', "_");
        let taken = params.contains(&name);
        params.push(if taken { format!("{name}{}", params.len() + 1) } else { name });
    }
    let run = |path: &[&'static str]| CommandRunner { bentobox: bentobox.clone(), root, path: path.to_vec(), params: params.clone() };
    let mut node = CommandNode::literal(label).execute(run(&path));
    for child in &spec.children {
        for word in std::iter::once(child.label).chain(child.aliases.iter().copied()) {
            node = node.then(command_node(bentobox, root, child, word, &path));
        }
    }
    if let Some(chain) = argument_nodes(bentobox, root, spec, &path, &params, 0, &run(&path)) {
        node = node.then(chain);
    }
    // The server takes no `*` for a word, so it is one of the command's own here.
    if spec.completes.first() == Some(&Completes::PlayersOrAll) {
        let everyone: Vec<&'static str> = path.iter().copied().chain(["*"]).collect();
        let runner = run(&everyone);
        let mut all = CommandNode::literal("*").execute(runner.clone());
        if let Some(chain) = argument_nodes(bentobox, root, spec, &path, &params, 1, &runner) {
            all = all.then(chain);
        }
        node = node.then(all);
    }
    node
}

/// The nodes of a command's arguments from the one at `first` on, each under the one
/// before it. `path` leads to the command.
fn argument_nodes<G: GameMode>(
    bentobox: &Arc<BentoBox<G>>,
    root: Root,
    spec: &CommandSpec,
    path: &[&'static str],
    params: &[String],
    first: usize,
    runner: &CommandRunner<G>,
) -> Option<CommandNode> {
    // Built from the last one back.
    let mut chain: Option<CommandNode> = None;
    for (index, name) in params.iter().enumerate().skip(first).rev() {
        // The last argument takes the rest of the line, for names of several words.
        let kind = if index + 1 == params.len() { StringType::Greedy } else { StringType::SingleWord };
        let mut arg = CommandNode::argument(name, &ArgumentType::String(kind)).execute(runner.clone());
        if spec.completes.get(index).is_some_and(|c| *c != Completes::Nothing) {
            arg = arg.suggest(Suggester { bentobox: bentobox.clone(), root, path: path.to_vec(), index });
        }
        if let Some(next) = chain.take() {
            arg = arg.then(next);
        }
        chain = Some(arg);
    }
    chain
}

/// Runs any command of either tree: it only hands the words to the core.
struct CommandRunner<G: GameMode> {
    bentobox: Arc<BentoBox<G>>,
    root: Root,
    /// The subcommand words that lead to this node.
    path: Vec<&'static str>,
    /// The names of the arguments that may follow, in order.
    params: Vec<String>,
}

// Not derived: that would ask it of the game mode as well.
impl<G: GameMode> Clone for CommandRunner<G> {
    fn clone(&self) -> Self {
        Self { bentobox: self.bentobox.clone(), root: self.root, path: self.path.clone(), params: self.params.clone() }
    }
}

impl<G: GameMode> CommandHandler for CommandRunner<G> {
    async fn handle(&self, sender: CommandSender, server: Server, args: ConsumedArgs) -> Result<i32, CommandError> {
        let given: Vec<String> = self
            .params
            .iter()
            .filter_map(|name| match args.get_value(name) {
                Arg::Simple(words) | Arg::Msg(words) => Some(words),
                _ => None,
            })
            .collect();
        let words: Vec<&str> = self.path.iter().copied().chain(given.iter().flat_map(|w| w.split_whitespace())).collect();
        let user = PumpkinUser { player: sender.as_player(), handle: sender.as_player().map(|player| PumpkinPlayer { player }), sender };
        self.bentobox.command(&PumpkinPlatform { server }, &user, self.root, &words).await;
        Ok(1)
    }
}

/// Runs `/bentobox`.
struct AboutRunner<G: GameMode> {
    bentobox: Arc<BentoBox<G>>,
    words: &'static [&'static str],
}

impl<G: GameMode> CommandHandler for AboutRunner<G> {
    async fn handle(&self, sender: CommandSender, server: Server, _args: ConsumedArgs) -> Result<i32, CommandError> {
        let user = PumpkinUser { player: sender.as_player(), handle: sender.as_player().map(|player| PumpkinPlayer { player }), sender };
        let games = GAMES.with(|games| games.borrow().clone());
        self.bentobox.about_command(&user, self.words, ("Pumpkin", &server.get_minecraft_version()), &games);
        Ok(1)
    }
}

/// Offers completions for one argument of a command, as the core decides.
struct Suggester<G: GameMode> {
    bentobox: Arc<BentoBox<G>>,
    root: Root,
    path: Vec<&'static str>,
    index: usize,
}

impl<G: GameMode> CommandSuggestionHandler for Suggester<G> {
    async fn suggest(&self, sender: CommandSender, server: Server, request: SuggestionRequest) -> CommandSuggestions {
        let user = PumpkinUser { player: sender.as_player(), handle: sender.as_player().map(|player| PumpkinPlayer { player }), sender };
        let platform = PumpkinPlatform { server };
        let options = self.bentobox.tab_complete(&platform, &user, self.root, &self.path, self.index, &request.remaining);
        CommandSuggestions {
            start: request.start,
            length: u32::try_from(request.remaining.len()).unwrap_or(0),
            values: options.into_iter().map(|value| CommandSuggestion { value, tooltip: None }).collect(),
        }
    }
}

/// Whoever sent a command: a player or the console.
struct PumpkinUser {
    sender: CommandSender,
    player: Option<Player>,
    /// The same player as a [`PumpkinPlayer`], which answers for what only a player has.
    handle: Option<PumpkinPlayer>,
}

impl PlayerHandle for PumpkinUser {
    // What follows is the same for a player who typed a command as for any player; the
    // console has none of it.
    fn game_mode(&self) -> String {
        self.handle.as_ref().map_or_else(|| "SURVIVAL".into(), PlayerHandle::game_mode)
    }
    fn is_dead(&self) -> bool {
        self.handle.as_ref().is_some_and(PlayerHandle::is_dead)
    }
    fn is_op(&self) -> bool {
        self.handle.as_ref().is_some_and(PlayerHandle::is_op)
    }
    fn send_action_bar(&self, message: &str) {
        if let Some(player) = &self.handle {
            player.send_action_bar(message);
        }
    }
    fn show_title(&self, title: &str, subtitle: &str, stay: u32) {
        if let Some(player) = &self.handle {
            player.show_title(title, subtitle, stay);
        }
    }
    async fn count_item(&self, wanted: &ItemMatch) -> u32 {
        match &self.handle {
            Some(player) => player.count_item(wanted).await,
            None => 0,
        }
    }
    async fn take_item(&self, wanted: &ItemMatch, count: u32) -> u32 {
        match &self.handle {
            Some(player) => player.take_item(wanted, count).await,
            None => 0,
        }
    }
    async fn give_item(&self, item: &ChestItem) {
        if let Some(player) = &self.handle {
            player.give_item(item).await;
        }
    }
    fn experience(&self) -> i32 {
        self.handle.as_ref().map_or(0, PlayerHandle::experience)
    }
    async fn add_experience(&self, points: i32) {
        if let Some(player) = &self.handle {
            player.add_experience(points).await;
        }
    }
    fn statistic(&self, name: &str) -> Option<i64> {
        self.handle.as_ref().and_then(|player| player.statistic(name))
    }
    fn looked_at_block(&self, reach: f64) -> Option<BlockPos> {
        self.handle.as_ref().and_then(|player| player.looked_at_block(reach))
    }
    async fn swap_held_item(&self, from: &str, to: &str) -> bool {
        match &self.handle {
            Some(player) => player.swap_held_item(from, to).await,
            None => false,
        }
    }
    fn is_falling(&self) -> bool {
        self.handle.as_ref().is_some_and(PlayerHandle::is_falling)
    }
    fn vehicle(&self) -> Option<String> {
        self.handle.as_ref().and_then(PlayerHandle::vehicle)
    }
    async fn armor(&self) -> [Option<String>; 4] {
        match &self.handle {
            Some(player) => player.armor().await,
            None => [None, None, None, None],
        }
    }
    fn armor_points(&self) -> f64 {
        self.handle.as_ref().map_or(0.0, PlayerHandle::armor_points)
    }
    async fn wear_armor(&self, amount: u32) {
        if let Some(player) = &self.handle {
            player.wear_armor(amount).await;
        }
    }
    async fn hurt(&self, amount: f32) {
        if let Some(player) = &self.handle {
            player.hurt(amount).await;
        }
    }
    fn health(&self) -> f32 {
        self.handle.as_ref().map_or(20.0, PlayerHandle::health)
    }
    async fn add_effect(&self, effect: &str, seconds: u32, amplifier: u8) {
        if let Some(player) = &self.handle {
            player.add_effect(effect, seconds, amplifier).await;
        }
    }
    fn has_effect(&self, effect: &str) -> bool {
        self.handle.as_ref().is_some_and(|player| player.has_effect(effect))
    }

    async fn set_game_mode(&self, mode: &str) {
        if let Some(player) = &self.player {
            player.set_gamemode(game_mode(mode)).await;
        }
    }

    fn is_player(&self) -> bool {
        self.player.is_some()
    }

    fn supports_dialogs(&self) -> bool {
        self.player.as_ref().is_some_and(|player| player.as_java().is_some())
    }

    async fn held_item(&self) -> Option<String> {
        let stack = self.player.as_ref()?.get_item_in_hand(Hand::Right)?;
        Some(stack.get_registry_key().await)
            .filter(|key| !key.is_empty() && bare_id(key) != "air")
            .map(|key| if key.contains(':') { key } else { format!("minecraft:{key}") })
    }

    fn locale(&self) -> String {
        self.player.as_ref().map_or_else(|| DEFAULT_LANGUAGE.to_string(), |p| p.get_locale())
    }

    async fn has_permission(&self, node: &str) -> bool {
        self.sender.has_permission(host_node(node)).await
    }

    fn id(&self) -> PlayerId {
        PlayerId(self.player.as_ref().map_or_else(|| "console".to_string(), |p| p.get_id().to_string()))
    }

    fn name(&self) -> String {
        self.sender.get_name()
    }

    fn send_message(&self, message: &str) {
        self.sender.send_system_message(text(message));
    }

    fn position(&self) -> [f64; 3] {
        let (x, y, z) = self.sender.position().unwrap_or_default();
        [x, y, z]
    }

    fn world(&self) -> String {
        self.sender.world().map(|w| w.get_name()).unwrap_or_default()
    }
}

/// Passes clicks in panels to the framework.
struct Menus<G: GameMode> {
    bentobox: Arc<BentoBox<G>>,
}

impl<G: GameMode> EventHandler<InventoryClickEvent> for Menus<G> {
    async fn handle(&self, server: Server, event: EventRef<'_, InventoryClickEvent>) {
        let Ok(data) = event.get() else { return };
        let id = PlayerId(data.player.get_id().to_string());
        let Some(panel) = self.bentobox.panel_of(&id) else { return };
        // A click in any other menu means the panel is no longer what the player sees.
        if data.window_type != Some(screen(panel.rows)) {
            self.bentobox.panel_closed(&id);
            MENUS.with(|menus| menus.borrow_mut().remove(&id));
            return;
        }
        let _ = event.update(|e| e.cancelled = true);
        let click = match data.click_type {
            ClickType::Left => Click::Left,
            ClickType::Right => Click::Right,
            ClickType::ShiftLeft => Click::ShiftLeft,
            ClickType::ShiftRight => Click::ShiftRight,
            _ => Click::Other,
        };
        if let Ok(slot) = u32::try_from(data.raw_slot) {
            self.bentobox.panel_click(&PumpkinPlatform { server }, &id, slot, click);
        }
    }
}

impl<G: GameMode> EventHandler<InventoryCloseEvent> for Menus<G> {
    async fn handle(&self, _server: Server, event: EventRef<'_, InventoryCloseEvent>) {
        if let Ok(data) = event.get() {
            let id = PlayerId(data.player.get_id().to_string());
            self.bentobox.panel_closed(&id);
            MENUS.with(|menus| menus.borrow_mut().remove(&id));
        }
    }
}

/// What a player types in answer to a question is the answer, not chat.
impl<G: GameMode> EventHandler<PlayerChatEvent> for Menus<G> {
    async fn handle(&self, server: Server, event: EventRef<'_, PlayerChatEvent>) {
        let Ok(data) = event.get() else { return };
        let id = PlayerId(data.player.get_id().to_string());
        if !data.cancelled && self.bentobox.chat(&PumpkinPlatform { server }, &id, &data.message) {
            let _ = event.update(|e| e.cancelled = true);
        }
    }
}

impl<G: GameMode> EventHandler<DialogClickActionEvent> for Menus<G> {
    async fn handle(&self, server: Server, event: EventRef<'_, DialogClickActionEvent>) {
        if let Ok(data) = event.get() {
            let id = PlayerId(data.player.get_id().to_string());
            self.bentobox.dialog_click(&PumpkinPlatform { server }, &id, &data.id);
        }
    }
}

/// Tells the framework what happens to mobs and players, for its boss fights.
struct BossGuard<G: GameMode> {
    bentobox: Arc<BentoBox<G>>,
}

/// True for the kinds of damage that come from an entity. Those are judged when the
/// server says who the entity was.
fn dealt_by_entity(kind: DamageType) -> bool {
    use DamageType::*;
    matches!(
        kind,
        Arrow
            | Explosion
            | Fireball
            | Fireworks
            | IndirectMagic
            | MaceSmash
            | Magic
            | MobAttack
            | MobAttackNoAggro
            | MobProjectile
            | PlayerAttack
            | PlayerExplosion
            | SonicBoom
            | Spear
            | Spit
            | Sting
            | Thorns
            | Thrown
            | Trident
            | UnattributedFireball
            | WindCharge
            | WitherSkull
    )
}

impl<G: GameMode> EventHandler<EntityDamageEvent> for BossGuard<G> {
    async fn handle(&self, server: Server, event: EventRef<'_, EntityDamageEvent>) {
        let Ok(data) = event.get() else { return };
        // The fall a player was in when they were teleported.
        if matches!(data.damage_type, DamageType::Fall) {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
            let soft = SOFT_LANDINGS.with(|landings| {
                let mut landings = landings.borrow_mut();
                landings.retain(|_, until| *until > now);
                landings.remove(&data.entity_id).is_some()
            });
            if soft {
                let _ = event.update(|e| e.cancelled = true);
                return;
            }
        }
        if !self.bentobox.is_boss(data.entity_id) {
            return;
        }
        let hurt = match data.damage_type {
            DamageType::OutOfWorld => Hurt::Void,
            DamageType::GenericKill => Hurt::Kill,
            kind if dealt_by_entity(kind) => return,
            _ => Hurt::Other,
        };
        if self.bentobox.boss_hurt(&PumpkinPlatform { server }, data.entity_id, hurt) {
            let _ = event.update(|e| e.cancelled = true);
        }
    }
}

impl<G: GameMode> EventHandler<EntityDamageByEntityEvent> for BossGuard<G> {
    async fn handle(&self, server: Server, event: EventRef<'_, EntityDamageByEntityEvent>) {
        let Ok(data) = event.get() else { return };
        if !self.bentobox.is_boss(data.entity_id) {
            return;
        }
        // A player, or what a player shot or threw.
        let uuid = data.shooter_uuid.or_else(|| data.target_world.get_entity_by_id(data.damager_id).map(|e| e.get_uuid()));
        let player = uuid.and_then(|uuid| server.get_player_by_uuid(uuid));
        let hurt = player.map_or(Hurt::Other, |p| Hurt::Player(PlayerId(p.get_id().to_string())));
        if self.bentobox.boss_hurt(&PumpkinPlatform { server }, data.entity_id, hurt) {
            let _ = event.update(|e| e.cancelled = true);
        }
    }
}

impl<G: GameMode> EventHandler<EntityDeathEvent> for BossGuard<G> {
    async fn handle(&self, server: Server, event: EventRef<'_, EntityDeathEvent>) {
        if let Ok(data) = event.get() {
            self.bentobox.mob_died(&PumpkinPlatform { server }, data.entity_id);
        }
    }
}

/// How long daylight sets a mob on fire for, in seconds.
const SUN_BURN_SECS: f32 = 8.0;

impl<G: GameMode> EventHandler<EntityCombustEvent> for BossGuard<G> {
    async fn handle(&self, _server: Server, event: EventRef<'_, EntityCombustEvent>) {
        let Ok(data) = event.get() else { return };
        // The event does not say what lit the mob, but daylight can be told by how long
        // it burns. Burning arrows and lava still work.
        if data.duration_secs == SUN_BURN_SECS && self.bentobox.is_fight_mob(data.entity_id) {
            let _ = event.update(|e| e.cancelled = true);
        }
    }
}

impl<G: GameMode> EventHandler<PlayerDeathEvent> for BossGuard<G> {
    async fn handle(&self, server: Server, event: EventRef<'_, PlayerDeathEvent>) {
        if let Ok(data) = event.get() {
            let (x, y, z) = data.player.get_position();
            let world = data.player.get_world().get_name();
            let id = data.player.get_id().to_string();
            self.bentobox.player_died(&world, [x, y, z]);
            self.bentobox.count_death_at(&world, [x, y, z], &PlayerId(id.clone()));
            DIED.with(|died| died.borrow_mut().insert(id, u64::MAX));
            let player = PumpkinPlayer { player: data.player };
            if self.bentobox.keeps_inventory(&PumpkinPlatform { server }, &player).await {
                // What the event itself can say about this is not looked at. The server
                // drops things right after it, by the world's rule.
                let rule = player_state::HeldRule::hold(player.player.get_world(), GameRule::KeepInventory, true);
                scheduler::schedule_delayed_task(1, move |_| async move { drop(rule) });
            }
        }
    }
}

/// Shows what the game mode wants when a player starts to break a block.
struct DamageHandler<G: GameMode> {
    bentobox: Arc<BentoBox<G>>,
}

impl<G: GameMode> EventHandler<BlockDamageEvent> for DamageHandler<G> {
    async fn handle(&self, server: Server, event: EventRef<'_, BlockDamageEvent>) {
        let Ok(data) = event.get() else { return };
        let world = data.player.get_world().get_name();
        let effects = self.bentobox.block_damage(&world, pos_of(data.block_pos));
        if !effects.is_empty() {
            self.bentobox.apply(&PumpkinPlatform { server }, &world, effects).await;
        }
    }
}

struct SignHandler<G: GameMode> {
    bentobox: Arc<BentoBox<G>>,
}

impl<G: GameMode> EventHandler<SignChangeEvent> for SignHandler<G> {
    async fn handle(&self, server: Server, event: EventRef<'_, SignChangeEvent>) {
        let Ok(data) = event.get() else { return };
        if data.cancelled {
            return;
        }
        let world = data.target_world.get_name();
        let Some(player) = server.get_player_by_uuid(data.player.get_id()).map(|player| PumpkinPlayer { player }) else { return };
        let platform = PumpkinPlatform { server };
        if let Some(lines) = self.bentobox.sign_changed(&platform, &player, &world, pos_of(data.block_pos), &data.lines).await {
            // The event takes plain text. The colours are put on a tick later, once the
            // server has written the sign.
            let plain: Vec<String> = lines.iter().map(|line| bentobox_core::text::to_plain(line)).collect();
            let _ = event.update(|e| e.lines = plain);
            let (pos, front) = (data.block_pos, data.is_front_text);
            scheduler::schedule_delayed_task(1, move |server| async move {
                if let Some(world) = server.get_world_by_name(&world) {
                    rewrite_sign_side(&world, pos, front, &lines);
                }
            });
        }
    }
}

struct BreakHandler<G: GameMode> {
    bentobox: Arc<BentoBox<G>>,
}

impl<G: GameMode> EventHandler<BlockBreakEvent> for BreakHandler<G> {
    async fn handle(&self, server: Server, event: EventRef<'_, BlockBreakEvent>) {
        let Ok(data) = event.get() else { return };
        if data.cancelled {
            return;
        }
        let world_name = data.target_world.get_name();
        let pos = BlockPos::new(data.block_pos.x, data.block_pos.y, data.block_pos.z);
        if let Some(player) = &data.player
            && let Err(message) = check(&self.bentobox, player, &world_name, pos, self.bentobox.break_flag(&world_name, pos)).await
        {
            player.show_actionbar(text(&message));
            let _ = event.update(|e| e.cancelled = true);
            return;
        }
        // A second handle to the same player: the event keeps its own.
        let breaker = data.player.as_ref().and_then(|p| server.get_player_by_uuid(p.get_id())).map(|player| PumpkinPlayer { player });
        let platform = PumpkinPlatform { server };
        if let Err(message) = self.bentobox.may_break(&platform, &world_name, pos, breaker.as_ref()).await {
            if let (Some(player), false) = (&breaker, message.is_empty()) {
                player.send_message(&message);
            }
            let _ = event.update(|e| e.cancelled = true);
            return;
        }
        match self.bentobox.block_break(&world_name, pos) {
            BreakOutcome::Allow => {}
            BreakOutcome::Cancel => {
                let _ = event.update(|e| e.cancelled = true);
            }
            BreakOutcome::Keep(effects) => {
                let _ = event.update(|e| e.cancelled = true);
                let by = data.player.as_ref().map(|p| PlayerId(p.get_id().to_string()));
                self.bentobox.apply_for(&platform, &world_name, by.as_ref(), effects).await;
            }
            BreakOutcome::Replace(new) => {
                // Do the whole break ourselves so there is never a tick with no block:
                // work out the drops, cancel the vanilla break, place the new block at once.
                let world = &data.target_world;
                let player = data.player.as_ref();
                let drops = drops_of(world, data.block_pos, player, new.lift_drops && data.should_drop).await;
                let _ = event.update(|e| e.cancelled = true);
                if let Some(world) = platform.world(&world_name) {
                    put_replacement(&world, pos, &new).await;
                }
                if let Some(player) = player {
                    if let Some(title) = &new.title {
                        player.show_title(text(title));
                    }
                    player.damage_held_item(1).await;
                }
                let by = player.map(|p| PlayerId(p.get_id().to_string()));
                self.bentobox.apply_for(&platform, &world_name, by.as_ref(), new.effects.clone()).await;
                self.bentobox.show_status_at(&platform, &world_name, pos, by.as_ref()).await;
                let fixed = self.bentobox.is_fixed_block(&world_name, pos);
                drop_a_tick_later(world_name, data.block_pos, drops, data.exp, fixed);
            }
        }
    }
}

/// What breaking the block at `pos` gives: its drops, if they are `wanted`, and what it
/// holds. A broken container spills what it holds, as in vanilla. Emptying it also stops
/// the items carrying over when the new block is a container too.
async fn drops_of(world: &World, pos: HostPos, player: Option<&Player>, wanted: bool) -> Vec<pumpkin_plugin_api::ItemStack> {
    let mut drops = Vec::new();
    if wanted {
        let tool = player.and_then(|p| p.get_item_in_hand(Hand::Right));
        let entity = player.map(|p| p.as_entity());
        drops = world.get_block_drops(pos, tool, entity).await;
    }
    if let Some(inventory) = container_at(world, pos) {
        for slot in 0..inventory.get_size() {
            drops.extend(inventory.remove_item(slot).await);
        }
    }
    drops
}

/// Puts the new block where the broken one was, with what it holds.
async fn put_replacement(world: &PumpkinWorld, pos: BlockPos, new: &Replacement) {
    if let Err(e) = bentobox_core::placing::put_replacement(world, pos, new).await {
        error!("magic block: {}", e.0);
    }
}

/// Drops the items a tick later, well above the block and moving up. Dropped in the same
/// tick they often ended up under the new block on the client.
fn drop_a_tick_later(world_name: String, pos: HostPos, drops: Vec<pumpkin_plugin_api::ItemStack>, exp: u32, fixed: bool) {
    scheduler::schedule_delayed_task(1, move |server| async move {
        let Some(world) = server.get_world_by_name(&world_name) else { return };
        // Safety net: if the new block has gone already (sand that fell before we could
        // stop it), put something solid there.
        if fixed && world.get_block(pos).name.ends_with("air") {
            let flags = BlockFlags::NOTIFY_NEIGHBORS | BlockFlags::NOTIFY_LISTENERS;
            world.set_block_by_name(pos, "minecraft:stone".into(), flags).await;
        }
        let above = (f64::from(pos.x) + 0.5, f64::from(pos.y) + 1.5, f64::from(pos.z) + 0.5);
        for item in drops {
            world.drop_item(above, item).await.set_velocity((0.0, 0.2, 0.0));
        }
        if exp > 0 {
            world.spawn_experience_orb(above, exp).await;
        }
    });
}

/// The block a position is in.
fn block_at((x, y, z): (f64, f64, f64)) -> BlockPos {
    BlockPos::new(x.floor() as i32, y.floor() as i32, z.floor() as i32)
}

/// What kind of entity this is, as in `ender_pearl`.
fn kind_of(entity: &pumpkin_plugin_api::host::world::Entity) -> String {
    snake_case(&format!("{:?}", entity.get_type()))
}

fn player_by_entity_id(server: &Server, id: i32) -> Option<Player> {
    server.get_all_players().into_iter().find(|player| i32::try_from(player.as_entity().get_id()) == Ok(id))
}

/// What kind of entity exploded. Lit TNT has been taken out of the world by the time its
/// explosion is told of, and is the only thing that has.
fn exploder(world: &World, id: i32) -> String {
    world.get_entity_by_id(id).map_or_else(|| "tnt".to_string(), |entity| kind_of(&entity))
}

fn pos_of(p: HostPos) -> BlockPos {
    BlockPos::new(p.x, p.y, p.z)
}

/// Asks the core whether `player` may do what `flag` guards at `pos`.
async fn check<G: GameMode>(bentobox: &BentoBox<G>, player: &Player, world: &str, pos: BlockPos, flag: Flag) -> Result<(), String> {
    let holds = async |node: &str| player.has_permission(host_node(node)).await;
    bentobox.check(world, pos, &PlayerId(player.get_id().to_string()), &player.get_locale(), &holds, flag).await
}

/// One handler type for every protection event; each event gets its own impl.
struct Protection<G: GameMode> {
    bentobox: Arc<BentoBox<G>>,
    /// The arrows and tridents in the air, with the players who shot them: what they hit
    /// is told without saying whose they are.
    shots: Arc<std::sync::Mutex<HashMap<i32, String>>>,
    arrivals: Arc<std::sync::Mutex<Arrivals>>,
}

/// What has lately appeared in the game's worlds. The server tells where a potion lands and
/// whom it reaches, but not whose it is. It tells of everything that is about to appear,
/// with its type as a number of its own that the plugin API has no names for.
#[derive(Default)]
struct Arrivals {
    /// What came from a player's hand, and the clouds of their potions, by entity id, with
    /// the player's id.
    thrown: HashMap<i32, String>,
    /// Where a lingering potion has just broken: its cloud is the next thing to appear
    /// there.
    broken: Option<(BlockPos, String)>,
    /// What else appeared in the last second, with its world and place. Its kind can be
    /// asked for once it is there.
    newborn: Vec<(String, i32, [f64; 3])>,
    /// Whom the potion that is taking effect now must not touch.
    spared: Vec<i32>,
}

impl Arrivals {
    fn remember(&mut self, entity: i32, player: String) {
        // Those that fell into the void are never heard of again, long before there are
        // so many.
        if self.thrown.len() >= 1000 {
            self.thrown.clear();
        }
        self.thrown.insert(entity, player);
    }
}

impl<G: GameMode> Protection<G> {
    /// Returns true, after telling the player, if the action must be stopped.
    async fn refused(&self, player: &Player, world: &str, pos: HostPos, flag: Flag) -> bool {
        match check(&self.bentobox, player, world, pos_of(pos), flag).await {
            Ok(()) => false,
            Err(message) => {
                player.show_actionbar(text(&message));
                true
            }
        }
    }

    /// [`refused`](Self::refused) for several flags, all of which must allow it.
    async fn any_refused(&self, player: &Player, world: &str, pos: HostPos, flags: &[Flag]) -> bool {
        for flag in flags {
            if self.refused(player, world, pos, *flag).await {
                return true;
            }
        }
        false
    }
}

impl<G: GameMode> EventHandler<PlayerCommandPreprocessEvent> for Protection<G> {
    async fn handle(&self, _server: Server, event: EventRef<'_, PlayerCommandPreprocessEvent>) {
        let Ok(data) = event.get() else { return };
        let player = PumpkinPlayer { player: data.player };
        if data.cancelled {
            return;
        }
        if let Some(why) = self.bentobox.command_refused(&player, &data.command).await {
            player.send_action_bar(&why);
            let _ = event.update(|e| e.cancelled = true);
        }
    }
}

impl<G: GameMode> EventHandler<BlockPlaceEvent> for Protection<G> {
    async fn handle(&self, _server: Server, event: EventRef<'_, BlockPlaceEvent>) {
        let Ok(data) = event.get() else { return };
        // This event carries no world; the player is in the world they are building in.
        let world = data.player.get_world().get_name();
        if !data.cancelled && self.refused(&data.player, &world, data.block_pos, Flag::PlaceBlocks).await {
            let _ = event.update(|e| e.cancelled = true);
            // The player's game has already taken the block from their hand, and the server,
            // which keeps it, does not say so. Sent again, it is back where they see it.
            for hand in [Hand::Right, Hand::Left] {
                if let Some(stack) = data.player.get_item_in_hand(hand) {
                    data.player.set_item_in_hand(hand, Some(stack)).await;
                }
            }
        }
    }
}

impl<G: GameMode> EventHandler<PlayerBucketEmptyEvent> for Protection<G> {
    async fn handle(&self, _server: Server, event: EventRef<'_, PlayerBucketEmptyEvent>) {
        let Ok(data) = event.get() else { return };
        if !data.cancelled && self.refused(&data.player, &data.target_world.get_name(), data.block_pos, Flag::Bucket).await {
            let _ = event.update(|e| e.cancelled = true);
        }
    }
}

impl<G: GameMode> EventHandler<PlayerBucketFillEvent> for Protection<G> {
    async fn handle(&self, server: Server, event: EventRef<'_, PlayerBucketFillEvent>) {
        let Ok(data) = event.get() else { return };
        if data.cancelled {
            return;
        }
        let (world_name, pos) = (data.target_world.get_name(), pos_of(data.block_pos));
        // Taking up a magic block that is water or lava is breaking it.
        let breaks = self.bentobox.is_fixed_block(&world_name, pos);
        let flag = if breaks { self.bentobox.break_flag(&world_name, pos) } else { Flag::Bucket };
        if self.refused(&data.player, &world_name, data.block_pos, flag).await {
            let _ = event.update(|e| e.cancelled = true);
            return;
        }
        if !breaks {
            return;
        }
        let Some(player) = server.get_player_by_uuid(data.player.get_id()).map(|player| PumpkinPlayer { player }) else { return };
        let by = player.id();
        let platform = PumpkinPlatform { server };
        if let Err(message) = self.bentobox.may_break(&platform, &world_name, pos, Some(&player)).await {
            if !message.is_empty() {
                player.send_message(&message);
            }
            let _ = event.update(|e| e.cancelled = true);
            return;
        }
        match self.bentobox.block_break(&world_name, pos) {
            BreakOutcome::Allow => {}
            BreakOutcome::Cancel => {
                let _ = event.update(|e| e.cancelled = true);
            }
            BreakOutcome::Keep(effects) => {
                let _ = event.update(|e| e.cancelled = true);
                self.bentobox.apply_for(&platform, &world_name, Some(&by), effects).await;
            }
            // The server takes the fluid away after this, so the new block waits a tick.
            BreakOutcome::Replace(new) => {
                let bentobox = self.bentobox.clone();
                scheduler::schedule_delayed_task(1, move |server| async move {
                    let platform = PumpkinPlatform { server };
                    let Some(world) = platform.world(&world_name) else { return };
                    put_replacement(&world, pos, &new).await;
                    if let (Some(title), Some(player)) = (&new.title, platform.player(&by)) {
                        player.player.show_title(text(title));
                    }
                    bentobox.apply_for(&platform, &world_name, Some(&by), new.effects).await;
                    bentobox.show_status_at(&platform, &world_name, pos, Some(&by)).await;
                });
            }
        }
    }
}

impl<G: GameMode> EventHandler<PlayerInteractEvent> for Protection<G> {
    async fn handle(&self, server: Server, event: EventRef<'_, PlayerInteractEvent>) {
        let Ok(data) = event.get() else { return };
        let Some(pos) = data.clicked_pos else { return };
        let world = data.player.get_world().get_name();
        // A dragon egg goes elsewhere when it is hit, without being broken.
        if matches!(data.action, InteractAction::LeftClickBlock) {
            let is_egg = data.block.ends_with("dragon_egg");
            if is_egg && !data.cancelled && self.refused(&data.player, &world, pos, Flag::DragonEgg).await {
                let _ = event.update(|e| e.cancelled = true);
            }
            return;
        }
        if !matches!(data.action, InteractAction::RightClickBlock) {
            return;
        }
        // Lighting fires, and putting down what is not a block.
        if !data.cancelled && self.bentobox.game_mode.settings().has_world(&world) {
            let held = match data.player.get_item_in_hand(data.hand) {
                Some(item) => item.get_registry_key().await,
                None => String::new(),
            };
            if self.any_refused(&data.player, &world, pos, Flag::for_item_used_on(&held, &data.block)).await {
                let _ = event.update(|e| e.cancelled = true);
                return;
            }
        }
        // A bucket on obsidian may scoop it back up as lava.
        if !data.cancelled && data.block.strip_prefix("minecraft:").unwrap_or(&data.block) == "obsidian" && matches!(data.hand, Hand::Right) {
            let at = pos_of(pos);
            let (x, y, z) = match data.clicked_face {
                Some(pumpkin_plugin_api::host::world::BlockDirection::Down) => (0, -1, 0),
                Some(pumpkin_plugin_api::host::world::BlockDirection::North) => (0, 0, -1),
                Some(pumpkin_plugin_api::host::world::BlockDirection::South) => (0, 0, 1),
                Some(pumpkin_plugin_api::host::world::BlockDirection::West) => (-1, 0, 0),
                Some(pumpkin_plugin_api::host::world::BlockDirection::East) => (1, 0, 0),
                _ => (0, 1, 0),
            };
            let (platform, player) = (PumpkinPlatform { server }, PumpkinPlayer { player: data.player });
            if self.bentobox.scoop_obsidian(&platform, &player, at, BlockPos::new(at.x + x, at.y + y, at.z + z)).await {
                let _ = event.update(|e| e.cancelled = true);
            }
            return;
        }
        let Some(flag) = Flag::for_use_of(&data.block) else { return };
        if !data.cancelled && self.refused(&data.player, &world, pos, flag).await {
            let _ = event.update(|e| e.cancelled = true);
        }
    }
}

/// Brushing suspicious sand or gravel uses it up.
impl<G: GameMode> EventHandler<BlockBrushEvent> for Protection<G> {
    async fn handle(&self, _server: Server, event: EventRef<'_, BlockBrushEvent>) {
        let Ok(data) = event.get() else { return };
        let world = data.target_world.get_name();
        let flag = self.bentobox.break_flag(&world, pos_of(data.block_pos));
        if !data.cancelled && self.refused(&data.player, &world, data.block_pos, flag).await {
            let _ = event.update(|e| e.cancelled = true);
        }
    }
}

impl<G: GameMode> EventHandler<ProjectileLaunchEvent> for Protection<G> {
    async fn handle(&self, server: Server, event: EventRef<'_, ProjectileLaunchEvent>) {
        let Ok(data) = event.get() else { return };
        let Some(player) = data.shooter_id.and_then(|id| player_by_entity_id(&server, id)) else { return };
        if !self.bentobox.game_mode.settings().has_world(&player.get_world().get_name()) {
            return;
        }
        let mut shots = self.shots.lock().unwrap();
        // Those that never hit anything fell into the void, long before there are so many.
        if shots.len() >= 1000 {
            shots.clear();
        }
        shots.insert(data.entity_id, player.get_id().to_string());
    }
}

/// Something about to appear: what a player throws, the cloud of a potion that broke, or
/// perhaps a mob that may not leave its island.
impl<G: GameMode> EventHandler<EntitySpawnEvent> for Protection<G> {
    async fn handle(&self, server: Server, event: EventRef<'_, EntitySpawnEvent>) {
        let Ok(data) = event.get() else { return };
        let world = data.target_world.get_name();
        if data.cancelled || !self.bentobox.game_mode.settings().has_world(&world) {
            return;
        }
        let at = data.position;
        // What is thrown starts right at its thrower's eyes.
        let thrower = server.get_all_players().into_iter().find(|player| {
            let (x, y, z) = player.as_entity().get_position();
            (at.0 - x).abs() < 0.01 && (at.2 - z).abs() < 0.01 && (0.2..2.0).contains(&(at.1 - y)) && player.get_world().get_name() == world
        });
        let mut arrivals = self.arrivals.lock().unwrap();
        if let Some((_, player)) = arrivals.broken.take_if(|(pos, _)| *pos == block_at(at)) {
            arrivals.remember(data.entity_id, player);
            return;
        }
        if let Some(player) = thrower {
            arrivals.remember(data.entity_id, player.get_id().to_string());
        }
        arrivals.newborn.push((world, data.entity_id, [at.0, at.1, at.2]));
    }
}

impl<G: GameMode> Protection<G> {
    /// Spares those of `reached` that a potion of `thrower`'s may not touch: whoever they
    /// may not hurt where they stand. As in Java, whatever the potion does. The server
    /// does not listen when they are taken off the event's list, but it asks about every
    /// effect right after, and those can be refused.
    async fn spare(&self, server: &Server, thrower: &str, reached: &[i32]) {
        let settings = self.bentobox.game_mode.settings();
        let id = PlayerId(thrower.to_string());
        // One who has left the game since has no permissions to ask for.
        let player = server.get_all_players().into_iter().find(|player| player.get_id().to_string() == thrower);
        let holds = async |node: &str| match &player {
            Some(player) => player.has_permission(host_node(node)).await,
            None => false,
        };
        let language = player.as_ref().map_or_else(|| bentobox_core::locale::DEFAULT_LANGUAGE.to_string(), |player| player.get_locale());
        let worlds: Vec<World> = server.get_all_worlds().into_iter().filter(|world| settings.has_world(&world.get_name())).collect();
        let mut spared = Vec::new();
        let mut refusal = None;
        for entity_id in reached {
            let found = worlds.iter().find_map(|world| Some((world, world.get_entity_by_id(*entity_id)?)));
            if let Some((world, target)) = found
                && target.get_uuid().to_string() != thrower
                && !self.bentobox.is_boss(*entity_id)
                && let Err(message) =
                    self.bentobox.check_hurt(&world.get_name(), block_at(target.get_position()), &id, &language, &holds, &kind_of(&target)).await
            {
                refusal = Some(message);
                spared.push(*entity_id);
            }
        }
        if let (Some(player), Some(message)) = (player, refusal) {
            player.show_actionbar(text(&message));
        }
        if spared.is_empty() {
            return;
        }
        self.arrivals.lock().unwrap().spared = spared;
        let arrivals = self.arrivals.clone();
        scheduler::schedule_delayed_task(1, move |_| async move { arrivals.lock().unwrap().spared.clear() });
    }
}

impl<G: GameMode> EventHandler<PotionSplashEvent> for Protection<G> {
    async fn handle(&self, server: Server, event: EventRef<'_, PotionSplashEvent>) {
        let Ok(data) = event.get() else { return };
        let Some(thrower) = self.arrivals.lock().unwrap().thrown.remove(&data.entity_id) else { return };
        if !data.cancelled {
            self.spare(&server, &thrower, &data.affected_entities).await;
        }
    }
}

impl<G: GameMode> EventHandler<EntityPotionEffectEvent> for Protection<G> {
    async fn handle(&self, _server: Server, event: EventRef<'_, EntityPotionEffectEvent>) {
        let Ok(data) = event.get() else { return };
        if self.arrivals.lock().unwrap().spared.contains(&data.entity_id) {
            let _ = event.update(|e| e.cancelled = true);
        }
    }
}

impl<G: GameMode> EventHandler<LingeringPotionSplashEvent> for Protection<G> {
    async fn handle(&self, _server: Server, event: EventRef<'_, LingeringPotionSplashEvent>) {
        let Ok(data) = event.get() else { return };
        let mut arrivals = self.arrivals.lock().unwrap();
        let Some(thrower) = arrivals.thrown.remove(&data.entity_id) else { return };
        arrivals.broken = (!data.cancelled).then_some((pos_of(data.location), thrower));
    }
}

impl<G: GameMode> EventHandler<AreaEffectCloudApplyEvent> for Protection<G> {
    async fn handle(&self, server: Server, event: EventRef<'_, AreaEffectCloudApplyEvent>) {
        let Ok(data) = event.get() else { return };
        let Some(thrower) = self.arrivals.lock().unwrap().thrown.get(&data.entity_id).cloned() else { return };
        if !data.cancelled {
            self.spare(&server, &thrower, &data.affected_entities).await;
        }
    }
}

/// TNT about to be lit by a burning arrow. Nothing says what lights it, so look for the
/// arrow, which is as far away as it flies in a tick.
impl<G: GameMode> EventHandler<TntPrimeEvent> for Protection<G> {
    async fn handle(&self, server: Server, event: EventRef<'_, TntPrimeEvent>) {
        let Ok(data) = event.get() else { return };
        if data.cancelled {
            return;
        }
        let shots: Vec<(i32, String)> = self.shots.lock().unwrap().iter().map(|(arrow, shooter)| (*arrow, shooter.clone())).collect();
        let pos = pos_of(data.block_pos);
        let platform = PumpkinPlatform { server };
        for (arrow, shooter) in shots {
            let Some(PumpkinPlayer { player }) = platform.player(&PlayerId(shooter)) else { continue };
            let world = player.get_world();
            let Some(arrow) = world.get_entity_by_id(arrow).filter(|arrow| arrow.is_on_fire()) else { continue };
            let (x, y, z) = arrow.get_position();
            let off = [x - f64::from(pos.x), y - f64::from(pos.y), z - f64::from(pos.z)];
            if off.iter().all(|d| d.abs() < 5.0) && self.refused(&player, &world.get_name(), data.block_pos, Flag::TntPriming).await {
                let _ = event.update(|e| e.cancelled = true);
                return;
            }
        }
    }
}

/// An arrow that would hold down a button. The server does not stop for a cancelled
/// event, but the button only looks for the arrow later, so the arrow is taken away.
impl<G: GameMode> EventHandler<ProjectileHitEvent> for Protection<G> {
    async fn handle(&self, server: Server, event: EventRef<'_, ProjectileHitEvent>) {
        let Ok(data) = event.get() else { return };
        let Some(shooter) = self.shots.lock().unwrap().remove(&data.entity_id) else { return };
        if data.hit_entity_id.is_some() {
            return;
        }
        let Some(PumpkinPlayer { player }) = (PumpkinPlatform { server }).player(&PlayerId(shooter)) else { return };
        let world = player.get_world();
        let Some(arrow) = world.get_entity_by_id(data.entity_id) else { return };
        // It hit a face, which two blocks share, so look a little to every side.
        let (x, y, z) = data.hit_position;
        let near = |at: f64| [(at - 0.1).floor() as i32, (at + 0.1).floor() as i32];
        for x in near(x) {
            for y in near(y) {
                for z in near(z) {
                    let pos = HostPos { x, y, z };
                    let Some(flag) = Flag::for_arrow_in(&world.get_block(pos).name) else { continue };
                    if self.refused(&player, &world.get_name(), pos, flag).await {
                        arrow.remove();
                        return;
                    }
                }
            }
        }
    }
}

impl<G: GameMode> EventHandler<PlayerDropItemEvent> for Protection<G> {
    async fn handle(&self, _server: Server, event: EventRef<'_, PlayerDropItemEvent>) {
        let Ok(data) = event.get() else { return };
        let (x, y, z) = data.player.get_position();
        let at = HostPos { x: x.floor() as i32, y: y.floor() as i32, z: z.floor() as i32 };
        if !data.cancelled && self.refused(&data.player, &data.player.get_world().get_name(), at, Flag::ItemDrop).await {
            let _ = event.update(|e| e.cancelled = true);
        }
    }
}

/// Item frames, armour stands, villagers and vehicles.
impl<G: GameMode> EventHandler<PlayerInteractEntityEvent> for Protection<G> {
    async fn handle(&self, _server: Server, event: EventRef<'_, PlayerInteractEntityEvent>) {
        let Ok(data) = event.get() else { return };
        let world = data.player.get_world();
        if data.cancelled || !self.bentobox.game_mode.settings().has_world(&world.get_name()) {
            return;
        }
        let Some(entity) = world.get_entity_by_id(data.entity_id) else { return };
        let kind = kind_of(&entity);
        let flags = match data.action {
            EntityInteractionAction::Attack => Flag::for_breaking_entity(&kind),
            _ => Flag::for_use_of_entity(&kind, data.sneaking),
        };
        let at = host_pos(block_at(entity.get_position()));
        if self.any_refused(&data.player, &world.get_name(), at, flags).await {
            let _ = event.update(|e| e.cancelled = true);
        }
    }
}

impl<G: GameMode> EventHandler<EntityPickupItemEvent> for Protection<G> {
    async fn handle(&self, server: Server, event: EventRef<'_, EntityPickupItemEvent>) {
        let Ok(data) = event.get() else { return };
        // Mobs may pick up what they like.
        let Some(player) = player_by_entity_id(&server, data.entity_id) else { return };
        let at = host_pos(block_at(player.get_position()));
        if !data.cancelled && self.refused(&player, &player.get_world().get_name(), at, Flag::ItemPickup).await {
            let _ = event.update(|e| e.cancelled = true);
        }
    }
}

/// How far from where a player is going an ender pearl may be to have sent them there.
const PEARL_REACH: f64 = 3.0;

impl<G: GameMode> EventHandler<PlayerTeleportEvent> for Protection<G> {
    async fn handle(&self, _server: Server, event: EventRef<'_, PlayerTeleportEvent>) {
        let Ok(data) = event.get() else { return };
        let world = data.player.get_world();
        if data.cancelled || !self.bentobox.game_mode.settings().has_world(&world.get_name()) {
            return;
        }
        // The event does not say what sent the player, but a pearl is still there then.
        let to = data.to_position;
        let (min, max) = ((to.0 - PEARL_REACH, to.1 - PEARL_REACH, to.2 - PEARL_REACH), (to.0 + PEARL_REACH, to.1 + PEARL_REACH, to.2 + PEARL_REACH));
        let by_pearl = world.get_entities_in_box(min, max).iter().any(|entity| kind_of(entity) == "ender_pearl");
        if by_pearl && self.refused(&data.player, &world.get_name(), host_pos(block_at(to)), Flag::EnderPearl).await {
            let _ = event.update(|e| e.cancelled = true);
            return;
        }
        let from = data.from_position;
        arrive_soon(&self.bentobox, PlayerId(data.player.get_id().to_string()), 1, Some((world.get_name(), [from.0, from.1, from.2])));
    }
}

/// Deals with a player who is about to be somewhere else, once they are: who they are told
/// they visit, and the monsters there. `from` is where they were, if they were alive: going
/// a few steps is not arriving.
fn arrive_soon<G: GameMode>(bentobox: &Arc<BentoBox<G>>, id: PlayerId, ticks: u64, from: Option<(String, [f64; 3])>) {
    let bentobox = bentobox.clone();
    scheduler::schedule_delayed_task(ticks, move |server| async move {
        let platform = PumpkinPlatform { server };
        let Some(player) = platform.player(&id) else { return };
        let (at, world_name) = (player.position(), player.world());
        if !bentobox.player_is_at(&platform, &player, at).await {
            return;
        }
        let near = |from: [f64; 3]| (0..3).map(|n| (at[n] - from[n]).powi(2)).sum::<f64>() < bentobox.game_mode.settings().clear_radius.powi(2);
        if from.is_none() && bentobox.respawned_nowhere(&world_name, at, &id) {
            return bentobox.send_away(&platform, &player).await;
        }
        if from.is_some_and(|(world, from)| world == world_name && near(from)) {
            return;
        }
        if let Some(world) = platform.world(&world_name) {
            bentobox.clear_monsters(&world, &world_name, &id, at);
        }
    });
}

impl<G: GameMode> EventHandler<EntityDamageEvent> for Protection<G> {
    async fn handle(&self, server: Server, event: EventRef<'_, EntityDamageEvent>) {
        let Ok(data) = event.get() else { return };
        let world = data.target_world.get_name();
        if data.cancelled || !self.bentobox.game_mode.settings().has_world(&world) {
            return;
        }
        let Some(player) = player_by_entity_id(&server, data.entity_id) else { return };
        let (x, y, z) = player.get_position();
        let id = PlayerId(player.get_id().to_string());
        let cause = damage_cause(data.damage_type);
        if !self.bentobox.visitor_is_spared(&world, [x, y, z], &id, cause) {
            return;
        }
        if cause == "VOID" {
            let platform = PumpkinPlatform { server };
            let saved = platform.player(&id).is_some_and(|player| self.bentobox.save_from_void(&platform, &player));
            if !saved {
                return;
            }
        }
        let _ = event.update(|e| e.cancelled = true);
    }
}

impl<G: GameMode> EventHandler<EntityTargetEvent> for Protection<G> {
    async fn handle(&self, server: Server, event: EventRef<'_, EntityTargetEvent>) {
        let Ok(data) = event.get() else { return };
        let Some(target) = data.target_id.filter(|_| !data.cancelled) else { return };
        // The event does not say in which world.
        let Some(player) = player_by_entity_id(&server, target) else { return };
        let (x, y, z) = player.get_position();
        let id = PlayerId(player.get_id().to_string());
        if self.bentobox.visitor_is_spared(&player.get_world().get_name(), [x, y, z], &id, "ENTITY_ATTACK") {
            let _ = event.update(|e| e.cancelled = true);
        }
    }
}

/// The name Bukkit has for the cause of a kind of damage.
fn damage_cause(kind: DamageType) -> &'static str {
    use DamageType::*;
    match kind {
        Arrow | MobProjectile | Thrown | Trident | Fireball | UnattributedFireball | Spit | WindCharge | WitherSkull => "PROJECTILE",
        BadRespawnPoint => "BLOCK_EXPLOSION",
        Explosion | PlayerExplosion | Fireworks => "ENTITY_EXPLOSION",
        Cactus | SweetBerryBush | Stalagmite => "CONTACT",
        Cramming => "CRAMMING",
        DragonBreath => "DRAGON_BREATH",
        Drown => "DROWNING",
        DryOut => "DRYOUT",
        Fall | EnderPearl => "FALL",
        FallingAnvil | FallingBlock | FallingStalactite => "FALLING_BLOCK",
        FlyIntoWall => "FLY_INTO_WALL",
        Freeze => "FREEZE",
        Generic => "CUSTOM",
        GenericKill => "KILL",
        HotFloor | SulfurCubeHot => "HOT_FLOOR",
        InFire | Campfire => "FIRE",
        InWall => "SUFFOCATION",
        Magic | IndirectMagic => "MAGIC",
        Lava => "LAVA",
        LightningBolt => "LIGHTNING",
        MaceSmash | MobAttack | MobAttackNoAggro | PlayerAttack | Spear | Sting => "ENTITY_ATTACK",
        OnFire => "FIRE_TICK",
        OutOfWorld => "VOID",
        OutsideBorder => "WORLD_BORDER",
        SonicBoom => "SONIC_BOOM",
        Starve => "STARVATION",
        Thorns => "THORNS",
        Wither => "WITHER",
    }
}

impl<G: GameMode> EventHandler<PlayerMoveEvent> for Protection<G> {
    async fn handle(&self, server: Server, event: EventRef<'_, PlayerMoveEvent>) {
        let Ok(data) = event.get() else { return };
        let (from, to) = (block_at(data.from_position), block_at(data.to_position));
        if data.cancelled {
            return;
        }
        if self.bentobox.is_caught(&PlayerId(data.player.get_id().to_string())) {
            let _ = event.update(|e| e.cancelled = true);
            return;
        }
        // A visitor safe from the void is caught as they leave the bottom of the world, not
        // when the void starts to hurt far below it, and held there until taken back.
        let bottom = data.player.get_world().get_min_y();
        if to.y < bottom && from.y >= bottom {
            let world = data.player.get_world().get_name();
            let id = PlayerId(data.player.get_id().to_string());
            let at = data.to_position;
            if self.bentobox.game_mode.settings().has_world(&world) && self.bentobox.visitor_is_spared(&world, [at.0, at.1, at.2], &id, "VOID") {
                let platform = PumpkinPlatform { server };
                if platform.player(&id).is_some_and(|player| self.bentobox.catch_at_bottom(&platform, &player)) {
                    let _ = event.update(|e| e.cancelled = true);
                }
                return;
            }
        }
        // Islands end at a column of blocks, and this is told of every step.
        if from.x == to.x && from.z == to.z {
            return;
        }
        let world = data.player.get_world().get_name();
        if !self.bentobox.game_mode.settings().has_world(&world) {
            return;
        }
        let player = PumpkinPlayer { player: data.player };
        if !self.bentobox.may_walk(&player, &world, from, to).await {
            let _ = event.update(|e| e.cancelled = true);
            return;
        }
        let at = data.to_position;
        self.bentobox.player_is_at(&PumpkinPlatform { server }, &player, [at.0, at.1, at.2]).await;
    }
}

impl<G: GameMode> EventHandler<BlockSpreadEvent> for Protection<G> {
    async fn handle(&self, _server: Server, event: EventRef<'_, BlockSpreadEvent>) {
        let Ok(data) = event.get() else { return };
        // Fire is all the server tells of, but grass and mushrooms spread too.
        let is_fire = data.target_world.get_block(data.source_pos).name.ends_with("fire");
        if !data.cancelled && is_fire && !self.bentobox.fire_may(&data.target_world.get_name(), pos_of(data.target_pos), Flag::FireSpread) {
            let _ = event.update(|e| e.cancelled = true);
        }
    }
}

impl<G: GameMode> EventHandler<BlockBurnEvent> for Protection<G> {
    async fn handle(&self, _server: Server, event: EventRef<'_, BlockBurnEvent>) {
        let Ok(data) = event.get() else { return };
        if !data.cancelled && !self.bentobox.fire_may(&data.target_world.get_name(), pos_of(data.block_pos), Flag::FireBurning) {
            let _ = event.update(|e| e.cancelled = true);
        }
    }
}

/// Hurting mobs is for the ranks the island allows, and hurting players for islands with
/// PVP on. Bosses look after themselves.
impl<G: GameMode> EventHandler<EntityDamageByEntityEvent> for Protection<G> {
    async fn handle(&self, server: Server, event: EventRef<'_, EntityDamageByEntityEvent>) {
        let Ok(data) = event.get() else { return };
        if data.cancelled || self.bentobox.is_boss(data.entity_id) {
            return;
        }
        if data.cause.to_lowercase().contains("explosion")
            && let Some(target) = data.target_world.get_entity_by_id(data.entity_id)
        {
            let kind = exploder(&data.target_world, data.damager_id);
            if !self.bentobox.blast_may_hurt(&data.target_world.get_name(), &kind, block_at(target.get_position())) {
                let _ = event.update(|e| e.cancelled = true);
                return;
            }
        }
        // A player, or what a player shot or threw.
        let uuid = data.shooter_uuid.or_else(|| data.target_world.get_entity_by_id(data.damager_id).map(|e| e.get_uuid()));
        let Some(player) = uuid.and_then(|uuid| server.get_player_by_uuid(uuid)) else { return };
        let Some(target) = data.target_world.get_entity_by_id(data.entity_id) else { return };
        let kind = snake_case(&format!("{:?}", target.get_type()));
        let (x, y, z) = target.get_position();
        let at = BlockPos::new(x.floor() as i32, y.floor() as i32, z.floor() as i32);
        let holds = async |node: &str| player.has_permission(host_node(node)).await;
        let id = PlayerId(player.get_id().to_string());
        if let Err(message) = self.bentobox.check_hurt(&data.target_world.get_name(), at, &id, &player.get_locale(), &holds, &kind).await {
            player.show_actionbar(text(&message));
            let _ = event.update(|e| e.cancelled = true);
        }
    }
}

/// Explosions leave fixed blocks (the magic block) standing.
macro_rules! keep_fixed_blocks_in_explosion {
    ($event:ty) => {
        impl<G: GameMode> EventHandler<$event> for Protection<G> {
            async fn handle(&self, _server: Server, event: EventRef<'_, $event>) {
                let Ok(data) = event.get() else { return };
                let world = data.target_world.get_name();
                let mut blocks: Vec<BlockPos> = data.affected_blocks.iter().copied().map(pos_of).collect();
                if !data.cancelled && self.bentobox.remove_fixed_blocks(&world, &mut blocks) {
                    let keep: Vec<HostPos> = blocks.into_iter().map(host_pos).collect();
                    let _ = event.update(move |e| e.affected_blocks = keep);
                }
            }
        }
    };
}
keep_fixed_blocks_in_explosion!(BlockExplodeEvent);

impl<G: GameMode> EventHandler<EntityExplodeEvent> for Protection<G> {
    async fn handle(&self, _server: Server, event: EventRef<'_, EntityExplodeEvent>) {
        let Ok(data) = event.get() else { return };
        if data.cancelled {
            return;
        }
        let world = data.target_world.get_name();
        let kind = exploder(&data.target_world, data.entity_id);
        let at = [data.position.0, data.position.1, data.position.2];
        let mut blocks: Vec<BlockPos> = data.affected_blocks.iter().copied().map(pos_of).collect();
        // What a boss fight blows up hurts players, not islands.
        if self.bentobox.is_fight_blast(&world, data.entity_id, &kind, at) {
            blocks.clear();
        } else if !self.bentobox.spare_from_blast(&world, &kind, block_at(data.position), &mut blocks) {
            return;
        }
        let keep: Vec<HostPos> = blocks.into_iter().map(host_pos).collect();
        let _ = event.update(move |e| e.affected_blocks = keep);
    }
}

/// A piston that would move a fixed block does not move at all.
macro_rules! stop_piston_moving_fixed_blocks {
    ($event:ty) => {
        impl<G: GameMode> EventHandler<$event> for Protection<G> {
            async fn handle(&self, _server: Server, event: EventRef<'_, $event>) {
                let Ok(data) = event.get() else { return };
                let world = data.target_world.get_name();
                let mut blocks: Vec<BlockPos> = data.blocks.iter().copied().map(pos_of).collect();
                if !data.cancelled && self.bentobox.remove_fixed_blocks(&world, &mut blocks) {
                    let _ = event.update(|e| e.cancelled = true);
                }
            }
        }
    };
}
stop_piston_moving_fixed_blocks!(BlockPistonExtendEvent);
stop_piston_moving_fixed_blocks!(BlockPistonRetractEvent);

/// Stops fixed blocks (the magic block) reacting to block updates, e.g. sand starting to fall.
struct PhysicsHandler<G: GameMode> {
    bentobox: Arc<BentoBox<G>>,
}

impl<G: GameMode> EventHandler<BlockPhysicsEvent> for PhysicsHandler<G> {
    async fn handle(&self, _server: Server, event: EventRef<'_, BlockPhysicsEvent>) {
        let Ok(data) = event.get() else { return };
        let pos = BlockPos::new(data.block_pos.x, data.block_pos.y, data.block_pos.z);
        if !data.cancelled && self.bentobox.is_fixed_block(&data.target_world.get_name(), pos) {
            let _ = event.update(|e| e.cancelled = true);
        }
    }
}

/// Shows a player who arrives in one of the game mode's worlds its weather. The server
/// tells clients about rain only when they join or when a world's weather changes, so a
/// player coming from a clear world would see clear sky in the rain (and the other way
/// round). The world's weather is flipped for a few ticks and put back, which tells
/// everyone there again. Those already there see the rain thin for a moment.
struct WeatherSync<G: GameMode> {
    bentobox: Arc<BentoBox<G>>,
}

/// Ticks the weather stays flipped: long enough for the strength of the rain to change,
/// which is what clients are sent.
const WEATHER_FLIP_TICKS: u64 = 3;

impl<G: GameMode> EventHandler<PlayerChangedWorldEvent> for WeatherSync<G> {
    async fn handle(&self, _server: Server, event: EventRef<'_, PlayerChangedWorldEvent>) {
        let Ok(data) = event.get() else { return };
        let (from, to) = (data.from_world.get_name(), data.to_world.get_name());
        // Only where the client's weather is wrong: the two worlds differ.
        let differs = data.from_world.is_raining() != data.to_world.is_raining();
        if data.cancelled || from == to || !differs || !self.bentobox.game_mode.settings().owns_world(&to) {
            return;
        }
        // Once the player is there.
        scheduler::schedule_delayed_task(1, move |server| async move {
            let Some(world) = server.get_world_by_name(&to) else { return };
            // One flip at a time: a second arrival is told by the first one's flip back.
            let busy = WEATHER_FLIPS.with(|flips| {
                let mut flips = flips.borrow_mut();
                let busy = flips.contains(&to);
                if !busy {
                    flips.push(to.clone());
                }
                busy
            });
            if busy {
                return;
            }
            let (raining, thundering, left) = (world.is_raining(), world.is_thundering(), world.get_weather_duration());
            world.set_raining(!raining).await;
            scheduler::schedule_delayed_task(WEATHER_FLIP_TICKS, move |server| async move {
                WEATHER_FLIPS.with(|flips| flips.borrow_mut().retain(|world| *world != to));
                let Some(world) = server.get_world_by_name(&to) else { return };
                world.set_raining(raining).await;
                world.set_thundering(thundering).await;
                world.set_weather_duration(left);
            });
        });
    }
}

/// Lets the game mode stop fluids making a block, e.g. lava making stone of an acid sea.
struct FormHandler<G: GameMode> {
    bentobox: Arc<BentoBox<G>>,
}

impl<G: GameMode> EventHandler<BlockFormEvent> for FormHandler<G> {
    async fn handle(&self, server: Server, event: EventRef<'_, BlockFormEvent>) {
        let Ok(data) = event.get() else { return };
        if data.cancelled {
            return;
        }
        let name = data.target_world.get_name();
        let pos = BlockPos::new(data.block_pos.x, data.block_pos.y, data.block_pos.z);
        let Some(world) = (PumpkinPlatform { server }).world(&name) else { return };
        if !self.bentobox.block_may_form(&name, &world, pos) {
            let _ = event.update(|e| e.cancelled = true);
        }
    }
}

/// Stops entities changing fixed blocks, e.g. a block turning into a falling block.
struct ChangeBlockHandler<G: GameMode> {
    bentobox: Arc<BentoBox<G>>,
}

impl<G: GameMode> EventHandler<EntityChangeBlockEvent> for ChangeBlockHandler<G> {
    async fn handle(&self, _server: Server, event: EventRef<'_, EntityChangeBlockEvent>) {
        let Ok(data) = event.get() else { return };
        // This event carries no world, so the position is checked against the game world.
        let world = self.bentobox.game_mode.settings().world_name.clone();
        let pos = BlockPos::new(data.block_pos.x, data.block_pos.y, data.block_pos.z);
        // The mobs of a boss fight change nothing.
        if !data.cancelled && (self.bentobox.is_fight_mob(data.entity_id) || self.bentobox.is_fixed_block(&world, pos)) {
            let _ = event.update(|e| e.cancelled = true);
        }
    }
}

/// Puts players back in the game world when they rejoin. Pumpkin saves only a player's
/// dimension, so everyone joins in the default world, whichever world they left from.
struct Presence<G: GameMode> {
    bentobox: Arc<BentoBox<G>>,
}

impl<G: GameMode> EventHandler<PlayerLeaveEvent> for Presence<G> {
    async fn handle(&self, server: Server, event: EventRef<'_, PlayerLeaveEvent>) {
        if let Ok(data) = event.get() {
            let (platform, player) = (PumpkinPlatform { server }, PumpkinPlayer { player: data.player });
            self.bentobox.player_left(&platform, &player);
            self.bentobox.tell_addons_left(&platform, &player).await;
        }
    }
}

impl<G: GameMode> EventHandler<PlayerJoinEvent> for Presence<G> {
    async fn handle(&self, server: Server, event: EventRef<'_, PlayerJoinEvent>) {
        if let Ok(data) = event.get() {
            let (platform, player) = (PumpkinPlatform { server }, PumpkinPlayer { player: data.player });
            player_state::learn_advancements(&platform.server);
            let returning_to = self.bentobox.player_joined(&platform, &player);
            self.bentobox.tell_addons_joined(&platform, &player, returning_to.as_deref()).await;
        }
    }
}

impl<G: GameMode> EventHandler<PlayerChangedWorldEvent> for Presence<G> {
    async fn handle(&self, server: Server, event: EventRef<'_, PlayerChangedWorldEvent>) {
        if let Ok(data) = event.get() {
            let from = data.from_world.get_name();
            self.bentobox.world_changed(&PumpkinPlatform { server }, &PumpkinPlayer { player: data.player }, &from).await;
        }
    }
}

/// Sends players who die in the game world back to their island.
///
/// A player who dies respawns in the world they died in unless their respawn point is in
/// another dimension, so only the position needs changing. Pumpkin applies changes to this
/// event; `PlayerRespawnEvent` is notify-only.
struct RespawnHandler<G: GameMode> {
    bentobox: Arc<BentoBox<G>>,
}

impl<G: GameMode> EventHandler<PlayerSpawnLocationEvent> for RespawnHandler<G> {
    async fn handle(&self, _server: Server, event: EventRef<'_, PlayerSpawnLocationEvent>) {
        let Ok(data) = event.get() else { return };
        // Only deaths: the event also fires when a living player comes back from the End.
        // The death is remembered because the player's health may be back before this runs.
        let id = data.player.get_id().to_string();
        let died = respawning_after_death(&id);
        if data.cancelled || !(died || data.player.get_health() <= 0.0) {
            return;
        }
        let id = PlayerId(id);
        let died_in = data.player.get_world().get_name();
        if let Some((_, pos)) = self.bentobox.respawn_point(&died_in, &id) {
            let _ = event.update(move |e| e.spawn_pos = (pos[0], pos[1], pos[2]));
        }
        // The server empties what they carry before they are there.
        arrive_soon(&self.bentobox, id.clone(), 2, None);
        let bentobox = self.bentobox.clone();
        scheduler::schedule_delayed_task(2, move |server| async move {
            bentobox.respawned(&PumpkinPlatform { server }, &id, &died_in).await;
        });
    }
}

/// Four lines of a sign as text components, from MiniMessage.
fn sign_lines(lines: &[String]) -> Vec<serde_json::Value> {
    let line = |n: usize| serde_json::from_str::<serde_json::Value>(&bentobox_core::text::to_json(lines.get(n).map_or("", String::as_str)));
    (0..4).map(|n| line(n).unwrap_or_else(|_| serde_json::json!({ "text": "" }))).collect()
}

/// One side of a sign as the game saves it.
fn sign_side(messages: &[serde_json::Value], color: &str, glowing: bool) -> serde_json::Value {
    serde_json::json!({ "has_glowing_text": glowing, "color": color, "messages": messages })
}

/// Writes both sides of the sign at `pos` as the data the game saves for it, which keeps
/// the colours of its lines and is sent to the players who can see it. (Lines set
/// through the sign's own interface are stored as they are, and plain text then shows
/// as an empty line.)
fn write_sign(world: &World, pos: HostPos, (front, back): (serde_json::Value, serde_json::Value), waxed: bool) {
    let hanging = world.get_block(pos).name.contains("hanging_sign");
    let id = if hanging { "minecraft:hanging_sign" } else { "minecraft:sign" };
    let sign = serde_json::json!({ "id": id, "is_waxed": waxed, "front_text": front, "back_text": back });
    if let Err(e) = world.set_block_entity_nbt(pos, &nbt_bytes(&sign)) {
        warn!("could not write on the sign at {},{},{}: {e}", pos.x, pos.y, pos.z);
    }
}

/// Puts new lines, in MiniMessage, on one side of the sign at `pos` and leaves the other
/// side as it is.
fn rewrite_sign_side(world: &World, pos: HostPos, front: bool, lines: &[String]) {
    use pumpkin_plugin_api::block_entity::{BlockEntityType, SignText};
    // What the server holds for a side: each line is a text component as JSON.
    let kept = |text: &SignText| {
        let messages: Vec<serde_json::Value> =
            text.messages.iter().map(|line| serde_json::from_str(line).unwrap_or_else(|_| serde_json::json!({ "text": line }))).collect();
        sign_side(&messages, &snake_case(&format!("{:?}", text.color)), text.has_glowing_text)
    };
    let (old_front, old_back, waxed) = match world.get_block_entity(pos) {
        Some(BlockEntityType::SignBlockEntity(sign)) => (sign.get_front_text(), sign.get_back_text(), sign.is_waxed()),
        Some(BlockEntityType::HangingSignBlockEntity(sign)) => (sign.get_front_text(), sign.get_back_text(), sign.is_waxed()),
        _ => return,
    };
    let new = |old: &SignText| sign_side(&sign_lines(lines), &snake_case(&format!("{:?}", old.color)), old.has_glowing_text);
    let sides = if front { (new(&old_front), kept(&old_back)) } else { (kept(&old_front), new(&old_back)) };
    write_sign(world, pos, sides, waxed);
}

/// Data in the game's saved form (NBT), as the bytes of an unnamed compound, from the
/// same data as JSON. True and false become bytes, whole numbers ints, and a list takes
/// the kind of its first element.
fn nbt_bytes(compound: &serde_json::Value) -> Vec<u8> {
    use serde_json::Value;
    const END: u8 = 0;
    const BYTE: u8 = 1;
    const INT: u8 = 3;
    const DOUBLE: u8 = 6;
    const STRING: u8 = 8;
    const LIST: u8 = 9;
    const COMPOUND: u8 = 10;
    fn kind(value: &Value) -> u8 {
        match value {
            Value::Null => END,
            Value::Bool(_) => BYTE,
            Value::Number(n) if n.is_i64() => INT,
            Value::Number(_) => DOUBLE,
            Value::String(_) => STRING,
            Value::Array(_) => LIST,
            Value::Object(_) => COMPOUND,
        }
    }
    fn string(out: &mut Vec<u8>, text: &str) {
        out.extend((text.len() as u16).to_be_bytes());
        out.extend(text.as_bytes());
    }
    fn payload(out: &mut Vec<u8>, value: &Value) {
        match value {
            Value::Null => {}
            Value::Bool(b) => out.push(u8::from(*b)),
            Value::Number(n) if n.is_i64() => out.extend((n.as_i64().unwrap_or(0) as i32).to_be_bytes()),
            Value::Number(n) => out.extend(n.as_f64().unwrap_or(0.0).to_be_bytes()),
            Value::String(s) => string(out, s),
            Value::Array(items) => {
                let of = items.first().map_or(END, kind);
                let items: Vec<&Value> = items.iter().filter(|item| kind(item) == of).collect();
                out.push(of);
                out.extend((items.len() as i32).to_be_bytes());
                for item in items {
                    payload(out, item);
                }
            }
            Value::Object(entries) => {
                for (name, value) in entries.iter().filter(|(_, value)| !value.is_null()) {
                    out.push(kind(value));
                    string(out, name);
                    payload(out, value);
                }
                out.push(END);
            }
        }
    }
    let mut out = vec![COMPOUND];
    payload(&mut out, compound);
    out
}

/// Reads data in the game's saved form (NBT), the bytes of an unnamed compound, as JSON:
/// the opposite of [`nbt_bytes`]. Numbers of every size become numbers and arrays lists.
/// `None` if the bytes are not that.
fn nbt_value(bytes: &[u8]) -> Option<serde_json::Value> {
    use serde_json::Value;
    struct Reader<'a>(&'a [u8]);
    impl Reader<'_> {
        fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
            let (head, rest) = self.0.split_first_chunk::<N>()?;
            self.0 = rest;
            Some(*head)
        }
        fn string(&mut self) -> Option<String> {
            let len = usize::from(u16::from_be_bytes(self.take()?));
            let (text, rest) = self.0.split_at_checked(len)?;
            self.0 = rest;
            Some(String::from_utf8_lossy(text).into_owned())
        }
        fn list(&mut self, kind: u8, depth: u8) -> Option<Value> {
            let len = i32::from_be_bytes(self.take()?).max(0);
            (0..len).map(|_| self.payload(kind, depth)).collect::<Option<Vec<Value>>>().map(Value::Array)
        }
        fn payload(&mut self, kind: u8, depth: u8) -> Option<Value> {
            // Saved data nests a few levels; anything deeper is not saved data.
            let depth = depth.checked_sub(1)?;
            Some(match kind {
                1 => Value::from(i8::from_be_bytes(self.take()?)),
                2 => Value::from(i16::from_be_bytes(self.take()?)),
                3 => Value::from(i32::from_be_bytes(self.take()?)),
                4 => Value::from(i64::from_be_bytes(self.take()?)),
                5 => Value::from(f32::from_be_bytes(self.take()?)),
                6 => Value::from(f64::from_be_bytes(self.take()?)),
                7 => self.list(1, depth)?,
                8 => Value::String(self.string()?),
                9 => {
                    let [of] = self.take()?;
                    self.list(of, depth)?
                }
                10 => {
                    let mut entries = serde_json::Map::new();
                    loop {
                        let [kind] = self.take()?;
                        if kind == 0 {
                            break Value::Object(entries);
                        }
                        let name = self.string()?;
                        entries.insert(name, self.payload(kind, depth)?);
                    }
                }
                11 => self.list(3, depth)?,
                12 => self.list(4, depth)?,
                _ => return None,
            })
        }
    }
    let mut reader = Reader(bytes);
    let [kind] = reader.take()?;
    if kind != 10 {
        return None;
    }
    reader.payload(kind, 64)
}

/// A mob spawner's saved data.
fn spawner_nbt(entity: &str) -> Vec<u8> {
    nbt_bytes(&serde_json::json!({ "id": "minecraft:mob_spawner", "SpawnData": { "entity": { "id": entity } } }))
}

/// How long a player stands in a nether portal before it takes them, as in the game.
const NETHER_PORTAL_MS: u64 = 4000;
/// A player seen in a portal this long ago has since stepped out of it.
const PORTAL_LEFT_MS: u64 = 500;
/// When each player stepped into a nether portal, and when they were last seen in it.
static IN_PORTAL: Shared<HashMap<String, (u64, u64)>> = Shared::new();

/// True once a player has stood in a nether portal long enough. Called every tick they
/// are in it.
fn portal_is_ready(id: &str, now: u64) -> bool {
    IN_PORTAL.with(|waiting| {
        let mut waiting = waiting.borrow_mut();
        waiting.retain(|_, (_, last)| now.saturating_sub(*last) <= PORTAL_LEFT_MS);
        let (since, last) = waiting.entry(id.to_string()).or_insert((now, now));
        *last = now;
        let ready = now.saturating_sub(*since) >= NETHER_PORTAL_MS;
        if ready {
            waiting.remove(id);
        }
        ready
    })
}

/// Portals in a game mode's worlds lead to the same island in its nether or end, and back.
///
/// The server tells of every tick an entity spends in a portal block, before its own
/// waiting and travelling, which are stopped here.
struct Portals<G: GameMode> {
    bentobox: Arc<BentoBox<G>>,
}

impl<G: GameMode> EventHandler<EntityPortalEvent> for Portals<G> {
    async fn handle(&self, server: Server, event: EventRef<'_, EntityPortalEvent>) {
        let Ok(data) = event.get() else { return };
        if data.cancelled {
            return;
        }
        let settings = self.bentobox.game_mode.settings();
        let worlds = settings.all_worlds().into_iter().filter_map(|name| server.get_world_by_name(&name));
        for world in worlds {
            let Some(entity) = world.get_entity_by_id(data.entity_id) else { continue };
            let block = world.get_block(data.portal_pos).name;
            if self.bentobox.portal_way(&world.get_name(), &block).is_none() {
                return;
            }
            // Mobs and things stay in the world they are in.
            let _ = event.update(|e| e.cancelled = true);
            let Some(player) = server.get_player_by_uuid(entity.get_uuid()) else { return };
            if player.get_world().get_name() != world.get_name() {
                return;
            }
            let instant = block.contains("end_") || matches!(player.get_gamemode(), GameModeKind::Creative);
            if instant || portal_is_ready(&player.get_id().to_string(), now_ms()) {
                self.bentobox.use_portal(&PumpkinPlatform { server }, &PumpkinPlayer { player }, &block);
            }
            return;
        }
    }
}

/// Builds a small NBT tree: tags are added child first, and each call returns its index.
#[derive(Default)]
struct NbtBuilder(Vec<NbtTag>);

impl NbtBuilder {
    fn add(&mut self, tag: NbtTag) -> u32 {
        self.0.push(tag);
        self.0.len() as u32 - 1
    }

    fn compound(&mut self, entries: Vec<(&str, u32)>) -> u32 {
        let entries = entries.into_iter().map(|(key, value)| NbtEntry { key: key.to_string(), value }).collect();
        self.add(NbtTag::Compound(entries))
    }

    /// JSON as saved data: true and false become bytes and whole numbers ints.
    fn json(&mut self, value: &serde_json::Value) -> u32 {
        use serde_json::Value;
        match value {
            Value::Null => self.add(NbtTag::StringTag(String::new())),
            Value::Bool(on) => self.add(NbtTag::Byte(i8::from(*on))),
            Value::Number(n) => match n.as_i64() {
                Some(whole) => self.add(NbtTag::Int(whole as i32)),
                None => self.add(NbtTag::Double(n.as_f64().unwrap_or_default())),
            },
            Value::String(text) => self.add(NbtTag::StringTag(text.clone())),
            Value::Array(items) => {
                let items = items.iter().map(|item| self.json(item)).collect();
                self.add(NbtTag::ListTag(items))
            }
            Value::Object(map) => {
                let entries = map.iter().map(|(key, value)| NbtEntry { key: key.clone(), value: self.json(value) }).collect();
                self.add(NbtTag::Compound(entries))
            }
        }
    }

    /// A name or a line of description: text as it is, or a text component when it has
    /// legacy `§` codes for colours and styles.
    fn line(&mut self, text: &str, always_component: bool) -> u32 {
        if !text.contains('§') && !always_component {
            return self.add(NbtTag::StringTag(text.to_string()));
        }
        let json = serde_json::from_str(&bentobox_core::text::legacy_to_json(text, None)).unwrap_or_else(|_| serde_json::json!({ "text": text }));
        self.json(&json)
    }

    /// A compound of enchantment id to level.
    fn levels(&mut self, enchantments: &[(String, u32)]) -> u32 {
        let entries = enchantments.iter().map(|(id, level)| (id.as_str(), self.add(NbtTag::Int(*level as i32)))).collect();
        self.compound(entries)
    }
}

/// The item stack for a chest item. Items with extra data are built from the same NBT the
/// game saves, so every kind of data goes through one path.
fn item_stack(item: &ChestItem) -> pumpkin_plugin_api::ItemStack {
    let plain = || pumpkin_plugin_api::ItemStack::new(&item.item, item.count);
    let mut nbt = NbtBuilder::default();
    let mut components = Vec::new();
    if !item.enchantments.is_empty() {
        components.push(("minecraft:enchantments", nbt.levels(&item.enchantments)));
    }
    if !item.stored_enchantments.is_empty() {
        components.push(("minecraft:stored_enchantments", nbt.levels(&item.stored_enchantments)));
    }
    if let Some(potion) = &item.potion {
        let potion = nbt.add(NbtTag::StringTag(potion.clone()));
        components.push(("minecraft:potion_contents", nbt.compound(vec![("potion", potion)])));
    }
    if let Some(name) = &item.name {
        components.push(("minecraft:custom_name", nbt.line(name, false)));
    }
    if !item.lore.is_empty() {
        // Every line the same kind of thing, as a list has to be.
        let lines = item.lore.iter().map(|line| nbt.line(line, true)).collect();
        components.push(("minecraft:lore", nbt.add(NbtTag::ListTag(lines))));
    }
    if item.damage > 0 {
        components.push(("minecraft:damage", nbt.add(NbtTag::Int(item.damage as i32))));
    }
    if item.unbreakable {
        components.push(("minecraft:unbreakable", nbt.compound(Vec::new())));
    }
    if components.is_empty() {
        return plain();
    }
    let id = nbt.add(NbtTag::StringTag(item.item.clone()));
    let count = nbt.add(NbtTag::Int(i32::from(item.count)));
    let components = nbt.compound(components);
    let root = nbt.compound(vec![("id", id), ("count", count), ("components", components)]);
    pumpkin_plugin_api::ItemStack::from_nbt(&NbtTree { root, tags: nbt.0 }).unwrap_or_else(|| {
        warn!("the server did not accept the extra data on {}; giving a plain one", item.item);
        plain()
    })
}

/// An item id as Pumpkin's inventories match it: without `minecraft:`.
fn bare_id(item: &str) -> &str {
    item.strip_prefix("minecraft:").unwrap_or(item)
}

/// The places armour is worn, in the order of `bentobox_core::ARMOR_SLOTS`.
const ARMOR_SLOTS: [EquipmentSlot; 4] = [EquipmentSlot::Head, EquipmentSlot::Chest, EquipmentSlot::Legs, EquipmentSlot::Feet];

/// The status effect of a name, with or without `minecraft:`. Bukkit's old names are known
/// too (`CONFUSION` is nausea).
fn status_effect(name: &str) -> Option<StatusEffectType> {
    use StatusEffectType::*;
    let name = name.rsplit(':').next().unwrap_or(name).to_lowercase();
    Some(match name.as_str() {
        "nausea" | "confusion" => Nausea,
        "blindness" => Blindness,
        "hunger" => Hunger,
        "slowness" | "slow" => Slowness,
        "mining_fatigue" | "slow_digging" => MiningFatigue,
        "weakness" => Weakness,
        "poison" => Poison,
        "darkness" => Darkness,
        "unluck" => Unluck,
        "wither" => Wither,
        "water_breathing" => WaterBreathing,
        "conduit_power" => ConduitPower,
        "glowing" => Glowing,
        "levitation" => Levitation,
        _ => return None,
    })
}

/// `IronGolem` to `iron_golem`: the name of an API enum's variant as an id.
fn snake_case(name: &str) -> String {
    // Some names come with their type in front: `EntityType::Cat`.
    let name = name.rsplit(':').next().unwrap_or(name);
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_uppercase() && !out.is_empty() {
            out.push('_');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

/// The statistic for a Bukkit name such as `MOB_KILLS`: the ones kept by number alone.
fn custom_statistic(name: &str) -> Option<pumpkin_plugin_api::CustomStatistic> {
    use pumpkin_plugin_api::CustomStatistic as S;
    Some(match name.trim().to_ascii_uppercase().as_str() {
        "MOB_KILLS" => S::MobKills,
        "PLAYER_KILLS" => S::PlayerKills,
        "DEATHS" => S::Deaths,
        "ANIMALS_BRED" => S::AnimalsBred,
        "FISH_CAUGHT" => S::FishCaught,
        "JUMP" => S::Jump,
        "DROP_COUNT" | "DROP" => S::Drop,
        "DAMAGE_DEALT" => S::DamageDealt,
        "DAMAGE_TAKEN" => S::DamageTaken,
        "LEAVE_GAME" => S::LeaveGame,
        "PLAY_ONE_MINUTE" | "PLAY_TIME" => S::PlayTime,
        "TOTAL_WORLD_TIME" => S::TotalWorldTime,
        "TIME_SINCE_DEATH" => S::TimeSinceDeath,
        "TIME_SINCE_REST" => S::TimeSinceRest,
        "SNEAK_TIME" => S::SneakTime,
        "WALK_ONE_CM" => S::WalkOneCm,
        "SPRINT_ONE_CM" => S::SprintOneCm,
        "SWIM_ONE_CM" => S::SwimOneCm,
        "FALL_ONE_CM" => S::FallOneCm,
        "CLIMB_ONE_CM" => S::ClimbOneCm,
        "FLY_ONE_CM" => S::FlyOneCm,
        "BOAT_ONE_CM" => S::BoatOneCm,
        "HORSE_ONE_CM" => S::HorseOneCm,
        "AVIATE_ONE_CM" => S::AviateOneCm,
        "TALKED_TO_VILLAGER" => S::TalkedToVillager,
        "TRADED_WITH_VILLAGER" => S::TradedWithVillager,
        "ITEM_ENCHANTED" | "ENCHANT_ITEM" => S::EnchantItem,
        "CAKE_SLICES_EATEN" | "EAT_CAKE_SLICE" => S::EatCakeSlice,
        "CHEST_OPENED" | "OPEN_CHEST" => S::OpenChest,
        _ => return None,
    })
}

/// The inventory of the container block at `pos`, if there is one.
fn container_at(world: &World, pos: HostPos) -> Option<pumpkin_plugin_api::host::inventory::Inventory> {
    use pumpkin_plugin_api::block_entity::BlockEntityType;
    let container = match world.get_block_entity(pos)? {
        BlockEntityType::ChestBlockEntity(chest) => chest.get_container(),
        BlockEntityType::TrappedChestBlockEntity(chest) => chest.get_container(),
        BlockEntityType::BarrelBlockEntity(barrel) => barrel.get_container(),
        BlockEntityType::ShulkerBoxBlockEntity(shulker_box) => shulker_box.get_container(),
        BlockEntityType::FurnaceBlockEntity(furnace) => furnace.get_container(),
        BlockEntityType::HopperBlockEntity(hopper) => hopper.get_container(),
        BlockEntityType::DispenserBlockEntity(dispenser) => dispenser.get_container(),
        BlockEntityType::DropperBlockEntity(dropper) => dropper.get_container(),
        BlockEntityType::CrafterBlockEntity(crafter) => crafter.get_container(),
        BlockEntityType::BlastingFurnaceBlockEntity(furnace) => furnace.get_container(),
        BlockEntityType::SmokerBlockEntity(smoker) => smoker.get_container(),
        BlockEntityType::BrewingStandBlockEntity(stand) => stand.get_container(),
        BlockEntityType::ChiseledBookshelfBlockEntity(shelf) => shelf.get_container(),
        BlockEntityType::ShelfBlockEntity(shelf) => shelf.get_container(),
        _ => return None,
    };
    Some(container.get_inventory())
}

/// The part of saved data under `index` as JSON. Whole numbers of every size become
/// numbers, so true and false come out as 1 and 0.
fn tree_json(tree: &NbtTree, index: u32) -> serde_json::Value {
    use serde_json::Value;
    let Some(tag) = tree.tags.get(index as usize) else { return Value::Null };
    match tag {
        NbtTag::Byte(n) => (*n).into(),
        NbtTag::Short(n) => (*n).into(),
        NbtTag::Int(n) => (*n).into(),
        NbtTag::Long(n) => (*n).into(),
        NbtTag::Float(n) => f64::from(*n).into(),
        NbtTag::Double(n) => (*n).into(),
        NbtTag::StringTag(text) => text.clone().into(),
        NbtTag::ListTag(items) => Value::Array(items.iter().map(|item| tree_json(tree, *item)).collect()),
        NbtTag::Compound(entries) => Value::Object(entries.iter().map(|entry| (entry.key.clone(), tree_json(tree, entry.value))).collect()),
        NbtTag::ByteArray(numbers) => Value::Array(numbers.iter().map(|n| (*n).into()).collect()),
        NbtTag::IntArray(numbers) => Value::Array(numbers.iter().map(|n| (*n).into()).collect()),
        NbtTag::LongArray(numbers) => Value::Array(numbers.iter().map(|n| (*n).into()).collect()),
    }
}

/// The item in a stack, with the extra data that [`item_stack`] writes: the opposite of it.
async fn chest_item(stack: &pumpkin_plugin_api::ItemStack, slot: u32) -> Option<ChestItem> {
    Some(read_item(stack, slot).await?.0)
}

/// What [`ChestItem`] has a place for, and how often an anvil has had the item, which
/// makes no difference to what it is.
const KNOWN_COMPONENTS: [&str; 8] = [
    "minecraft:enchantments",
    "minecraft:stored_enchantments",
    "minecraft:potion_contents",
    "minecraft:custom_name",
    "minecraft:lore",
    "minecraft:damage",
    "minecraft:unbreakable",
    "minecraft:repair_cost",
];

/// An item as the core knows it, and whether it holds anything more than that.
async fn read_item(stack: &pumpkin_plugin_api::ItemStack, slot: u32) -> Option<(ChestItem, bool)> {
    let item = stack.get_registry_key().await;
    if item.is_empty() || item.ends_with(":air") || item == "air" {
        return None;
    }
    let mut out = ChestItem { slot, item: bentobox_core::items::material_id(&item), count: stack.get_count().await, ..Default::default() };
    let Ok(Some(tree)) = stack.to_nbt().await else { return Some((out, false)) };
    let tag = |index: u32| tree.tags.get(index as usize);
    let child = |of: u32, key: &str| match tag(of)? {
        NbtTag::Compound(entries) => entries.iter().find(|entry| entry.key == key).map(|entry| entry.value),
        _ => None,
    };
    let string = |index: u32| match tag(index)? {
        NbtTag::StringTag(text) => Some(text.clone()),
        _ => None,
    };
    let levels = |index: u32| {
        // Older saves keep the levels one step further in.
        let index = child(index, "levels").unwrap_or(index);
        let Some(NbtTag::Compound(entries)) = tag(index) else { return Vec::new() };
        let level = |entry: &NbtEntry| match tag(entry.value)? {
            NbtTag::Int(level) => Some((entry.key.clone(), (*level).max(0) as u32)),
            NbtTag::Short(level) => Some((entry.key.clone(), (*level).max(0) as u32)),
            NbtTag::Byte(level) => Some((entry.key.clone(), (*level).max(0) as u32)),
            _ => None,
        };
        entries.iter().filter_map(level).collect()
    };
    let Some(components) = child(tree.root, "components") else { return Some((out, false)) };
    let more = matches!(tag(components), Some(NbtTag::Compound(entries)) if entries.iter().any(|entry| !KNOWN_COMPONENTS.contains(&entry.key.as_str())));
    if let Some(index) = child(components, "minecraft:enchantments") {
        out.enchantments = levels(index);
    }
    if let Some(index) = child(components, "minecraft:stored_enchantments") {
        out.stored_enchantments = levels(index);
    }
    out.potion = child(components, "minecraft:potion_contents").and_then(|index| child(index, "potion")).and_then(string);
    // A name or a line is saved as text, as chat JSON or as a compound with the text and
    // its style in it.
    let line = |index: u32| match tag(index)? {
        NbtTag::StringTag(text) => Some(legacy_line(text)),
        NbtTag::Compound(_) => Some(legacy_line(&tree_json(&tree, index).to_string())),
        _ => None,
    };
    if let Some(index) = child(components, "minecraft:custom_name") {
        out.name = line(index).filter(|name| !name.is_empty());
    }
    if let Some(NbtTag::ListTag(lines)) = child(components, "minecraft:lore").and_then(tag) {
        out.lore = lines.iter().filter_map(|index| line(*index)).collect();
    }
    if let Some(index) = child(components, "minecraft:damage") {
        out.damage = match tag(index) {
            Some(NbtTag::Int(damage)) => (*damage).max(0) as u32,
            Some(NbtTag::Short(damage)) => (*damage).max(0) as u32,
            _ => 0,
        };
    }
    out.unbreakable = child(components, "minecraft:unbreakable").is_some();
    Some((out, more))
}

/// A line the server holds as a text component in JSON, as text with legacy `§` codes
/// for its colours and styles. Text that is not such a component is given as it is.
fn legacy_line(line: &str) -> String {
    bentobox_core::text::component_to_legacy(line)
}

/// The dye colours by name, as the game and the API know them.
const DYE_COLORS: [(&str, pumpkin_plugin_api::DyeColor); 16] = {
    use pumpkin_plugin_api::DyeColor as C;
    [
        ("white", C::White),
        ("orange", C::Orange),
        ("magenta", C::Magenta),
        ("light_blue", C::LightBlue),
        ("yellow", C::Yellow),
        ("lime", C::Lime),
        ("pink", C::Pink),
        ("gray", C::Gray),
        ("light_gray", C::LightGray),
        ("cyan", C::Cyan),
        ("purple", C::Purple),
        ("blue", C::Blue),
        ("brown", C::Brown),
        ("green", C::Green),
        ("red", C::Red),
        ("black", C::Black),
    ]
};

fn dye_name(color: pumpkin_plugin_api::DyeColor) -> String {
    snake_case(&format!("{color:?}"))
}

/// The villager professions by name.
const PROFESSIONS: [(&str, pumpkin_plugin_api::VillagerProfession); 15] = {
    use pumpkin_plugin_api::VillagerProfession as P;
    [
        ("none", P::None),
        ("armorer", P::Armorer),
        ("butcher", P::Butcher),
        ("cartographer", P::Cartographer),
        ("cleric", P::Cleric),
        ("farmer", P::Farmer),
        ("fisherman", P::Fisherman),
        ("fletcher", P::Fletcher),
        ("leatherworker", P::Leatherworker),
        ("librarian", P::Librarian),
        ("mason", P::Mason),
        ("nitwit", P::Nitwit),
        ("shepherd", P::Shepherd),
        ("toolsmith", P::Toolsmith),
        ("weaponsmith", P::Weaponsmith),
    ]
};

/// Whether an entity of this kind hangs on a block and so faces a way.
fn hangs(kind: &str) -> bool {
    kind.contains("item_frame") || kind.contains("painting")
}

/// The way an entity that hangs on a block faces, from the way it is turned.
fn facing_of(yaw: f32, pitch: f32) -> &'static str {
    if pitch <= -45.0 {
        return "up";
    }
    if pitch >= 45.0 {
        return "down";
    }
    ["south", "west", "north", "east"][((yaw.rem_euclid(360.0) + 45.0) / 90.0) as usize % 4]
}

/// The turn, as yaw and pitch, of an entity that faces `facing`: the opposite of
/// [`facing_of`].
fn turn_of(facing: &str) -> Option<(f32, f32)> {
    Some(match facing {
        "up" => (0.0, -90.0),
        "down" => (0.0, 90.0),
        "south" => (0.0, 0.0),
        "west" => (90.0, 0.0),
        "north" => (180.0, 0.0),
        "east" => (270.0, 0.0),
        _ => return None,
    })
}

/// What a blueprint keeps of an entity besides its kind and name: what Java BentoBox
/// reads off one, as far as the server tells.
fn entity_detail(entity: &pumpkin_plugin_api::host::world::Entity, kind: &str) -> bentobox_core::EntityDetail {
    use pumpkin_plugin_api::MobData;
    let mut detail = bentobox_core::EntityDetail {
        glowing: Some(entity.is_glowing()),
        gravity: Some(entity.has_gravity()),
        visual_fire: Some(entity.has_visual_fire()),
        silent: Some(entity.is_silent()),
        invulnerable: Some(entity.is_invulnerable()),
        fire_ticks: entity.get_fire_ticks(),
        ..Default::default()
    };
    if hangs(kind) {
        detail.facing = Some(facing_of(entity.get_yaw(), entity.get_pitch()).to_string());
    }
    // A mob that is still growing has an age below nothing.
    if entity.as_living().is_some_and(|living| living.get_age() < 0) {
        detail.adult = Some(false);
    }
    match entity.as_mob().map(|mob| mob.get_mob_data()) {
        Some(MobData::Sheep(sheep)) => detail.color = Some(dye_name(sheep.color)),
        Some(MobData::Shulker(shulker)) => detail.color = shulker.color.map(dye_name),
        Some(MobData::Wolf(wolf)) => detail.tamed = Some(wolf.is_tamed),
        Some(MobData::Cat(cat)) => detail.tamed = Some(cat.is_tamed),
        Some(MobData::Zombie(zombie)) if zombie.is_baby => detail.adult = Some(false),
        Some(MobData::Ageable(ageable)) if ageable.is_baby => detail.adult = Some(false),
        Some(MobData::Villager(villager)) => {
            detail.profession = Some(snake_case(&format!("{:?}", villager.profession)));
            detail.level = Some(u32::from(villager.level));
            detail.experience = Some(villager.experience);
        }
        _ => {}
    }
    detail
}

/// Makes a new entity what a blueprint says it was: the opposite of [`entity_detail`].
/// What the blueprint does not say is left as the game made it.
fn apply_entity_detail(entity: &pumpkin_plugin_api::host::world::Entity, detail: &bentobox_core::EntityDetail) {
    use pumpkin_plugin_api::MobData;
    if let Some(glowing) = detail.glowing {
        entity.set_glowing(glowing);
    }
    if let Some(gravity) = detail.gravity {
        entity.set_has_gravity(gravity);
    }
    if let Some(fire) = detail.visual_fire {
        entity.set_visual_fire(fire);
    }
    if let Some(silent) = detail.silent {
        entity.set_silent(silent);
    }
    if let Some(invulnerable) = detail.invulnerable {
        entity.set_invulnerable(invulnerable);
    }
    if detail.fire_ticks > 0 {
        entity.set_fire_ticks(detail.fire_ticks);
    }
    if let Some((yaw, pitch)) = detail.facing.as_deref().and_then(turn_of) {
        entity.set_rotation(yaw, pitch);
    }
    let Some(mob) = entity.as_mob() else { return };
    let baby = detail.adult == Some(false);
    let color = detail.color.as_deref().and_then(|name| DYE_COLORS.iter().find(|(known, _)| *known == name)).map(|(_, color)| *color);
    let changed = match mob.get_mob_data() {
        MobData::Sheep(mut sheep) => color.map(|color| {
            sheep.color = color;
            MobData::Sheep(sheep)
        }),
        MobData::Shulker(mut shulker) => color.map(|color| {
            shulker.color = Some(color);
            MobData::Shulker(shulker)
        }),
        MobData::Wolf(mut wolf) => detail.tamed.map(|tamed| {
            wolf.is_tamed = tamed;
            MobData::Wolf(wolf)
        }),
        MobData::Cat(mut cat) => detail.tamed.map(|tamed| {
            cat.is_tamed = tamed;
            MobData::Cat(cat)
        }),
        MobData::Zombie(mut zombie) => baby.then(|| {
            zombie.is_baby = true;
            MobData::Zombie(zombie)
        }),
        MobData::Villager(mut villager) => {
            let named = detail.profession.as_deref().and_then(|name| PROFESSIONS.iter().find(|(known, _)| *known == name));
            if let Some((_, profession)) = named {
                villager.profession = *profession;
            }
            villager.level = detail.level.map_or(villager.level, |level| level.min(255) as u8);
            villager.experience = detail.experience.unwrap_or(villager.experience);
            Some(MobData::Villager(villager))
        }
        _ => None,
    };
    if let Some(data) = changed {
        mob.set_mob_data(data);
    }
    // Being a baby is kept apart from the rest of what most mobs are.
    if baby {
        // Setting the age through the plugin API stores it without telling clients, so
        // the mob looks grown; and once it is stored the server sees no change to tell
        // them of. The server's data command goes through the mob's own ageing instead.
        let id = entity.get_uuid();
        let (high, low) = (id.high, id.low);
        let uuid = format!("{:08x}-{:04x}-{:04x}-{:04x}-{:012x}", high >> 32, (high >> 16) & 0xffff, high & 0xffff, low >> 48, low & 0xffff_ffff_ffff);
        NEW_BABIES.with(|babies| babies.borrow_mut().push(uuid));
    }
}

/// Makes the mobs that were spawned as babies since the last call look like babies.
async fn show_babies(server: &Server) {
    let babies: Vec<String> = NEW_BABIES.with(|babies| std::mem::take(&mut *babies.borrow_mut()));
    for uuid in babies {
        server.execute_command(format!("data merge entity {uuid} {{Age:{BABY_AGE}}}"), ServerCommandSender::Console).await;
    }
}

/// The age a mob is given to be a baby.
const BABY_AGE: i32 = -24000;

/// What the block at `pos` holds: a sign's text, a container's items or a spawner's mob.
async fn block_contents(world: &World, pos: HostPos) -> bentobox_core::BlockContents {
    use pumpkin_plugin_api::block_entity::{BlockEntityType, SignText};
    let mut contents = bentobox_core::BlockContents::default();
    let sign = |front: SignText, back: SignText| {
        // With their colours and styles, as Bukkit gives a sign's lines.
        let lines = |side: &SignText| side.messages.iter().map(|line| legacy_line(line)).collect();
        bentobox_core::SignText { front: lines(&front), back: lines(&back), glowing: (front.has_glowing_text, back.has_glowing_text) }
    };
    match world.get_block_entity(pos) {
        None => {}
        Some(BlockEntityType::SignBlockEntity(entity)) => contents.sign = Some(sign(entity.get_front_text(), entity.get_back_text())),
        Some(BlockEntityType::HangingSignBlockEntity(entity)) => contents.sign = Some(sign(entity.get_front_text(), entity.get_back_text())),
        Some(BlockEntityType::MobSpawnerBlockEntity(_)) => {
            // The spawner says how fast it works but not what it makes: that is only in
            // its saved data.
            let saved = world.get_block_entity_nbt(pos).and_then(|bytes| nbt_value(&bytes));
            let mob = saved.as_ref().and_then(|saved| saved.pointer("/SpawnData/entity/id")).and_then(|id| id.as_str());
            contents.spawner = mob.map(str::to_string);
        }
        Some(_) => {
            if let Some(inventory) = container_at(world, pos) {
                let mut items = Vec::new();
                for slot in 0..inventory.get_size() {
                    if let Some(stack) = inventory.get_item(slot)
                        && let Some(item) = chest_item(&stack, slot).await
                    {
                        items.push(item);
                    }
                }
                contents.items = Some(items);
            }
        }
    }
    contents
}

/// Puts an item in the decorated pot at `pos`. The server offers a pot's item only in its
/// saved data, where its sherds are too, so those are kept.
async fn fill_pot(world: &World, pos: HostPos, items: &[ChestItem]) {
    let Some(item) = items.first() else { return };
    let Ok(Some(tree)) = item_stack(item).to_nbt().await else { return };
    let mut pot = world.get_block_entity_nbt(pos).and_then(|bytes| nbt_value(&bytes)).unwrap_or_else(|| serde_json::json!({}));
    pot["id"] = "minecraft:decorated_pot".into();
    pot["item"] = tree_json(&tree, tree.root);
    if let Err(e) = world.set_block_entity_nbt(pos, &nbt_bytes(&pot)) {
        warn!("could not put an item in the pot at {},{},{}: {e}", pos.x, pos.y, pos.z);
    }
}

/// Puts items in the container block at `pos`, if there is one.
async fn fill_container(world: &World, pos: HostPos, items: &[ChestItem]) {
    if world.get_block(pos).name.ends_with("decorated_pot") {
        return fill_pot(world, pos, items).await;
    }
    let Some(inventory) = container_at(world, pos) else {
        warn!("no container at {},{},{} to fill", pos.x, pos.y, pos.z);
        return;
    };
    let size = inventory.get_size();
    for item in items.iter().filter(|i| i.slot < size) {
        let stack = item_stack(item);
        inventory.set_item(item.slot, Some(stack)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::{Clock, NbtBuilder, NbtTree, clock_to_follow, facing_of, legacy_line, nbt_bytes, nbt_value, spawner_nbt, tree_json, turn_of};

    #[test]
    fn a_styled_line_goes_into_saved_data_and_comes_back() {
        // A coloured name is saved as a text component, and read back with its codes.
        let mut nbt = NbtBuilder::default();
        let name = "§6§lOld §r§x§1§2§A§B§3§FFaithful";
        let root = nbt.line(name, false);
        let tree = NbtTree { root, tags: nbt.0 };
        let saved = tree_json(&tree, tree.root);
        assert_eq!(saved["extra"][0], serde_json::json!({ "text": "Old ", "color": "gold", "bold": 1 }));
        assert_eq!(legacy_line(&saved.to_string()), name);
        // A plain one is saved as it is, unless it is one line of several.
        let mut nbt = NbtBuilder::default();
        let (plain, listed) = (nbt.line("Hoe", false), nbt.line("Hoe", true));
        let tree = NbtTree { root: plain, tags: nbt.0 };
        assert_eq!(tree_json(&tree, plain), serde_json::json!("Hoe"));
        assert_eq!(legacy_line(&tree_json(&tree, listed).to_string()), "Hoe");
        // A sign's line as the server holds it.
        assert_eq!(legacy_line(r#"{"text":"","extra":[{"text":"[Welcome]","color":"green"}]}"#), "§a[Welcome]");
    }

    #[test]
    fn a_hanging_thing_faces_the_way_it_is_turned() {
        for facing in ["up", "down", "south", "west", "north", "east"] {
            let (yaw, pitch) = turn_of(facing).unwrap();
            assert_eq!(facing_of(yaw, pitch), facing);
        }
        assert_eq!(facing_of(-90.0, 10.0), "east");
        assert_eq!(turn_of("sideways"), None);
    }

    #[test]
    fn saved_data_is_read_back_as_it_was_written() {
        let sign = serde_json::json!({
            "id": "minecraft:sign",
            "is_waxed": false,
            "front_text": { "has_glowing_text": true, "color": "black", "messages": [{ "text": "[start]" }, { "text": "" }] },
            "x": -12,
            "scale": 1.5
        });
        // True and false are saved as bytes.
        let mut read = nbt_value(&nbt_bytes(&sign)).unwrap();
        assert_eq!((read["is_waxed"].take(), read["front_text"]["has_glowing_text"].take()), (0.into(), 1.into()));
        let mut sign = sign;
        sign["is_waxed"].take();
        sign["front_text"]["has_glowing_text"].take();
        assert_eq!(read, sign);
        // What a spawner makes is found in its saved data.
        let spawner = nbt_value(&spawner_nbt("minecraft:blaze")).unwrap();
        assert_eq!(spawner.pointer("/SpawnData/entity/id").and_then(|id| id.as_str()), Some("minecraft:blaze"));
        // Bytes that are not saved data are refused, not read past their end.
        assert_eq!(nbt_value(&[10, 8, 0, 2, b'i', b'd', 0, 9, b'x']), None);
        assert_eq!(nbt_value(&[3, 0, 0, 0, 1]), None);
    }

    #[test]
    fn the_clock_that_was_set_leads_and_the_main_world_leads_at_the_start() {
        // Just started: the game world's clock begins at 0, the main world's was saved.
        assert_eq!(clock_to_follow(None, (100, 240_600), 100), Some(Clock::Main));
        // Running together: nothing to do.
        assert_eq!(clock_to_follow(Some((5000, 5000)), (5100, 5100), 100), None);
        // `/time set night` in the game world, then in the main world.
        assert_eq!(clock_to_follow(Some((5000, 5000)), (13_000, 5100), 100), Some(Clock::Game));
        assert_eq!(clock_to_follow(Some((5000, 5000)), (5100, 13_000), 100), Some(Clock::Main));
        // Time stopped in both worlds and they agree: leave them.
        assert_eq!(clock_to_follow(Some((5000, 5000)), (5000, 5000), 100), None);
    }
}
