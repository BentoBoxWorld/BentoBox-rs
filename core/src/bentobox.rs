use crate::addons::AddonSet;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use crate::commands::{CommandSpec, Invite, PLAYERS, Pending, PlayerRecord, Root};
use crate::flags::Flag;
use crate::gamemode::{BreakOutcome, Env, GameMode};
use crate::island::Island;
use crate::islands_manager::IslandsManager;
use crate::locale::Locales;
use crate::platform::{Platform, PlayerHandle, WorldAccess};
use crate::storage::Storage;
use crate::types::{BlockPos, PlayerId};

/// The framework: islands, locale and one game mode.
pub struct BentoBox<G: GameMode> {
    pub islands: Mutex<IslandsManager>,
    pub game_mode: G,
    pub locales: Locales,
    /// Players whose island command is still in progress.
    busy: Mutex<HashSet<PlayerId>>,
    pub(crate) storage: Arc<dyn Storage>,
    /// What is remembered about players: their last known name and where they logged out.
    pub(crate) players: Mutex<HashMap<PlayerId, PlayerRecord>>,
    /// Team invitations waiting for an answer, by invited player.
    pub(crate) invites: Mutex<HashMap<PlayerId, Invite>>,
    /// Commands waiting to be confirmed, by sender.
    pub(crate) pending: Mutex<HashMap<PlayerId, Pending>>,
    /// Removed islands whose chunks are still being deleted.
    pub(crate) deletions: Mutex<std::collections::VecDeque<crate::deletion::Job>>,
    /// True while deletion work is scheduled.
    pub(crate) deleting: std::sync::atomic::AtomicBool,
    /// Holograms on show, by world and position, each with the number it was given, and
    /// the last number given out.
    pub(crate) holograms: Mutex<(HashMap<String, u64>, u64)>,
    pub(crate) bosses: Mutex<crate::bosses::Bosses>,
    /// The islands whose status bar is on show.
    pub(crate) status_bars: Mutex<std::collections::HashSet<String>>,
    /// What admins changed about the world's flags. See [`crate::world_flags`].
    pub(crate) world_flags: std::sync::RwLock<crate::world_flags::WorldFlags>,
    /// How much of the settings panel each player has asked to see.
    pub(crate) settings_modes: Mutex<HashMap<PlayerId, crate::flags::Mode>>,
    /// When each island last changed a setting that has a cool down, by island and flag.
    pub(crate) setting_changes: Mutex<HashMap<(String, &'static str), std::time::Instant>>,
    /// The buttons of the dialog each player was last shown, with the number it was
    /// given, and the last number given out.
    pub(crate) dialogs: Mutex<(HashMap<PlayerId, (u64, Vec<crate::dialogs::DialogAction>)>, u64)>,
    /// Questions waiting for an answer in chat, by player.
    pub(crate) prompts: Mutex<HashMap<PlayerId, crate::prompts::Prompt>>,
    /// Players on a locked island who were told that they may be there.
    pub(crate) lock_bypassed: Mutex<HashSet<PlayerId>>,
    /// Players who have switched off their right to bypass protection.
    pub(crate) no_bypass: Mutex<HashSet<PlayerId>>,
    /// Players whose protection checks are reported to the console, and the reports
    /// waiting to be written there.
    pub(crate) why: Mutex<HashSet<PlayerId>>,
    pub(crate) why_reports: Mutex<Vec<String>>,
    /// The addons that run with the game mode.
    pub addons: G::Addons,
    /// The layouts of panels.
    pub(crate) templates: crate::templates::Templates,
    /// The panel each player is looking at.
    pub(crate) panels: Mutex<HashMap<PlayerId, crate::panels::Panel>>,
    pub(crate) player_commands: CommandSpec,
    pub(crate) admin_commands: CommandSpec,
}

/// Java BentoBox's locale files, unchanged.
static CORE_LOCALES: include_dir::Dir<'_> = include_dir::include_dir!("$CARGO_MANIFEST_DIR/locales");
/// The framework's panel templates, from Java BentoBox.
static CORE_PANELS: [(&str, &str); 2] =
    [("settings_panel", include_str!("../panels/settings_panel.yml")), ("admin_settings_panel", include_str!("../panels/admin_settings_panel.yml"))];
/// Messages only BentoBox-rs has.
static CORE_LOCALES_RS: include_dir::Dir<'_> = include_dir::include_dir!("$CARGO_MANIFEST_DIR/locales-rs");

/// How long to wait for an island's chunk before giving up (10 seconds).
pub(crate) const MAX_CHUNK_WAIT_TICKS: u32 = 200;

/// A player on their way to an island, waiting for its chunk.
struct Arrival {
    island: Island,
    is_new: bool,
    /// True if no island had ever been made in this game mode before this one.
    first_ever: bool,
    player: PlayerId,
    /// The name of the home to arrive at; empty for the default one.
    home: String,
    tries: u32,
}

impl<G: GameMode> BentoBox<G> {
    /// Loads saved islands and the game mode.
    pub fn load(env: &Env) -> Result<Self, String> {
        let storage: Arc<dyn Storage> = env.storage.clone();
        let players = crate::storage::load_all::<PlayerRecord>(&*storage, PLAYERS)
            .map_err(|e| format!("loading player names: {e}"))?
            .into_iter()
            .map(|p| (p.unique_id.clone(), p))
            .collect();
        let game_mode = G::load(env)?;
        let addons = <G::Addons as AddonSet>::load(env, &game_mode)?;
        // Shipped locale files first, then the copies an admin may have edited on disk.
        let mut locales = Locales::default();
        for file in CORE_LOCALES.files().chain(CORE_LOCALES_RS.files()) {
            if let (Some(language), Some(text)) = (file.path().file_stem().and_then(|s| s.to_str()), file.contents_utf8())
                && file.path().extension().is_some_and(|e| e == "yml")
            {
                locales.add(language, text)?;
            }
        }
        let shipped = game_mode.locales();
        for (language, text) in &shipped {
            locales.add(language, text)?;
        }
        let addon_locales = addons.locales();
        for (_, language, text) in &addon_locales {
            locales.add(language, text)?;
        }
        if env.data_dir.is_dir() {
            let (core_dir, gm_dir) = (env.data_dir.join("locales/BentoBox"), env.data_dir.join("locales").join(game_mode.name()));
            if !core_dir.exists() {
                let _ = std::fs::create_dir_all(&core_dir);
                for file in CORE_LOCALES.files() {
                    let _ = std::fs::write(core_dir.join(file.path()), file.contents());
                }
            }
            if !gm_dir.exists() && !shipped.is_empty() {
                let _ = std::fs::create_dir_all(&gm_dir);
                for (language, text) in &shipped {
                    let _ = std::fs::write(gm_dir.join(format!("{language}.yml")), text);
                }
            }
            locales.add_dir(&core_dir)?;
            locales.add_dir(&gm_dir)?;
            // Each addon's files, in a folder of its own beside the others.
            for name in addons.names() {
                let dir = env.data_dir.join("locales").join(name);
                if !dir.exists() {
                    let _ = std::fs::create_dir_all(&dir);
                    for (_, language, text) in addon_locales.iter().filter(|(addon, ..)| *addon == name) {
                        let _ = std::fs::write(dir.join(format!("{language}.yml")), text);
                    }
                }
                locales.add_dir(&dir)?;
            }
        }
        let mut templates = crate::templates::Templates::default();
        let on_disk = env.data_dir.is_dir();
        templates.add(on_disk.then(|| env.data_dir.join("panels")).as_deref(), &CORE_PANELS);
        templates.add(on_disk.then(|| env.data_dir.join(game_mode.name().to_lowercase()).join("panels")).as_deref(), &game_mode.panels());
        let addon_panels = addons.panels();
        for name in addons.names() {
            let own: Vec<(&str, &str)> = addon_panels.iter().filter(|(addon, ..)| *addon == name).map(|(_, panel, yaml)| (*panel, *yaml)).collect();
            templates.add(on_disk.then(|| env.data_dir.join(name.to_lowercase()).join("panels")).as_deref(), &own);
        }
        let deletions = crate::storage::load_all::<crate::deletion::Deletion>(&*storage, crate::deletion::DELETIONS)
            .map_err(|e| format!("loading island deletions: {e}"))?;
        Ok(Self {
            deletions: Mutex::new(deletions.into_iter().map(Into::into).collect()),
            deleting: Default::default(),
            holograms: Default::default(),
            bosses: Default::default(),
            panels: Default::default(),
            templates,
            status_bars: Default::default(),
            world_flags: std::sync::RwLock::new(Self::load_world_flags(&*storage, game_mode.name())),
            settings_modes: Default::default(),
            lock_bypassed: Default::default(),
            no_bypass: Default::default(),
            why: Default::default(),
            why_reports: Default::default(),
            prompts: Default::default(),
            dialogs: Default::default(),
            setting_changes: Default::default(),
            storage: storage.clone(),
            players: Mutex::new(players),
            invites: Mutex::new(HashMap::new()),
            pending: Mutex::new(HashMap::new()),
            player_commands: CommandSpec::player_root().extended(game_mode.commands(Root::Player)).extended(addons.commands(Root::Player)),
            admin_commands: CommandSpec::admin_root().extended(game_mode.commands(Root::Admin)).extended(addons.commands(Root::Admin)),
            islands: Mutex::new(IslandsManager::load(storage).map_err(|e| format!("loading islands: {e}"))?),
            game_mode,
            addons,
            locales,
            busy: Mutex::new(HashSet::new()),
        })
    }

    /// The message for `key` in a language, with placeholders filled in.
    pub fn tr(&self, language: &str, key: &str, vars: &[(&str, &str)]) -> String {
        self.locales.get(language, key, vars)
    }

    /// Sends the message for `key` to a user in their own language, as Java BentoBox's
    /// `User.sendMessage` does.
    pub fn tell<U: PlayerHandle>(&self, user: &U, key: &str, vars: &[(&str, &str)]) {
        user.send_message(&self.tr(&user.locale(), key, vars));
    }

    /// The player command with no arguments: go to your island, making it first if needed.
    ///
    /// This returns at once. The island's chunk is requested here and the rest happens in
    /// later callbacks, once the chunk has loaded.
    pub fn island_command<P: Platform, U: PlayerHandle>(self: &Arc<Self>, platform: &P, player: &U) {
        self.go_home(platform, player, "");
    }

    /// The island command, arriving at the named home. An unknown name gives the default.
    pub fn go_home<P: Platform, U: PlayerHandle>(self: &Arc<Self>, platform: &P, player: &U, home: &str) {
        if let Err(error) = self.start_go_or_create(platform, player, home) {
            self.tell(player, "bentobox-rs.errors.general", &[("error", &error)]);
        }
    }

    fn start_go_or_create<P: Platform, U: PlayerHandle>(self: &Arc<Self>, platform: &P, player: &U, home: &str) -> Result<(), String> {
        let gm = self.game_mode.name();
        let settings = self.game_mode.settings();
        let id = player.id();
        let Some(world) = platform.world(&settings.world_name) else {
            self.tell(player, "bentobox-rs.errors.no-world", &[("gamemode", &settings.friendly_name)]);
            return Ok(());
        };
        if !self.busy.lock().unwrap().insert(id.clone()) {
            self.tell(player, "commands.island.go.in-progress", &[]);
            return Ok(());
        }
        let existing = self.islands.lock().unwrap().island_of(gm, &id).cloned();
        let (island, is_new, first_ever) = match existing {
            Some(island) => (island, false, false),
            None => {
                self.tell(player, "commands.island.create.creating-island", &[]);
                let mut islands = self.islands.lock().unwrap();
                let made = islands.create_island(gm, settings, id.clone(), platform.now_ms());
                match made {
                    Ok(island) => {
                        if settings.deaths_reset_on_new_island {
                            self.change_player(&id, |record| record.deaths = 0);
                        }
                        let first_ever = islands.is_first_ever(&island);
                        (island, true, first_ever)
                    }
                    Err(e) => {
                        self.busy.lock().unwrap().remove(&id);
                        return Err(e.to_string());
                    }
                }
            }
        };
        let chunk = (island.center.x >> 4, island.center.z >> 4);
        world.request_chunks(chunk, chunk);
        self.finish_later(platform, Arrival { island, is_new, first_ever, player: id, home: home.to_string(), tries: 0 });
        Ok(())
    }

    /// Sends a player to someone's island: to the named home if it has one, else to its
    /// main home. The island's chunk is loaded first, so the player arrives a moment
    /// later and is told when they do.
    pub fn send_to_island<P: Platform, U: PlayerHandle>(self: &Arc<Self>, platform: &P, player: &U, island: Island, home: &str) {
        let id = player.id();
        let Some(world) = platform.world(&island.world) else {
            self.tell(player, "bentobox-rs.errors.no-world", &[("gamemode", &self.game_mode.settings().friendly_name)]);
            return;
        };
        if !self.busy.lock().unwrap().insert(id.clone()) {
            self.tell(player, "commands.island.go.in-progress", &[]);
            return;
        }
        let chunk = (island.center.x >> 4, island.center.z >> 4);
        world.request_chunks(chunk, chunk);
        self.finish_later(platform, Arrival { island, is_new: false, first_ever: false, player: id, home: home.to_string(), tries: 0 });
    }

    fn finish_later<P: Platform>(self: &Arc<Self>, platform: &P, arrival: Arrival) {
        let this = self.clone();
        platform.run_later(1, Box::new(move |platform: P| Box::pin(async move { this.finish(platform, arrival).await })));
    }

    /// Second half of the island command, run on later ticks until the chunk is loaded.
    async fn finish<P: Platform>(self: &Arc<Self>, platform: P, mut arrival: Arrival) {
        let island = &arrival.island;
        let chunk = (island.center.x >> 4, island.center.z >> 4);
        let player = platform.player(&arrival.player);
        let result = match platform.world(&island.world) {
            None => Err("the world was unloaded".to_string()),
            Some(world) if !world.chunks_loaded(chunk, chunk) => {
                if arrival.tries < MAX_CHUNK_WAIT_TICKS {
                    arrival.tries += 1;
                    return self.finish_later(&platform, arrival);
                }
                world.release_chunks(chunk, chunk);
                Err(format!("the island's chunk did not load within {} seconds", MAX_CHUNK_WAIT_TICKS / 20))
            }
            Some(world) => {
                let built = async {
                    if arrival.is_new {
                        self.game_mode.create_island(&world, island).await?;
                        let language = player.as_ref().map_or_else(|| crate::locale::DEFAULT_LANGUAGE.to_string(), |p| p.locale());
                        let effects = self.game_mode.on_island_created(self, island, &language);
                        self.apply(&platform, &island.world, effects).await;
                        // Whoever makes the very first island in a new world arrives in
                        // daylight. After that the clock is left alone.
                        if arrival.first_ever {
                            world.set_time_of_day(1000);
                        }
                    }
                    if let Some(player) = &player {
                        let home = island.homes.get(&arrival.home).or_else(|| island.homes.get("")).copied();
                        let home = home.unwrap_or_else(|| self.arrival_point(island));
                        platform.teleport(player, &island.world, home).await?;
                        if arrival.is_new {
                            player.set_game_mode(&self.game_mode.settings().default_game_mode).await;
                        }
                    }
                    Ok::<(), crate::PlatformError>(())
                }
                .await;
                world.release_chunks(chunk, chunk);
                built.map_err(|e| e.0)
            }
        };
        self.busy.lock().unwrap().remove(&arrival.player);
        if result.is_ok() && arrival.is_new {
            self.addons.on_island_created(self, &platform, island);
        }
        if result.is_err() && arrival.is_new {
            // Do not leave a record for an island that was never built.
            let _ = self.islands.lock().unwrap().abandon_island(island);
        }
        if let Some(player) = &player {
            match result {
                Ok(()) if arrival.is_new => self.tell(player, "commands.island.create.pasting.done", &[]),
                Ok(()) if island.homes.contains_key(&arrival.home) && !arrival.home.is_empty() => {
                    self.tell(player, "commands.island.go.teleported", &[("number", &arrival.home)]);
                }
                // The spawn is nobody's island, and the spawn command has said where to.
                Ok(()) if island.spawn => {}
                Ok(()) => self.tell(player, "commands.island.go.teleport", &[]),
                Err(error) => self.tell(player, "bentobox-rs.errors.general", &[("error", &error)]),
            }
        }
    }

    /// Checks whether `player` may do what `flag` guards at `pos`. On refusal the error is
    /// the message to show them, in `language`. `bypass` is for operators.
    ///
    /// Outside the game world everything is allowed. Inside it, players may only act within
    /// the protected area of an island where their rank is high enough.
    pub fn check(&self, world: &str, pos: BlockPos, player: &PlayerId, language: &str, bypass: bool, flag: Flag) -> Result<(), String> {
        if world != self.game_mode.settings().world_name {
            return Ok(());
        }
        let refusal = |key: &str| {
            let hint = self.tr(language, &format!("protection.flags.{}.hint", flag.id()), &[]);
            Err(self.tr(language, key, &[("description", &hint)]))
        };
        let (result, why) = if bypass && !self.no_bypass.lock().unwrap().contains(player) {
            (Ok(()), "BYPASS_EVERYWHERE")
        } else {
            match self.island_at(world, pos) {
                Some(island) if island.on_island(pos.x, pos.z) => {
                    if self.allowed(&island, player, flag) {
                        (Ok(()), "RANK_ALLOWED")
                    } else {
                        (refusal("protection.protected"), "NOT_ALLOWED")
                    }
                }
                _ if self.world_flag(flag) => (Ok(()), "SETTING_ALLOWED_IN_WORLD"),
                _ => (refusal("protection.world-protected"), "SETTING_NOT_ALLOWED_IN_WORLD"),
            }
        };
        if self.why.lock().unwrap().contains(player) {
            let report = format!("Why: {} {} - {why} in {world} at {},{},{}", self.name_of(player), flag.id(), pos.x, pos.y, pos.z);
            self.why_reports.lock().unwrap().push(report);
        }
        result
    }

    /// Whether `player` may hurt a `kind` of mob, or another player, at `pos`: `Ok`, or
    /// the message to show them. Mobs are guarded by the `HURT_` protection flags;
    /// players by the island's PVP setting, which nobody bypasses.
    pub fn check_hurt(&self, world: &str, pos: BlockPos, player: &PlayerId, language: &str, bypass: bool, kind: &str) -> Result<(), String> {
        if world != self.game_mode.settings().world_name {
            return Ok(());
        }
        if kind.strip_prefix("minecraft:").unwrap_or(kind) != "player" {
            return Flag::for_hurting(kind).map_or(Ok(()), |flag| self.check(world, pos, player, language, bypass, flag));
        }
        let flag = Flag::PvpOverworld;
        let on = match self.island_at(world, pos) {
            Some(island) if island.on_island(pos.x, pos.z) => self.setting_on(&island, flag),
            _ => self.island_default(flag) >= crate::flags::ON,
        };
        if on { Ok(()) } else { Err(self.tr(language, &format!("protection.flags.{}.hint", flag.id()), &[])) }
    }

    /// Takes fixed blocks out of a list of blocks about to be destroyed or moved. Returns
    /// true if any were removed.
    pub fn remove_fixed_blocks(&self, world: &str, blocks: &mut Vec<BlockPos>) -> bool {
        let before = blocks.len();
        blocks.retain(|pos| !self.is_fixed_block(world, *pos));
        blocks.len() != before
    }

    /// Asks the game mode whether a block may be broken at all. See
    /// [`GameMode::may_break`]. Call before [`block_break`](Self::block_break).
    pub async fn may_break<P: Platform, U: PlayerHandle>(self: &Arc<Self>, platform: &P, world: &str, pos: BlockPos, player: Option<&U>) -> Result<(), String> {
        if world == self.game_mode.settings().world_name {
            self.addons.may_break(self, pos, player).await?;
        }
        match self.island_at(world, pos) {
            Some(island) => self.game_mode.may_break(self, platform, &island, pos, player).await,
            None => Ok(()),
        }
    }

    /// Decides what happens when a block is broken.
    pub fn block_break(&self, world: &str, pos: BlockPos) -> BreakOutcome {
        let settings = self.game_mode.settings();
        if world != settings.world_name {
            return BreakOutcome::Allow;
        }
        self.addons.on_block_broken(self, pos);
        let island = self.islands.lock().unwrap().island_at(world, pos.x, pos.z, settings).cloned();
        match island {
            Some(island) => self.game_mode.on_block_break(&island, pos),
            None => BreakOutcome::Allow,
        }
    }

    pub fn island_at(&self, world: &str, pos: BlockPos) -> Option<Island> {
        let settings = self.game_mode.settings();
        if world != settings.world_name {
            return None;
        }
        self.islands.lock().unwrap().island_at(world, pos.x, pos.z, settings).cloned()
    }

    /// True if the block at `pos` must not fall, be pushed or be destroyed by the world.
    pub fn is_fixed_block(&self, world: &str, pos: BlockPos) -> bool {
        self.island_at(world, pos).is_some_and(|island| self.game_mode.is_fixed_block(&island, pos))
    }

    /// Where a player who died in `died_in` should respawn: on their island, if they died
    /// in the game mode's world and have one. `None` leaves the server's choice alone.
    pub fn respawn_point(&self, died_in: &str, player: &PlayerId) -> Option<(String, [f64; 3])> {
        if died_in != self.game_mode.settings().world_name || !self.world_flag(Flag::IslandRespawn) {
            return None;
        }
        let islands = self.islands.lock().unwrap();
        let island = islands.island_of(self.game_mode.name(), player)?;
        let home = island.homes.get("").copied().unwrap_or_else(|| self.arrival_point(island));
        Some((island.world.clone(), home))
    }
}
