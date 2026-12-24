//! Level: works out an island's level from the blocks on it, and ranks islands in a top
//! ten. A port of Java BentoBox's Level addon, with its `config.yml`, `blockconfig.yml`,
//! locale files and panels.
//!
//! An island is counted a few chunks at a time, over several ticks, one island after
//! another. Other code asks for an island's level with `bentobox.request("level", island)`.

mod panels;
mod placeholders;
mod values;

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex};

use bentobox_core::Environment;
use bentobox_core::items::pretty;
use bentobox_core::storage::{self, Storage};
use bentobox_core::{
    Addon, BentoBox, BlockPos, Button, Click, CommandCall, CommandSpec, Completes, Env, Fail, GameMode, Island, Panel, Platform, PlayerHandle, PlayerId,
    RangeChange, Reloadable, Root, WorldAccess, WorldSettings,
};
use serde::{Deserialize, Serialize};
use serde_yaml_ng::Value;
pub use values::BlockValues;
use values::{Counted, Points, Tally, total};

pub mod formula;

/// The table island levels are saved in, as in Java.
const TABLE: &str = "IslandLevels";
/// The name the wait between a player's level calculations is kept under.
const COOLDOWN: &str = "Level:level";
/// How many chunks are loaded and counted together.
const STRIP: i32 = 4;
/// Ticks to wait for chunks to load before giving up on an island.
const MAX_WAIT_TICKS: u32 = 200;
/// The lowest block of a world, where the count of blocks under the sea starts.
const WORLD_BOTTOM: i32 = -64;
/// How far past an island's points the points for its next level are looked for, as in
/// Java.
const MAX_AMOUNT: i64 = 10_000_000;
/// Seconds one island is taken to need before any has been timed, as in Java.
const START_DURATION: u64 = 10;
/// The line between the parts of the console report.
const LINE_BREAK: &str = "==================================";

static CONFIG: &str = include_str!("../resources/config.yml");
static BLOCK_CONFIG: &str = include_str!("../resources/blockconfig.yml");
static LOCALES: bentobox_embed::Folder = bentobox_embed::embed!("locales");

/// The settings in `config.yml` that this port uses.
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    /// Game modes the addon stays out of.
    pub disabled_game_modes: Vec<String>,
    /// Points in one level.
    pub level_cost: i64,
    /// Seconds a player waits between level calculations.
    pub level_wait: u64,
    /// Whether a new island starts at level zero whatever it is made of.
    pub zero_new_island_levels: bool,
    /// Whether large levels are shortened, e.g. `1.5k`.
    pub shorthand: bool,
    /// Whether a level asked for from the console is followed by a report of what was
    /// counted.
    pub log_report_to_console: bool,
    /// Whether an island's parts in the nether and in the end count towards its level.
    pub nether: bool,
    pub end: bool,
    /// What a block at or below sea level is worth, times its usual value.
    pub underwater: f64,
    /// The sum that turns points into a level. See [`formula`].
    pub level_calc: String,
    /// Points an island loses for each death. Zero for none.
    pub death_penalty: i64,
    /// No longer used for the level, which counts every death on the island. Read once
    /// per island, when deaths counted for players are carried over to it: true for the
    /// sum of the team's deaths, false for the owner's.
    pub sum_team_deaths: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            disabled_game_modes: Vec::new(),
            level_cost: 100,
            level_wait: 60,
            zero_new_island_levels: true,
            shorthand: false,
            log_report_to_console: true,
            nether: false,
            end: false,
            underwater: 1.0,
            level_calc: formula::DEFAULT.to_string(),
            death_penalty: 100,
            sum_team_deaths: false,
        }
    }
}

impl Config {
    fn parse(yaml: &str) -> Result<Self, String> {
        let root: Value = serde_yaml_ng::from_str(yaml).map_err(|e| format!("config.yml: {e}"))?;
        let mut config = Self::default();
        if let Some(Value::Sequence(names)) = root.get("disabled-game-modes") {
            config.disabled_game_modes = names.iter().filter_map(|n| n.as_str().map(str::to_string)).collect();
        }
        if let Some(cost) = root.get("levelcost").and_then(Value::as_i64).filter(|cost| *cost > 0) {
            config.level_cost = cost;
        }
        if let Some(wait) = root.get("levelwait").and_then(Value::as_u64) {
            config.level_wait = wait;
        }
        if let Some(zero) = root.get("zero-new-island-levels").and_then(Value::as_bool) {
            config.zero_new_island_levels = zero;
        }
        if let Some(shorthand) = root.get("shorthand").and_then(Value::as_bool) {
            config.shorthand = shorthand;
        }
        if let Some(report) = root.get("log-report-to-console").and_then(Value::as_bool) {
            config.log_report_to_console = report;
        }
        if let Some(nether) = root.get("nether").and_then(Value::as_bool) {
            config.nether = nether;
        }
        if let Some(end) = root.get("end").and_then(Value::as_bool) {
            config.end = end;
        }
        if let Some(underwater) = root.get("underwater").and_then(Value::as_f64).filter(|times| times.is_finite() && *times >= 0.0) {
            config.underwater = underwater;
        }
        if let Some(calc) = root.get("level-calc").and_then(Value::as_str).filter(|calc| !calc.trim().is_empty()) {
            config.level_calc = calc.trim().to_string();
        }
        if let Some(penalty) = root.get("deathpenalty").and_then(Value::as_i64).filter(|penalty| *penalty >= 0) {
            config.death_penalty = penalty;
        }
        if let Some(sum) = root.get("sumteamdeaths").and_then(Value::as_bool) {
            config.sum_team_deaths = sum;
        }
        Ok(config)
    }
}

/// A number of deaths held to the most the game mode counts for a player, where it has
/// such a limit.
fn cap_deaths(max: u32, deaths: u32) -> u32 {
    if max > 0 { deaths.min(max) } else { deaths }
}

/// A number with commas between its thousands.
fn grouped(number: i64) -> String {
    let digits = number.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    if number < 0 { format!("-{out}") } else { out }
}

/// What is saved for an island, in Java's `IslandLevels` layout.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct IslandLevels {
    pub unique_id: String,
    pub level: i64,
    /// Levels taken off: the island's handicap.
    pub initial_level: Option<i64>,
    /// Points the island had when it was made, which do not count.
    pub initial_count: Option<i64>,
    pub points_to_next_level: i64,
    pub total_points: i64,
    /// How many of each block were counted, those at or below sea level left out.
    pub md_count: BTreeMap<String, u64>,
    /// How many of each block were counted at or below sea level.
    pub uw_count: BTreeMap<String, u64>,
    /// True if an admin took the island out of the top ten. The next calculation puts
    /// it back.
    pub hidden_from_top: bool,
    /// Deaths on this island by those now in its team, by player id.
    pub member_deaths: BTreeMap<String, u32>,
    /// Deaths that count against the island but are nobody's now: what was carried over
    /// from the deaths counted for players, and what members who left had.
    pub anonymous_deaths: u64,
    /// Whether the deaths counted for players have been carried over. False in a record
    /// saved before deaths were kept for islands; a new record has nothing to carry.
    pub deaths_migrated: bool,
}

impl IslandLevels {
    /// The record of an island that had none.
    fn new(island_id: &str) -> Self {
        Self { unique_id: island_id.to_string(), deaths_migrated: true, ..Self::default() }
    }

    /// Every death that counts against the island.
    pub fn total_deaths(&self) -> u64 {
        self.member_deaths.values().fold(self.anonymous_deaths, |sum, deaths| sum.saturating_add(u64::from(*deaths)))
    }
}

/// An island being counted.
struct Job {
    island: Island,
    /// Who asked, to be told the answer.
    asker: Option<PlayerId>,
    /// True for the count made when an island is new.
    initial: bool,
    /// The world being counted, and the island's other worlds still to count: its parts
    /// in the nether and the end, where the config counts them and they have been built.
    world: String,
    more_worlds: VecDeque<String>,
    /// True for the count of a part of the island that has just been built in the
    /// nether or the end: what it is made of is added to what does not count.
    new_part: bool,
    /// The chunk rectangles still to count.
    strips: VecDeque<((i32, i32), (i32, i32))>,
    /// Ticks spent waiting for the first of them to load.
    waited: u32,
    /// What has been found so far in this world, and in those before it.
    counted: Counted,
    earlier: Vec<Counted>,
    /// When counting began, in milliseconds.
    started: Option<u64>,
}

/// What a calculation found besides what is saved, for the messages and the report.
struct Outcome {
    /// The level before this calculation.
    previous: i64,
    /// Deaths that count against the island.
    handicap: i64,
    /// The deaths of those in the team, by name.
    deaths: Vec<(String, u32)>,
    /// The deaths that are nobody's now.
    anonymous: u64,
    /// Points gained since the island reached its level.
    points_from_current_level: i64,
    /// What each block came to.
    tally: Tally,
}

pub struct Level {
    config: Reloadable<Config>,
    /// Shared by the game modes, as `blockconfig.yml` is.
    values: Arc<Reloadable<BlockValues>>,
    /// Where `blockconfig.yml` is.
    values_file: PathBuf,
    /// False in a game mode the config turns the addon off for.
    enabled: bool,
    storage: Arc<dyn Storage>,
    levels: Mutex<HashMap<String, IslandLevels>>,
    queue: Mutex<VecDeque<Job>>,
    /// True while a tick is due to carry on with the queue.
    running: Mutex<bool>,
    /// The height of the sea: blocks at or below it are worth `underwater` times as much.
    /// Zero, as in a world without a sea, turns that off.
    sea_height: AtomicI32,
    /// The milliseconds spent on calculations so far, and how many there were.
    timing: Mutex<(u64, u64)>,
    warnings: Vec<String>,
}

impl Level {
    pub fn new(config: Config, values: BlockValues, storage: Arc<dyn Storage>) -> Result<Self, String> {
        let saved = storage::load_all::<IslandLevels>(&*storage, TABLE).map_err(|e| format!("loading {TABLE}: {e}"))?;
        Ok(Self {
            config: Reloadable::new(config),
            values: Arc::new(Reloadable::new(values)),
            values_file: PathBuf::new(),
            enabled: true,
            storage,
            levels: Mutex::new(saved.into_iter().map(|l| (l.unique_id.clone(), l)).collect()),
            queue: Default::default(),
            running: Default::default(),
            sea_height: AtomicI32::new(0),
            timing: Default::default(),
            warnings: Vec::new(),
        })
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub fn values(&self) -> &BlockValues {
        &self.values
    }

    /// An island's level. Zero if it has never been calculated.
    pub fn level_of(&self, island_id: &str) -> i64 {
        self.levels.lock().unwrap().get(island_id).map_or(0, |l| l.level)
    }

    /// What is saved for an island.
    pub fn record(&self, island_id: &str) -> Option<IslandLevels> {
        self.levels.lock().unwrap().get(island_id).cloned()
    }

    /// The height of the sea in the game world. Zero if it has none.
    pub fn sea_height(&self) -> i32 {
        self.sea_height.load(Ordering::Relaxed)
    }

    /// Sets the height of the sea. Blocks at or below it are counted apart from then on,
    /// and are worth the config's `underwater` times their value.
    pub fn set_sea_height(&self, height: i32) {
        self.sea_height.store(height, Ordering::Relaxed);
    }

    /// Seconds one island takes to count: the average so far, as Java works it out.
    pub fn seconds_an_island(&self) -> u64 {
        let (spent, count) = *self.timing.lock().unwrap();
        if spent == 0 || count == 0 { START_DURATION } else { spent / count / 1000 }
    }

    /// The level that `points` come to for an island with `members` in its team: the
    /// config's formula, with the points the island started with taken off first. A
    /// formula that cannot be worked out gives level zero, as in Java.
    fn level_for(&self, points: i64, start: i64, members: usize) -> i64 {
        // Rounded towards zero, as Java's cast to a long does.
        formula::level(&self.config.level_calc, points - start, self.config.level_cost, members).map_or(0, |level| level as i64)
    }

    /// Carries the deaths counted for players over to an island whose record was saved
    /// before deaths were kept for islands, once: the team's deaths with `sumteamdeaths`,
    /// or else the owner's. They become deaths that are nobody's, so the island's level
    /// stays what it was. Java Level's `checkDeathsMigration`.
    fn migrate_deaths<G: GameMode>(&self, bentobox: &BentoBox<G>, island: &Island) {
        let waiting = |levels: &HashMap<String, IslandLevels>| levels.get(&island.unique_id).is_some_and(|record| !record.deaths_migrated);
        if !waiting(&self.levels.lock().unwrap()) {
            return;
        }
        let seed: u64 = if self.config.sum_team_deaths {
            island.team().map(|member| u64::from(bentobox.deaths(member))).sum()
        } else {
            island.owner.as_ref().map_or(0, |owner| u64::from(bentobox.deaths(owner)))
        };
        let record = {
            let mut levels = self.levels.lock().unwrap();
            let Some(record) = levels.get_mut(&island.unique_id).filter(|record| !record.deaths_migrated) else { return };
            record.anonymous_deaths = seed;
            record.deaths_migrated = true;
            record.clone()
        };
        self.save(&record);
    }

    /// Changes the deaths kept for an island and saves them. `change` is given the
    /// record and the most deaths the game mode counts for a player.
    fn change_deaths<G: GameMode>(&self, bentobox: &BentoBox<G>, island: &Island, change: impl FnOnce(&mut IslandLevels, u32)) {
        self.migrate_deaths(bentobox, island);
        let max = bentobox.game_mode.settings().deaths_max;
        let record = {
            let mut levels = self.levels.lock().unwrap();
            let record = levels.entry(island.unique_id.clone()).or_insert_with(|| IslandLevels::new(&island.unique_id));
            change(record, max);
            record.clone()
        };
        self.save(&record);
    }

    /// A death of a member on their island. A player's count stops at the game mode's
    /// `deaths.max`. Java Level's `addDeath`.
    pub fn add_death<G: GameMode>(&self, bentobox: &BentoBox<G>, island: &Island, player: &PlayerId) {
        if bentobox.game_mode.settings().deaths_max == 0 {
            return;
        }
        self.change_deaths(bentobox, island, |record, max| {
            let deaths = record.member_deaths.entry(player.0.clone()).or_default();
            *deaths = deaths.saturating_add(1).min(max);
        });
    }

    /// The deaths of a player who leaves the team stay with the island, as nobody's.
    /// Java Level's `rollDeathsToAnonymous`.
    pub fn roll_deaths_to_anonymous<G: GameMode>(&self, bentobox: &BentoBox<G>, island: &Island, player: &PlayerId) {
        self.change_deaths(bentobox, island, |record, _| {
            let balance = record.member_deaths.remove(&player.0).unwrap_or(0);
            record.anonymous_deaths = record.anonymous_deaths.saturating_add(u64::from(balance));
        });
    }

    /// An admin sets a player's deaths on an island. The deaths that are nobody's go too:
    /// an admin who sets the deaths expects them gone. Java Level's `setDeaths`.
    pub fn set_deaths<G: GameMode>(&self, bentobox: &BentoBox<G>, island: &Island, player: &PlayerId, deaths: u32) {
        self.change_deaths(bentobox, island, |record, max| {
            record.anonymous_deaths = 0;
            match cap_deaths(max, deaths) {
                0 => record.member_deaths.remove(&player.0),
                count => record.member_deaths.insert(player.0.clone(), count),
            };
        });
    }

    /// An admin adds to a player's deaths on an island. Java Level's `addDeaths`.
    pub fn add_deaths<G: GameMode>(&self, bentobox: &BentoBox<G>, island: &Island, player: &PlayerId, amount: u32) {
        if amount == 0 {
            return;
        }
        self.change_deaths(bentobox, island, |record, max| {
            let current = record.member_deaths.get(&player.0).copied().unwrap_or(0);
            record.member_deaths.insert(player.0.clone(), cap_deaths(max, current.saturating_add(amount)));
        });
    }

    /// An admin takes deaths off a player on an island: off the player's own first, and
    /// what is left over off those that are nobody's. Java Level's `removeDeaths`.
    pub fn remove_deaths<G: GameMode>(&self, bentobox: &BentoBox<G>, island: &Island, player: &PlayerId, amount: u32) {
        if amount == 0 {
            return;
        }
        self.change_deaths(bentobox, island, |record, _| {
            let current = record.member_deaths.get(&player.0).copied().unwrap_or(0);
            let from_player = current.min(amount);
            if current > from_player {
                record.member_deaths.insert(player.0.clone(), current - from_player);
            } else {
                record.member_deaths.remove(&player.0);
            }
            record.anonymous_deaths = record.anonymous_deaths.saturating_sub(u64::from(amount - from_player));
        });
    }

    /// The deaths that count against an island: every death on it by someone who was in
    /// its team at the time. Java Level's `getDeathHandicap`.
    pub fn death_handicap<G: GameMode>(&self, bentobox: &BentoBox<G>, island: &Island) -> u64 {
        self.migrate_deaths(bentobox, island);
        self.levels.lock().unwrap().get(&island.unique_id).map_or(0, |record| record.total_deaths().min(i32::MAX as u64))
    }

    /// How many islands are waiting to be counted.
    pub fn queued(&self) -> usize {
        self.queue.lock().unwrap().len()
    }

    /// A level as shown to players: shortened with a unit if the config says so.
    pub fn format(&self, level: i64) -> String {
        if !self.config.shorthand || level.abs() < 1000 {
            return level.to_string();
        }
        let units = ["k", "M", "G", "T"];
        let mut value = level as f64;
        let mut unit = "";
        for u in units {
            if value.abs() < 1000.0 {
                break;
            }
            value /= 1000.0;
            unit = u;
        }
        // As Java's `#.#`: no decimal where it is zero.
        let value = format!("{value:.1}");
        format!("{}{unit}", value.strip_suffix(".0").unwrap_or(&value))
    }

    fn save(&self, record: &IslandLevels) {
        let _ = storage::save(&*self.storage, TABLE, &record.unique_id, record);
    }

    /// The islands with a level above zero, highest first, at most `size` of them.
    pub fn top<G: GameMode>(&self, bentobox: &BentoBox<G>, size: usize) -> Vec<(Island, i64)> {
        let levels: Vec<(String, i64)> =
            self.levels.lock().unwrap().values().filter(|l| l.level > 0 && !l.hidden_from_top).map(|l| (l.unique_id.clone(), l.level)).collect();
        let islands = bentobox.islands.lock().unwrap();
        let mut top: Vec<(Island, i64)> = levels
            .into_iter()
            .filter_map(|(id, level)| islands.get(&id).filter(|i| i.owner.is_some() && i.game_mode == bentobox.game_mode.name()).map(|i| (i.clone(), level)))
            .collect();
        top.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.unique_id.cmp(&b.0.unique_id)));
        top.truncate(size);
        top
    }

    /// Queues an island to be counted. Returns its place in the queue, from 1, or `None`
    /// if it was in the queue already.
    pub fn calculate<G: GameMode, P: Platform>(
        &self,
        bentobox: &Arc<BentoBox<G>>,
        platform: &P,
        island: &Island,
        asker: Option<PlayerId>,
        initial: bool,
    ) -> Option<usize> {
        let place = {
            let mut queue = self.queue.lock().unwrap();
            if queue.iter().any(|job| job.island.unique_id == island.unique_id) {
                return None;
            }
            // As in Java Level, the island's parts in the nether and the end count where
            // the config says so. Here a part is built when a player first goes there.
            let settings = bentobox.game_mode.settings();
            let counted = [(Environment::Nether, self.config.nether), (Environment::TheEnd, self.config.end)];
            let built = |environment: Environment| island.built_in.iter().any(|built| built == environment.id());
            let more_worlds = counted
                .into_iter()
                .filter(|(environment, on)| *on && built(*environment))
                .filter_map(|(environment, _)| settings.world_for(environment))
                .collect();
            queue.push_back(Job {
                island: island.clone(),
                asker,
                initial,
                world: island.world.clone(),
                more_worlds,
                new_part: false,
                strips: Self::strips_of(island),
                waited: 0,
                counted: Counted::default(),
                earlier: Vec::new(),
                started: None,
            });
            queue.len()
        };
        let mut running = self.running.lock().unwrap();
        if !*running {
            *running = true;
            Self::step_later(bentobox, platform);
        }
        Some(place)
    }

    /// An island's protected area, in strips of chunks along x.
    fn strips_of(island: &Island) -> VecDeque<((i32, i32), (i32, i32))> {
        let range = island.protection_range;
        let (min, max) = ((island.center.x - range) >> 4, (island.center.x + range) >> 4);
        let mut strips = VecDeque::new();
        for z in ((island.center.z - range) >> 4)..=((island.center.z + range) >> 4) {
            let mut x = min;
            while x <= max {
                let end = (x + STRIP - 1).min(max);
                strips.push_back(((x, z), (end, z)));
                x = end + 1;
            }
        }
        strips
    }

    /// Counts the part of an island that has just been built in the nether or the end,
    /// so that what it is made of does not count towards the level.
    fn zero_new_part<G: GameMode, P: Platform>(&self, bentobox: &Arc<BentoBox<G>>, platform: &P, island: &Island, world: String) {
        self.queue.lock().unwrap().push_back(Job {
            island: island.clone(),
            asker: None,
            initial: false,
            world,
            more_worlds: VecDeque::new(),
            new_part: true,
            strips: Self::strips_of(island),
            waited: 0,
            counted: Counted::default(),
            earlier: Vec::new(),
            started: None,
        });
        let mut running = self.running.lock().unwrap();
        if !*running {
            *running = true;
            Self::step_later(bentobox, platform);
        }
    }

    fn step_later<G: GameMode, P: Platform>(bentobox: &Arc<BentoBox<G>>, platform: &P) {
        let bentobox = bentobox.clone();
        platform.run_later(
            1,
            Box::new(move |platform: P| {
                Box::pin(async move {
                    if let Some(level) = bentobox.addon::<Level>() {
                        level.step(&bentobox, &platform).await;
                    }
                })
            }),
        );
    }

    /// Carries on with the island at the head of the queue: counts its next strip of
    /// chunks if they have loaded, and finishes it when there are none left.
    async fn step<G: GameMode, P: Platform>(&self, bentobox: &Arc<BentoBox<G>>, platform: &P) {
        let job = self.queue.lock().unwrap().pop_front();
        if let Some(mut job) = job {
            job.started.get_or_insert_with(|| platform.now_ms());
            let mut failed = None;
            match (platform.world(&job.world), job.strips.front().copied()) {
                (None, _) => failed = Some("island.level.time-out"),
                (Some(_), None) => {}
                (Some(world), Some((min, max))) => {
                    if job.waited == 0 {
                        world.request_chunks(min, max);
                    }
                    if world.chunks_loaded(min, max) {
                        // Only the part of these chunks inside the protected area.
                        let (center, range) = (job.island.center, job.island.protection_range);
                        let from = ((min.0 << 4).max(center.x - range), (min.1 << 4).max(center.z - range));
                        let to = (((max.0 << 4) + 15).min(center.x + range - 1), ((max.1 << 4) + 15).min(center.z + range - 1));
                        // Where there is a sea, what is at or below it is counted apart.
                        // The game mode's sea, unless a height was set here.
                        let sea = match self.sea_height() {
                            0 => bentobox.game_mode.settings().sea_height,
                            set => set,
                        };
                        let mut below = if sea > 0 {
                            world.count_blocks_in(BlockPos::new(from.0, WORLD_BOTTOM, from.1), BlockPos::new(to.0, sea, to.1))
                        } else {
                            HashMap::new()
                        };
                        for (block, count) in world.count_blocks(from, to) {
                            // Kept without `minecraft:`, as the block values are.
                            let under = below.remove(&block).unwrap_or(0).min(count);
                            let name = block.trim_start_matches("minecraft:");
                            if under > 0 {
                                *job.counted.underwater.entry(name.to_string()).or_default() += under;
                            }
                            if count > under {
                                *job.counted.regular.entry(name.to_string()).or_default() += count - under;
                            }
                        }
                        world.release_chunks(min, max);
                        job.strips.pop_front();
                        job.waited = 0;
                    } else {
                        job.waited += 1;
                        if job.waited > MAX_WAIT_TICKS {
                            world.release_chunks(min, max);
                            failed = Some("island.level.time-out");
                        }
                    }
                }
            }
            if let Some(key) = failed {
                if let Some(asker) = job.asker.as_ref().and_then(|id| platform.player(id)) {
                    bentobox.tell(&asker, key, &[]);
                }
            } else if job.strips.is_empty() {
                match job.more_worlds.pop_front() {
                    // On to the island's part in the next world.
                    Some(world) => {
                        let world = std::mem::replace(&mut job.world, world);
                        job.earlier.push(Counted { world, ..std::mem::take(&mut job.counted) });
                        job.strips = Self::strips_of(&job.island);
                        self.queue.lock().unwrap().push_front(job);
                    }
                    None => self.finish(bentobox, platform, job),
                }
            } else {
                self.queue.lock().unwrap().push_front(job);
            }
        }
        let mut running = self.running.lock().unwrap();
        *running = !self.queue.lock().unwrap().is_empty();
        if *running {
            Self::step_later(bentobox, platform);
        }
    }

    /// Turns a finished count into a level, saves it and tells whoever asked.
    fn finish<G: GameMode, P: Platform>(&self, bentobox: &Arc<BentoBox<G>>, platform: &P, job: Job) {
        if let Some(started) = job.started {
            let mut timing = self.timing.lock().unwrap();
            *timing = (timing.0 + platform.now_ms().saturating_sub(started), timing.1 + 1);
        }
        // Blocks under the sea are worth more or less than the rest; the fraction left
        // over is dropped, as in Java.
        let mut found = job.earlier;
        found.push(Counted { world: job.world, ..job.counted });
        let tally = self.values.tally(&bentobox.game_mode.settings().world_name, &found);
        let points = total(&tally.regular).saturating_add((total(&tally.underwater) as f64 * self.config.underwater) as i64);
        if job.new_part {
            // Only what the new part is made of was counted: it is added to what the
            // island started with, and the level is left for the next calculation.
            let mut levels = self.levels.lock().unwrap();
            let record = levels.entry(job.island.unique_id.clone()).or_insert_with(|| IslandLevels::new(&job.island.unique_id));
            record.initial_count = Some(record.initial_count.unwrap_or(0).saturating_add(points));
            let record = record.clone();
            drop(levels);
            self.save(&record);
            return;
        }
        let (cost, members) = (self.config.level_cost, job.island.team().count());
        let handicap = i64::try_from(self.death_handicap(&**bentobox, &job.island)).unwrap_or(i64::MAX);
        let (member_deaths, anonymous) =
            self.levels.lock().unwrap().get(&job.island.unique_id).map(|record| (record.member_deaths.clone(), record.anonymous_deaths)).unwrap_or_default();
        let deaths: Vec<(String, u32)> = member_deaths.into_iter().map(|(player, deaths)| (bentobox.name_of(&PlayerId(player)), deaths)).collect();
        let previous = self.levels.lock().unwrap().get(&job.island.unique_id).map_or(0, |record| record.level);
        let (record, points_from_current_level) = {
            let mut levels = self.levels.lock().unwrap();
            let record = levels.entry(job.island.unique_id.clone()).or_insert_with(|| IslandLevels::new(&job.island.unique_id));
            record.unique_id = job.island.unique_id.clone();
            record.md_count.clear();
            record.uw_count.clear();
            for part in found {
                for (block, count) in part.regular {
                    *record.md_count.entry(block).or_default() += count;
                }
                for (block, count) in part.underwater {
                    *record.uw_count.entry(block).or_default() += count;
                }
            }
            record.total_points = points;
            if job.initial {
                record.initial_count = Some(points);
            }
            let start = if self.config.zero_new_island_levels { record.initial_count.unwrap_or(0) } else { 0 };
            // Each death takes points off before the level is worked out.
            let net = points.saturating_sub(handicap.saturating_mul(self.config.death_penalty));
            let level = self.level_for(net, start, members);
            record.level = level - record.initial_level.unwrap_or(0);
            // The fewest points that make the next level, and the fewest that made this
            // one: looked for rather than worked out, because the formula may be anything.
            let (mut lo, mut hi) = (net + 1, net.saturating_add(MAX_AMOUNT));
            while lo < hi {
                let mid = lo + (hi - lo) / 2;
                if self.level_for(mid, start, members) > level { hi = mid } else { lo = mid + 1 }
            }
            record.points_to_next_level = lo - net;
            let (mut lo, mut hi) = (start.max(net.saturating_sub(MAX_AMOUNT)), net);
            while lo < hi {
                let mid = lo + (hi - lo) / 2;
                if self.level_for(mid, start, members) >= level { hi = mid } else { lo = mid + 1 }
            }
            record.hidden_from_top = false;
            (record.clone(), (net - lo).max(0))
        };
        self.save(&record);
        if job.initial {
            return;
        }
        let outcome = Outcome { previous, handicap, deaths, anonymous, points_from_current_level, tally };
        // The one who asked gets the progress too; the rest of the team just the level.
        let level = self.format(record.level);
        if job.asker.is_none() && self.config.log_report_to_console {
            // Asked for from the console: the whole count, as Java Level logs it.
            for line in self.report(bentobox.game_mode.settings(), &job.island, &record, &outcome) {
                platform.log(false, &line);
            }
        }
        // An admin who asked about somebody else's island is told as well.
        let mut told: Vec<&PlayerId> = job.island.team().collect();
        told.extend(job.asker.as_ref().filter(|asker| !job.island.is_team_member(asker)));
        for member in told {
            let Some(player) = platform.player(member) else { continue };
            bentobox.tell(&player, "island.level.island-level-is", &[("level", &level)]);
            if job.asker.as_ref() == Some(member) {
                if self.config.death_penalty != 0 {
                    bentobox.tell(&player, "island.level.deaths", &[("number", &outcome.handicap.to_string())]);
                }
                // The size of this level: what was gained in it and what is left of it.
                let mut interval = outcome.points_from_current_level + record.points_to_next_level;
                if interval <= 0 {
                    interval = cost;
                }
                bentobox.tell(
                    &player,
                    "island.level.required-points-to-next-level",
                    &[
                        ("points", &record.points_to_next_level.to_string()),
                        ("progress", &outcome.points_from_current_level.to_string()),
                        ("levelcost", &interval.to_string()),
                    ],
                );
            }
        }
    }

    /// The lines of one part of the report: the blocks worth something, the most numerous
    /// first, with what they came to.
    fn report_blocks(&self, main: &str, points: &Points) -> Vec<String> {
        let mut worth: Vec<(&str, u64, i64, i64)> = Vec::new();
        for (block, (count, points)) in points {
            let value = self.values.value_in(main, main, block).unwrap_or(0);
            if value != 0 || *points != 0 {
                worth.push((block, *count, value, *points));
            }
        }
        worth.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        let total: u64 = worth.iter().map(|(_, count, ..)| count).sum();
        let mut lines = Vec::new();
        let mut subtotal = 0i64;
        for (block, count, value, points) in worth {
            let count = i64::try_from(count).unwrap_or(i64::MAX);
            subtotal = subtotal.saturating_add(points);
            if value.saturating_mul(count) == points {
                lines.push(format!("{}: {} blocks x {value} = {points}", pretty(block), grouped(count)));
            } else {
                // Some of them are in a world with a value of its own, e.g. the nether.
                lines.push(format!("{}: {} blocks = {points} (value varies by world)", pretty(block), grouped(count)));
            }
        }
        lines.insert(0, grouped(i64::try_from(total).unwrap_or(i64::MAX)));
        lines.push(format!("Subtotal = {subtotal}"));
        lines.push(LINE_BREAK.to_string());
        lines
    }

    /// What was counted on an island and what it came to, line by line, in the form of
    /// Java Level's console report.
    fn report(&self, settings: &WorldSettings, island: &Island, record: &IslandLevels, outcome: &Outcome) -> Vec<String> {
        let (center, cost) = (island.center, self.config.level_cost);
        let mut lines = vec![
            format!("Level Log for island in {} at {},{},{}", settings.friendly_name, center.x, center.y, center.z),
            format!("Island owner UUID = {}", island.owner.as_ref().map_or("none", |owner| owner.0.as_str())),
            format!("Total block value count = {}", grouped(record.total_points)),
            format!("Formula to calculate island level: {}", self.config.level_calc),
            format!("Level cost = {cost}"),
            format!("Island members = {}", island.team().count()),
            format!("Deaths handicap = {}", outcome.handicap),
        ];
        for (name, deaths) in &outcome.deaths {
            lines.push(format!("  Deaths by {name} = {deaths}"));
        }
        if outcome.anonymous > 0 {
            lines.push(format!("  Deaths by former members or migrated from pre-island tracking = {}", outcome.anonymous));
        }
        if self.config.zero_new_island_levels {
            lines.push(format!("Initial island count = {}", -record.initial_count.unwrap_or(0)));
        }
        if let Some(handicap) = record.initial_level.filter(|handicap| *handicap != 0) {
            lines.push(format!("Level handicap = {}", -handicap));
        }
        lines.push(format!("Previous level = {}", outcome.previous));
        lines.push(format!("New level = {}", record.level));
        lines.push(LINE_BREAK.to_string());

        let under = |block: &str| record.uw_count.get(block).copied().unwrap_or(0);
        if !record.uw_count.is_empty() {
            // Java prints the multiplier as a decimal, e.g. x2.0.
            lines.push(format!("Underwater block count (Multiplier = x{:?}) value", self.config.underwater));
            let mut blocks = self.report_blocks(&settings.world_name, &outcome.tally.underwater);
            lines.push(format!("Total number of underwater blocks = {}", blocks.remove(0)));
            lines.extend(blocks);
        }
        lines.push("Regular block count".to_string());
        let mut blocks = self.report_blocks(&settings.world_name, &outcome.tally.regular);
        lines.push(format!("Total number of blocks = {}", blocks.remove(0)));
        lines.extend(blocks);

        // Blocks over their limit, wherever they are.
        let mut over: Vec<(&str, u64, u64)> = Vec::new();
        let names: std::collections::BTreeSet<&str> = record.md_count.keys().chain(record.uw_count.keys()).map(|block| block.as_str()).collect();
        for block in names {
            let block = block.trim_start_matches("minecraft:");
            let Some(limit) = self.values.limit(block) else { continue };
            let found = under(block) + record.md_count.get(block).copied().unwrap_or(0);
            if found > limit && self.values.value_in(&settings.world_name, &settings.world_name, block).is_some_and(|value| value != 0) {
                over.push((block, found - limit, limit));
            }
        }
        let excess: u64 = over.iter().map(|(_, excess, _)| excess).sum();
        lines.push(format!("Blocks not counted because they exceeded limits: {}", grouped(i64::try_from(excess).unwrap_or(i64::MAX))));
        for (block, excess, limit) in over {
            lines.push(format!("{}: {} blocks (max {limit})", pretty(block), grouped(i64::try_from(excess).unwrap_or(i64::MAX))));
        }
        lines.push(LINE_BREAK.to_string());
        lines
    }

    /// The place an island's level gives it among all islands, from 1.
    fn rank<G: GameMode>(&self, bentobox: &BentoBox<G>, level: i64) -> usize {
        self.top(bentobox, usize::MAX).iter().filter(|(_, other)| *other > level).count() + 1
    }

    /// The top ten panel, laid out by the `top_panel` template. Its button types are
    /// `TOP` (the island at the place `index` names), `VIEW` (the viewer's own island) and
    /// `PERIOD` (only the all-time view exists so far).
    fn top_panel<G: GameMode>(&self, bentobox: &BentoBox<G>, language: &str, viewer: &PlayerId) -> Panel {
        let tr = |key: &str, vars: &[(&str, &str)]| bentobox.tr(language, &format!("level.gui.{key}"), vars);
        let top = self.top(bentobox, 10);
        let view = tr("views.all-time", &[]);
        // An island's head, with its place and level.
        let head = |island: &Island, place: usize, level: i64| {
            let owner = island.owner.as_ref().map(|o| bentobox.name_of(o)).unwrap_or_else(|| tr("buttons.island.unknown", &[]));
            let name = island.name.clone().unwrap_or_else(|| tr("buttons.island.owners-island", &[("player", &owner)]));
            let mut members = String::new();
            let others: Vec<&PlayerId> = island.team().filter(|m| island.owner.as_ref() != Some(*m)).collect();
            if !others.is_empty() {
                members = tr("buttons.island.members-title", &[]);
                for member in others {
                    members.push('\n');
                    members.push_str(&tr("buttons.island.member", &[("player", &bentobox.name_of(member))]));
                }
            }
            Button::new("minecraft:player_head", &tr("buttons.island.name", &[("name", &name)]))
                .var("name", &name)
                .var("owner", &tr("buttons.island.owner", &[("player", &owner)]))
                .var("members", &members)
                .var("place", &tr("buttons.island.place", &[("number", &place.to_string())]))
                .var("level", &tr("buttons.island.level", &[("number", &self.format(level))]))
        };
        // The place of the last TOP button asked for, for the fallback shown in its stead.
        let mut place = 0;
        bentobox.build_panel("top_panel", &Self::panel_name("top"), "", language, &[("view", &view)], |button, nth| match button.kind().as_str() {
            "PERIOD" if button.data("view") == Some("ALL_TIME") => {
                Some(Button::new("minecraft:nether_star", &view).var("view", &view).var("period", "").glowing(true))
            }
            "TOP" => {
                place = button.data("index").and_then(|i| i.parse().ok()).unwrap_or(nth + 1);
                let (island, level) = top.get(place.checked_sub(1)?)?;
                let head = head(island, place, *level);
                // With the Warps addon, a click goes to the owner's warp sign.
                let has_warp = bentobox.request("has-warp", island).as_deref() == Some("true");
                let owner = island.owner.as_ref().filter(|_| has_warp).map(|owner| bentobox.name_of(owner));
                Some(match owner {
                    Some(owner) => head.without("VISIT").id(&format!("warp:{owner}")),
                    None => head,
                })
            }
            // The viewer's own island, whatever its place: a click shows its blocks.
            "VIEW" => {
                let island = bentobox.own_island(viewer).ok().filter(|island| island.owner.is_some())?;
                let level = self.level_of(&island.unique_id);
                Some(head(&island, self.rank(bentobox, level), level).id("detail"))
            }
            // The fallback of a place nobody holds.
            "" => Some(Button::new("minecraft:lime_stained_glass_pane", " ").var("name", &place.to_string())),
            _ => None,
        })
    }
}

impl Level {
    /// The values all game modes use that read this file, which are now `values`.
    fn share(file: &Path, values: &BlockValues) -> Arc<Reloadable<BlockValues>> {
        static ALL: Mutex<BTreeMap<PathBuf, Arc<Reloadable<BlockValues>>>> = Mutex::new(BTreeMap::new());
        let mut all = ALL.lock().unwrap();
        let shared = all.entry(file.to_path_buf()).or_insert_with(|| Arc::new(Reloadable::new(values.clone())));
        if ***shared != *values {
            shared.set(values.clone());
        }
        shared.clone()
    }

    /// Sets what a block is worth in `blockconfig.yml` and from the next count on.
    fn set_value(&self, block: &str, value: i64, world: Option<&str>) -> Result<(), String> {
        let yaml = std::fs::read_to_string(&self.values_file).map_err(|e| e.to_string())?;
        // From the file, which may have been edited since it was read.
        let mut values = BlockValues { known: self.values.known.clone(), ..BlockValues::parse(&yaml)? };
        let mut yaml = values.set(block, value, world, &yaml).ok_or("its layout is not one this command can change: edit it by hand")?;
        if let Some(added) = values.add_missing(&self.values.known, &yaml) {
            yaml = added;
        }
        std::fs::write(&self.values_file, yaml).map_err(|e| e.to_string())?;
        self.values.set(values);
        Ok(())
    }

    /// The addon's files, from the data folder where there is one, with what was wrong
    /// in them.
    fn read(env: &Env) -> Result<(Config, BlockValues, Vec<String>), String> {
        let dir = env.data_dir.join("level");
        // Each file is written on first run and read from the data folder afterwards.
        let read = |name: &str, shipped: &str| {
            if !env.data_dir.is_dir() {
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
        let mut config = Config::parse(&read("config.yml", CONFIG)).unwrap_or_else(|e| {
            warnings.push(format!("{e}; using the default settings"));
            Config::default()
        });
        // A formula that cannot be worked out would make every island level zero.
        if let Err(e) = formula::level(&config.level_calc, 1000, config.level_cost, 1) {
            warnings.push(format!("config.yml: level-calc '{}': {e}; using '{}'", config.level_calc, formula::DEFAULT));
            config.level_calc = formula::DEFAULT.to_string();
        }
        let yaml = read("blockconfig.yml", BLOCK_CONFIG);
        let mut values = match BlockValues::parse(&yaml) {
            Ok(values) => values,
            Err(e) => {
                warnings.push(format!("{e}; using the built-in block values"));
                BlockValues::parse(BLOCK_CONFIG)?
            }
        };
        // A file that could not be read is left for its owner to mend.
        if let Some(yaml) = values.add_missing(&env.blocks, &yaml)
            && env.data_dir.is_dir()
            && let Err(e) = std::fs::write(dir.join("blockconfig.yml"), yaml)
        {
            warnings.push(format!("blockconfig.yml: the blocks it misses could not be added: {e}"));
        }
        Ok((config, values, warnings))
    }
}

impl Addon for Level {
    const NAME: &str = "Level";

    fn load<G: GameMode>(env: &Env, game_mode: &G) -> Result<Self, String> {
        let (config, values, warnings) = Self::read(env)?;
        let enabled = !config.disabled_game_modes.iter().any(|name| name.eq_ignore_ascii_case(game_mode.name()));
        let values_file = env.data_dir.join("level").join("blockconfig.yml");
        let shared = Self::share(&values_file, &values);
        Ok(Self { enabled, warnings, values: shared, values_file, ..Self::new(config, values, env.storage.clone())? })
    }

    fn reload(&self, env: &Env) -> Result<(), String> {
        let (config, values, warnings) = Self::read(env)?;
        if let Some(problem) = warnings.first() {
            return Err(problem.clone());
        }
        self.config.set(config);
        self.values.set(values);
        Ok(())
    }

    fn commands(&self, root: Root) -> Vec<CommandSpec> {
        if !self.enabled {
            return Vec::new();
        }
        match root {
            Root::Player => vec![
                CommandSpec::addon("level", "island.level", false, "Level:level", "island.level").completing(&[Completes::Players]),
                CommandSpec::addon("top", "island.top", true, "Level:top", "island.top"),
                CommandSpec::addon("value", "island.value", true, "Level:value", "level.commands.value").completing(&[Completes::GameMode]),
                CommandSpec::addon("detail", "island.detail", true, "Level:detail", "island.detail"),
            ],
            Root::Admin => vec![
                CommandSpec::addon("level", "admin.level", false, "Level:admin-level", "admin.level").completing(&[Completes::Players]).with(vec![
                    CommandSpec::addon("sethandicap", "admin.level.sethandicap", false, "Level:sethandicap", "admin.level.sethandicap")
                        .completing(&[Completes::Players]),
                    CommandSpec::addon("setvalue", "admin.level.setvalue", false, "Level:setvalue", "admin.level.setvalue").completing(&[
                        Completes::GameMode,
                        Completes::Nothing,
                        Completes::GameMode,
                    ]),
                ]),
                CommandSpec::addon("levelstatus", "admin.levelstatus", false, "Level:status", "admin.levelstatus"),
                CommandSpec::addon("stats", "admin.stats", false, "Level:stats", "admin.stats"),
                CommandSpec::addon("top", "admin.top", false, "Level:admin-top", "admin.top").with(vec![
                    CommandSpec::addon("remove", "admin.top.remove", false, "Level:top-remove", "admin.top.remove").completing(&[Completes::Players]),
                ]),
            ],
        }
    }

    async fn command<G: GameMode, P: Platform, U: PlayerHandle>(
        &self,
        name: &str,
        bentobox: &Arc<BentoBox<G>>,
        call: &CommandCall<'_, P, U>,
    ) -> Result<(), Fail> {
        let tell = |key: &str, vars: &[(&str, &str)]| bentobox.tell(call.user, key, vars);
        let level_is = |island: &Island| tell("island.level.island-level-is", &[("level", &self.format(self.level_of(&island.unique_id)))]);
        // What Java says when a count is queued: `place` is the island's place in the queue.
        let queued = |place: usize| {
            tell("island.level.calculating", &[]);
            tell("island.level.estimated-wait", &[("number", &(self.seconds_an_island() * place as u64).to_string())]);
            if place > 1 {
                tell("island.level.in-queue", &[("number", &place.to_string())]);
            }
        };
        match (name, call.args) {
            // Counts the player's own island. Naming another player shows what their island was
            // last worked out to be, except to ops and those who may use the admin level
            // command: for them it is counted. They do not wait between counts either.
            ("level", [] | [_]) => {
                let admin = call.skips_cooldowns || call.user.has_permission(&bentobox.permission_node("admin.level")).await;
                let asker = call.user.is_player().then(|| call.user.id());
                let island = match (call.args, &asker) {
                    ([player, ..], _) => bentobox.island_of_named(player)?,
                    ([], Some(id)) => bentobox.own_island(id)?,
                    ([], None) => return Err(Fail::key("general.errors.use-in-game", &[])),
                };
                let own = asker.as_ref().is_some_and(|id| call.args.is_empty() || island.owner.as_ref() == Some(id));
                if !admin && !own {
                    level_is(&island);
                    return Ok(());
                }
                let now = call.platform.now_ms();
                let waits = asker.as_ref().filter(|_| !admin);
                if let Some(left) = waits.and_then(|id| bentobox.cooldown_left(now, COOLDOWN, &id.0, None)) {
                    return Err(Fail::key("island.level.cooldown", &[("time", &left.to_string())]));
                }
                match self.calculate(bentobox, call.platform, &island, asker.clone(), false) {
                    Some(place) => {
                        if let Some(id) = &asker {
                            bentobox.set_cooldown(now, COOLDOWN, &id.0, None, self.config.level_wait);
                        }
                        queued(place);
                    }
                    None => tell("island.level.in-progress", &[]),
                }
                Ok(())
            }
            ("top", []) => {
                if let Some(player) = call.platform.player(&call.user.id()) {
                    let panel = self.top_panel(bentobox, &player.locale(), &player.id());
                    bentobox.open_panel(call.platform, &player, panel).await;
                }
                Ok(())
            }
            ("value", []) => {
                if let Some(player) = call.platform.player(&call.user.id()) {
                    self.open_values(bentobox, call.platform, &player, "").await;
                }
                Ok(())
            }
            // What a block is worth: the one named, or the one in the player's hand.
            ("value", [named]) => {
                let hand = bentobox.tr(&call.user.locale(), "island.donate.hand.keyword", &[]);
                let in_hand = named.eq_ignore_ascii_case("hand") || named.eq_ignore_ascii_case(bentobox_core::text::to_plain(&hand).trim());
                let block = if in_hand {
                    call.user.held_item().await.ok_or_else(|| Fail::key("level.conversations.empty-hand", &[]))?
                } else {
                    named.to_ascii_lowercase()
                };
                let block = block.trim_start_matches("minecraft:");
                let main = &bentobox.game_mode.settings().world_name;
                let Some(value) = self.values.value_in(main, main, block) else {
                    // Blocks without an item all have a value, so this is an item or nothing.
                    if !call.platform.item_exists(&format!("minecraft:{block}")).await {
                        return Err(Fail::key("level.conversations.unknown-item", &[("material", named)]));
                    }
                    return Err(Fail::key("level.conversations.no-value", &[]));
                };
                let name = pretty(block);
                tell("level.conversations.value", &[("material", &name), ("value", &value.to_string())]);
                if self.config.underwater != 1.0 {
                    let below = (value as f64 * self.config.underwater).to_string();
                    tell("level.conversations.value-underwater", &[("material", &name), ("value", &below)]);
                }
                let record = bentobox.own_island(&call.user.id()).ok().and_then(|island| self.record(&island.unique_id)).unwrap_or_default();
                let count = record.md_count.get(block).unwrap_or(&0) + record.uw_count.get(block).unwrap_or(&0);
                tell("level.conversations.you-have", &[("number", &count.to_string())]);
                if let Some(limit) = self.values.limit(block) {
                    tell("level.conversations.you-can-place", &[("number", &limit.to_string())]);
                }
                Ok(())
            }
            ("detail", []) => match call.platform.player(&call.user.id()) {
                Some(player) => self.open_detail(bentobox, call.platform, &player, "").await,
                None => Ok(()),
            },
            // An admin counts a player's island and is told the answer.
            ("admin-level", [player]) => {
                let island = bentobox.island_of_named(player)?;
                let asker = call.user.is_player().then(|| call.user.id());
                match self.calculate(bentobox, call.platform, &island, asker, false) {
                    Some(place) => queued(place),
                    None => {
                        tell("island.level.calculating", &[]);
                        tell("island.level.in-progress", &[]);
                    }
                }
                Ok(())
            }
            ("sethandicap", [player, change]) => {
                let island = bentobox.island_of_named(player)?;
                let amount: i64 = change.trim_start_matches('+').parse().map_err(|_| Fail::key("admin.level.sethandicap.invalid-level", &[]))?;
                let relative = change.starts_with(['+', '-']);
                let (old, new) = {
                    let mut levels = self.levels.lock().unwrap();
                    let record = levels.entry(island.unique_id.clone()).or_insert_with(|| IslandLevels::new(&island.unique_id));
                    record.unique_id = island.unique_id.clone();
                    let old = record.initial_level.unwrap_or(0);
                    let new = if relative { old + amount } else { amount };
                    record.initial_level = Some(new);
                    record.level += old - new;
                    self.save(record);
                    (old, new)
                };
                tell("admin.level.sethandicap.changed", &[("number", &old.to_string()), ("new_number", &new.to_string())]);
                Ok(())
            }
            ("setvalue", [named, value] | [named, value, _]) => {
                let refused = |key: &str, vars: &[(&str, &str)]| Fail::key(&format!("admin.level.setvalue.{key}"), vars);
                let block = named.to_ascii_lowercase();
                let block = block.trim_start_matches("minecraft:");
                if self.values.known.binary_search_by(|known| known.as_str().cmp(block)).is_err() && !self.values.values.contains_key(block) {
                    return Err(refused("unknown-block", &[("block", named)]));
                }
                let value: i32 = value.parse().map_err(|_| refused("invalid-value", &[]))?;
                let settings = bentobox.game_mode.settings();
                let world = match call.args.get(2) {
                    None => None,
                    Some(name) => {
                        let found = settings.all_worlds().into_iter().find(|world| world.eq_ignore_ascii_case(name));
                        Some(found.ok_or_else(|| refused("unknown-world", &[("name", name)]))?)
                    }
                };
                let number = value.to_string();
                let tr = |key: &str, vars: &[(&str, &str)]| bentobox.tr(&call.user.locale(), &format!("admin.level.setvalue.{key}"), vars);
                let mut prompt = Vec::new();
                match &world {
                    None => {
                        prompt.push(tr("confirm-all", &[("block", block), ("number", &number)]));
                        let own = self.values.worlds_with(block);
                        if !own.is_empty() {
                            prompt.push(tr("confirm-removes", &[("worlds", &own.join(", "))]));
                        }
                    }
                    Some(world) => {
                        prompt.push(tr("confirm-world", &[("block", block), ("number", &number), ("name", world)]));
                        prompt.push(tr(if *world == settings.world_name { "overworld-note" } else { "dimension-note" }, &[]));
                    }
                }
                prompt.push(tr("next-calculation", &[]));
                bentobox.ask_confirmation_saying(call, prompt)?;
                if let Err(e) = self.set_value(block, value.into(), world.as_deref()) {
                    call.platform.log(true, &format!("Level: could not change blockconfig.yml: {e}"));
                    return Err(refused("not-saved", &[]));
                }
                tell("admin.level.setvalue.changed", &[("block", block), ("number", &number)]);
                Ok(())
            }
            ("status", []) => {
                tell("admin.levelstatus.islands-in-queue", &[("number", &self.queued().to_string())]);
                Ok(())
            }
            // The spread of island levels, as Java's `admin stats` shows it.
            ("stats", []) => {
                tell("admin.stats.title", &[]);
                let mut levels: Vec<i64> = self.top(bentobox, usize::MAX).into_iter().map(|(_, level)| level).collect();
                levels.sort_unstable();
                let (Some(lowest), Some(highest)) = (levels.first().copied(), levels.last().copied()) else {
                    tell("admin.stats.no-data", &[]);
                    return Ok(());
                };
                tell("admin.stats.world", &[("name", &bentobox.game_mode.settings().world_name)]);
                let average = levels.iter().sum::<i64>() as f64 / levels.len() as f64;
                let mut frequency: BTreeMap<i64, usize> = BTreeMap::new();
                let mut ranges: BTreeMap<i64, usize> = BTreeMap::new();
                for level in &levels {
                    *frequency.entry(*level).or_default() += 1;
                    *ranges.entry(level.div_euclid(100) * 100).or_default() += 1;
                }
                // The commonest level; the lowest of them if several are as common.
                let mode = frequency.iter().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0))).map_or(lowest, |(level, _)| *level);
                let number = |key: &str, number: String| tell(&format!("admin.stats.{key}"), &[("number", &number)]);
                number("average-level", format!("{average:?}"));
                number("median-level", levels[levels.len() / 2].to_string());
                number("mode-level", mode.to_string());
                number("highest-level", highest.to_string());
                number("lowest-level", lowest.to_string());
                tell("admin.stats.distribution", &[]);
                let islands = bentobox.tr(&call.user.locale(), "admin.stats.islands", &[]);
                for (start, count) in ranges {
                    call.user.send_message(&format!("{start}-{}: {count} {islands}", start + 99));
                }
                Ok(())
            }
            ("admin-top", []) => {
                tell("island.top.gui-title", &[]);
                for (rank, (island, level)) in self.top(bentobox, 10).iter().enumerate() {
                    let name = island.owner.as_ref().map(|o| bentobox.name_of(o)).unwrap_or_default();
                    tell("admin.top.display", &[("rank", &(rank + 1).to_string()), ("name", &name), ("level", &self.format(*level))]);
                }
                Ok(())
            }
            ("top-remove", [player]) => {
                let island = bentobox.island_of_named(player)?;
                if let Some(record) = self.levels.lock().unwrap().get_mut(&island.unique_id) {
                    record.hidden_from_top = true;
                    self.save(record);
                }
                tell("general.success", &[]);
                Ok(())
            }
            _ => Err(Fail::Usage),
        }
    }

    fn complete<G: GameMode>(&self, bentobox: &BentoBox<G>, name: &str, index: usize) -> Vec<String> {
        match (name, index) {
            ("value", 0) => {}
            ("setvalue", 0) => return self.values.known.clone(),
            ("setvalue", 2) => return bentobox.game_mode.settings().all_worlds(),
            _ => return Vec::new(),
        }
        let hand = bentobox.tr(bentobox_core::locale::DEFAULT_LANGUAGE, "island.donate.hand.keyword", &[]);
        std::iter::once(bentobox_core::text::to_plain(&hand).trim().to_string()).chain(self.values.known.iter().cloned()).collect()
    }

    fn locales(&self) -> Vec<(&'static str, &'static str)> {
        let files = LOCALES.files().filter(|f| f.path().extension().is_some_and(|e| e == "yml"));
        files.filter_map(|f| Some((f.path().file_stem()?.to_str()?, f.contents_utf8()?))).collect()
    }

    fn panels(&self) -> Vec<(&'static str, &'static str)> {
        vec![
            ("top_panel", include_str!("../panels/top_panel.yml")),
            ("value_panel", include_str!("../panels/value_panel.yml")),
            ("detail_panel", include_str!("../panels/detail_panel.yml")),
        ]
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
        if self.blocks_panel_click(bentobox, platform, player, panel, id, click).await {
            return;
        }
        if id == "detail" {
            if let Err(Fail::Key(key, _)) = self.open_detail(bentobox, platform, player, "").await {
                platform.close_panel(player).await;
                bentobox.tell(player, &key, &[]);
            }
            return;
        }
        // The top ten's heads: the Warps addon's warp command does the work.
        if let (Some(owner), Click::Left) = (id.strip_prefix("warp:"), click) {
            platform.close_panel(player).await;
            bentobox.command(platform, player, Root::Player, &["warp", owner]).await;
        }
    }

    fn on_island_created<G: GameMode, P: Platform>(&self, bentobox: &Arc<BentoBox<G>>, platform: &P, island: &Island) {
        // What a new island is made of does not count towards its level.
        if self.enabled && self.config.zero_new_island_levels {
            self.calculate(bentobox, platform, island, None, true);
        }
    }

    fn on_island_part_built<G: GameMode, P: Platform>(&self, bentobox: &Arc<BentoBox<G>>, platform: &P, island: &Island, environment: Environment) {
        let counted = match environment {
            Environment::Normal => false,
            Environment::Nether => self.config.nether,
            Environment::TheEnd => self.config.end,
        };
        // Nor does what its part in the nether or the end is made of, where that counts.
        if self.enabled
            && self.config.zero_new_island_levels
            && counted
            && let Some(world) = bentobox.game_mode.settings().world_for(environment)
        {
            self.zero_new_part(bentobox, platform, island, world);
        }
    }

    /// A death counts against an island only if it happens in that island's space and
    /// the player is in its team; deaths anywhere else are left out.
    fn on_player_death<G: GameMode>(&self, bentobox: &BentoBox<G>, world: &str, pos: BlockPos, player: &PlayerId) {
        if !self.enabled {
            return;
        }
        if let Some(island) = bentobox.island_at(world, pos).filter(|island| island.is_team_member(player)) {
            self.add_death(bentobox, &island, player);
        }
    }

    fn on_team_left<G: GameMode>(&self, bentobox: &BentoBox<G>, island: &Island, player: &PlayerId) {
        if self.enabled {
            self.roll_deaths_to_anonymous(bentobox, island, player);
        }
    }

    /// The admin deaths commands change the deaths on the player's island too.
    fn on_deaths_changed<G: GameMode>(&self, bentobox: &BentoBox<G>, player: &PlayerId, change: RangeChange, amount: u32) {
        if !self.enabled {
            return;
        }
        let island = bentobox.islands.lock().unwrap().island_of(bentobox.game_mode.name(), player).cloned();
        let Some(island) = island else { return };
        match change {
            RangeChange::Set => self.set_deaths(bentobox, &island, player, amount),
            RangeChange::Reset => self.set_deaths(bentobox, &island, player, 0),
            RangeChange::Add => self.add_deaths(bentobox, &island, player, amount),
            RangeChange::Remove => self.remove_deaths(bentobox, &island, player, amount),
        }
    }

    fn on_island_removed<G: GameMode>(&self, _bentobox: &BentoBox<G>, island: &Island) {
        self.queue.lock().unwrap().retain(|job| job.island.unique_id != island.unique_id);
        if self.levels.lock().unwrap().remove(&island.unique_id).is_some() {
            let _ = self.storage.delete(TABLE, &island.unique_id);
        }
    }

    fn request<G: GameMode>(&self, _bentobox: &BentoBox<G>, key: &str, island: &Island) -> Option<String> {
        match key {
            "level" if self.enabled => Some(self.level_of(&island.unique_id).to_string()),
            _ => None,
        }
    }

    fn placeholders(&self) -> Vec<(String, String)> {
        self.placeholder_list()
    }

    fn placeholder<G: GameMode>(&self, bentobox: &BentoBox<G>, name: &str, viewer: &bentobox_core::Viewer) -> Option<String> {
        self.placeholder_value(bentobox, name, viewer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bentobox_core::storage::MemoryStorage;
    use bentobox_core::testing::{FakePlatform, FakePlayer, FakeWorld, block_on};
    use bentobox_core::text::to_plain;
    use bentobox_oneblock::OneBlockWith;

    type Mode = OneBlockWith<(Level,)>;

    /// OneBlock with Level on a fake server, and a player with a new island.
    fn loaded(test: &str) -> (Arc<BentoBox<Mode>>, FakePlatform, FakePlayer, Island) {
        let data_dir = std::env::temp_dir().join(format!("bentobox-level-test-{}-{test}", std::process::id()));
        let env = Env { data_dir: data_dir.clone(), storage: Arc::new(MemoryStorage::default()), minecraft_version: "26.4".into(), blocks: Default::default() };
        let bentobox = Arc::new(BentoBox::<Mode>::load(&env).unwrap());
        let _ = std::fs::remove_dir_all(&data_dir);
        let platform = FakePlatform::with_world(FakeWorld::default());
        let alice = platform.join("alice");
        bentobox.island_command(&platform, &alice);
        platform.run_ticks();
        let island = bentobox.own_island(&alice.id()).ok().unwrap();
        (bentobox, platform, alice, island)
    }

    fn run(bentobox: &Arc<BentoBox<Mode>>, platform: &FakePlatform, player: &FakePlayer, root: Root, words: &[&str]) -> String {
        block_on(bentobox.command(platform, player, root, words));
        platform.run_ticks();
        to_plain(&player.heard())
    }

    /// Puts `count` of a block on the island, in a row above its centre.
    fn build(platform: &FakePlatform, island: &Island, block: &str, count: i32) {
        let world = platform.world.as_ref().unwrap();
        for i in 0..count {
            world.blocks.borrow_mut().insert(BlockPos::new(island.center.x + i % 20, island.center.y + 5 + i / 20, island.center.z + 3), block.into());
        }
    }

    #[test]
    fn admins_set_what_a_block_is_worth() {
        let data_dir = std::env::temp_dir().join(format!("bentobox-level-test-{}-setvalue", std::process::id()));
        let _ = std::fs::remove_dir_all(&data_dir);
        std::fs::create_dir_all(&data_dir).unwrap();
        let blocks = ["diamond_block", "dirt", "stone"].map(String::from).to_vec();
        let env = Env { data_dir: data_dir.clone(), storage: Arc::new(MemoryStorage::default()), minecraft_version: "26.4".into(), blocks: blocks.into() };
        let bentobox = Arc::new(BentoBox::<Mode>::load(&env).unwrap());
        // Another game mode of the same server.
        let other = Arc::new(BentoBox::<Mode>::load(&env).unwrap());
        let platform = FakePlatform::with_world(FakeWorld::default());
        let admin = platform.join_admin("admin");
        let main = bentobox.game_mode.settings().world_name.clone();
        let say = |words: &[&str]| {
            admin.messages.borrow_mut().clear();
            run(&bentobox, &platform, &admin, Root::Admin, &[&["level", "setvalue"], words].concat())
        };
        let worth = |of: &Arc<BentoBox<Mode>>| of.addon::<Level>().unwrap().values().value_in(&main, &main, "diamond_block");
        let file = || std::fs::read_to_string(data_dir.join("level/blockconfig.yml")).unwrap();
        let before = file();

        assert!(say(&["nothing", "5"]).contains("Unknown block: nothing"));
        assert!(say(&["stone", "5."]).contains("Use an integer"));
        assert!(say(&["stone", "5", "nowhere"]).contains("Unknown world: nowhere"));
        let heard = say(&["minecraft:Diamond_Block", "7"]);
        assert!(heard.contains("Set diamond_block to 7 in all worlds.") && !heard.contains("This removes"), "{heard}");
        assert_eq!((worth(&bentobox), file() == before), (Some(300), true), "it asks first");
        assert!(say(&["minecraft:Diamond_Block", "7"]).contains("diamond_block is now worth 7"));
        assert_eq!((worth(&bentobox), worth(&other)), (Some(7), Some(7)), "all game modes share the file");
        assert_eq!(file(), before.replace("\n  diamond_block: 300\n", "\n  diamond_block: 7\n"));

        // In this world only, and then in all again.
        assert!(say(&["diamond_block", "9", &main]).contains("only."));
        say(&["diamond_block", "9", &main]);
        assert_eq!((worth(&bentobox), bentobox.addon::<Level>().unwrap().values().values["diamond_block"]), (Some(9), 7));
        assert!(say(&["diamond_block", "300"]).contains(&format!("in these world sections: {main}")));
        say(&["diamond_block", "300"]);
        assert_eq!((worth(&bentobox), file()), (Some(300), before));

        let offered = |index, typed: &str| bentobox.tab_complete(&platform, &admin, Root::Admin, &["level", "setvalue"], index, typed);
        assert_eq!((offered(0, "d"), offered(1, "")), (vec!["diamond_block".to_string(), "dirt".into()], vec![]));
        assert!(offered(2, "").contains(&main));
        let _ = std::fs::remove_dir_all(&data_dir);
    }

    #[test]
    fn an_islands_nether_part_counts_where_the_config_says_so() {
        use bentobox_bskyblock::BSkyBlockWith;
        type Sky = BSkyBlockWith<(Level,)>;
        const NETHER: &str = "bskyblock_world_nether";
        let data_dir = std::env::temp_dir().join(format!("bentobox-level-test-{}-nether", std::process::id()));
        let env = Env { data_dir: data_dir.clone(), storage: Arc::new(MemoryStorage::default()), minecraft_version: "26.4".into(), blocks: Default::default() };
        let bentobox = Arc::new(BentoBox::<Sky>::load(&env).unwrap());
        let _ = std::fs::remove_dir_all(&data_dir);
        let nether = FakeWorld::default();
        let platform = FakePlatform::with_world(FakeWorld::default());
        platform.worlds.borrow_mut().insert(NETHER.into(), nether.clone());
        let level = bentobox.addon::<Level>().unwrap();
        level.config.set(Config { nether: true, death_penalty: 0, level_wait: 0, ..Config::default() });
        let alice = platform.join("alice");
        let say = |words: &[&str]| {
            alice.messages.borrow_mut().clear();
            block_on(bentobox.command(&platform, &alice, Root::Player, words));
            platform.run_ticks();
            to_plain(&alice.heard())
        };
        say(&["create", "default"]);
        let island = bentobox.own_island(&alice.id()).ok().unwrap();
        let start = level.record(&island.unique_id).unwrap().initial_count.unwrap();

        // What the nether part is made of is added to what does not count, when it is built.
        assert!(bentobox.use_portal(&platform, &alice, "minecraft:nether_portal"));
        platform.run_ticks();
        let island = bentobox.own_island(&alice.id()).ok().unwrap();
        let with_nether = level.record(&island.unique_id).unwrap().initial_count.unwrap();
        assert!(with_nether > start, "{with_nether} > {start}");
        assert!(say(&["level"]).contains("Island level is 0"));

        // 7 diamond blocks in the nether are 21 levels; none with the nether left out.
        for i in 0..7 {
            nether.blocks.borrow_mut().insert(BlockPos::new(island.center.x + i, island.center.y + 20, island.center.z + 3), "minecraft:diamond_block".into());
        }
        let heard = say(&["level"]);
        assert!(heard.contains("Island level is 21"), "{heard}");
        level.config.set(Config { nether: false, death_penalty: 0, level_wait: 0, ..Config::default() });
        let heard = say(&["level"]);
        assert!(!heard.contains("Island level is 21"), "{heard}");
    }

    #[test]
    fn shipped_files_parse() {
        let values = BlockValues::parse(BLOCK_CONFIG).unwrap();
        assert_eq!(values.value_in("w", "w", "minecraft:diamond_block"), Some(300));
        assert_eq!(values.value_in("w", "w", "grass_block"), Some(4));
        assert_eq!(values.limit("cobblestone"), Some(10000));
        assert_eq!(values.value_in("caveblock-world_nether", "caveblock-world", "netherrack"), Some(0));
        assert!(values.is_hidden("minecraft:bedrock"));
        assert_eq!(Config::parse(CONFIG).unwrap(), Config::default());
        let config = Config::parse("levelcost: 50\nlevelwait: 5\nshorthand: true\nzero-new-island-levels: false\ndisabled-game-modes: [OneBlock]").unwrap();
        assert_eq!((config.level_cost, config.level_wait, config.shorthand, config.zero_new_island_levels), (50, 5, true, false));
        assert_eq!(config.disabled_game_modes, vec!["OneBlock"]);
    }

    #[test]
    fn naming_a_player_counts_their_island_for_an_op_and_shows_the_last_count_to_others() {
        let (bentobox, platform, alice, island) = loaded("named");
        bentobox.player_joined(&platform, &alice);
        platform.run_ticks();
        build(&platform, &island, "minecraft:diamond_block", 7);
        run(&bentobox, &platform, &alice, Root::Player, &["level"]);
        platform.advance(3_600_000);
        build(&platform, &island, "minecraft:diamond_block", 14);
        let bob = platform.join("bob");
        let heard = run(&bentobox, &platform, &bob, Root::Player, &["level", "alice"]);
        assert!(!heard.contains("Calculating") && heard.contains("21"), "{heard}");
        // The op who asked is told.
        let admin = platform.join_admin("admin");
        let heard = run(&bentobox, &platform, &admin, Root::Player, &["level", "alice"]);
        assert!(heard.contains("Calculating") && heard.contains("Island level is 42"), "{heard}");
        // Now the others see that count.
        let heard = run(&bentobox, &platform, &bob, Root::Player, &["level", "alice"]);
        assert!(heard.contains("42"), "{heard}");
        // Alice naming herself counts her island, and then has to wait.
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["level", "alice"]);
        assert!(heard.contains("Calculating"), "{heard}");
        alice.messages.borrow_mut().clear();
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["level", "alice"]);
        assert!(!heard.contains("Calculating"), "{heard}");
    }

    #[test]
    fn a_level_asked_for_from_the_console_is_followed_by_a_report() {
        let (bentobox, platform, alice, island) = loaded("report");
        bentobox.player_joined(&platform, &alice);
        build(&platform, &island, "minecraft:diamond_block", 7);
        let console = FakePlayer { console: true, ..platform.join_admin("console") };
        let heard = run(&bentobox, &platform, &console, Root::Admin, &["level", "alice"]);
        assert!(heard.contains("Calculating level"), "{heard} / {:?}", platform.commands.borrow());
        let log: Vec<String> = platform.commands.borrow().iter().filter_map(|line| line.strip_prefix("LOG ").map(str::to_string)).collect();
        let log = log.join("\n");
        assert!(log.contains("Level Log for island in OneBlock at"), "{log}");
        assert!(log.contains("Previous level = 0\nNew level = 21"), "{log}");
        assert!(log.contains("Diamond Block: 7 blocks x 300 = 2100"), "{log}");
        assert!(log.contains("Blocks not counted because they exceeded limits: 0"), "{log}");
        assert!(log.contains("Formula to calculate island level: blocks / level_cost\nLevel cost = 100\nIsland members = 1"), "{log}");
        assert!(log.contains("Deaths handicap = 0\nInitial island count = "), "{log}");
        assert!(!log.contains("Underwater block count"), "{log}");
        assert_eq!(grouped(-1234567), "-1,234,567");
    }

    /// The lines logged since the last call.
    fn logged(platform: &FakePlatform) -> String {
        let log: Vec<String> = platform.commands.borrow().iter().filter_map(|line| line.strip_prefix("LOG ").map(str::to_string)).collect();
        platform.commands.borrow_mut().clear();
        log.join("\n")
    }

    /// Puts a player in an island's team.
    fn add_member(bentobox: &BentoBox<Mode>, island: &Island, player: PlayerId) {
        let mut island = bentobox.islands.lock().unwrap().get(&island.unique_id).cloned().unwrap();
        island.members.insert(player, bentobox_core::RanksManager::MEMBER_RANK);
        bentobox.islands.lock().unwrap().save(island).unwrap();
    }

    fn console(platform: &FakePlatform) -> FakePlayer {
        FakePlayer { console: true, ..platform.join_admin("console") }
    }

    /// A death of `player` where `island` is.
    fn die_on(bentobox: &BentoBox<Mode>, island: &Island, player: &FakePlayer) {
        let center = island.center;
        bentobox.count_death_at(&island.world, [f64::from(center.x) + 0.5, f64::from(center.y), f64::from(center.z) + 0.5], &player.id());
    }

    /// The deaths kept for an island: each member's, and those that are nobody's.
    fn deaths_of(level: &Level, island: &Island) -> (Vec<(String, u32)>, u64) {
        let record = level.record(&island.unique_id).unwrap();
        (record.member_deaths.into_iter().collect(), record.anonymous_deaths)
    }

    #[test]
    fn deaths_on_the_island_take_points_off_the_level() {
        let (bentobox, platform, alice, island) = loaded("deaths");
        let level = bentobox.addon::<Level>().unwrap();
        bentobox.player_joined(&platform, &alice);
        let bob = platform.join("bob");
        bentobox.player_joined(&platform, &bob);
        // Bob dies on the island before he is in its team: that is not the island's.
        die_on(&bentobox, &island, &bob);
        assert_eq!(deaths_of(level, &island), (vec![], 0));
        add_member(&bentobox, &island, bob.id());
        build(&platform, &island, "minecraft:diamond_block", 7);
        for _ in 0..3 {
            die_on(&bentobox, &island, &alice);
        }
        for _ in 0..2 {
            die_on(&bentobox, &island, &bob);
        }
        // A death away from the island is not the island's either, though the game mode
        // counts it for the player.
        let far = [f64::from(island.center.x) + 5000.0, 80.0, f64::from(island.center.z)];
        bentobox.count_death_at(&island.world, far, &alice.id());
        assert_eq!(bentobox.deaths(&alice.id()), 4);
        assert_eq!(deaths_of(level, &island), (vec![("alice".into(), 3), ("bob".into(), 2)], 0));

        // Every death on the island counts: 2100 points less 5 deaths of 100 is level 16.
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["level"]);
        assert!(heard.contains("Island level is 16"), "{heard}");
        assert!(heard.contains("(5 deaths)"), "{heard}");
        assert!(heard.contains("Level progress: 0/100 points"), "{heard}");

        // The report says whose they are.
        logged(&platform);
        run(&bentobox, &platform, &console(&platform), Root::Admin, &["level", "alice"]);
        let log = logged(&platform);
        assert!(log.contains("Island members = 2\nDeaths handicap = 5\n  Deaths by alice = 3\n  Deaths by bob = 2\nInitial island count"), "{log}");
        assert!(log.contains("Previous level = 16\nNew level = 16"), "{log}");
        // The total is what the blocks are worth, before deaths.
        assert_eq!(level.record(&island.unique_id).unwrap().total_points - level.record(&island.unique_id).unwrap().initial_count.unwrap(), 2100);

        // A penalty of zero turns it off, and the player is not told of deaths.
        level.config.set(Config { death_penalty: 0, level_wait: 0, ..Config::default() });
        // The wait that began with the last count runs out.
        platform.advance(60_000);
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["level"]);
        let heard = heard.rsplit("Calculating").next().unwrap();
        assert!(heard.contains("Island level is 21") && !heard.contains("deaths"), "{heard}");
    }

    #[test]
    fn a_disbanded_teams_deaths_stay_with_the_island() {
        let (bentobox, platform, alice, island) = loaded("disband");
        let level = bentobox.addon::<Level>().unwrap();
        bentobox.player_joined(&platform, &alice);
        let bob = platform.join("bob");
        bentobox.player_joined(&platform, &bob);
        add_member(&bentobox, &island, bob.id());
        die_on(&bentobox, &island, &alice);
        die_on(&bentobox, &island, &bob);
        let admin = platform.join_admin("admin");
        run(&bentobox, &platform, &admin, Root::Admin, &["team", "disband", "alice"]);
        assert_eq!(deaths_of(level, &island), (vec![("alice".into(), 1)], 1));
    }

    #[test]
    fn a_leavers_deaths_stay_with_the_island() {
        let (bentobox, platform, alice, island) = loaded("leaver");
        let level = bentobox.addon::<Level>().unwrap();
        bentobox.player_joined(&platform, &alice);
        let bob = platform.join("bob");
        bentobox.player_joined(&platform, &bob);
        let carol = platform.join("carol");
        bentobox.player_joined(&platform, &carol);
        add_member(&bentobox, &island, bob.id());
        add_member(&bentobox, &island, carol.id());
        die_on(&bentobox, &island, &alice);
        die_on(&bentobox, &island, &bob);
        die_on(&bentobox, &island, &bob);
        die_on(&bentobox, &island, &carol);

        // Bob leaves (the command is given twice to confirm) and Carol is kicked.
        run(&bentobox, &platform, &bob, Root::Player, &["team", "leave"]);
        run(&bentobox, &platform, &bob, Root::Player, &["team", "leave"]);
        assert_eq!(deaths_of(level, &island), (vec![("alice".into(), 1), ("carol".into(), 1)], 2));
        run(&bentobox, &platform, &alice, Root::Player, &["team", "kick", "carol"]);
        run(&bentobox, &platform, &alice, Root::Player, &["team", "kick", "carol"]);
        assert_eq!(deaths_of(level, &island), (vec![("alice".into(), 1)], 3));
        assert_eq!(level.death_handicap(&*bentobox, &island), 4);
        // Out of the team, Bob's deaths on the island are his own business.
        die_on(&bentobox, &island, &bob);
        assert_eq!(level.death_handicap(&*bentobox, &island), 4);

        logged(&platform);
        run(&bentobox, &platform, &console(&platform), Root::Admin, &["level", "alice"]);
        let log = logged(&platform);
        let lines = "Deaths handicap = 4\n  Deaths by alice = 1\n  Deaths by former members or migrated from pre-island tracking = 3\n";
        assert!(log.contains(lines), "{log}");
    }

    #[test]
    fn deaths_stop_at_the_most_the_game_mode_counts_and_admins_change_them() {
        let (bentobox, platform, alice, island) = loaded("deathcap");
        let level = bentobox.addon::<Level>().unwrap();
        bentobox.player_joined(&platform, &alice);
        let max = bentobox.game_mode.settings().deaths_max;
        for _ in 0..max + 5 {
            die_on(&bentobox, &island, &alice);
        }
        assert_eq!(deaths_of(level, &island), (vec![("alice".into(), max)], 0));

        // Deaths that are nobody's, as a leaver would have left.
        let bob = PlayerId("bob".into());
        level.add_deaths(&*bentobox, &island, &bob, 4);
        level.roll_deaths_to_anonymous(&*bentobox, &island, &bob);
        assert_eq!(deaths_of(level, &island), (vec![("alice".into(), max)], 4));

        let admin = platform.join_admin("admin");
        // Taking away comes off the player first and then off those that are nobody's.
        run(&bentobox, &platform, &admin, Root::Admin, &["deaths", "remove", "alice", &(max + 1).to_string()]);
        assert_eq!(deaths_of(level, &island), (vec![], 3));
        // Adding stops at the most counted.
        run(&bentobox, &platform, &admin, Root::Admin, &["deaths", "add", "alice", &(max + 7).to_string()]);
        assert_eq!(deaths_of(level, &island), (vec![("alice".into(), max)], 3));
        // Setting clears those that are nobody's, and so does a reset.
        run(&bentobox, &platform, &admin, Root::Admin, &["deaths", "set", "alice", "2"]);
        assert_eq!(deaths_of(level, &island), (vec![("alice".into(), 2)], 0));
        level.add_deaths(&*bentobox, &island, &bob, 4);
        level.roll_deaths_to_anonymous(&*bentobox, &island, &bob);
        run(&bentobox, &platform, &admin, Root::Admin, &["deaths", "reset", "alice"]);
        assert_eq!(deaths_of(level, &island), (vec![], 0));
        assert_eq!(level.death_handicap(&*bentobox, &island), 0);
    }

    #[test]
    fn deaths_counted_for_players_are_carried_over_once() {
        let (bentobox, platform, alice, island) = loaded("migrate");
        let level = bentobox.addon::<Level>().unwrap();
        bentobox.player_joined(&platform, &alice);
        let bob = platform.join("bob");
        bentobox.player_joined(&platform, &bob);
        add_member(&bentobox, &island, bob.id());
        // A new island's record has nothing to carry over.
        assert!(level.record(&island.unique_id).unwrap().deaths_migrated);

        // A record saved before deaths were kept for islands has none of the fields.
        let old: IslandLevels = serde_json::from_str(&format!(r#"{{"uniqueId":"{}","level":3}}"#, island.unique_id)).unwrap();
        assert!(!old.deaths_migrated && old.member_deaths.is_empty() && old.anonymous_deaths == 0);
        let far = [f64::from(island.center.x) + 5000.0, 80.0, f64::from(island.center.z)];
        for _ in 0..3 {
            bentobox.count_death_at(&island.world, far, &alice.id());
        }
        bentobox.count_death_at(&island.world, far, &bob.id());

        // The owner's deaths are carried over as nobody's...
        level.levels.lock().unwrap().insert(island.unique_id.clone(), old.clone());
        assert_eq!(level.death_handicap(&*bentobox, &island), 3);
        assert_eq!(deaths_of(level, &island), (vec![], 3));
        // ...once: more deaths away from the island change nothing.
        bentobox.count_death_at(&island.world, far, &alice.id());
        assert_eq!(level.death_handicap(&*bentobox, &island), 3);
        // The saved record is in Java's layout.
        let saved = serde_json::to_string(&level.record(&island.unique_id).unwrap()).unwrap();
        assert!(saved.contains(r#""memberDeaths":{}"#) && saved.contains(r#""anonymousDeaths":3"#) && saved.contains(r#""deathsMigrated":true"#), "{saved}");

        // With `sumteamdeaths` it is the team's deaths that are carried over.
        level.config.set(Config { sum_team_deaths: true, ..Config::default() });
        level.levels.lock().unwrap().insert(island.unique_id.clone(), old);
        die_on(&bentobox, &island, &bob);
        assert_eq!(deaths_of(level, &island), (vec![("bob".into(), 1)], 6));
    }

    #[test]
    fn the_level_formula_can_be_changed() {
        let (bentobox, platform, alice, island) = loaded("formula");
        let level = bentobox.addon::<Level>().unwrap();
        bentobox.player_joined(&platform, &alice);
        level.config.set(Config { level_calc: "3 * sqrt(blocks / level_cost)".into(), ..Config::default() });
        // 12 diamond blocks are 3600 points: 3 x the root of 36 is level 18. Level 19
        // starts at 4012 points, so this level is 412 points long.
        build(&platform, &island, "minecraft:diamond_block", 12);
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["level"]);
        assert!(heard.contains("Island level is 18"), "{heard}");
        assert!(heard.contains("Level progress: 0/412 points"), "{heard}");
        assert_eq!(level.record(&island.unique_id).unwrap().points_to_next_level, 412);

        // One more block is 300 points into that level.
        build(&platform, &island, "minecraft:diamond_block", 13);
        logged(&platform);
        let admin = platform.join_admin("admin");
        let heard = run(&bentobox, &platform, &admin, Root::Admin, &["level", "alice"]);
        assert!(heard.contains("Island level is 18") && heard.contains("Level progress: 300/412 points"), "{heard}");
        run(&bentobox, &platform, &console(&platform), Root::Admin, &["level", "alice"]);
        assert!(logged(&platform).contains("Formula to calculate island level: 3 * sqrt(blocks / level_cost)"));

        // A team shares its points out with `island_members`.
        level.config.set(Config { level_calc: "blocks / level_cost / island_members".into(), ..Config::default() });
        add_member(&bentobox, &island, PlayerId("bob".into()));
        let heard = run(&bentobox, &platform, &admin, Root::Admin, &["level", "alice"]);
        assert!(heard.contains("Island level is 19"), "{heard}");

        // A formula that cannot be worked out makes the level zero rather than a crash.
        level.config.set(Config { level_calc: "blocks / nonsense".into(), ..Config::default() });
        let heard = run(&bentobox, &platform, &admin, Root::Admin, &["level", "alice"]);
        assert!(heard.contains("Island level is 0"), "{heard}");
    }

    #[test]
    fn a_formula_that_cannot_be_worked_out_is_warned_about() {
        let data_dir = std::env::temp_dir().join(format!("bentobox-level-test-{}-badformula", std::process::id()));
        std::fs::create_dir_all(data_dir.join("level")).unwrap();
        std::fs::write(data_dir.join("level/config.yml"), "level-calc: blocks / (level_cost\nunderwater: 2.5\ndeathpenalty: 7\nsumteamdeaths: true\n").unwrap();
        let env = Env { data_dir: data_dir.clone(), storage: Arc::new(MemoryStorage::default()), minecraft_version: "26.4".into(), blocks: Default::default() };
        let (config, _, warnings) = Level::read(&env).unwrap();
        let _ = std::fs::remove_dir_all(&data_dir);
        assert_eq!(config.level_calc, formula::DEFAULT);
        assert_eq!((config.underwater, config.death_penalty, config.sum_team_deaths), (2.5, 7, true));
        assert!(warnings.iter().any(|warning| warning.contains("level-calc 'blocks / (level_cost'")), "{warnings:?}");
    }

    #[test]
    fn blocks_under_the_sea_are_worth_more() {
        let (bentobox, platform, alice, island) = loaded("underwater");
        let level = bentobox.addon::<Level>().unwrap();
        bentobox.player_joined(&platform, &alice);
        // A sea well below the island, so that what it started with stays dry.
        let sea = island.center.y - 30;
        assert!(sea > 0);
        level.set_sea_height(sea);
        level.config.set(Config { underwater: 2.0, ..Config::default() });
        build(&platform, &island, "minecraft:diamond_block", 3);
        for i in 0..4 {
            let pos = BlockPos::new(island.center.x + i, sea - i % 2, island.center.z);
            platform.world.as_ref().unwrap().blocks.borrow_mut().insert(pos, "minecraft:diamond_block".into());
        }
        // 3 dry blocks are 900 points and 4 wet ones 1200, doubled: level 33.
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["level"]);
        assert!(heard.contains("Island level is 33"), "{heard}");
        let record = level.record(&island.unique_id).unwrap();
        assert_eq!((record.uw_count.get("diamond_block"), record.md_count.get("diamond_block")), (Some(&4), Some(&3)));

        logged(&platform);
        run(&bentobox, &platform, &console(&platform), Root::Admin, &["level", "alice"]);
        let log = logged(&platform);
        let underwater =
            "Underwater block count (Multiplier = x2.0) value\nTotal number of underwater blocks = 4\nDiamond Block: 4 blocks x 300 = 1200\nSubtotal = 1200\n";
        assert!(log.contains(&format!("{underwater}{LINE_BREAK}\nRegular block count\n")), "{log}");
        assert!(log.contains("Diamond Block: 3 blocks x 300 = 900"), "{log}");

        // A limit is used up under the sea first, and the rest is reported as left out.
        let mut values = level.values().clone();
        values.limits.insert("diamond_block".into(), 5);
        level.values.set(values);
        run(&bentobox, &platform, &console(&platform), Root::Admin, &["level", "alice"]);
        let log = logged(&platform);
        assert!(log.contains("Diamond Block: 1 blocks x 300 = 300"), "{log}");
        assert!(log.contains("Blocks not counted because they exceeded limits: 2\nDiamond Block: 2 blocks (max 5)"), "{log}");
        // 1200 doubled and 300: level 27.
        assert!(log.contains("New level = 27"), "{log}");
    }

    #[test]
    fn stats_show_the_spread_of_levels() {
        let (bentobox, platform, alice, island) = loaded("stats");
        let admin = platform.join_admin("admin");
        let heard = run(&bentobox, &platform, &admin, Root::Admin, &["stats"]);
        assert!(heard.contains("Server Island Stats") && heard.contains("No data to process."), "{heard}");

        let bob = platform.join("bob");
        bentobox.island_command(&platform, &bob);
        platform.run_ticks();
        let bobs = bentobox.own_island(&bob.id()).ok().unwrap();
        build(&platform, &island, "minecraft:diamond_block", 2);
        build(&platform, &bobs, "minecraft:diamond_block", 50);
        // The first in the queue is told how long an island takes.
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["level"]);
        assert!(heard.contains("Estimated wait: 10 seconds") && !heard.contains("in the queue"), "{heard}");
        run(&bentobox, &platform, &bob, Root::Player, &["level"]);
        let heard = run(&bentobox, &platform, &admin, Root::Admin, &["stats"]);
        for line in [
            "Average Island Level: 78.0",
            "Median Island Level: 150",
            "Mode Island Level: 6",
            "Highest Island Level: 150",
            "Lowest Island Level: 6",
            "Island Level Distribution:",
            "0-99: 1 islands",
            "100-199: 1 islands",
        ] {
            assert!(heard.contains(line), "{line}: {heard}");
        }
    }

    #[test]
    fn level_counts_what_was_built_since_the_island_was_new() {
        let (bentobox, platform, alice, island) = loaded("level");
        let level = bentobox.addon::<Level>().unwrap();
        // The new island was counted when it was made, and is level zero.
        let start = level.record(&island.unique_id).expect("counted when created");
        assert_eq!(start.level, 0);
        assert_eq!(start.initial_count, Some(start.total_points));
        assert_eq!(bentobox.request("level", &island).as_deref(), Some("0"));

        // 7 diamond blocks are 2100 points: 21 levels.
        build(&platform, &island, "minecraft:diamond_block", 7);
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["level"]);
        assert!(heard.contains("Calculating level..."), "{heard}");
        assert!(heard.contains("Island level is 21"), "{heard}");
        assert!(heard.contains("Level progress: 0/100 points"), "{heard}");
        assert_eq!(level.level_of(&island.unique_id), 21);
        assert_eq!(bentobox.request("level", &island).as_deref(), Some("21"));
        assert_eq!(level.record(&island.unique_id).unwrap().md_count.get("diamond_block"), Some(&7));
        // Commands run for the island's players can name the level.
        block_on(bentobox.run_commands(&platform, Some(&alice.id()), None, &["say [player] is level [level]".to_string()]));
        assert_eq!(platform.commands.borrow().last().map(String::as_str), Some("console: say alice is level 21"));
        // Every chunk asked for was let go.
        assert!(platform.world.as_ref().unwrap().requested.borrow().is_empty());

        // Asking again straight away is refused.
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["level"]);
        assert!(heard.contains("You must wait 60 seconds until you can do that again"), "{heard}");
        // An operator does not wait.
        let op = FakePlayer { admin: true, ..alice.clone() };
        alice.messages.borrow_mut().clear();
        let heard = run(&bentobox, &platform, &op, Root::Player, &["level"]);
        assert!(heard.contains("Calculating level...") && !heard.contains("You must wait"), "{heard}");

        // Anybody can see the level without a new count.
        let bob = platform.join("bob");
        let heard = run(&bentobox, &platform, &bob, Root::Player, &["level", "alice"]);
        assert!(heard.contains("Island level is 21"), "{heard}");
        assert_eq!(level.queued(), 0);
    }

    #[test]
    fn top_ten_ranks_islands_and_admins_can_adjust() {
        let (bentobox, platform, alice, island) = loaded("top");
        let level = bentobox.addon::<Level>().unwrap();
        let bob = platform.join("bob");
        bentobox.island_command(&platform, &bob);
        platform.run_ticks();
        let bobs = bentobox.own_island(&bob.id()).ok().unwrap();
        build(&platform, &island, "minecraft:diamond_block", 2);
        build(&platform, &bobs, "minecraft:diamond_block", 5);
        run(&bentobox, &platform, &alice, Root::Player, &["level"]);
        run(&bentobox, &platform, &bob, Root::Player, &["level"]);
        let top: Vec<(String, i64)> = level.top(&*bentobox, 10).into_iter().map(|(island, level)| (island.unique_id, level)).collect();
        assert_eq!(top, vec![(bobs.unique_id.clone(), 15), (island.unique_id.clone(), 6)]);

        // The panel shows them in order, and glass where nobody is.
        block_on(bentobox.command(&platform, &alice, Root::Player, &["top"]));
        let panel = platform.panels.borrow().get(&alice.id()).cloned().expect("top ten opened");
        assert_eq!(panel.name, "Level:top");
        let heads: Vec<String> = panel.items.iter().filter(|i| i.icon == "minecraft:player_head").map(|i| to_plain(&i.name)).collect();
        assert_eq!(heads, vec!["bob's Island", "alice's Island", "alice's Island"], "the last is the viewer's own");
        let first = panel.items.iter().find(|i| i.icon == "minecraft:player_head").unwrap();
        let lore = first.lore.iter().map(|l| to_plain(l)).collect::<Vec<_>>().join("|");
        assert!(lore.contains("Owner: bob") && lore.contains("1. place") && lore.contains("Level: 15"), "{lore}");
        assert_eq!(panel.items.iter().filter(|i| i.icon == "minecraft:lime_stained_glass_pane").count(), 8);

        // The viewer's own island is at the bottom, and a click shows its blocks.
        let own = panel.items.iter().rfind(|i| i.icon == "minecraft:player_head").unwrap();
        let lore = own.lore.iter().map(|l| to_plain(l)).collect::<Vec<_>>().join("|");
        assert!(own.slot == 49 && lore.contains("2. place") && lore.contains("Level: 6") && lore.contains("Click to view."), "{own:?}");
        bentobox.panel_click(&platform, &alice.id(), own.slot, Click::Left);
        platform.run_ticks();
        assert_eq!(bentobox.panel_of(&alice.id()).unwrap().name, "Level:detail");
        // Without an island there is no such button.
        let carol = platform.join("carol");
        block_on(bentobox.command(&platform, &carol, Root::Player, &["top"]));
        assert_eq!(bentobox.panel_of(&carol.id()).unwrap().items.iter().filter(|i| i.icon == "minecraft:player_head").count(), 2);

        // A handicap takes levels off; removing from the top ten hides until the next count.
        let admin = platform.join_admin("admin");
        let heard = run(&bentobox, &platform, &admin, Root::Admin, &["level", "sethandicap", "bob", "+5"]);
        assert!(heard.contains("Initial island handicap changed from 0 to 5."), "{heard}");
        assert_eq!(level.level_of(&bobs.unique_id), 10);
        run(&bentobox, &platform, &admin, Root::Admin, &["top", "remove", "bob"]);
        assert_eq!(level.top(&*bentobox, 10).len(), 1);
        let heard = run(&bentobox, &platform, &admin, Root::Admin, &["top"]);
        assert!(heard.contains("1. alice - 6"), "{heard}");
        let heard = run(&bentobox, &platform, &admin, Root::Admin, &["level", "bob"]);
        assert!(heard.contains("Island level is 10"), "{heard}");
        assert_eq!(level.top(&*bentobox, 10).len(), 2);
    }

    /// What the items of the panel a player looks at are called, as plain text.
    fn shown(bentobox: &BentoBox<Mode>, player: &FakePlayer) -> Vec<String> {
        let panel = bentobox.panel_of(&player.id()).expect("a panel");
        panel.items.iter().map(|item| to_plain(&item.name)).filter(|name| !name.trim().is_empty()).collect()
    }

    /// The item of the open panel with this name.
    fn item(bentobox: &BentoBox<Mode>, player: &FakePlayer, name: &str) -> bentobox_core::PanelItem {
        let panel = bentobox.panel_of(&player.id()).expect("a panel");
        let found = panel.items.iter().find(|item| to_plain(&item.name) == name).cloned();
        found.unwrap_or_else(|| panic!("no {name} among {:?}", shown(bentobox, player)))
    }

    fn click(bentobox: &Arc<BentoBox<Mode>>, platform: &FakePlatform, player: &FakePlayer, name: &str, click: Click) {
        bentobox.panel_click(platform, &player.id(), item(bentobox, player, name).slot, click);
        platform.run_ticks();
    }

    #[test]
    fn value_tells_what_a_block_is_worth() {
        let (bentobox, platform, alice, island) = loaded("value");
        build(&platform, &island, "minecraft:diamond_block", 3);
        run(&bentobox, &platform, &alice, Root::Player, &["level"]);
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["value", "diamond_block"]);
        assert!(heard.contains("The value of 'Diamond Block' is: 300") && heard.contains("You have 3 at last count."), "{heard}");
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["value", "cobblestone"]);
        assert!(heard.contains("You can place up to 10000"), "{heard}");
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["value", "hand"]);
        assert!(heard.contains("There are no blocks in your hand"), "{heard}");
        *alice.held.borrow_mut() = Some("minecraft:gold_block".into());
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["value", "hand"]);
        assert!(heard.contains("The value of 'Gold Block' is: 150"), "{heard}");
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["value", "stick"]);
        assert!(heard.contains("That item has no value."), "{heard}");
    }

    #[test]
    fn the_value_panel_is_sorted_searched_and_paged() {
        let (bentobox, platform, alice, _) = loaded("valuepanel");
        run(&bentobox, &platform, &alice, Root::Player, &["value"]);
        let first = shown(&bentobox, &alice);
        assert!(
            first.contains(&"Acacia Button".to_string()) && !first.contains(&"Bedrock".to_string()) && !first.contains(&"Previous Page".to_string()),
            "{first:?}"
        );
        click(&bentobox, &platform, &alice, "Next Page", Click::Left);
        assert!(!shown(&bentobox, &alice).contains(&"Acacia Button".to_string()));
        assert_eq!(item(&bentobox, &alice, "Next Page").count, 3);
        click(&bentobox, &platform, &alice, "Previous Page", Click::Left);
        assert_eq!(shown(&bentobox, &alice), first);
        // By value, and the other way round: the dearest first.
        click(&bentobox, &platform, &alice, "Sort by Value", Click::Left);
        let sort = item(&bentobox, &alice, "Sort by Value");
        assert!(sort.glow && sort.lore.iter().any(|line| line.contains("decreasing")) && !sort.lore.iter().any(|line| line.contains("increasing")), "{sort:?}");
        click(&bentobox, &platform, &alice, "Sort by Value", Click::Left);
        let level = bentobox.addon::<Level>().unwrap();
        let dearest = level.values().listed().map(|block| level.values().values[block]).max().unwrap();
        let lore = |name: &str| item(&bentobox, &alice, name).lore.iter().map(|line| to_plain(line)).collect::<Vec<_>>();
        let top = shown(&bentobox, &alice)[3].clone();
        assert!(lore(&top).contains(&format!("Block value: {dearest}")), "{top}: {:?}", lore(&top));
        // The search is asked for in chat, and keeps the order.
        click(&bentobox, &platform, &alice, "Search", Click::Left);
        assert!(bentobox.chat(&platform, &alice.id(), "Diamond B"));
        platform.run_ticks();
        let found = shown(&bentobox, &alice);
        assert_eq!(found, ["Sort by Name", "Search", "Sort by Value", "Diamond Block"]);
        assert_eq!(lore("Diamond Block"), ["Block value: 300"], "no empty lines, and no id for a player who is not an op");
        click(&bentobox, &platform, &alice, "Search", Click::Right);
        assert!(shown(&bentobox, &alice).len() > 20);
    }

    #[test]
    fn the_detail_panel_shows_the_blocks_of_the_island() {
        let (bentobox, platform, alice, island) = loaded("detailpanel");
        let level = bentobox.addon::<Level>().unwrap();
        let sea = island.center.y - 30;
        level.set_sea_height(sea);
        let world = platform.world.as_ref().unwrap();
        build(&platform, &island, "minecraft:diamond_block", 2);
        build(&platform, &Island { center: BlockPos::new(island.center.x, island.center.y + 5, island.center.z), ..island.clone() }, "minecraft:dirt", 70);
        for (x, block) in [(0, "minecraft:diamond_block"), (1, "minecraft:mystery"), (2, "minecraft:bedrock")] {
            world.blocks.borrow_mut().insert(BlockPos::new(island.center.x + x, sea, island.center.z), block.into());
        }
        run(&bentobox, &platform, &alice, Root::Player, &["level"]);
        run(&bentobox, &platform, &alice, Root::Player, &["detail"]);
        let blocks = || shown(&bentobox, &alice).into_iter().filter(|name| name.contains(" x ")).collect::<Vec<_>>();
        // The blocks with a value, from both sides of the sea's surface.
        let all = blocks();
        assert!(all.contains(&"3 x Diamond Block".into()) && all.contains(&"70 x Dirt".into()) && !all.iter().any(|name| name.contains("Mystery")), "{all:?}");
        let diamonds = item(&bentobox, &alice, "3 x Diamond Block");
        assert_eq!((diamonds.icon.as_str(), diamonds.count), ("minecraft:diamond_block", 3));
        assert_eq!(diamonds.lore.iter().map(|line| to_plain(line)).collect::<Vec<_>>(), ["Number of blocks: 3", "Block value: 300", "Calculated value: 900"]);
        assert!(!shown(&bentobox, &alice).iter().any(|name| name == "Spawners" || name == "Donated Blocks"));

        click(&bentobox, &platform, &alice, "Blocks Under Sea level", Click::Left);
        assert_eq!(blocks(), ["1 x Diamond Block", "1 x Mystery"], "bedrock is hidden");
        click(&bentobox, &platform, &alice, "Blocks Above Sea Level", Click::Left);
        assert!(blocks().contains(&"2 x Diamond Block".into()));
        click(&bentobox, &platform, &alice, "All Blocks", Click::Left);
        assert!(blocks().contains(&"1 x Mystery".into()));
        // Up from names to values, and on to counts; down goes back.
        click(&bentobox, &platform, &alice, "Sort by Name", Click::Left);
        assert_eq!(blocks()[0], "3 x Diamond Block");
        click(&bentobox, &platform, &alice, "Sort by Value", Click::Left);
        assert_eq!(blocks()[0], "70 x Dirt");
        click(&bentobox, &platform, &alice, "Sort by Count", Click::Right);
        assert_eq!(blocks()[0], "3 x Diamond Block");
    }

    #[test]
    fn detail_needs_an_island_that_was_counted() {
        let (bentobox, platform, alice, island) = loaded("nodetail");
        let bob = platform.join("bob");
        let heard = run(&bentobox, &platform, &bob, Root::Player, &["detail"]);
        assert!(heard.contains("island") && bentobox.panel_of(&bob.id()).is_none(), "{heard}");
        bentobox.addon::<Level>().unwrap().levels.lock().unwrap().remove(&island.unique_id);
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["detail"]);
        assert!(heard.contains("Run level to see the block report."), "{heard}");
    }

    #[test]
    fn a_worlds_own_values_count_towards_the_level() {
        let (bentobox, platform, alice, island) = loaded("worldvalues");
        let level = bentobox.addon::<Level>().unwrap();
        let mut values = level.values().clone();
        values.worlds.insert(island.world.clone(), [("diamond_block".to_string(), 500)].into());
        level.values.set(values);
        build(&platform, &island, "minecraft:diamond_block", 2);
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["level"]);
        assert!(heard.contains("Island level is 10"), "{heard}");
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["value", "diamond_block"]);
        assert!(heard.contains("is: 500"), "{heard}");
    }

    #[test]
    fn a_removed_island_is_forgotten() {
        let (bentobox, platform, alice, island) = loaded("removed");
        let level = bentobox.addon::<Level>().unwrap();
        assert!(level.record(&island.unique_id).is_some());
        platform.advance(bentobox_core::testing::RESET_WAIT_MS);
        run(&bentobox, &platform, &alice, Root::Player, &["reset"]);
        run(&bentobox, &platform, &alice, Root::Player, &["reset"]);
        assert!(level.record(&island.unique_id).is_none());
    }
}
