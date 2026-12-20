//! Challenges: tasks players complete for rewards, grouped into levels that open one
//! after another. A port of Java BentoBox's Challenges addon: it reads the same
//! `default.json`, uses the same locale files and the same panel templates.
//!
//! The challenges are read from `challenges/default.json` in the plugin's data folder,
//! which is written on first run and can be edited. Progress is kept for an island or
//! for a player, as `store-island-data` in `challenges/config.yml` says.

mod data;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};

use bentobox_core::items::{ItemMatch, describe, pretty};
use bentobox_core::ranks::RanksManager;
use bentobox_core::storage::{self, Storage};
use bentobox_core::text::to_plain;
use bentobox_core::{
    Addon, BentoBox, BlockPos, Button, ButtonTemplate, ChestItem, Click, CommandCall, CommandSpec, Completes, Env, Fail, GameMode, Island, Panel, Platform,
    PlayerHandle, PlayerId, Reloadable, Root, StateParts, WorldAccess,
};
use serde_yaml_ng::Value;

use data::Reward;
pub use data::{Challenge, Definitions, Level, LevelStatus, Progress, Requirements, Surroundings};

/// The table progress is saved in, as in Java.
const TABLE: &str = "ChallengesPlayerData";
/// What "as many times as possible" asks for.
const MAX_TIMES: u32 = 10_000;

static CONFIG: &str = include_str!("../resources/config.yml");
static DEFAULTS: &str = include_str!("../resources/default.json");
static LOCALES: include_dir::Dir<'_> = include_dir::include_dir!("$CARGO_MANIFEST_DIR/locales");

/// The settings in `config.yml` that this port uses.
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    /// Whether one-time challenges that are done are left out of the panel.
    pub remove_complete_one_time: bool,
    /// Whether completed challenges glow.
    pub add_completed_glow: bool,
    /// The item shown for a level that is still locked.
    pub locked_level_icon: String,
    /// True to keep progress for an island and its whole team; false for each player.
    pub store_island_data: bool,
    /// Whether progress is wiped when an island is reset or deleted.
    pub reset_challenges: bool,
    /// Whether everyone is told when a challenge or level is completed.
    pub broadcast_messages: bool,
    pub show_title: bool,
    /// Ticks a title stays.
    pub title_showtime: u32,
    /// Game modes the addon stays out of.
    pub disabled_game_modes: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            remove_complete_one_time: false,
            add_completed_glow: true,
            locked_level_icon: "minecraft:barrier".into(),
            store_island_data: true,
            reset_challenges: true,
            broadcast_messages: true,
            show_title: true,
            title_showtime: 70,
            disabled_game_modes: Vec::new(),
        }
    }
}

impl Config {
    fn parse(yaml: &str) -> Result<Self, String> {
        let root: Value = serde_yaml_ng::from_str(yaml).map_err(|e| format!("config.yml: {e}"))?;
        let mut config = Self::default();
        let flag = |section: Option<&Value>, key: &str, to: &mut bool| {
            if let Some(value) = section.and_then(|s| s.get(key)).and_then(Value::as_bool) {
                *to = value;
            }
        };
        let gui = root.get("gui-settings");
        flag(gui, "remove-complete-one-time-challenges", &mut config.remove_complete_one_time);
        flag(gui, "add-completed-glow", &mut config.add_completed_glow);
        if let Some(icon) = gui.and_then(|g| g.get("locked-level-icon")).and_then(|i| i.get("type")).and_then(Value::as_str) {
            config.locked_level_icon = bentobox_core::items::material_id(icon);
        }
        flag(Some(&root), "store-island-data", &mut config.store_island_data);
        flag(Some(&root), "reset-challenges", &mut config.reset_challenges);
        flag(Some(&root), "broadcast-messages", &mut config.broadcast_messages);
        flag(root.get("title"), "show-title", &mut config.show_title);
        if let Some(ticks) = root.get("title").and_then(|t| t.get("title-showtime")).and_then(Value::as_u64) {
            config.title_showtime = u32::try_from(ticks).unwrap_or(70);
        }
        if let Some(Value::Sequence(names)) = root.get("disabled-gamemodes") {
            config.disabled_game_modes = names.iter().filter_map(|n| n.as_str().map(str::to_string)).collect();
        }
        Ok(config)
    }
}

pub struct Challenges {
    config: Reloadable<Config>,
    /// False in a game mode the config turns the addon off for.
    enabled: bool,
    definitions: RwLock<Arc<Definitions>>,
    /// The file the challenges are read from, if there is a data folder.
    file: Option<PathBuf>,
    storage: Arc<dyn Storage>,
    progress: Mutex<HashMap<String, Progress>>,
    /// Whose progress is being changed by a completion that has not finished.
    busy: Mutex<HashSet<String>>,
    warnings: Vec<String>,
}

/// A player trying to complete a challenge, and what is needed to deal with them.
struct Attempt<'a, G: GameMode, P: Platform> {
    bentobox: &'a Arc<BentoBox<G>>,
    platform: &'a P,
    player: &'a P::Player,
}

impl<G: GameMode, P: Platform> Clone for Attempt<'_, G, P> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<G: GameMode, P: Platform> Copy for Attempt<'_, G, P> {}

/// Why a challenge cannot be completed: the messages to tell the player, as locale keys
/// with what goes in them.
struct Refusal(Vec<(String, Vec<(String, String)>)>);

impl Refusal {
    fn key(key: &str) -> Self {
        Self::with(key, &[])
    }

    fn with(key: &str, vars: &[(&str, &str)]) -> Self {
        Self(vec![(key.to_string(), vars.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect())])
    }
}

/// The block a player's feet are in.
fn feet<U: PlayerHandle>(player: &U) -> BlockPos {
    let at = player.position();
    BlockPos::new(at[0].floor() as i32, at[1].floor() as i32, at[2].floor() as i32)
}

/// Fills `[name]` placeholders with text that may be several lines or none, and leaves out
/// the lines that end up empty.
fn compose(template: &str, vars: &[(&str, String)]) -> String {
    let mut out = template.to_string();
    for (name, value) in vars {
        out = out.replace(&format!("[{name}]"), value);
    }
    out.lines().filter(|line| !to_plain(line).trim().is_empty()).collect::<Vec<_>>().join("\n")
}

/// What items are called and how many there are, those called the same added together, in
/// the order they first come.
fn grouped(items: &[ChestItem]) -> Vec<(String, u32)> {
    let mut out: Vec<(String, u32)> = Vec::new();
    for item in items {
        let name = describe(item);
        match out.iter_mut().find(|(other, _)| *other == name) {
            Some((_, count)) => *count += u32::from(item.count),
            None => out.push((name, u32::from(item.count))),
        }
    }
    out
}

/// A block or entity name with `minecraft:` in front, as the definitions have them.
fn ids(wanted: &[(String, u32)]) -> Vec<&str> {
    wanted.iter().map(|(id, _)| id.as_str()).collect()
}

/// The square of the distance, which puts things in the same order.
fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum()
}

/// Of the things found, each with its distance and kind, the nearest of each kind wanted,
/// `factor` times over.
fn nearest<T>(mut found: Vec<(f64, String, T)>, wanted: &[(String, u32)], factor: u32) -> Vec<T> {
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut left: HashMap<&str, u32> = wanted.iter().map(|(id, count)| (id.as_str(), count.saturating_mul(factor))).collect();
    let mut take = |kind: &str| left.get_mut(kind).filter(|left| **left > 0).map(|left| *left -= 1).is_some();
    found.into_iter().filter(|(_, kind, _)| take(kind)).map(|(_, _, thing)| thing).collect()
}

impl Challenges {
    pub fn new(config: Config, definitions: Definitions, storage: Arc<dyn Storage>) -> Result<Self, String> {
        let saved = storage::load_all::<Progress>(&*storage, TABLE).map_err(|e| format!("loading {TABLE}: {e}"))?;
        Ok(Self {
            config: Reloadable::new(config),
            enabled: true,
            warnings: definitions.warnings.clone(),
            definitions: RwLock::new(Arc::new(definitions)),
            file: None,
            storage,
            progress: Mutex::new(saved.into_iter().map(|p| (p.unique_id.clone(), p)).collect()),
            busy: Default::default(),
        })
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    /// The challenges and levels in use.
    pub fn definitions(&self) -> Arc<Definitions> {
        self.definitions.read().unwrap().clone()
    }

    /// What progress is filed under for a player: their island, or themselves.
    fn key<G: GameMode>(&self, bentobox: &BentoBox<G>, player: &PlayerId) -> String {
        match bentobox.own_island(player) {
            Ok(island) if self.config.store_island_data => island.unique_id,
            _ => player.0.clone(),
        }
    }

    /// A player's progress.
    pub fn progress_of<G: GameMode>(&self, bentobox: &BentoBox<G>, player: &PlayerId) -> Progress {
        let key = self.key(bentobox, player);
        self.progress.lock().unwrap().get(&key).cloned().unwrap_or_else(|| Progress { unique_id: key, ..Default::default() })
    }

    fn store(&self, progress: Progress) {
        let _ = storage::save(&*self.storage, TABLE, &progress.unique_id, &progress);
        self.progress.lock().unwrap().insert(progress.unique_id.clone(), progress);
    }

    fn forget(&self, key: &str) {
        if self.progress.lock().unwrap().remove(key).is_some() {
            let _ = self.storage.delete(TABLE, key);
        }
    }

    /// Gives a player items, experience and the result of commands, `times` over.
    async fn reward<G: GameMode, P: Platform>(&self, attempt: &Attempt<'_, G, P>, owner: Option<&PlayerId>, reward: &Reward<'_>, times: u32) {
        let Attempt { bentobox, platform, player } = *attempt;
        for _ in 0..times {
            for item in reward.items {
                player.give_item(item).await;
            }
        }
        if reward.experience > 0 {
            player.add_experience(reward.experience.saturating_mul(i32::try_from(times).unwrap_or(i32::MAX))).await;
        }
        // Java's `[SELF]` is the framework's `[SUDO]`: run as the player.
        let commands: Vec<String> =
            reward.commands.iter().map(|c| c.strip_prefix("[SELF]").map_or_else(|| c.clone(), |rest| format!("[SUDO]{rest}"))).collect();
        for _ in 0..times {
            for failed in bentobox.run_commands(platform, Some(&player.id()), owner, &commands).await {
                platform.log(true, &format!("Challenges: a reward command failed: {failed}"));
            }
        }
    }

    /// Tries to complete a challenge for a player `wanted` times, as often as what they
    /// have allows. Tells them why not if it cannot be done. True if it was completed.
    pub async fn complete<G: GameMode, P: Platform>(
        &self,
        bentobox: &Arc<BentoBox<G>>,
        platform: &P,
        player: &P::Player,
        challenge_id: &str,
        wanted: u32,
    ) -> bool {
        let key = self.key(bentobox, &player.id());
        // One completion at a time for the same progress: a second click must not be
        // rewarded from the same items.
        if !self.busy.lock().unwrap().insert(key.clone()) {
            return false;
        }
        let done = self.complete_now(bentobox, platform, player, challenge_id, wanted).await;
        self.busy.lock().unwrap().remove(&key);
        done
    }

    async fn complete_now<G: GameMode, P: Platform>(
        &self,
        bentobox: &Arc<BentoBox<G>>,
        platform: &P,
        player: &P::Player,
        challenge_id: &str,
        wanted: u32,
    ) -> bool {
        let attempt = Attempt { bentobox, platform, player };
        match self.try_complete(&attempt, challenge_id, wanted).await {
            Ok(()) => true,
            Err(refusal) => {
                for (key, vars) in refusal.0 {
                    let vars: Vec<(&str, &str)> = vars.iter().map(|(name, value)| (name.as_str(), value.as_str())).collect();
                    bentobox.tell(player, &key, &vars);
                }
                false
            }
        }
    }

    async fn try_complete<G: GameMode, P: Platform>(&self, attempt: &Attempt<'_, G, P>, challenge_id: &str, wanted: u32) -> Result<(), Refusal> {
        let Attempt { bentobox, platform, player } = *attempt;
        let definitions = self.definitions();
        let challenge = definitions.challenge(challenge_id).ok_or_else(|| Refusal::key("challenges.errors.unknown-challenge"))?;
        let island = Self::island_to_complete_on(attempt, challenge, wanted)?;
        let mut progress = self.progress_of(bentobox, &player.id());
        let now = platform.now_ms();
        self.check_open(attempt, &definitions, challenge, &progress, now).await?;
        let times = progress.times(&challenge.id);
        let available = if !challenge.repeatable || challenge.timeout > 0 {
            1
        } else if challenge.max_times > 0 {
            wanted.min(challenge.max_times - times)
        } else {
            wanted
        };
        let factor = Self::meet_requirements(attempt, &island, challenge, available).await?.max(1);

        let was_completed = times > 0;
        self.give_rewards(attempt, &island, challenge, was_completed, factor).await;
        *progress.challenge_status.entry(challenge.id.clone()).or_default() += factor;
        progress.challenges_timestamp.insert(challenge.id.clone(), now);

        // The first completion of a level's last challenge completes the level.
        let level = definitions.level(&challenge.level).filter(|level| !was_completed && !progress.levels_done.contains(&level.id));
        if let Some(level) = level.filter(|level| definitions.challenges_of(&level.id).iter().all(|c| progress.is_done(&c.id))) {
            progress.levels_done.insert(level.id.clone());
            self.reward(attempt, island.owner.as_ref(), &level.reward(), 1).await;
            bentobox.tell(player, "challenges.messages.you-completed-level", &[("value", &level.friendly_name)]);
            self.announce(bentobox, platform, player, "level", &level.friendly_name);
        }
        self.store(progress);
        Ok(())
    }

    /// The island the player stands on, if the challenge can be done there by them.
    fn island_to_complete_on<G: GameMode, P: Platform>(attempt: &Attempt<'_, G, P>, challenge: &Challenge, wanted: u32) -> Result<Island, Refusal> {
        let Attempt { bentobox, player, .. } = *attempt;
        let settings = bentobox.game_mode.settings();
        if !challenge.deployed {
            return Err(Refusal::key("challenges.errors.not-deployed"));
        }
        if wanted < 1 {
            return Err(Refusal::with("challenges.errors.not-valid-integer", &[("value", "0"), ("min", "1"), ("max", &MAX_TIMES.to_string())]));
        }
        if player.world() != settings.world_name {
            return Err(Refusal::key("general.errors.wrong-world"));
        }
        let island = bentobox.island_at(&settings.world_name, feet(player)).ok_or_else(|| Refusal::key("challenges.errors.not-on-island"))?;
        if island.rank_of(&player.id()) < RanksManager::MEMBER_RANK {
            return Err(Refusal::key("challenges.errors.no-rank"));
        }
        Ok(island)
    }

    /// Whether the challenge is open to the player now: its level, how often it has been
    /// done, its cooldown, the world and the permissions it asks for.
    async fn check_open<G: GameMode, P: Platform>(
        &self,
        attempt: &Attempt<'_, G, P>,
        definitions: &Definitions,
        challenge: &Challenge,
        progress: &Progress,
        now: u64,
    ) -> Result<(), Refusal> {
        let Attempt { bentobox, player, .. } = *attempt;
        let unlocked = challenge.level.is_empty() || definitions.level_status(progress).iter().any(|s| s.level.id == challenge.level && s.unlocked);
        if !unlocked {
            return Err(Refusal::key("challenges.errors.challenge-level-not-available"));
        }
        let times = progress.times(&challenge.id);
        let used_up = if challenge.repeatable { challenge.max_times > 0 && times >= challenge.max_times } else { times > 0 };
        if used_up {
            return Err(Refusal::key("challenges.errors.not-repeatable"));
        }
        let language = player.locale();
        if let Some(last) = progress.challenges_timestamp.get(&challenge.id).filter(|last| challenge.timeout > 0 && now < **last + challenge.timeout) {
            let (timeout, wait) = (self.duration(bentobox, &language, challenge.timeout), self.duration(bentobox, &language, last + challenge.timeout - now));
            return Err(Refusal::with("challenges.errors.timeout", &[("timeout", &timeout), ("wait-time", &wait)]));
        }
        // The game world is an overworld.
        if !challenge.environment.is_empty() && !challenge.environment.iter().any(|e| e == "NORMAL") {
            return Err(Refusal::key("challenges.errors.wrong-environment"));
        }
        for permission in &challenge.permissions {
            if !player.has_permission(permission).await {
                return Err(Refusal::key("challenges.errors.no-permission"));
            }
        }
        Ok(())
    }

    /// Checks what the challenge asks for, takes what it takes, and says how many times
    /// over the player has it, up to `available`.
    async fn meet_requirements<G: GameMode, P: Platform>(
        attempt: &Attempt<'_, G, P>,
        island: &Island,
        challenge: &Challenge,
        available: u32,
    ) -> Result<u32, Refusal> {
        match &challenge.requirements {
            Requirements::Inventory { items, take } => Self::inventory_factor(attempt.player, items, *take, available).await,
            Requirements::Island(near) => Self::surroundings_factor(attempt, island, near, available).await,
            Requirements::Other { experience, take_experience, level } => {
                if *level > 0 {
                    // The Level addon answers; without it the challenge cannot be done.
                    let have = attempt.bentobox.request("level", island).and_then(|l| l.parse::<i64>().ok());
                    let have = have.ok_or_else(|| Refusal::key("challenges.errors.missing-addon"))?;
                    if have < *level {
                        return Err(Refusal::with("challenges.errors.island-level", &[("number", &level.to_string())]));
                    }
                }
                Self::experience_factor(attempt.player, *experience, *take_experience, available).await
            }
            Requirements::Statistic { list } => Self::statistics_met(attempt.player, list).map(|()| 1),
        }
    }

    /// Items the player carries. If they cannot all be taken, the player's inventory is put
    /// back as it was and the challenge is not completed.
    async fn inventory_factor<U: PlayerHandle>(player: &U, items: &[(ItemMatch, u32)], take: bool, available: u32) -> Result<u32, Refusal> {
        let creative = player.game_mode().eq_ignore_ascii_case("CREATIVE");
        let needed = if creative { &[] } else { items };
        let mut factor = available;
        for (item, count) in needed {
            let have = player.count_item(item).await;
            if have < *count {
                let name = describe(&item.item);
                let what = if *count > 1 { format!("{count} x {name}") } else { name };
                return Err(Refusal::with("challenges.errors.not-enough-items", &[("items", &what)]));
            }
            factor = factor.min(have / count);
        }
        if take && !needed.is_empty() {
            let cannot = || Refusal::key("challenges.errors.cannot-remove-items");
            let parts = StateParts { inventory: true, ..StateParts::default() };
            let before = player.save_state(&parts).await.map_err(|_| cannot())?;
            for (item, count) in needed {
                let wanted = count * factor;
                if player.take_item(item, wanted).await < wanted {
                    player.restore_state(&before, &parts).await;
                    return Err(cannot());
                }
            }
        }
        Ok(factor)
    }

    /// Blocks and mobs near the player, on their island. The nearest of them are removed
    /// if the challenge says so.
    async fn surroundings_factor<G: GameMode, P: Platform>(
        attempt: &Attempt<'_, G, P>,
        island: &Island,
        near: &Surroundings,
        available: u32,
    ) -> Result<u32, Refusal> {
        let Attempt { bentobox, platform, player } = *attempt;
        let settings = bentobox.game_mode.settings();
        let world = platform.world(&settings.world_name).ok_or_else(|| Refusal::key("general.errors.wrong-world"))?;
        let r = near.radius.min(settings.distance_between_islands);
        let (at, feet) = (player.position(), feet(player));
        // Not those of a neighbour.
        let (min, max) = (
            BlockPos::new((feet.x - r).max(island.center.x - island.range), feet.y - r, (feet.z - r).max(island.center.z - island.range)),
            BlockPos::new((feet.x + r).min(island.center.x + island.range - 1), feet.y + r, (feet.z + r).min(island.center.z + island.range - 1)),
        );
        let mut blocks = if near.blocks.is_empty() { Vec::new() } else { world.find_blocks_in(min, max, &ids(&near.blocks)) };
        if near.remove_blocks {
            // Such as OneBlock's magic block, which is not the player's to give.
            blocks.retain(|(pos, _)| !bentobox.is_fixed_block(&settings.world_name, *pos));
        }
        let reach = f64::from(r);
        let mobs = if near.entities.is_empty() {
            Vec::new()
        } else {
            let (low, high) = ([f64::from(min.x), at[1] - reach, f64::from(min.z)], [f64::from(max.x + 1), at[1] + reach, f64::from(max.z + 1)]);
            world.find_entities_in(low, high, &ids(&near.entities))
        };

        let count = |id: &String, found: &mut dyn Iterator<Item = &String>| found.filter(|other| *other == id).count() as u64;
        let have_blocks = near.blocks.iter().map(|(id, needed)| (id, *needed, count(id, &mut blocks.iter().map(|(_, id)| id))));
        let have_entities = near.entities.iter().map(|(id, needed)| (id, *needed, count(id, &mut mobs.iter().map(|mob| &mob.kind))));
        let mut factor = available;
        let mut refusal = Refusal::with("challenges.errors.not-close-enough", &[("number", &r.to_string())]);
        for (id, needed, have) in have_blocks.chain(have_entities) {
            if have < u64::from(needed) {
                let amount = (u64::from(needed) - have).to_string();
                refusal.0.push(Refusal::with("challenges.errors.you-still-need", &[("amount", &amount), ("item", &pretty(id))]).0.remove(0));
            } else {
                factor = factor.min(u32::try_from(have / u64::from(needed.max(1))).unwrap_or(u32::MAX));
            }
        }
        if refusal.0.len() > 1 {
            return Err(refusal);
        }

        if near.remove_entities {
            let found = mobs.into_iter().map(|mob| (distance(at, mob.at), mob.kind, mob.id)).collect();
            for id in nearest(found, &near.entities, factor) {
                world.remove_mob(id);
            }
        }
        if near.remove_blocks {
            let middle = |pos: &BlockPos| [f64::from(pos.x) + 0.5, f64::from(pos.y) + 0.5, f64::from(pos.z) + 0.5];
            let found = blocks.into_iter().map(|(pos, id)| (distance(at, middle(&pos)), id, pos)).collect();
            for pos in nearest(found, &near.blocks, factor) {
                if let Err(e) = world.set_block(pos, "minecraft:air").await {
                    platform.log(true, &format!("Challenges could not remove the block at {} {} {}: {}", pos.x, pos.y, pos.z, e.0));
                }
            }
        }
        Ok(factor)
    }

    /// Experience points, which the challenge may take.
    async fn experience_factor<U: PlayerHandle>(player: &U, experience: i32, take: bool, available: u32) -> Result<u32, Refusal> {
        if experience <= 0 {
            return Ok(available);
        }
        let have = player.experience();
        if have < experience {
            return Err(Refusal::with("challenges.errors.not-enough-experience", &[("value", &experience.to_string())]));
        }
        let factor = available.min(u32::try_from(have / experience).unwrap_or(1));
        if take {
            player.add_experience(-experience.saturating_mul(i32::try_from(factor).unwrap_or(1))).await;
        }
        Ok(factor)
    }

    /// Statistics the player must have reached.
    fn statistics_met<U: PlayerHandle>(player: &U, list: &[(String, i64)]) -> Result<(), Refusal> {
        for (statistic, amount) in list {
            let have = player.statistic(statistic).ok_or_else(|| Refusal::key("challenges.errors.missing-addon"))?;
            if have < *amount {
                let vars = [("statistic", &*pretty(statistic)), ("number", &*amount.to_string()), ("value", &*have.to_string())];
                return Err(Refusal::with("challenges.errors.requirement-not-met", &vars));
            }
        }
        Ok(())
    }

    /// Rewards: the first completion's, then the repeat ones for every time after it.
    async fn give_rewards<G: GameMode, P: Platform>(
        &self,
        attempt: &Attempt<'_, G, P>,
        island: &Island,
        challenge: &Challenge,
        was_completed: bool,
        factor: u32,
    ) {
        let Attempt { bentobox, platform, player } = *attempt;
        let owner = island.owner.as_ref();
        let name = &challenge.friendly_name;
        if !was_completed {
            self.reward(attempt, owner, &challenge.first_reward(), 1).await;
            if factor == 1 {
                bentobox.tell(player, "challenges.messages.you-completed-challenge", &[("value", name)]);
            }
            self.announce(bentobox, platform, player, "challenge", name);
        }
        if was_completed || factor > 1 {
            self.reward(attempt, owner, &challenge.repeat_reward(), factor - u32::from(!was_completed)).await;
            if factor > 1 {
                bentobox.tell(player, "challenges.messages.you-repeated-challenge-multiple", &[("value", name), ("count", &factor.to_string())]);
            } else {
                bentobox.tell(player, "challenges.messages.you-repeated-challenge", &[("value", name)]);
            }
        }
    }

    /// Tells everyone that a player completed a challenge or level, and shows the player
    /// a title, as the config says.
    fn announce<G: GameMode, P: Platform>(&self, bentobox: &Arc<BentoBox<G>>, platform: &P, player: &P::Player, what: &str, name: &str) {
        if self.config.broadcast_messages {
            for other in platform.online_players() {
                bentobox.tell(&other, &format!("challenges.messages.name-has-completed-{what}"), &[("name", &player.name()), ("value", name)]);
            }
        }
        if self.config.show_title {
            let language = player.locale();
            let line = |part: &str| bentobox.tr(&language, &format!("challenges.titles.{what}-{part}"), &[("friendlyName", name)]);
            player.show_title(&line("title"), &line("subtitle"), self.config.title_showtime);
        }
    }

    /// A length of time in days, hours, minutes and seconds, in the player's language.
    fn duration<G: GameMode>(&self, bentobox: &BentoBox<G>, language: &str, ms: u64) -> String {
        let seconds = ms.div_ceil(1000);
        let parts = [("in-days", seconds / 86400), ("in-hours", seconds / 3600 % 24), ("in-minutes", seconds / 60 % 60), ("in-seconds", seconds % 60)];
        let part =
            |(key, n): &(&str, u64)| bentobox.tr(language, &format!("challenges.gui.descriptions.challenge.cooldown.{key}"), &[("number", &n.to_string())]);
        parts.iter().filter(|(_, n)| *n > 0).map(part).collect::<String>().trim().to_string()
    }

    /// The lines for a list of items: a title, then one line for each kind.
    fn item_lines<G: GameMode>(&self, bentobox: &BentoBox<G>, language: &str, section: &str, title: &str, items: &[ChestItem]) -> String {
        let tr = |key: &str, vars: &[(&str, &str)]| bentobox.tr(language, &format!("challenges.gui.descriptions.{section}.{key}"), vars);
        let mut lines = Vec::new();
        for (item, count) in grouped(items) {
            lines.push(if count > 1 { tr("items-value", &[("number", &count.to_string()), ("item", &item)]) } else { tr("item-value", &[("item", &item)]) });
        }
        if lines.is_empty() { String::new() } else { format!("{}\n{}", tr(title, &[]), lines.join("\n")) }
    }

    /// A reward's lines: text, items, experience and commands.
    fn reward_lines<G: GameMode>(&self, bentobox: &BentoBox<G>, language: &str, section: &str, reward: &Reward<'_>) -> String {
        let tr = |key: &str, vars: &[(&str, &str)]| bentobox.tr(language, &format!("challenges.gui.descriptions.{section}.{key}"), vars);
        let commands = if reward.commands.is_empty() {
            String::new()
        } else {
            let lines: Vec<String> = reward.commands.iter().map(|c| tr("command", &[("command", c)])).collect();
            format!("{}\n{}", tr("commands-title", &[]), lines.join("\n"))
        };
        let vars = [
            ("text", reward.text.to_string()),
            ("items", self.item_lines(bentobox, language, section, "item-title", reward.items)),
            ("experience", if reward.experience > 0 { tr("experience", &[("number", &reward.experience.to_string())]) } else { String::new() }),
            ("money", String::new()),
            ("commands", commands),
        ];
        let body = compose(&tr("lore", &[]), &vars);
        // The heading alone says nothing.
        if body.lines().count() > 1 { body } else { String::new() }
    }

    /// A challenge's button: its description, how often it has been done, what it needs
    /// and what it gives.
    fn challenge_button<G: GameMode>(&self, bentobox: &BentoBox<G>, language: &str, challenge: &Challenge, progress: &Progress, now: u64) -> Button {
        let tr = |key: &str, vars: &[(&str, &str)]| bentobox.tr(language, &format!("challenges.gui.descriptions.challenge.{key}"), vars);
        let times = progress.times(&challenge.id);
        let (done, max) = (times > 0, challenge.max_times);
        let all_done = done && (!challenge.repeatable || (max > 0 && times >= max));
        let number = times.to_string();
        let status = match (done, challenge.repeatable, max) {
            (false, ..) => String::new(),
            (true, false, _) => tr("status.completed", &[]),
            (true, true, 0) => tr("status.completed-times", &[("number", &number)]),
            (true, true, max) if times < max => tr("status.completed-times-of", &[("number", &number), ("max", &max.to_string())]),
            (true, true, max) => tr("status.completed-times-reached", &[("max", &max.to_string())]),
        };
        let cooldown = if challenge.timeout > 0 {
            let waiting = progress.challenges_timestamp.get(&challenge.id).map(|last| last + challenge.timeout).filter(|until| *until > now);
            let wait = waiting.map(|until| tr("cooldown.wait-time", &[("time", &self.duration(bentobox, language, until - now))])).unwrap_or_default();
            compose(
                &tr("cooldown.lore", &[]),
                &[("timeout", tr("cooldown.timeout", &[("time", &self.duration(bentobox, language, challenge.timeout))])), ("wait-time", wait)],
            )
        } else {
            String::new()
        };
        let requirements = if all_done { String::new() } else { self.requirement_lines(bentobox, language, challenge) };
        let rewards = match (all_done, done) {
            (true, _) => String::new(),
            (false, true) => self.reward_lines(bentobox, language, "challenge.rewards", &challenge.repeat_reward()),
            (false, false) => self.reward_lines(bentobox, language, "challenge.rewards", &challenge.first_reward()),
        };
        let vars = [
            ("description", challenge.description.join("\n")),
            ("status", status),
            ("cooldown", cooldown),
            ("requirements", requirements),
            ("rewards", rewards),
        ];
        let button =
            Button::new(&challenge.icon, &challenge.friendly_name).describe(&compose(&tr("lore", &[]), &vars)).glowing(done && self.config.add_completed_glow);
        if all_done { button } else { button.id(&format!("challenge:{}", challenge.id)) }
    }

    fn requirement_lines<G: GameMode>(&self, bentobox: &BentoBox<G>, language: &str, challenge: &Challenge) -> String {
        let tr = |key: &str, vars: &[(&str, &str)]| bentobox.tr(language, &format!("challenges.gui.descriptions.challenge.requirements.{key}"), vars);
        let called = |of: &[(String, u32)]| of.iter().map(|(id, count)| (pretty(id), *count)).collect::<Vec<_>>();
        let list = |title: &str, one: &str, many: &str, name: &str, of: &[(String, u32)]| {
            let lines: Vec<String> = of
                .iter()
                .map(|(what, count)| if *count > 1 { tr(many, &[("number", &count.to_string()), (name, what)]) } else { tr(one, &[(name, what)]) })
                .collect();
            if lines.is_empty() { String::new() } else { format!("{}\n{}", tr(title, &[]), lines.join("\n")) }
        };
        let of_type = match &challenge.requirements {
            Requirements::Inventory { items, take } => compose(
                &tr("inventory.lore", &[]),
                &[
                    (
                        "items",
                        list(
                            "inventory.item-title",
                            "inventory.item-value",
                            "inventory.items-value",
                            "item",
                            &items.iter().map(|(item, count)| (describe(&item.item), *count)).collect::<Vec<_>>(),
                        ),
                    ),
                    ("warning", if *take { tr("inventory.warning", &[]) } else { String::new() }),
                ],
            ),
            Requirements::Island(Surroundings { blocks, entities, radius, remove_blocks, remove_entities }) => compose(
                &tr("island.lore", &[]),
                &[
                    ("blocks", list("island.blocks-title", "island.block-value", "island.blocks-value", "material", &called(blocks))),
                    ("entities", list("island.entities-title", "island.entity-value", "island.entities-value", "entity", &called(entities))),
                    ("biomes", String::new()),
                    ("search-radius", tr("island.search-radius", &[("number", &radius.to_string())])),
                    ("warning-block", if *remove_blocks { tr("island.warning-block", &[]) } else { String::new() }),
                    ("warning-entity", if *remove_entities { tr("island.warning-entity", &[]) } else { String::new() }),
                ],
            ),
            Requirements::Other { experience, take_experience, level } => compose(
                &tr("other.lore", &[]),
                &[
                    ("experience", if *experience > 0 { tr("other.experience", &[("number", &experience.to_string())]) } else { String::new() }),
                    ("experience-warning", if *take_experience && *experience > 0 { tr("other.experience-warning", &[]) } else { String::new() }),
                    ("money", String::new()),
                    ("money-warning", String::new()),
                    ("level", if *level > 0 { tr("other.level", &[("number", &level.to_string())]) } else { String::new() }),
                ],
            ),
            Requirements::Statistic { list } => {
                let lines: Vec<String> =
                    list.iter().map(|(name, amount)| tr("statistic.statistic", &[("statistic", &pretty(name)), ("number", &amount.to_string())])).collect();
                compose(&tr("statistic.lore", &[]), &[("statistic", lines.join("\n")), ("warning", String::new())])
            }
        };
        let environment = match challenge.environment.as_slice() {
            [] => String::new(),
            [one] => tr("environment-single", &[("environment", &pretty(one))]),
            many => {
                let lines: Vec<String> = many.iter().map(|e| tr("environment-list", &[("environment", &pretty(e))])).collect();
                format!("{}\n{}", tr("environment-title", &[]), lines.join("\n"))
            }
        };
        let permissions = match challenge.permissions.as_slice() {
            [] => String::new(),
            [one] => tr("permission-single", &[("permission", one)]),
            many => {
                let lines: Vec<String> = many.iter().map(|p| tr("permissions-list", &[("permission", p)])).collect();
                format!("{}\n{}", tr("permissions-title", &[]), lines.join("\n"))
            }
        };
        compose(&tr("lore", &[]), &[("environment", environment), ("type-requirement", of_type), ("permissions", permissions)])
    }

    /// A level's button: locked, open or completed, with what completing it gives.
    fn level_button<G: GameMode>(&self, bentobox: &BentoBox<G>, language: &str, status: &LevelStatus<'_>, selected: bool) -> Button {
        let tr = |key: &str, vars: &[(&str, &str)]| bentobox.tr(language, &format!("challenges.gui.descriptions.level.{key}"), vars);
        let level = status.level;
        let state = if !status.unlocked {
            format!("{}\n{}", tr("status.locked", &[]), tr("status.missing-challenges", &[("number", &status.to_do.max(1).to_string())]))
        } else if status.complete() {
            tr("status.completed", &[])
        } else {
            tr("status.completed-challenges-of", &[("number", &status.done.to_string()), ("max", &status.total.to_string())])
        };
        let open = status.unlocked && !status.complete();
        let waiver = if open && level.waiver_amount > 0 { tr("waiver", &[("number", &level.waiver_amount.to_string())]) } else { String::new() };
        let rewards = if open { self.reward_lines(bentobox, language, "level.rewards", &level.reward()) } else { String::new() };
        let vars = [("text", level.unlock_message.clone()), ("status", state), ("waiver", waiver), ("rewards", rewards)];
        let icon = if status.unlocked { &level.icon } else { &self.config.locked_level_icon };
        let button = Button::new(icon, &level.friendly_name).describe(&compose(&tr("lore", &[]), &vars)).glowing(selected);
        if status.unlocked { button.id(&format!("level:{}", level.id)) } else { button }
    }

    /// The challenges panel, laid out by the `main_panel` template. `view` is the level
    /// whose challenges are shown (empty for the free ones), then the page of
    /// challenges and the page of levels, as `level|page|page`. Its button types are
    /// `CHALLENGE`, `LEVEL`, `PREVIOUS` and `NEXT` (with a `target`) and
    /// `UNASSIGNED_CHALLENGES`.
    fn panel<G: GameMode>(&self, bentobox: &BentoBox<G>, language: &str, player: &PlayerId, view: &str, now: u64) -> Panel {
        let definitions = self.definitions();
        let progress = self.progress_of(bentobox, player);
        let statuses = definitions.level_status(&progress);
        let mut parts = view.split('|');
        let wanted = parts.next().unwrap_or_default();
        let (challenge_page, level_page) =
            (parts.next().and_then(|p| p.parse().ok()).unwrap_or(0usize), parts.next().and_then(|p| p.parse().ok()).unwrap_or(0usize));
        let has_free = !definitions.challenges_of("").is_empty();
        // With nothing asked for: the last level that is open, or the free challenges.
        let selected = match wanted {
            "" if !has_free || view.is_empty() => statuses.iter().rev().find(|s| s.unlocked).map_or("", |s| s.level.id.as_str()),
            other => other,
        };
        let selected = if statuses.iter().any(|s| s.level.id == selected && s.unlocked) { selected } else { "" };
        let shown: Vec<&Challenge> = definitions
            .challenges_of(selected)
            .into_iter()
            .filter(|c| c.deployed)
            .filter(|c| !(!c.repeatable && progress.is_done(&c.id) && (self.config.remove_complete_one_time || c.remove_when_completed)))
            .collect();
        let per = |kind: &str| bentobox.template("main_panel").map_or(0, |t| t.count(kind)).max(1);
        let (per_challenges, per_levels) = (per("CHALLENGE"), per("LEVEL"));
        let pages = |count: usize, per: usize| count.div_ceil(per).max(1);
        let (challenge_pages, level_pages) = (pages(shown.len(), per_challenges), pages(statuses.len(), per_levels));
        let (challenge_page, level_page) = (challenge_page.min(challenge_pages - 1), level_page.min(level_pages - 1));
        let context = format!("{selected}|{challenge_page}|{level_page}");
        let tr = |key: &str, vars: &[(&str, &str)]| bentobox.tr(language, &format!("challenges.gui.buttons.{key}"), vars);
        let turn = |button: &ButtonTemplate, which: &str| {
            let levels = button.data("target") == Some("LEVEL");
            let (page, pages) = if levels { (level_page, level_pages) } else { (challenge_page, challenge_pages) };
            let to = if which == "previous" { page.checked_sub(1)? } else { Some(page + 1).filter(|to| *to < pages)? };
            let number = (to + 1).to_string();
            let mut arrow = Button::new("minecraft:arrow", &tr(&format!("{which}.name"), &[]))
                .var("number", &number)
                .id(&format!("{}:{to}", if levels { "lpage" } else { "cpage" }));
            if button.data("indexing") == Some("true") {
                arrow.count = u8::try_from(to + 1).unwrap_or(64).min(64);
            }
            Some(arrow)
        };
        bentobox.build_panel("main_panel", &Self::panel_name("main"), &context, language, &[], |button, nth| match button.kind().as_str() {
            "CHALLENGE" => shown.get(challenge_page * per_challenges + nth).map(|c| self.challenge_button(bentobox, language, c, &progress, now)),
            "LEVEL" => statuses.get(level_page * per_levels + nth).map(|s| self.level_button(bentobox, language, s, s.level.id == selected)),
            "PREVIOUS" => turn(button, "previous"),
            "NEXT" => turn(button, "next"),
            "UNASSIGNED_CHALLENGES" if has_free && !statuses.is_empty() => {
                Some(Button::new("minecraft:iron_bars", &tr("free-challenges.name", &[])).glowing(selected.is_empty()).id("level:"))
            }
            _ => None,
        })
    }

    /// The panel that asks how many times to complete a challenge, laid out by the
    /// `multiple_panel` template. Its button types are `REDUCE`, `INCREASE` and `ACCEPT`.
    fn multiple_panel<G: GameMode>(&self, bentobox: &BentoBox<G>, language: &str, challenge: &str, count: u32, back: &str) -> Panel {
        let tr = |key: &str, vars: &[(&str, &str)]| bentobox.tr(language, &format!("challenges.gui.buttons.{key}"), vars);
        let context = format!("{challenge}|{count}|{back}");
        bentobox.build_panel("multiple_panel", &Self::panel_name("multiple"), &context, language, &[], |button, _| {
            let step = button.data("value").and_then(|v| v.parse::<u32>().ok()).unwrap_or(1);
            match button.kind().as_str() {
                "REDUCE" => Some(
                    Button::new("minecraft:red_stained_glass_pane", &tr("reduce.name", &[])).var("number", &step.to_string()).id(&format!("reduce:{step}")),
                ),
                "INCREASE" => Some(
                    Button::new("minecraft:blue_stained_glass_pane", &tr("increase.name", &[]))
                        .var("number", &step.to_string())
                        .id(&format!("increase:{step}")),
                ),
                "ACCEPT" => {
                    let mut accept = Button::new("minecraft:green_stained_glass_pane", &tr("accept.name", &[])).var("number", &count.to_string()).id("accept");
                    accept.count = u8::try_from(count).unwrap_or(64).clamp(1, 64);
                    Some(accept)
                }
                _ => None,
            }
        })
    }

    async fn open_main<G: GameMode, P: Platform>(&self, bentobox: &Arc<BentoBox<G>>, platform: &P, player: &P::Player, view: &str) {
        let panel = self.panel(bentobox, &player.locale(), &player.id(), view, platform.now_ms());
        bentobox.open_panel(platform, player, panel).await;
    }
}

impl Challenges {
    /// The addon's files, from the data folder where there is one, with what was wrong
    /// in them.
    fn read(env: &Env) -> Result<(Config, Definitions, Vec<String>), String> {
        let dir = env.data_dir.join("challenges");
        let on_disk = env.data_dir.is_dir();
        // Each file is written on first run and read from the data folder afterwards.
        let read = |name: &str, shipped: &str| {
            if !on_disk {
                return shipped.to_string();
            }
            let path = dir.join(name);
            std::fs::read_to_string(&path).unwrap_or_else(|_| {
                let _ = std::fs::create_dir_all(&dir);
                let _ = std::fs::write(&path, shipped);
                shipped.to_string()
            })
        };
        let mut warnings = Vec::new();
        let config = Config::parse(&read("config.yml", CONFIG)).unwrap_or_else(|e| {
            warnings.push(format!("{e}; using the default settings"));
            Config::default()
        });
        let definitions = match Definitions::parse(&read("default.json", DEFAULTS)) {
            Ok(definitions) => definitions,
            Err(e) => {
                warnings.push(format!("default.json: {e}; using the built-in challenges"));
                Definitions::parse(DEFAULTS)?
            }
        };
        Ok((config, definitions, warnings))
    }
}

impl Addon for Challenges {
    const NAME: &str = "Challenges";

    fn load<G: GameMode>(env: &Env, game_mode: &G) -> Result<Self, String> {
        let (config, definitions, mut warnings) = Self::read(env)?;
        let enabled = !config.disabled_game_modes.iter().any(|name| name.eq_ignore_ascii_case(game_mode.name()));
        let mut addon = Self::new(config, definitions, env.storage.clone())?;
        warnings.append(&mut addon.warnings);
        let file = env.data_dir.is_dir().then(|| env.data_dir.join("challenges").join("default.json"));
        Ok(Self { enabled, warnings, file, ..addon })
    }

    fn reload(&self, env: &Env) -> Result<(), String> {
        let (config, definitions, warnings) = Self::read(env)?;
        if let Some(problem) = warnings.first() {
            return Err(problem.clone());
        }
        self.config.set(config);
        *self.definitions.write().unwrap() = Arc::new(definitions);
        Ok(())
    }

    fn commands(&self, root: Root) -> Vec<CommandSpec> {
        if !self.enabled {
            return Vec::new();
        }
        let players = &[Completes::Players, Completes::GameMode];
        match root {
            Root::Player => vec![CommandSpec::addon("challenges", "challenges", true, "Challenges:main", "challenges.commands.user.main").with(vec![
                CommandSpec::addon("complete", "challenges", true, "Challenges:complete", "challenges.commands.user.complete")
                    .completing(&[Completes::GameMode]),
            ])],
            Root::Admin => vec![CommandSpec::addon("challenges", "admin.challenges", false, "Challenges:admin", "challenges.commands.admin.main").with(vec![
                    CommandSpec::addon("complete", "admin.challenges", false, "Challenges:admin-complete", "challenges.commands.admin.complete")
                        .completing(players),
                    CommandSpec::addon("reset", "admin.challenges", false, "Challenges:admin-reset", "challenges.commands.admin.reset").completing(players),
                    CommandSpec::addon("show", "admin.challenges", false, "Challenges:admin-show", "challenges.commands.admin.show"),
                    CommandSpec::addon("reload", "admin.challenges", false, "Challenges:admin-reload", "challenges.commands.admin.reload"),
                ])],
        }
    }

    fn permissions(&self) -> Vec<(&'static str, &'static str, bool)> {
        vec![("challenges.multiple", "may complete a challenge several times at once", true)]
    }

    fn complete<G: GameMode>(&self, _bentobox: &BentoBox<G>, name: &str, _index: usize) -> Vec<String> {
        let mut ids: Vec<String> = self.definitions().challenges.iter().filter(|c| c.deployed).map(|c| c.id.clone()).collect();
        if name == "admin-reset" {
            ids.push("all".into());
        }
        ids
    }

    async fn command<G: GameMode, P: Platform, U: PlayerHandle>(
        &self,
        name: &str,
        bentobox: &Arc<BentoBox<G>>,
        call: &CommandCall<'_, P, U>,
    ) -> Result<(), Fail> {
        let tell = |key: &str, vars: &[(&str, &str)]| bentobox.tell(call.user, &format!("challenges.{key}"), vars);
        let definitions = self.definitions();
        // The player a command is about, by name, and where their progress is filed.
        let owner_named = |name: &str| -> Result<PlayerId, Fail> {
            bentobox.island_of_named(name)?.owner.ok_or_else(|| Fail::key("general.errors.player-has-no-island", &[]))
        };
        match (name, call.args) {
            ("main", []) => {
                if definitions.challenges.is_empty() {
                    return Err(Fail::key("challenges.errors.no-challenges", &[]));
                }
                if let Some(player) = call.platform.player(&call.user.id()) {
                    self.open_main(bentobox, call.platform, &player, "").await;
                }
                Ok(())
            }
            ("complete", [challenge] | [challenge, _]) => {
                let Some(player) = call.platform.player(&call.user.id()) else { return Err(Fail::key("general.errors.use-in-game", &[])) };
                let times = match call.args.get(1) {
                    None => 1,
                    Some(count) => {
                        let times: u32 = count.parse().ok().filter(|n| *n >= 1).ok_or_else(|| {
                            Fail::key("challenges.errors.not-valid-integer", &[("value", count), ("min", "1"), ("max", &MAX_TIMES.to_string())])
                        })?;
                        if times > 1 && !call.user.has_permission(&bentobox.permission_node("challenges.multiple")).await {
                            return Err(Fail::key("challenges.errors.no-multiple-permission", &[]));
                        }
                        times.min(MAX_TIMES)
                    }
                };
                self.complete(bentobox, call.platform, &player, challenge, times).await;
                Ok(())
            }
            ("admin-complete", [player, challenge]) => {
                let owner = owner_named(player)?;
                let challenge = definitions.challenge(challenge).ok_or_else(|| Fail::key("challenges.errors.unknown-challenge", &[]))?;
                let mut progress = self.progress_of(bentobox, &owner);
                if progress.is_done(&challenge.id) {
                    tell("messages.already-completed", &[]);
                } else {
                    progress.challenge_status.insert(challenge.id.clone(), 1);
                    progress.challenges_timestamp.insert(challenge.id.clone(), call.platform.now_ms());
                    self.store(progress);
                    tell("messages.completed", &[("name", &challenge.friendly_name), ("player", player)]);
                }
                Ok(())
            }
            ("admin-reset", [player, challenge]) => {
                let owner = owner_named(player)?;
                let mut progress = self.progress_of(bentobox, &owner);
                if challenge.eq_ignore_ascii_case("all") {
                    self.forget(&progress.unique_id);
                    tell("messages.reset-all", &[("player", player)]);
                    return Ok(());
                }
                let challenge = definitions.challenge(challenge).ok_or_else(|| Fail::key("challenges.errors.unknown-challenge", &[]))?;
                if progress.challenge_status.remove(&challenge.id).is_some() {
                    progress.challenges_timestamp.remove(&challenge.id);
                    progress.levels_done.remove(&challenge.level);
                    self.store(progress);
                    tell("messages.reset", &[("name", &challenge.friendly_name), ("player", player)]);
                } else {
                    tell("messages.not-completed", &[]);
                }
                Ok(())
            }
            ("admin-show", []) => {
                let ids: Vec<&str> = definitions.challenges.iter().map(|c| c.id.as_str()).collect();
                call.user.send_message(&ids.join(", "));
                Ok(())
            }
            ("admin-reload", []) => {
                let text = self.file.as_ref().and_then(|file| std::fs::read_to_string(file).ok()).unwrap_or_else(|| DEFAULTS.to_string());
                let definitions =
                    Definitions::parse(&text).map_err(|e| Fail::key("challenges.errors.no-load", &[("file", "default.json"), ("message", &e)]))?;
                for warning in &definitions.warnings {
                    call.platform.log(false, &format!("Challenges: {warning}"));
                }
                *self.definitions.write().unwrap() = Arc::new(definitions);
                bentobox.tell(call.user, "general.success", &[]);
                Ok(())
            }
            _ => Err(Fail::Usage),
        }
    }

    fn locales(&self) -> Vec<(&'static str, &'static str)> {
        let files = LOCALES.files().filter(|f| f.path().extension().is_some_and(|e| e == "yml"));
        files.filter_map(|f| Some((f.path().file_stem()?.to_str()?, f.contents_utf8()?))).collect()
    }

    fn panels(&self) -> Vec<(&'static str, &'static str)> {
        vec![("main_panel", include_str!("../panels/main_panel.yml")), ("multiple_panel", include_str!("../panels/multiple_panel.yml"))]
    }

    fn load_warnings(&self) -> Vec<String> {
        self.warnings.clone()
    }

    async fn on_panel_click<G: GameMode, P: Platform>(
        &self,
        bentobox: &Arc<BentoBox<G>>,
        platform: &P,
        player: &P::Player,
        panel: &Panel,
        id: &str,
        click: Click,
    ) {
        let mut parts = panel.context.splitn(3, '|');
        if panel.name == Self::panel_name("multiple") {
            // How many times: the context is the challenge, the count, and the view of
            // the main panel to go back to.
            let challenge = parts.next().unwrap_or_default().to_string();
            let count: u32 = parts.next().and_then(|c| c.parse().ok()).unwrap_or(1);
            let back = parts.next().unwrap_or_default().to_string();
            let step = |by: &str| by.parse::<u32>().unwrap_or(1);
            let count = match id.split_once(':') {
                Some(("reduce", by)) => count.saturating_sub(step(by)).max(1),
                Some(("increase", by)) => (count + step(by)).min(MAX_TIMES),
                _ if id == "accept" && click == Click::Left => {
                    self.complete(bentobox, platform, player, &challenge, count).await;
                    return self.open_main(bentobox, platform, player, &back).await;
                }
                _ => return,
            };
            let panel = self.multiple_panel(bentobox, &player.locale(), &challenge, count, &back);
            return bentobox.open_panel(platform, player, panel).await;
        }
        let (level, challenge_page, level_page) = (parts.next().unwrap_or_default(), parts.next().unwrap_or("0"), parts.next().unwrap_or("0"));
        let view = match id.split_once(':') {
            Some(("level", level)) => format!("{level}|0|{level_page}"),
            Some(("cpage", page)) => format!("{level}|{page}|{level_page}"),
            Some(("lpage", page)) => format!("{level}|{challenge_page}|{page}"),
            Some(("challenge", challenge)) => {
                // The template says what each click on a challenge does.
                let action =
                    bentobox.template("main_panel").and_then(|t| t.first("CHALLENGE")).and_then(|b| b.action_for(click)).unwrap_or("COMPLETE").to_string();
                let repeatable = self.definitions().challenge(challenge).is_some_and(|c| c.repeatable);
                let may_repeat = repeatable && player.has_permission(&bentobox.permission_node("challenges.multiple")).await;
                match action.as_str() {
                    "MULTIPLE_PANEL" if may_repeat => {
                        let panel = self.multiple_panel(bentobox, &player.locale(), challenge, 1, &panel.context);
                        return bentobox.open_panel(platform, player, panel).await;
                    }
                    "MULTIPLE_PANEL" => return,
                    "COMPLETE_MAX" if may_repeat => self.complete(bentobox, platform, player, challenge, MAX_TIMES).await,
                    _ => self.complete(bentobox, platform, player, challenge, 1).await,
                };
                panel.context.clone()
            }
            _ => return,
        };
        self.open_main(bentobox, platform, player, &view).await;
    }

    fn on_island_removed<G: GameMode>(&self, _bentobox: &BentoBox<G>, island: &Island) {
        if !self.config.reset_challenges {
            return;
        }
        // Filed under the island, or under each of its players.
        self.forget(&island.unique_id);
        for member in island.team() {
            self.forget(&member.0);
        }
    }

    fn request<G: GameMode>(&self, bentobox: &BentoBox<G>, key: &str, island: &Island) -> Option<String> {
        // How many challenges the island's owner has completed.
        match key {
            "challenges-completed" if self.enabled => {
                let progress = self.progress_of(bentobox, island.owner.as_ref()?);
                Some(progress.challenge_status.values().filter(|times| **times > 0).count().to_string())
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bentobox_core::MobSpec;
    use bentobox_core::storage::MemoryStorage;
    use bentobox_core::testing::{FakeMob, FakePlatform, FakePlayer, FakeWorld, block_on};
    use bentobox_level::Level as LevelAddon;
    use bentobox_oneblock::OneBlockWith;

    type Mode = OneBlockWith<(LevelAddon, Challenges)>;

    /// OneBlock with Level and Challenges on a fake server, and a player on a new island.
    fn loaded(test: &str) -> (Arc<BentoBox<Mode>>, FakePlatform, FakePlayer, Island) {
        let data_dir = std::env::temp_dir().join(format!("bentobox-challenges-test-{}-{test}", std::process::id()));
        let env = Env { data_dir: data_dir.clone(), storage: Arc::new(MemoryStorage::default()), minecraft_version: "26.4".into() };
        let bentobox = Arc::new(BentoBox::<Mode>::load(&env).unwrap());
        let _ = std::fs::remove_dir_all(&data_dir);
        let platform = FakePlatform::with_world(FakeWorld::default());
        let alice = platform.join("alice");
        bentobox.island_command(&platform, &alice);
        platform.run_ticks();
        let island = bentobox.own_island(&alice.id()).ok().unwrap();
        alice.messages.borrow_mut().clear();
        (bentobox, platform, alice, island)
    }

    fn run(bentobox: &Arc<BentoBox<Mode>>, platform: &FakePlatform, player: &FakePlayer, root: Root, words: &[&str]) -> String {
        player.messages.borrow_mut().clear();
        block_on(bentobox.command(platform, player, root, words));
        platform.run_ticks();
        to_plain(&player.heard())
    }

    fn give(player: &FakePlayer, item: &str, count: u32) {
        *player.items.borrow_mut().entry(item.to_string()).or_default() += count;
    }

    fn has(player: &FakePlayer, item: &str) -> u32 {
        player.items.borrow().get(item).copied().unwrap_or(0)
    }

    /// Two small levels and a free challenge, to follow a player through.
    fn small() -> Definitions {
        let item = |kind: &str, amount: u32| format!("is:\n  ==: org.bukkit.inventory.ItemStack\n  type: {kind}\n  amount: {amount}\n");
        let challenge = |id: &str, level: &str, order: u32| {
            serde_json::json!({
                "uniqueId": id, "friendlyName": format!("&a{id}"), "deployed": true, "description": ["&7 do it"], "icon": item("STONE", 1),
                "order": order, "challengeType": "INVENTORY", "environment": [], "level": level,
                "requirements": {"class": "InventoryRequirements", "parameters": {"requiredItems": [item("DIRT", 2)], "takeItems": true, "requiredPermissions": []}},
                "rewardText": "", "rewardItems": [item("APPLE", 1)], "rewardExperience": 10, "rewardCommands": ["say [player] did it"],
                "repeatable": false, "repeatRewardText": "", "maxTimes": 0, "repeatExperienceReward": 0, "repeatItemReward": [], "repeatRewardCommands": []
            })
        };
        let level = |id: &str, order: u32, waiver: u32, challenges: &[&str]| {
            serde_json::json!({
                "uniqueId": id, "friendlyName": format!("&b{id}"), "icon": item("BOOK", 1), "order": order, "waiverAmount": waiver, "unlockMessage": "",
                "rewardText": "", "rewardItems": [item("DIAMOND", 3)], "rewardExperience": 100, "rewardCommands": [], "challenges": challenges
            })
        };
        let json = serde_json::json!({
            "challengeList": [challenge("a1", "first", 1), challenge("a2", "first", 2), challenge("a3", "first", 3), challenge("b1", "second", 1), challenge("free", "", 1)],
            "challengeLevelList": [level("first", 1, 1, &["a1", "a2", "a3"]), level("second", 2, 0, &["b1"])]
        });
        Definitions::parse(&json.to_string()).unwrap()
    }

    fn with_small(bentobox: &Arc<BentoBox<Mode>>) -> &Challenges {
        let challenges = bentobox.addon::<Challenges>().unwrap();
        *challenges.definitions.write().unwrap() = Arc::new(small());
        challenges
    }

    #[test]
    fn javas_default_challenges_load() {
        let definitions = Definitions::parse(DEFAULTS).unwrap();
        assert_eq!((definitions.challenges.len(), definitions.levels.len()), (62, 5));
        let cobble = definitions.challenge("cobblecollector").unwrap();
        assert_eq!(
            (cobble.friendly_name.as_str(), cobble.icon.as_str(), cobble.repeatable, cobble.reward_experience),
            ("&f&l Cobble Stone Exchange", "minecraft:cobblestone", true, 50)
        );
        match &cobble.requirements {
            Requirements::Inventory { items, take } => assert_eq!((items[0].0.item.item.as_str(), items[0].1, *take), ("minecraft:cobblestone", 64, true)),
            other => panic!("{other:?}"),
        }
        assert_eq!((cobble.reward_items[0].item.as_str(), cobble.reward_items[0].count), ("minecraft:gravel", 4));
        let zoo = definitions.challenge("enderkiller").unwrap();
        assert!(matches!(&zoo.requirements, Requirements::Island(near) if near.entities.contains(&("minecraft:zombified_piglin".to_string(), 1))));
        let order: Vec<&str> = definitions.levels.iter().map(|l| l.id.as_str()).collect();
        assert_eq!(order, ["novice", "competent", "expert", "advanced", "elite"]);
        assert_eq!(definitions.challenges_of("novice").len(), 14);
        assert_eq!(definitions.challenges_of("").len(), 9);
        assert_eq!(Config::parse(CONFIG).unwrap(), Config::default());
    }

    #[test]
    fn levels_open_when_enough_of_the_one_before_is_done() {
        let definitions = small();
        let mut progress = Progress::default();
        let unlocked = |progress: &Progress| definitions.level_status(progress).iter().map(|s| s.unlocked).collect::<Vec<_>>();
        assert_eq!(unlocked(&progress), [true, false]);
        assert_eq!(definitions.level_status(&progress)[1].to_do, 2);
        progress.challenge_status.insert("a1".into(), 1);
        assert_eq!(unlocked(&progress), [true, false]);
        // One of the three may be skipped.
        progress.challenge_status.insert("a3".into(), 1);
        assert_eq!(unlocked(&progress), [true, true]);
    }

    #[test]
    fn an_inventory_challenge_takes_items_and_rewards_first_and_repeat_times() {
        let (bentobox, platform, alice, _island) = loaded("inventory");
        // Not enough cobblestone.
        give(&alice, "minecraft:cobblestone", 10);
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["challenges", "complete", "cobblecollector"]);
        assert!(heard.contains("You do not have enough 64 x Cobblestone to complete this challenge!"), "{heard}");
        assert_eq!(has(&alice, "minecraft:cobblestone"), 10);

        // The first time: 64 cobblestone for 4 gravel and 50 experience, told to everyone, with a title.
        give(&alice, "minecraft:cobblestone", 300);
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["challenges", "complete", "cobblecollector"]);
        assert!(heard.contains("You completed the  Cobble Stone Exchange challenge!"), "{heard}");
        assert!(heard.contains("alice has completed the  Cobble Stone Exchange challenge!"), "{heard}");
        assert_eq!((has(&alice, "minecraft:cobblestone"), has(&alice, "minecraft:gravel"), *alice.xp.borrow()), (246, 4, 50));
        assert_eq!(alice.titles.borrow().len(), 1);

        // Three more at once: the repeat reward, one gravel and 5 experience each.
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["challenges", "complete", "cobblecollector", "3"]);
        assert!(heard.contains("You repeated the  Cobble Stone Exchange challenge 3 times!"), "{heard}");
        assert_eq!((has(&alice, "minecraft:cobblestone"), has(&alice, "minecraft:gravel"), *alice.xp.borrow()), (54, 7, 65));
        // As many as there is cobblestone for: none.
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["challenges", "complete", "cobblecollector", "50"]);
        assert!(heard.contains("You do not have enough"), "{heard}");
        let challenges = bentobox.addon::<Challenges>().unwrap();
        assert_eq!(challenges.progress_of(&bentobox, &alice.id()).times("cobblecollector"), 4);
        assert_eq!(bentobox.request("challenges-completed", &bentobox.own_island(&alice.id()).ok().unwrap()).as_deref(), Some("1"));

        // Unknown challenges and bad counts are refused.
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["challenges", "complete", "nothing"]);
        assert!(heard.contains("Unknown challenge"), "{heard}");
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["challenges", "complete", "cobblecollector", "x"]);
        assert!(heard.contains("is not valid"), "{heard}");
    }

    #[test]
    fn island_challenges_look_around_the_player() {
        let (bentobox, platform, alice, island) = loaded("island");
        let world = platform.world.as_ref().unwrap();
        let near = |dx: i32, dy: i32| BlockPos::new(island.center.x + dx, island.center.y + dy, island.center.z + 1);
        world.blocks.borrow_mut().insert(near(1, 1), "minecraft:cobblestone".into());
        world.blocks.borrow_mut().insert(near(2, 1), "minecraft:lava".into());
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["challenges", "complete", "cobblegenerator"]);
        assert!(heard.contains("You must be standing within 5 blocks of all required items."), "{heard}");
        assert!(heard.contains("You still need 1 x Water"), "{heard}");
        world.blocks.borrow_mut().insert(near(3, 1), "minecraft:water".into());
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["challenges", "complete", "cobblegenerator"]);
        assert!(heard.contains("You completed the"), "{heard}");
        // It is not repeatable.
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["challenges", "complete", "cobblegenerator"]);
        assert!(heard.contains("This challenge is not repeatable!"), "{heard}");

        // Mobs count by kind. Snow golems are `SNOWMAN` in Java's file.
        let challenges = bentobox.addon::<Challenges>().unwrap();
        let at = alice.at.borrow().clone().unwrap().1;
        let mob = |kind: &str| FakeMob {
            spec: MobSpec { kind: kind.into(), ..Default::default() },
            boss: false,
            pos: [at[0] + 2.0, at[1], at[2]],
            health: 1.0,
            alive: true,
            target: None,
        };
        world.blocks.borrow_mut().insert(near(1, 2), "minecraft:snow".into());
        world.mobs.borrow_mut().push(mob("minecraft:snow_golem"));
        // The level it is in is still locked.
        assert!(!block_on(challenges.complete(&bentobox, &platform, &alice, "snowgolemfarm", 1)));
        assert!(to_plain(&alice.heard()).contains("You have not unlocked the required level"), "{}", to_plain(&alice.heard()));
        // A player off any island cannot complete anything.
        *alice.at.borrow_mut() = Some((island.world.clone(), [5000.0, 100.0, 5000.0]));
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["challenges", "complete", "cobblecollector"]);
        assert!(heard.contains("You must be on your island to do that!"), "{heard}");
    }

    /// One repeatable challenge of a type, with its parameters.
    fn only(bentobox: &Arc<BentoBox<Mode>>, kind: &str, parameters: serde_json::Value) {
        let json = serde_json::json!({"challengeList": [{
            "uniqueId": "only", "friendlyName": "only", "deployed": true, "description": [], "icon": "", "order": 1, "challengeType": kind,
            "environment": [], "level": "", "repeatable": true, "requirements": {"parameters": parameters}
        }], "challengeLevelList": []});
        let challenges = bentobox.addon::<Challenges>().unwrap();
        *challenges.definitions.write().unwrap() = Arc::new(Definitions::parse(&json.to_string()).unwrap());
    }

    #[test]
    fn the_nearest_blocks_and_mobs_are_removed() {
        let (bentobox, platform, alice, island) = loaded("removed");
        let world = platform.world.as_ref().unwrap();
        only(
            &bentobox,
            "ISLAND",
            serde_json::json!({"requiredBlocks": {"DIAMOND_BLOCK": 2}, "removeBlocks": true, "requiredEntities": {"COW": 1}, "removeEntities": true, "searchRadius": 10}),
        );
        let feet = feet(&alice);
        world.loaded.borrow_mut().extend([-1, 0].into_iter().flat_map(|x| [-1, 0].map(|z| ((feet.x >> 4) + x, (feet.z >> 4) + z))));
        let put = |dx: i32, block: &str| world.blocks.borrow_mut().insert(BlockPos::new(feet.x + dx, feet.y + 1, feet.z), block.into());
        for dx in [-6, -4, 1, 2, 5] {
            put(dx, "minecraft:diamond_block");
        }
        put(3, "minecraft:gold_block");
        let cow = |dx: f64, kind: &str| FakeMob {
            spec: MobSpec { kind: kind.into(), ..Default::default() },
            boss: false,
            pos: [f64::from(feet.x) + dx, f64::from(feet.y), f64::from(feet.z)],
            health: 1.0,
            alive: true,
            target: None,
        };
        world.mobs.borrow_mut().extend([cow(8.0, "minecraft:cow"), cow(2.0, "minecraft:cow"), cow(1.0, "minecraft:pig"), cow(5.0, "minecraft:cow")]);
        // Five blocks are enough for two times, however often it is asked for.
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["challenges", "complete", "only", "9"]);
        assert!(heard.contains("2 times"), "{heard} / {:?}", platform.commands.borrow());
        let diamonds = || {
            let blocks = world.blocks.borrow();
            let mut left: Vec<i32> = blocks.iter().filter(|(_, b)| *b == "minecraft:diamond_block").map(|(pos, _)| pos.x - feet.x).collect();
            left.sort_unstable();
            left
        };
        assert_eq!(diamonds(), [-6], "the nearest four are gone");
        assert_eq!(world.mobs.borrow().iter().map(|mob| mob.alive).collect::<Vec<_>>(), [true, false, true, false]);
        assert!(world.blocks.borrow().values().any(|b| b == "minecraft:gold_block"));
        // With too few left, nothing is removed.
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["challenges", "complete", "only"]);
        assert!(heard.contains("You still need 1 x Diamond Block"), "{heard}");
        assert_eq!(diamonds(), [-6]);
        assert!(world.mobs.borrow()[0].alive);

        // Neither a neighbour's blocks nor the magic block count.
        let edge = island.center.x + island.range;
        *alice.at.borrow_mut() = Some((island.world.clone(), [f64::from(edge) - 1.5, 90.0, f64::from(island.center.z)]));
        for dx in [0, 1] {
            world.blocks.borrow_mut().insert(BlockPos::new(edge + dx, 90, island.center.z), "minecraft:diamond_block".into());
        }
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["challenges", "complete", "only"]);
        assert!(heard.contains("You still need 2 x Diamond Block"), "{heard}");
        assert!(bentobox.is_fixed_block(&island.world, island.center));
        *alice.at.borrow_mut() = Some((island.world.clone(), [f64::from(island.center.x), f64::from(island.center.y) + 1.0, f64::from(island.center.z)]));
        only(&bentobox, "ISLAND", serde_json::json!({"requiredBlocks": {"EMERALD_BLOCK": 1}, "removeBlocks": true, "searchRadius": 2}));
        world.blocks.borrow_mut().insert(island.center, "minecraft:emerald_block".into());
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["challenges", "complete", "only"]);
        assert!(heard.contains("You still need 1 x Emerald Block"), "{heard}");
    }

    #[test]
    fn items_are_all_taken_or_none() {
        let (bentobox, platform, alice, _island) = loaded("taken");
        let item = |kind: &str, amount: u32| format!("is:\n  ==: org.bukkit.inventory.ItemStack\n  type: {kind}\n  amount: {amount}\n");
        only(&bentobox, "INVENTORY", serde_json::json!({"requiredItems": [item("DIRT", 64), item("DIRT", 36), item("STONE", 5)], "takeItems": true}));
        give(&alice, "minecraft:dirt", 150);
        give(&alice, "minecraft:stone", 7);
        // The server counts the stone but does not hand it over.
        *alice.stuck_item.borrow_mut() = Some("minecraft:stone".into());
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["challenges", "complete", "only"]);
        assert!(!heard.contains("You completed"), "{heard}");
        assert_eq!((has(&alice, "minecraft:dirt"), has(&alice, "minecraft:stone")), (150, 7), "everything is given back");
        // Nor is anything taken that could not be given back.
        *alice.stuck_item.borrow_mut() = None;
        alice.unsaveable.set(true);
        run(&bentobox, &platform, &alice, Root::Player, &["challenges", "complete", "only"]);
        assert_eq!(has(&alice, "minecraft:dirt"), 150);
        alice.unsaveable.set(false);
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["challenges", "complete", "only"]);
        assert!(heard.contains("You completed"), "{heard}");
        assert_eq!((has(&alice, "minecraft:dirt"), has(&alice, "minecraft:stone")), (50, 2));
    }

    #[test]
    fn items_must_be_just_like_those_asked_for_unless_their_data_is_ignored() {
        let (bentobox, platform, alice, _island) = loaded("alike");
        let potion = |kind: &str| format!("is:\n  type: POTION\n  meta:\n    ==: ItemMeta\n    meta-type: POTION\n    potion-type: minecraft:{kind}\n");
        let needs = |ignored: &[&str]| {
            let items = [potion("healing"), potion("swiftness"), "is:\n  type: IRON_HOE\n".to_string()];
            only(&bentobox, "INVENTORY", serde_json::json!({"requiredItems": items, "takeItems": true, "ignoreMetaData": ignored}));
        };
        let hold = |item: ChestItem| block_on(alice.give_item(&item));
        let brewed = |kind: &str| ChestItem { item: "minecraft:potion".into(), count: 1, potion: Some(format!("minecraft:{kind}")), ..Default::default() };
        let complete = || run(&bentobox, &platform, &alice, Root::Player, &["challenges", "complete", "only"]);
        needs(&[]);
        // Three potions, but not the two it is about.
        (0..3).for_each(|_| hold(brewed("healing")));
        let heard = complete();
        assert!(heard.contains("not have enough Potion (Swiftness)"), "{heard}");
        // The only hoe has a name of its own, so it is not just any hoe.
        hold(brewed("swiftness"));
        hold(ChestItem { item: "minecraft:iron_hoe".into(), count: 1, name: Some("Old Faithful".into()), ..Default::default() });
        let heard = complete();
        assert!(heard.contains("not have enough Iron Hoe"), "{heard}");
        // Ignoring the data of both still leaves potions what they are.
        needs(&["IRON_HOE", "POTION"]);
        let heard = complete();
        assert!(heard.contains("You completed"), "{heard}");
        assert_eq!((has(&alice, "minecraft:potion"), has(&alice, "minecraft:iron_hoe")), (2, 0));
    }

    #[test]
    fn other_and_statistic_challenges_ask_the_level_addon_and_the_players_statistics() {
        let (bentobox, platform, alice, island) = loaded("other");
        let challenges = bentobox.addon::<Challenges>().unwrap();
        // "competent" needs island level 20; unlock its level by marking the novice ones done.
        let mut progress = challenges.progress_of(&bentobox, &alice.id());
        for challenge in challenges.definitions().challenges_of("novice") {
            progress.challenge_status.insert(challenge.id.clone(), 1);
        }
        challenges.store(progress);
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["challenges", "complete", "competent"]);
        assert!(heard.contains("Your island must be at least level 20 to complete this challenge!"), "{heard}");
        let world = platform.world.as_ref().unwrap();
        for i in 0..7 {
            world.blocks.borrow_mut().insert(BlockPos::new(island.center.x + i, island.center.y + 8, island.center.z - 4), "minecraft:diamond_block".into());
        }
        run(&bentobox, &platform, &alice, Root::Player, &["level"]);
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["challenges", "complete", "competent"]);
        assert!(heard.contains("You completed the"), "{heard}");

        // 1000 mob kills.
        alice.stats.borrow_mut().insert("MOB_KILLS".into(), 12);
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["challenges", "complete", "combinedeffort"]);
        assert!(heard.contains("This challenge requires Mob Kills of 1000. You only have 12."), "{heard}");
        alice.stats.borrow_mut().insert("MOB_KILLS".into(), 1000);
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["challenges", "complete", "combinedeffort"]);
        assert!(heard.contains("You completed the"), "{heard}");
    }

    #[test]
    fn completing_a_level_rewards_and_opens_the_next() {
        let (bentobox, platform, alice, _island) = loaded("levels");
        let challenges = with_small(&bentobox);
        give(&alice, "minecraft:dirt", 20);
        // The second level is locked.
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["challenges", "complete", "b1"]);
        assert!(heard.contains("You have not unlocked the required level"), "{heard}");
        run(&bentobox, &platform, &alice, Root::Player, &["challenges", "complete", "a1"]);
        assert_eq!(platform.commands.borrow().last().map(String::as_str), Some("console: say alice did it"));
        run(&bentobox, &platform, &alice, Root::Player, &["challenges", "complete", "a2"]);
        // Two of three with a waiver of one: the next level is open, the first not yet complete.
        let progress = challenges.progress_of(&bentobox, &alice.id());
        assert!(progress.levels_done.is_empty());
        assert_eq!(has(&alice, "minecraft:diamond"), 0);
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["challenges", "complete", "b1"]);
        assert!(heard.contains("You completed the b1 challenge!") && heard.contains("You completed the second level!"), "{heard}");
        assert!(heard.contains("alice has completed the second level!"), "{heard}");
        assert_eq!((has(&alice, "minecraft:diamond"), *alice.xp.borrow()), (3, 130));
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["challenges", "complete", "a3"]);
        assert!(heard.contains("You completed the first level!"), "{heard}");
        assert_eq!(has(&alice, "minecraft:diamond"), 6);
        let progress = challenges.progress_of(&bentobox, &alice.id());
        assert_eq!(progress.levels_done.len(), 2);
        assert_eq!((has(&alice, "minecraft:dirt"), has(&alice, "minecraft:apple")), (12, 4));
    }

    #[test]
    fn the_panel_shows_levels_and_challenges_and_completes_on_click() {
        let (bentobox, platform, alice, _island) = loaded("panel");
        let challenges = with_small(&bentobox);
        give(&alice, "minecraft:dirt", 20);
        block_on(bentobox.command(&platform, &alice, Root::Player, &["challenges"]));
        let panel = platform.panels.borrow().get(&alice.id()).cloned().expect("challenges panel opened");
        assert_eq!((panel.name.as_str(), panel.context.as_str(), to_plain(&panel.title).as_str()), ("Challenges:main", "first|0|0", "Challenges Menu"));
        let named = |panel: &Panel, name: &str| panel.items.iter().find(|i| to_plain(&i.name) == name).cloned().unwrap_or_else(|| panic!("no {name}"));
        // The open level's challenges, the two levels (the second locked), and the free challenges.
        let a1 = named(&panel, "a1");
        let lore = a1.lore.iter().map(|l| to_plain(l)).collect::<Vec<_>>().join("|");
        assert!(lore.contains("do it") && lore.contains("Required Items:") && lore.contains("2 x Dirt") && lore.contains("Item(s) will be removed"), "{lore}");
        assert!(lore.contains("Rewards:") && lore.contains("- Apple") && lore.contains("Experience: 10") && lore.contains("Click to complete."), "{lore}");
        let first = named(&panel, "first");
        assert!(first.glow && first.icon == "minecraft:book");
        let second = named(&panel, "second");
        assert_eq!((second.icon.as_str(), second.id.as_str()), ("minecraft:barrier", ""));
        let lore = second.lore.iter().map(|l| to_plain(l)).collect::<Vec<_>>().join("|");
        assert!(lore.contains("Locked") && lore.contains("2 more challenges need to be"), "{lore}");
        named(&panel, "Free Challenges");

        // A left click completes; the panel comes back with the challenge done and glowing.
        assert!(bentobox.panel_click(&platform, &alice.id(), a1.slot, Click::Left));
        platform.run_ticks();
        assert_eq!(challenges.progress_of(&bentobox, &alice.id()).times("a1"), 1);
        let panel = platform.panels.borrow().get(&alice.id()).cloned().unwrap();
        let a1 = named(&panel, "a1");
        assert!(a1.glow && a1.id.is_empty(), "done and not repeatable");
        assert!(a1.lore.iter().any(|l| to_plain(l) == "Completed"));

        // The free challenges are a click away.
        let free = named(&panel, "Free Challenges");
        assert!(bentobox.panel_click(&platform, &alice.id(), free.slot, Click::Left));
        platform.run_ticks();
        let panel = platform.panels.borrow().get(&alice.id()).cloned().unwrap();
        assert_eq!(panel.context, "|0|0");
        named(&panel, "free");
    }

    #[test]
    fn a_right_click_asks_how_many_times() {
        let (bentobox, platform, alice, _island) = loaded("multiple");
        let challenges = bentobox.addon::<Challenges>().unwrap();
        give(&alice, "minecraft:cobblestone", 64 * 5);
        // The free challenges of Java's file, where the cobblestone exchange is.
        let panel = challenges.panel(&*bentobox, "en-US", &alice.id(), "|0|0", 0);
        block_on(bentobox.open_panel(&platform, &alice, panel.clone()));
        let cobble = panel.items.iter().find(|i| i.id == "challenge:cobblecollector").expect("the exchange is shown").clone();
        assert!(bentobox.panel_click(&platform, &alice.id(), cobble.slot, Click::Right));
        platform.run_ticks();
        let panel = platform.panels.borrow().get(&alice.id()).cloned().unwrap();
        assert_eq!((panel.name.as_str(), panel.context.as_str(), panel.rows), ("Challenges:multiple", "cobblecollector|1||0|0", 1));
        let click = |id: &str| {
            let panel = platform.panels.borrow().get(&alice.id()).cloned().unwrap();
            let item = panel.items.iter().find(|i| i.id == id).unwrap_or_else(|| panic!("no {id}")).clone();
            assert!(bentobox.panel_click(&platform, &alice.id(), item.slot, Click::Left));
            platform.run_ticks();
        };
        click("increase:5");
        click("reduce:1");
        let panel = platform.panels.borrow().get(&alice.id()).cloned().unwrap();
        assert_eq!(panel.context, "cobblecollector|5||0|0");
        click("accept");
        assert_eq!(has(&alice, "minecraft:cobblestone"), 0);
        assert_eq!(challenges.progress_of(&bentobox, &alice.id()).times("cobblecollector"), 5);
        assert_eq!(platform.panels.borrow().get(&alice.id()).unwrap().name, "Challenges:main");
    }

    #[test]
    fn admins_complete_and_reset_and_a_reset_island_starts_again() {
        let (bentobox, platform, alice, _island) = loaded("admin");
        let challenges = bentobox.addon::<Challenges>().unwrap();
        let admin = platform.join_admin("admin");
        // A player's name is known once they have used a command.
        run(&bentobox, &platform, &alice, Root::Player, &["challenges", "complete", "nothing"]);
        let heard = run(&bentobox, &platform, &admin, Root::Admin, &["challenges", "complete", "alice", "cobblegenerator"]);
        assert!(heard.contains("You completed the challenge  Cobble Stone Generator for alice!"), "{heard}");
        let heard = run(&bentobox, &platform, &admin, Root::Admin, &["challenges", "complete", "alice", "cobblegenerator"]);
        assert!(heard.contains("This challenge has already been completed!"), "{heard}");
        assert_eq!(challenges.progress_of(&bentobox, &alice.id()).times("cobblegenerator"), 1);
        let heard = run(&bentobox, &platform, &admin, Root::Admin, &["challenges", "reset", "alice", "cobblegenerator"]);
        assert!(heard.contains("You have reset the challenge  Cobble Stone Generator for alice!"), "{heard}");
        let heard = run(&bentobox, &platform, &admin, Root::Admin, &["challenges", "reset", "alice", "cobblegenerator"]);
        assert!(heard.contains("This challenge has not been completed yet!"), "{heard}");
        let heard = run(&bentobox, &platform, &admin, Root::Admin, &["challenges", "show"]);
        assert!(heard.contains("cobblecollector") && heard.contains("zoomaker"), "{heard}");

        run(&bentobox, &platform, &admin, Root::Admin, &["challenges", "complete", "alice", "cobblegenerator"]);
        platform.advance(bentobox_core::testing::RESET_WAIT_MS);
        run(&bentobox, &platform, &alice, Root::Player, &["reset"]);
        run(&bentobox, &platform, &alice, Root::Player, &["reset"]);
        assert_eq!(challenges.progress_of(&bentobox, &alice.id()).times("cobblegenerator"), 0);
    }

    #[test]
    fn remove_when_completed_hides_one_time_challenges_from_panel() {
        let (bentobox, platform, alice, _island) = loaded("remove_when_completed");
        let challenges = bentobox.addon::<Challenges>().unwrap();

        // Create a small set with removeWhenCompleted flags
        let item = |kind: &str, amount: u32| format!("is:\n  ==: org.bukkit.inventory.ItemStack\n  type: {kind}\n  amount: {amount}\n");
        let challenge = |id: &str, level: &str, order: u32, remove_when_completed: bool| {
            serde_json::json!({
                "uniqueId": id, "friendlyName": format!("&a{id}"), "deployed": true, "description": ["do it"], "icon": item("STONE", 1),
                "order": order, "challengeType": "INVENTORY", "environment": [], "level": level,
                "requirements": {"class": "InventoryRequirements", "parameters": {"requiredItems": [item("DIRT", 2)], "takeItems": true, "requiredPermissions": []}},
                "rewardText": "", "rewardItems": [item("APPLE", 1)], "rewardExperience": 10, "rewardCommands": [],
                "repeatable": false, "repeatRewardText": "", "maxTimes": 0, "repeatExperienceReward": 0, "repeatItemReward": [], "repeatRewardCommands": [],
                "removeWhenCompleted": remove_when_completed
            })
        };
        let level = |id: &str, order: u32, challenges: &[&str]| {
            serde_json::json!({
                "uniqueId": id, "friendlyName": format!("&b{id}"), "icon": item("BOOK", 1), "order": order, "waiverAmount": 0, "unlockMessage": "",
                "rewardText": "", "rewardItems": [], "rewardExperience": 0, "rewardCommands": [], "challenges": challenges
            })
        };
        let json = serde_json::json!({
            "challengeList": [
                challenge("c1", "lvl", 1, true),    // per-challenge flag set
                challenge("c2", "lvl", 2, false),   // per-challenge flag not set
                challenge("c3", "", 1, true),       // free challenge with flag set
            ],
            "challengeLevelList": [level("lvl", 1, &["c1", "c2"])]
        });
        *challenges.definitions.write().unwrap() = Arc::new(Definitions::parse(&json.to_string()).unwrap());

        // All challenges shown before completion
        give(&alice, "minecraft:dirt", 100);
        let panel = challenges.panel(&*bentobox, "en-US", &alice.id(), "lvl|0|0", 0);
        let ids: Vec<&str> = panel.items.iter().filter_map(|i| i.id.strip_prefix("challenge:")).collect();
        assert_eq!(ids, ["c1", "c2"], "both challenges shown before completion");

        // Complete c1 (has removeWhenCompleted=true)
        block_on(bentobox.command(&platform, &alice, Root::Player, &["challenges", "complete", "c1"]));
        platform.run_ticks();

        // c1 should now be hidden (removeWhenCompleted=true), c2 should still show (removeWhenCompleted=false)
        let panel = challenges.panel(&*bentobox, "en-US", &alice.id(), "lvl|0|0", 0);
        let ids: Vec<&str> = panel.items.iter().filter_map(|i| i.id.strip_prefix("challenge:")).collect();
        assert_eq!(ids, ["c2"], "c1 hidden when removeWhenCompleted=true, c2 still shown");

        // Complete c2 (has removeWhenCompleted=false)
        block_on(bentobox.command(&platform, &alice, Root::Player, &["challenges", "complete", "c2"]));
        platform.run_ticks();

        // c2 should still be shown (removeWhenCompleted=false with no global override)
        let panel = challenges.panel(&*bentobox, "en-US", &alice.id(), "lvl|0|0", 0);
        // c2 is completed, so it won't have a "challenge:" id, but it should still be shown by name
        let found_c2 = panel.items.iter().any(|i| to_plain(&i.name) == "c2");
        assert!(found_c2, "c2 still shown when removeWhenCompleted=false");
    }
}
