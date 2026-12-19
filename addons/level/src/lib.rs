//! Level: works out an island's level from the blocks on it, and ranks islands in a top
//! ten. A port of Java BentoBox's Level addon, with its `config.yml`, `blockconfig.yml`,
//! locale files and top ten panel.
//!
//! An island is counted a few chunks at a time, over several ticks, one island after
//! another. Other code asks for an island's level with `bentobox.request("level", island)`.

mod placeholders;

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex};

use bentobox_core::items::pretty;
use bentobox_core::storage::{self, Storage};
use bentobox_core::{
    Addon, BentoBox, BlockPos, Button, Click, CommandCall, CommandSpec, Completes, Env, Fail, GameMode, Island, Panel, Platform, PlayerHandle, PlayerId,
    Reloadable, Root, WorldAccess,
};
use serde::{Deserialize, Serialize};
use serde_yaml_ng::Value;

pub mod formula;

/// The table island levels are saved in, as in Java.
const TABLE: &str = "IslandLevels";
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
static LOCALES: include_dir::Dir<'_> = include_dir::include_dir!("$CARGO_MANIFEST_DIR/locales");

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
    /// What a block at or below sea level is worth, times its usual value.
    pub underwater: f64,
    /// The sum that turns points into a level. See [`formula`].
    pub level_calc: String,
    /// Points an island loses for each death. Zero for none.
    pub death_penalty: i64,
    /// Whether the deaths of the whole team count, or only the owner's.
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

/// `blockconfig.yml`: what each block is worth, by name without `minecraft:`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BlockValues {
    pub values: HashMap<String, i64>,
    /// The most of a block that counts.
    pub limits: HashMap<String, u64>,
}

impl BlockValues {
    fn parse(yaml: &str) -> Result<Self, String> {
        let root: Value = serde_yaml_ng::from_str(yaml).map_err(|e| format!("blockconfig.yml: {e}"))?;
        let mut values = Self::default();
        let name = |key: &Value| key.as_str().map(|k| k.trim().to_ascii_lowercase().trim_start_matches("minecraft:").to_string());
        if let Some(Value::Mapping(blocks)) = root.get("blocks") {
            for (key, value) in blocks {
                if let (Some(key), Some(value)) = (name(key), value.as_i64()) {
                    values.values.insert(key, value);
                }
            }
        }
        if let Some(Value::Mapping(limits)) = root.get("limits") {
            for (key, value) in limits {
                if let (Some(key), Some(value)) = (name(key), value.as_u64()) {
                    values.limits.insert(key, value);
                }
            }
        }
        Ok(values)
    }

    /// What a block is worth. `None` if it is not listed.
    pub fn value(&self, block: &str) -> Option<i64> {
        self.values.get(block.trim_start_matches("minecraft:")).copied()
    }

    /// The points for a count of each block, by block name.
    pub fn points(&self, counts: &BTreeMap<String, u64>) -> i64 {
        self.points_of(counts, |block, count| self.counted(block, 0, count).1)
    }

    /// How many of a block count towards the level, of those at or below sea level and of
    /// the rest. A block's limit is used up by the ones under the sea first.
    pub fn counted(&self, block: &str, underwater: u64, regular: u64) -> (u64, u64) {
        match self.limits.get(block.trim_start_matches("minecraft:")) {
            Some(limit) => {
                let underwater = underwater.min(*limit);
                (underwater, regular.min(limit - underwater))
            }
            None => (underwater, regular),
        }
    }

    /// The points for the blocks in `counts`, with `counted` saying how many of each
    /// count.
    fn points_of(&self, counts: &BTreeMap<String, u64>, counted: impl Fn(&str, u64) -> u64) -> i64 {
        let points = counts.iter().map(|(block, count)| {
            let block = block.trim_start_matches("minecraft:");
            self.values.get(block).copied().unwrap_or(0).saturating_mul(i64::try_from(counted(block, *count)).unwrap_or(i64::MAX))
        });
        points.fold(0i64, i64::saturating_add)
    }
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
}

/// An island being counted.
struct Job {
    island: Island,
    /// Who asked, to be told the answer.
    asker: Option<PlayerId>,
    /// True for the count made when an island is new.
    initial: bool,
    /// The chunk rectangles still to count.
    strips: VecDeque<((i32, i32), (i32, i32))>,
    /// Ticks spent waiting for the first of them to load.
    waited: u32,
    counts: BTreeMap<String, u64>,
    /// The blocks at or below sea level, which are not in `counts`.
    underwater: BTreeMap<String, u64>,
    /// When counting began, in milliseconds.
    started: Option<u64>,
}

/// What a calculation found besides what is saved, for the messages and the report.
struct Outcome {
    /// The level before this calculation.
    previous: i64,
    /// Deaths that count against the island.
    handicap: i64,
    /// Whose deaths they are, by name.
    deaths: Vec<(String, u32)>,
    /// Points gained since the island reached its level.
    points_from_current_level: i64,
}

pub struct Level {
    config: Reloadable<Config>,
    values: Reloadable<BlockValues>,
    /// False in a game mode the config turns the addon off for.
    enabled: bool,
    storage: Arc<dyn Storage>,
    levels: Mutex<HashMap<String, IslandLevels>>,
    queue: Mutex<VecDeque<Job>>,
    /// True while a tick is due to carry on with the queue.
    running: Mutex<bool>,
    /// When each player last asked for a calculation, in milliseconds.
    asked: Mutex<HashMap<PlayerId, u64>>,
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
            values: Reloadable::new(values),
            enabled: true,
            storage,
            levels: Mutex::new(saved.into_iter().map(|l| (l.unique_id.clone(), l)).collect()),
            queue: Default::default(),
            running: Default::default(),
            asked: Default::default(),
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

    /// The deaths that count against an island: its owner's, or with `sumteamdeaths`
    /// those of its whole team, owner first.
    fn deaths<G: GameMode>(&self, bentobox: &BentoBox<G>, island: &Island) -> Vec<(String, u32)> {
        let mut who: Vec<&PlayerId> = island.owner.iter().collect();
        if self.config.sum_team_deaths {
            let mut team: Vec<&PlayerId> = island.team().filter(|member| island.owner.as_ref() != Some(*member)).collect();
            team.sort();
            who.extend(team);
        }
        who.into_iter().map(|player| (bentobox.name_of(player), bentobox.deaths(player))).collect()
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
        format!("{value:.1}{unit}")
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
            // The protected area, in strips of chunks along x.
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
            queue.push_back(Job {
                island: island.clone(),
                asker,
                initial,
                strips,
                waited: 0,
                counts: BTreeMap::new(),
                underwater: BTreeMap::new(),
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
            match (platform.world(&job.island.world), job.strips.front().copied()) {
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
                        let sea = self.sea_height();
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
                                *job.underwater.entry(name.to_string()).or_default() += under;
                            }
                            if count > under {
                                *job.counts.entry(name.to_string()).or_default() += count - under;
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
                self.finish(bentobox, platform, job);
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
        let under = self.values.points_of(&job.underwater, |block, count| self.values.counted(block, count, 0).0);
        let regular = self.values.points_of(&job.counts, |block, count| self.values.counted(block, job.underwater.get(block).copied().unwrap_or(0), count).1);
        let points = regular.saturating_add((under as f64 * self.config.underwater) as i64);
        let (cost, members) = (self.config.level_cost, job.island.team().count());
        let deaths = self.deaths(&**bentobox, &job.island);
        let handicap: i64 = deaths.iter().map(|(_, deaths)| i64::from(*deaths)).sum();
        let previous = self.levels.lock().unwrap().get(&job.island.unique_id).map_or(0, |record| record.level);
        let (record, points_from_current_level) = {
            let mut levels = self.levels.lock().unwrap();
            let record = levels.entry(job.island.unique_id.clone()).or_default();
            record.unique_id = job.island.unique_id.clone();
            record.md_count = job.counts;
            record.uw_count = job.underwater;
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
        let outcome = Outcome { previous, handicap, deaths, points_from_current_level };
        // The one who asked gets the progress too; the rest of the team just the level.
        let level = self.format(record.level);
        if job.asker.is_none() && self.config.log_report_to_console {
            // Asked for from the console: the whole count, as Java Level logs it.
            for line in self.report(&bentobox.game_mode.settings().friendly_name, &job.island, &record, &outcome) {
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
    /// first, with what they came to. `counted` says how many of a block count.
    fn report_blocks(&self, counts: &BTreeMap<String, u64>, counted: impl Fn(&str, u64) -> u64) -> Vec<String> {
        let mut worth: Vec<(&str, u64, i64)> = Vec::new();
        for (block, count) in counts {
            let block = block.trim_start_matches("minecraft:");
            if let Some(value) = self.values.value(block).filter(|value| *value != 0) {
                worth.push((block, counted(block, *count), value));
            }
        }
        worth.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        let total: u64 = worth.iter().map(|(_, count, _)| count).sum();
        let mut lines = Vec::new();
        let mut subtotal = 0i64;
        for (block, count, value) in worth {
            let count = i64::try_from(count).unwrap_or(i64::MAX);
            let points = value.saturating_mul(count);
            subtotal = subtotal.saturating_add(points);
            lines.push(format!("{}: {} blocks x {value} = {points}", pretty(block), grouped(count)));
        }
        lines.insert(0, grouped(i64::try_from(total).unwrap_or(i64::MAX)));
        lines.push(format!("Subtotal = {subtotal}"));
        lines.push(LINE_BREAK.to_string());
        lines
    }

    /// What was counted on an island and what it came to, line by line, in the form of
    /// Java Level's console report.
    fn report(&self, game_mode: &str, island: &Island, record: &IslandLevels, outcome: &Outcome) -> Vec<String> {
        let (center, cost) = (island.center, self.config.level_cost);
        let mut lines = vec![
            format!("Level Log for island in {game_mode} at {},{},{}", center.x, center.y, center.z),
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
            let mut blocks = self.report_blocks(&record.uw_count, |block, count| self.values.counted(block, count, 0).0);
            lines.push(format!("Total number of underwater blocks = {}", blocks.remove(0)));
            lines.extend(blocks);
        }
        lines.push("Regular block count".to_string());
        let mut blocks = self.report_blocks(&record.md_count, |block, count| self.values.counted(block, under(block), count).1);
        lines.push(format!("Total number of blocks = {}", blocks.remove(0)));
        lines.extend(blocks);

        // Blocks over their limit, wherever they are.
        let mut over: Vec<(&str, u64, u64)> = Vec::new();
        let names: std::collections::BTreeSet<&str> = record.md_count.keys().chain(record.uw_count.keys()).map(|block| block.as_str()).collect();
        for block in names {
            let block = block.trim_start_matches("minecraft:");
            let Some(limit) = self.values.limits.get(block) else { continue };
            let found = under(block) + record.md_count.get(block).copied().unwrap_or(0);
            if found > *limit && self.values.value(block).is_some_and(|value| value != 0) {
                over.push((block, found - limit, *limit));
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

    /// The top ten panel, laid out by the `top_panel` template. Its button types are
    /// `TOP` (the island at the place `index` names) and `PERIOD` (only the all-time view
    /// exists so far).
    fn top_panel<G: GameMode>(&self, bentobox: &BentoBox<G>, language: &str) -> Panel {
        let tr = |key: &str, vars: &[(&str, &str)]| bentobox.tr(language, &format!("level.gui.{key}"), vars);
        let top = self.top(bentobox, 10);
        let view = tr("views.all-time", &[]);
        // The place of the last TOP button asked for, for the fallback shown in its stead.
        let mut place = 0;
        bentobox.build_panel("top_panel", &Self::panel_name("top"), "", language, &[("view", &view)], |button, nth| match button.kind().as_str() {
            "PERIOD" if button.data("view") == Some("ALL_TIME") => {
                Some(Button::new("minecraft:nether_star", &view).var("view", &view).var("period", "").glowing(true))
            }
            "TOP" => {
                place = button.data("index").and_then(|i| i.parse().ok()).unwrap_or(nth + 1);
                let (island, level) = top.get(place.checked_sub(1)?)?;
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
                let head = Button::new("minecraft:player_head", &tr("buttons.island.name", &[("name", &name)]))
                    .var("name", &name)
                    .var("owner", &tr("buttons.island.owner", &[("player", &owner)]))
                    .var("members", &members)
                    .var("place", &tr("buttons.island.place", &[("number", &place.to_string())]))
                    .var("level", &tr("buttons.island.level", &[("number", &self.format(*level))]));
                // With the Warps addon, a click goes to the owner's warp sign.
                let has_warp = bentobox.request("has-warp", island).as_deref() == Some("true");
                Some(if has_warp { head.id(&format!("warp:{owner}")) } else { head })
            }
            // The fallback of a place nobody holds.
            "" => Some(Button::new("minecraft:lime_stained_glass_pane", " ").var("name", &place.to_string())),
            _ => None,
        })
    }
}

impl Level {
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
        let values = match BlockValues::parse(&read("blockconfig.yml", BLOCK_CONFIG)) {
            Ok(values) => values,
            Err(e) => {
                warnings.push(format!("{e}; using the built-in block values"));
                BlockValues::parse(BLOCK_CONFIG)?
            }
        };
        Ok((config, values, warnings))
    }
}

impl Addon for Level {
    const NAME: &str = "Level";

    fn load<G: GameMode>(env: &Env, game_mode: &G) -> Result<Self, String> {
        let (config, values, warnings) = Self::read(env)?;
        let enabled = !config.disabled_game_modes.iter().any(|name| name.eq_ignore_ascii_case(game_mode.name()));
        Ok(Self { enabled, warnings, ..Self::new(config, values, env.storage.clone())? })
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
                CommandSpec::addon("value", "island.value", true, "Level:value", "level.commands.value"),
            ],
            Root::Admin => vec![
                CommandSpec::addon("level", "admin.level", false, "Level:admin-level", "admin.level").completing(&[Completes::Players]).with(vec![
                    CommandSpec::addon("sethandicap", "admin.level.sethandicap", false, "Level:sethandicap", "admin.level.sethandicap")
                        .completing(&[Completes::Players]),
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
            // Counts the player's own island.
            ("level", []) => {
                if !call.user.is_player() {
                    return Err(Fail::key("general.errors.use-in-game", &[]));
                }
                let id = call.user.id();
                let island = bentobox.own_island(&id)?;
                let (now, wait) = (call.platform.now_ms(), self.config.level_wait * 1000);
                let last = self.asked.lock().unwrap().get(&id).copied();
                if let Some(left) = last.map(|last| (last + wait).saturating_sub(now)).filter(|left| *left > 0) {
                    return Err(Fail::key("island.level.cooldown", &[("time", &left.div_ceil(1000).to_string())]));
                }
                match self.calculate(bentobox, call.platform, &island, Some(id.clone()), false) {
                    Some(place) => {
                        self.asked.lock().unwrap().insert(id, now);
                        queued(place);
                    }
                    None => tell("island.level.in-progress", &[]),
                }
                Ok(())
            }
            // Shows what another player's island was last worked out to be.
            ("level", [player]) => {
                level_is(&bentobox.island_of_named(player)?);
                Ok(())
            }
            ("top", []) => {
                if let Some(player) = call.platform.player(&call.user.id()) {
                    let panel = self.top_panel(bentobox, &player.locale());
                    bentobox.open_panel(call.platform, &player, panel).await;
                }
                Ok(())
            }
            // What a block is worth: the one named, or the one in the player's hand.
            ("value", [] | [_]) => {
                let hand = bentobox.tr(&call.user.locale(), "island.donate.hand.keyword", &[]);
                let named = call.args.first().filter(|name| !name.eq_ignore_ascii_case(bentobox_core::text::to_plain(&hand).trim()));
                let block = match named {
                    Some(name) => name.to_ascii_lowercase(),
                    None => call.user.held_item().await.ok_or_else(|| Fail::key("level.conversations.empty-hand", &[]))?,
                };
                let block = block.trim_start_matches("minecraft:").to_string();
                match self.values.value(&block).filter(|value| *value != 0) {
                    Some(value) => {
                        tell("level.conversations.value", &[("material", &block), ("value", &value.to_string())]);
                        if let Some(limit) = self.values.limits.get(&block) {
                            tell("level.conversations.you-can-place", &[("number", &limit.to_string())]);
                        }
                    }
                    None => tell("level.conversations.no-value", &[]),
                }
                Ok(())
            }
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
                    let record = levels.entry(island.unique_id.clone()).or_default();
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

    fn locales(&self) -> Vec<(&'static str, &'static str)> {
        let files = LOCALES.files().filter(|f| f.path().extension().is_some_and(|e| e == "yml"));
        files.filter_map(|f| Some((f.path().file_stem()?.to_str()?, f.contents_utf8()?))).collect()
    }

    fn panels(&self) -> Vec<(&'static str, &'static str)> {
        vec![("top_panel", include_str!("../panels/top_panel.yml"))]
    }

    fn load_warnings(&self) -> Vec<String> {
        self.warnings.clone()
    }

    async fn on_panel_click<G: GameMode, P: Platform>(
        &self,
        bentobox: &Arc<BentoBox<G>>,
        platform: &P,
        player: &P::Player,
        _panel: &Panel,
        id: &str,
        click: Click,
    ) {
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
        let env = Env { data_dir: data_dir.clone(), storage: Arc::new(MemoryStorage::default()), minecraft_version: "26.4".into() };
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
    fn shipped_files_parse() {
        let values = BlockValues::parse(BLOCK_CONFIG).unwrap();
        assert_eq!(values.value("minecraft:diamond_block"), Some(300));
        assert_eq!(values.value("grass_block"), Some(4));
        assert_eq!(values.limits.get("cobblestone"), Some(&10000));
        assert_eq!(Config::parse(CONFIG).unwrap(), Config::default());
        let config = Config::parse("levelcost: 50\nlevelwait: 5\nshorthand: true\nzero-new-island-levels: false\ndisabled-game-modes: [OneBlock]").unwrap();
        assert_eq!((config.level_cost, config.level_wait, config.shorthand, config.zero_new_island_levels), (50, 5, true, false));
        assert_eq!(config.disabled_game_modes, vec!["OneBlock"]);
    }

    #[test]
    fn points_respect_limits_and_unlisted_blocks() {
        let values =
            BlockValues { values: [("gold_block".to_string(), 150), ("netherrack".to_string(), 1)].into(), limits: [("netherrack".to_string(), 10)].into() };
        let counts: BTreeMap<String, u64> =
            [("minecraft:gold_block".to_string(), 2), ("minecraft:netherrack".to_string(), 500), ("minecraft:mystery".to_string(), 9)].into();
        assert_eq!(values.points(&counts), 310);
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
        assert!(log.contains("Deaths handicap = 0\n  Deaths by alice = 0\nInitial island count = "), "{log}");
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
        let mut island = island.clone();
        island.members.insert(player, bentobox_core::RanksManager::MEMBER_RANK);
        bentobox.islands.lock().unwrap().save(island).unwrap();
    }

    fn console(platform: &FakePlatform) -> FakePlayer {
        FakePlayer { console: true, ..platform.join_admin("console") }
    }

    #[test]
    fn deaths_take_points_off_the_level() {
        let (bentobox, platform, alice, island) = loaded("deaths");
        let level = bentobox.addon::<Level>().unwrap();
        bentobox.player_joined(&platform, &alice);
        let bob = platform.join("bob");
        bentobox.player_joined(&platform, &bob);
        add_member(&bentobox, &island, bob.id());
        build(&platform, &island, "minecraft:diamond_block", 7);
        for _ in 0..3 {
            bentobox.count_death(&island.world, &alice.id());
        }
        for _ in 0..2 {
            bentobox.count_death(&island.world, &bob.id());
        }

        // Only the owner's deaths count: 2100 points less 3 deaths of 100 is level 18.
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["level"]);
        assert!(heard.contains("Island level is 18"), "{heard}");
        assert!(heard.contains("(3 deaths)"), "{heard}");
        assert!(heard.contains("Level progress: 0/100 points"), "{heard}");

        // With `sumteamdeaths` the whole team's do, and the report says whose they are.
        level.config.set(Config { sum_team_deaths: true, ..Config::default() });
        logged(&platform);
        run(&bentobox, &platform, &console(&platform), Root::Admin, &["level", "alice"]);
        let log = logged(&platform);
        assert!(log.contains("Island members = 2\nDeaths handicap = 5\n  Deaths by alice = 3\n  Deaths by bob = 2\n"), "{log}");
        assert!(log.contains("Previous level = 18\nNew level = 16"), "{log}");
        // The total is what the blocks are worth, before deaths.
        assert_eq!(level.record(&island.unique_id).unwrap().total_points - level.record(&island.unique_id).unwrap().initial_count.unwrap(), 2100);

        // A penalty of zero turns it off, and the player is not told of deaths.
        level.config.set(Config { death_penalty: 0, level_wait: 0, ..Config::default() });
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["level"]);
        let heard = heard.rsplit("Calculating").next().unwrap();
        assert!(heard.contains("Island level is 21") && !heard.contains("deaths"), "{heard}");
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
        let env = Env { data_dir: data_dir.clone(), storage: Arc::new(MemoryStorage::default()), minecraft_version: "26.4".into() };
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
        assert_eq!(values.counted("minecraft:diamond_block", 4, 3), (4, 1));
        assert_eq!(values.counted("diamond_block", 9, 3), (5, 0));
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
        assert_eq!(heads, vec!["bob's Island", "alice's Island"]);
        let first = panel.items.iter().find(|i| i.icon == "minecraft:player_head").unwrap();
        let lore = first.lore.iter().map(|l| to_plain(l)).collect::<Vec<_>>().join("|");
        assert!(lore.contains("Owner: bob") && lore.contains("1. place") && lore.contains("Level: 15"), "{lore}");
        assert_eq!(panel.items.iter().filter(|i| i.icon == "minecraft:lime_stained_glass_pane").count(), 8);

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

    #[test]
    fn value_tells_what_a_block_is_worth() {
        let (bentobox, platform, alice, _island) = loaded("value");
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["value", "diamond_block"]);
        assert!(heard.contains("The value of 'diamond_block' is: 300"), "{heard}");
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["value"]);
        assert!(heard.contains("There are no blocks in your hand"), "{heard}");
        *alice.held.borrow_mut() = Some("minecraft:gold_block".into());
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["value", "hand"]);
        assert!(heard.contains("The value of 'gold_block' is: 150"), "{heard}");
        let heard = run(&bentobox, &platform, &alice, Root::Player, &["value", "stick"]);
        assert!(heard.contains("That item has no value."), "{heard}");
    }

    #[test]
    fn a_removed_island_is_forgotten() {
        let (bentobox, platform, alice, island) = loaded("removed");
        let level = bentobox.addon::<Level>().unwrap();
        assert!(level.record(&island.unique_id).is_some());
        run(&bentobox, &platform, &alice, Root::Player, &["reset"]);
        run(&bentobox, &platform, &alice, Root::Player, &["reset"]);
        assert!(level.record(&island.unique_id).is_none());
    }
}
