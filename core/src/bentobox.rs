use crate::addons::AddonSet;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use crate::commands::{CommandSpec, PLAYERS, Pending, PlayerRecord, Root};
use crate::flags::Flag;
use crate::gamemode::{BreakOutcome, Env, GameMode};
use crate::invites::Invite;
use crate::island::Island;
use crate::islands_manager::IslandsManager;
use crate::locale::Locales;
use crate::platform::{Platform, PlayerHandle};
use crate::storage::Storage;
use crate::types::{BlockPos, PlayerId};

/// The framework: islands, locale and one game mode.
pub struct BentoBox<G: GameMode> {
    pub islands: Mutex<IslandsManager>,
    pub game_mode: G,
    pub locales: crate::locale::LiveLocales,
    /// What the framework was loaded with, for reading files again.
    pub(crate) env: Env,
    /// What each admin has marked and copied with the blueprint commands.
    pub(crate) clipboards: Mutex<HashMap<PlayerId, crate::blueprint_admin::Clipboard>>,
    /// Players whose island command is still in progress.
    pub(crate) busy: Mutex<HashSet<PlayerId>>,
    /// Visitors held at the bottom of the world until they are taken back.
    pub(crate) caught: Mutex<HashSet<PlayerId>>,
    /// When each player last had the respawn commands run for them.
    pub(crate) respawned: Mutex<HashMap<PlayerId, u64>>,
    /// Command cool downs still running. See [`crate::cooldowns`].
    pub(crate) cooldowns: Mutex<crate::cooldowns::Cooldowns>,
    /// Players standing still for a teleport, and the last number given to a wait.
    pub(crate) waiting: Mutex<(HashMap<PlayerId, crate::cooldowns::Waiting>, u64)>,
    /// The islands the game mode builds, if it builds them from blueprints.
    pub blueprints: crate::Reloadable<crate::blueprints::Blueprints>,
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
    /// Players turned back at an island's edge, who have been told why.
    pub(crate) kept_out: Mutex<HashSet<PlayerId>>,
    /// Players with something put away for them since they died as visitors.
    pub(crate) kept: Mutex<HashSet<PlayerId>>,
    /// The island each player is on.
    pub(crate) visiting: Mutex<std::collections::HashMap<PlayerId, String>>,
    /// Players who have switched off their right to bypass protection.
    pub(crate) no_bypass: Mutex<HashSet<PlayerId>>,
    /// Players whose protection checks are reported to the console, and the reports
    /// waiting to be written there.
    pub(crate) why: Mutex<HashSet<PlayerId>>,
    pub(crate) why_reports: Mutex<Vec<String>>,
    /// The mobs that may not leave their island.
    pub(crate) home_mobs: Mutex<Vec<crate::mob_limits::HomeMob>>,
    /// The addons that run with the game mode.
    pub addons: G::Addons,
    /// The layouts of panels.
    pub(crate) templates: crate::Reloadable<crate::templates::Templates>,
    /// The panel each player is looking at.
    pub(crate) panels: Mutex<HashMap<PlayerId, crate::panels::Panel>>,
    pub(crate) player_commands: CommandSpec,
    pub(crate) admin_commands: CommandSpec,
}

/// Java BentoBox's locale files, unchanged.
static CORE_LOCALES: include_dir::Dir<'_> = include_dir::include_dir!("$CARGO_MANIFEST_DIR/locales");
/// The framework's panel templates, from Java BentoBox.
static CORE_PANELS: [(&str, &str); 3] = [
    ("settings_panel", include_str!("../panels/settings_panel.yml")),
    ("admin_settings_panel", include_str!("../panels/admin_settings_panel.yml")),
    ("island_creation_panel", include_str!("../panels/island_creation_panel.yml")),
];
/// Messages only BentoBox-rs has.
static CORE_LOCALES_RS: include_dir::Dir<'_> = include_dir::include_dir!("$CARGO_MANIFEST_DIR/locales-rs");

impl<G: GameMode> BentoBox<G> {
    /// Loads saved islands and the game mode.
    pub fn load(env: &Env) -> Result<Self, String> {
        let storage: Arc<dyn Storage> = env.storage.clone();
        let players = crate::storage::load_all::<PlayerRecord>(&*storage, PLAYERS)
            .map_err(|e| format!("loading player names: {e}"))?
            .into_iter()
            .map(|p| (p.unique_id.clone(), p))
            .collect();
        let invites = Self::load_invites(&*storage)?;
        let game_mode = G::load(env)?;
        let addons = <G::Addons as AddonSet>::load(env, &game_mode)?;
        let locales = Self::read_locales(env, &game_mode, &addons)?;
        let templates = Self::read_templates(env, &game_mode, &addons);
        let blueprints = Self::read_blueprints(env, &game_mode);
        let deletions = crate::storage::load_all::<crate::deletion::Deletion>(&*storage, crate::deletion::DELETIONS)
            .map_err(|e| format!("loading island deletions: {e}"))?;
        Ok(Self {
            deletions: Mutex::new(deletions.into_iter().map(Into::into).collect()),
            deleting: Default::default(),
            holograms: Default::default(),
            clipboards: Default::default(),
            bosses: Default::default(),
            panels: Default::default(),
            templates: crate::Reloadable::new(templates),
            env: env.clone(),
            status_bars: Default::default(),
            world_flags: std::sync::RwLock::new(Self::load_world_flags(&*storage, game_mode.name())),
            settings_modes: Default::default(),
            lock_bypassed: Default::default(),
            kept_out: Default::default(),
            kept: Default::default(),
            visiting: Default::default(),
            no_bypass: Default::default(),
            why: Default::default(),
            why_reports: Default::default(),
            home_mobs: Default::default(),
            prompts: Default::default(),
            dialogs: Default::default(),
            setting_changes: Default::default(),
            storage: storage.clone(),
            players: Mutex::new(players),
            invites: Mutex::new(invites),
            pending: Mutex::new(HashMap::new()),
            player_commands: CommandSpec::player_root().extended(game_mode.commands(Root::Player)).extended(addons.commands(Root::Player)),
            admin_commands: CommandSpec::admin_root().extended(game_mode.commands(Root::Admin)).extended(addons.commands(Root::Admin)),
            islands: Mutex::new(IslandsManager::load(storage).map_err(|e| format!("loading islands: {e}"))?),
            game_mode,
            addons,
            locales: crate::locale::LiveLocales::new(locales),
            busy: Mutex::new(HashSet::new()),
            caught: Default::default(),
            respawned: Default::default(),
            cooldowns: Default::default(),
            waiting: Default::default(),
            blueprints: crate::Reloadable::new(blueprints),
        })
    }

    /// The messages: shipped locale files first, then the copies an admin may have edited
    /// on disk.
    pub(crate) fn read_locales(env: &Env, game_mode: &G, addons: &G::Addons) -> Result<Locales, String> {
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
        Ok(locales)
    }

    /// The panel layouts, from the data folder where there is one.
    pub(crate) fn read_templates(env: &Env, game_mode: &G, addons: &G::Addons) -> crate::templates::Templates {
        let mut templates = crate::templates::Templates::default();
        let on_disk = env.data_dir.is_dir();
        templates.add(on_disk.then(|| env.data_dir.join("panels")).as_deref(), &CORE_PANELS);
        templates.add(on_disk.then(|| env.data_dir.join(game_mode.name().to_lowercase()).join("panels")).as_deref(), &game_mode.panels());
        let addon_panels = addons.panels();
        for name in addons.names() {
            let own: Vec<(&str, &str)> = addon_panels.iter().filter(|(addon, ..)| *addon == name).map(|(_, panel, yaml)| (*panel, *yaml)).collect();
            templates.add(on_disk.then(|| env.data_dir.join(name.to_lowercase()).join("panels")).as_deref(), &own);
        }
        templates
    }

    /// The game mode's blueprints and bundles, if it has any.
    pub(crate) fn read_blueprints(env: &Env, game_mode: &G) -> crate::blueprints::Blueprints {
        let on_disk = env.data_dir.is_dir();
        let shipped_blueprints = game_mode.blueprints();
        if shipped_blueprints.is_empty() {
            Default::default()
        } else {
            let dir = on_disk.then(|| env.data_dir.join(game_mode.name().to_lowercase()).join("blueprints"));
            crate::blueprints::Blueprints::load(dir.as_deref(), &shipped_blueprints)
        }
    }

    /// The message for `key` in a language, with placeholders filled in.
    pub fn tr(&self, language: &str, key: &str, vars: &[(&str, &str)]) -> String {
        self.locales.get(language, key, vars)
    }

    /// Sends the message for `key` to a user in their own language, as Java BentoBox's
    /// `User.sendMessage` does.
    pub fn tell<U: PlayerHandle>(&self, user: &U, key: &str, vars: &[(&str, &str)]) {
        // What an admin wrote into the message may hold placeholders.
        user.send_message(&self.replace_placeholders(user, &self.tr(&user.locale(), key, vars)));
    }

    /// Why `player` may do what `flag` guards at `pos` although they are not allowed to, if
    /// a permission lets them, as in Java BentoBox's `FlagListener`. `holds` says whether
    /// they have a permission. An admin who has switched the bypass off has none.
    async fn bypass(&self, player: &PlayerId, holds: &impl AsyncFn(&str) -> bool, flag: Flag, on_island: bool) -> Option<&'static str> {
        if self.no_bypass.lock().unwrap().contains(player) {
            return None;
        }
        // Operators hold this one.
        if holds(&self.permission_node("mod.bypassprotect")).await || holds(&self.permission_node(&format!("mod.bypass.{}.everywhere", flag.id()))).await {
            return Some("BYPASS_EVERYWHERE");
        }
        let here = on_island && holds(&self.permission_node(&format!("mod.bypass.{}.island", flag.id()))).await;
        here.then_some("BYPASS_ISLAND")
    }

    /// Checks whether `player` may do what `flag` guards at `pos`. On refusal the error is
    /// the message to show them, in `language`. `holds` says whether they have a
    /// permission; it is only asked about those who would be refused.
    ///
    /// Outside the game world everything is allowed. Inside it, players may only act within
    /// the protected area of an island where their rank is high enough.
    pub async fn check(
        &self,
        world: &str,
        pos: BlockPos,
        player: &PlayerId,
        language: &str,
        holds: &impl AsyncFn(&str) -> bool,
        flag: Flag,
    ) -> Result<(), String> {
        if !self.game_mode.settings().has_world(world) {
            return Ok(());
        }
        let island = self.island_at(world, pos).filter(|island| island.on_island(pos.x, pos.z));
        let allowed = match &island {
            Some(island) if self.allowed(island, player, flag) => Some("RANK_ALLOWED"),
            None if self.world_flag(flag) => Some("ALLOWED_IN_WORLD"),
            _ => self.bypass(player, holds, flag, island.is_some()).await,
        };
        let (refusal, refused) = match island {
            Some(_) => ("protection.protected", "NOT_ALLOWED_ON_ISLAND"),
            None => ("protection.world-protected", "NOT_ALLOWED_IN_WORLD"),
        };
        if self.why.lock().unwrap().contains(player) {
            let why = allowed.unwrap_or(refused);
            let report = format!("Why: {} {} - {why} in {world} at {},{},{}", self.name_of(player), flag.id(), pos.x, pos.y, pos.z);
            self.why_reports.lock().unwrap().push(report);
        }
        if allowed.is_some() {
            return Ok(());
        }
        let hint = self.tr(language, &format!("protection.flags.{}.hint", flag.id()), &[]);
        Err(self.tr(language, refusal, &[("description", &hint)]))
    }

    /// [`check`](Self::check) for several flags, all of which must allow it.
    pub async fn check_all(
        &self,
        world: &str,
        pos: BlockPos,
        player: &PlayerId,
        language: &str,
        holds: &impl AsyncFn(&str) -> bool,
        flags: impl IntoIterator<Item = Flag>,
    ) -> Result<(), String> {
        for flag in flags {
            self.check(world, pos, player, language, holds, flag).await?;
        }
        Ok(())
    }

    /// Whether `player` may hurt a `kind` of mob, or another player, at `pos`: `Ok`, or
    /// the message to show them. Mobs are guarded by the `HURT_` protection flags;
    /// players by the island's PVP setting, which nobody bypasses.
    pub async fn check_hurt(
        &self,
        world: &str,
        pos: BlockPos,
        player: &PlayerId,
        language: &str,
        holds: &impl AsyncFn(&str) -> bool,
        kind: &str,
    ) -> Result<(), String> {
        if !self.game_mode.settings().has_world(world) {
            return Ok(());
        }
        if kind.strip_prefix("minecraft:").unwrap_or(kind) != "player" {
            let flags = Flag::for_breaking_entity(kind).iter().copied().chain(Flag::for_hurting(kind));
            return self.check_all(world, pos, player, language, holds, flags).await;
        }
        let flag = Flag::pvp_in(self.game_mode.settings().environment_of(world).unwrap_or(crate::Environment::Normal));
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
        if self.game_mode.settings().has_world(world) {
            self.addons.may_break(self, platform, world, pos, player).await?;
        }
        match self.island_at(world, pos).filter(|island| island.world == world) {
            Some(island) => self.game_mode.may_break(self, platform, &island, pos, player).await,
            None => Ok(()),
        }
    }

    /// Decides what happens when a block is broken.
    pub fn block_break(&self, world: &str, pos: BlockPos) -> BreakOutcome {
        let settings = self.game_mode.settings();
        if settings.has_world(world) {
            self.addons.on_block_broken(self, world, pos);
        }
        if world != settings.world_name {
            return BreakOutcome::Allow;
        }
        let island = self.islands.lock().unwrap().island_at(world, pos.x, pos.z, settings).cloned();
        match island {
            Some(island) => self.game_mode.on_block_break(&island, pos),
            None => BreakOutcome::Allow,
        }
    }

    /// The island whose space holds `pos`, in the game world or in its nether or end: an
    /// island has the same place in each.
    pub fn island_at(&self, world: &str, pos: BlockPos) -> Option<Island> {
        let settings = self.game_mode.settings();
        settings.environment_of(world)?;
        self.islands.lock().unwrap().island_at(&settings.world_name, pos.x, pos.z, settings).cloned()
    }

    /// True if the block at `pos` must not fall, be pushed or be destroyed by the world.
    /// Whether fluids may make a block at `pos`: the game mode may refuse, with a sound.
    pub fn block_may_form<W: crate::WorldAccess>(&self, world_name: &str, world: &W, pos: BlockPos) -> bool {
        if !self.game_mode.settings().has_world(world_name) {
            return true;
        }
        let (replaced, above) = (world.get_block(pos), world.get_block(BlockPos::new(pos.x, pos.y + 1, pos.z)));
        let name = |block: &str| crate::BlockSpec::parse(block).name;
        match self.game_mode.refuses_block_forming(world_name, &name(&replaced), &name(&above)) {
            None => true,
            Some(sound) => {
                if !sound.is_empty() {
                    world.play_sound([f64::from(pos.x) + 0.5, f64::from(pos.y) + 0.5, f64::from(pos.z) + 0.5], sound, 1.0, 2.0);
                }
                false
            }
        }
    }

    /// The flag that guards the block at `pos` against being broken: `BREAK_BLOCKS`,
    /// unless the game mode has one of its own for it.
    pub fn break_flag(&self, world: &str, pos: BlockPos) -> Flag {
        let own = self.island_at(world, pos).filter(|island| island.world == world).and_then(|island| self.game_mode.break_flag(&island, pos));
        own.unwrap_or(Flag::BreakBlocks)
    }

    pub fn is_fixed_block(&self, world: &str, pos: BlockPos) -> bool {
        self.island_at(world, pos).is_some_and(|island| island.world == world && self.game_mode.is_fixed_block(&island, pos))
    }

    /// Where a player who died in `died_in` should respawn: on their island, if they died
    /// in one of the game mode's worlds and have one. `None` leaves the server's choice alone.
    pub fn respawn_point(&self, died_in: &str, player: &PlayerId) -> Option<(String, [f64; 3])> {
        let settings = self.game_mode.settings();
        if !settings.owns_world(died_in) || !self.world_flag(Flag::IslandRespawn) {
            return None;
        }
        let islands = self.islands.lock().unwrap();
        let island = islands.island_of(self.game_mode.name(), player)?;
        // Players respawn in the world they died in: in the nether or the end, where they
        // arrive there. From a nether or an end without islands they go home.
        let environment = settings.environment_of(died_in).unwrap_or(crate::Environment::Normal);
        let home = island.homes.get("").copied().filter(|_| island.home_environment("") == environment);
        Some((settings.world_for(environment)?, home.unwrap_or_else(|| self.arrival_point(island, environment))))
    }
}
