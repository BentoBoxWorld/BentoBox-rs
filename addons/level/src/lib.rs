//! Level: works out an island's level from the blocks on it, and ranks islands in a top
//! ten. A port of Java BentoBox's Level addon, with its `config.yml`, `blockconfig.yml`,
//! locale files and top ten panel.
//!
//! An island is counted a few chunks at a time, over several ticks, one island after
//! another. Other code asks for an island's level with `bentobox.request("level", island)`.

mod placeholders;

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use bentobox_core::items::pretty;
use bentobox_core::storage::{self, Storage};
use bentobox_core::{
    Addon, BentoBox, Button, Click, CommandCall, CommandSpec, Completes, Env, Fail, GameMode, Island, Panel, Platform, PlayerHandle, PlayerId, Reloadable,
    Root, WorldAccess,
};
use serde::{Deserialize, Serialize};
use serde_yaml_ng::Value;

/// The table island levels are saved in, as in Java.
const TABLE: &str = "IslandLevels";
/// How many chunks are loaded and counted together.
const STRIP: i32 = 4;
/// Ticks to wait for chunks to load before giving up on an island.
const MAX_WAIT_TICKS: u32 = 200;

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
}

impl Default for Config {
    fn default() -> Self {
        Self { disabled_game_modes: Vec::new(), level_cost: 100, level_wait: 60, zero_new_island_levels: true, shorthand: false, log_report_to_console: true }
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
        counts
            .iter()
            .map(|(block, count)| {
                let block = block.trim_start_matches("minecraft:");
                let counted = self.limits.get(block).map_or(*count, |limit| (*count).min(*limit));
                self.values.get(block).copied().unwrap_or(0).saturating_mul(i64::try_from(counted).unwrap_or(i64::MAX))
            })
            .sum()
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
    /// How many of each block were counted.
    pub md_count: BTreeMap<String, u64>,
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
            queue.push_back(Job { island: island.clone(), asker, initial, strips, waited: 0, counts: BTreeMap::new() });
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
                        for (block, count) in world.count_blocks(from, to) {
                            // Kept without `minecraft:`, as the block values are.
                            *job.counts.entry(block.trim_start_matches("minecraft:").to_string()).or_default() += count;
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
        let points = self.values.points(&job.counts);
        let cost = self.config.level_cost;
        let previous = self.levels.lock().unwrap().get(&job.island.unique_id).map_or(0, |record| record.level);
        let record = {
            let mut levels = self.levels.lock().unwrap();
            let record = levels.entry(job.island.unique_id.clone()).or_default();
            record.unique_id = job.island.unique_id.clone();
            record.md_count = job.counts;
            record.total_points = points;
            if job.initial {
                record.initial_count = Some(points);
            }
            let start = if self.config.zero_new_island_levels { record.initial_count.unwrap_or(0) } else { 0 };
            let net = points - start;
            record.level = net.div_euclid(cost) - record.initial_level.unwrap_or(0);
            record.points_to_next_level = cost - net.rem_euclid(cost);
            record.hidden_from_top = false;
            record.clone()
        };
        self.save(&record);
        if job.initial {
            return;
        }
        // The one who asked gets the progress too; the rest of the team just the level.
        let level = self.format(record.level);
        if job.asker.is_none() && self.config.log_report_to_console {
            // Asked for from the console: the whole count, as Java Level logs it.
            for line in self.report(&bentobox.game_mode.settings().friendly_name, &job.island, &record, previous) {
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
                let progress = (cost - record.points_to_next_level).to_string();
                bentobox.tell(&player, "island.level.required-points-to-next-level", &[("progress", &progress), ("levelcost", &cost.to_string())]);
            }
        }
    }

    /// What was counted on an island and what it came to, line by line, in the form of
    /// Java Level's console report.
    fn report(&self, game_mode: &str, island: &Island, record: &IslandLevels, previous: i64) -> Vec<String> {
        const LINE_BREAK: &str = "==================================";
        let (center, cost) = (island.center, self.config.level_cost);
        let mut lines = vec![
            format!("Level Log for island in {game_mode} at {},{},{}", center.x, center.y, center.z),
            format!("Island owner UUID = {}", island.owner.as_ref().map_or("none", |owner| owner.0.as_str())),
            format!("Total block value count = {}", grouped(record.total_points)),
            "Formula to calculate island level: blocks / level_cost".to_string(),
            format!("Level cost = {cost}"),
            format!("Island members = {}", island.team().count()),
        ];
        if self.config.zero_new_island_levels {
            lines.push(format!("Initial island count = {}", -record.initial_count.unwrap_or(0)));
        }
        if let Some(handicap) = record.initial_level.filter(|handicap| *handicap != 0) {
            lines.push(format!("Level handicap = {}", -handicap));
        }
        lines.push(format!("Previous level = {previous}"));
        lines.push(format!("New level = {}", record.level));
        lines.push(LINE_BREAK.to_string());

        // Blocks that are worth something, the most numerous first.
        let mut worth: Vec<(&str, u64, i64)> = Vec::new();
        for (block, count) in &record.md_count {
            let block = block.trim_start_matches("minecraft:");
            if let Some(value) = self.values.value(block).filter(|value| *value != 0) {
                worth.push((block, *count, value));
            }
        }
        worth.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        let limited = |block: &str, count: u64| self.values.limits.get(block).map_or(count, |limit| count.min(*limit));
        let counted: u64 = worth.iter().map(|(block, count, _)| limited(block, *count)).sum();
        lines.push("Regular block count".to_string());
        lines.push(format!("Total number of blocks = {}", grouped(i64::try_from(counted).unwrap_or(i64::MAX))));
        let mut subtotal = 0i64;
        for (block, count, value) in &worth {
            let counted = i64::try_from(limited(block, *count)).unwrap_or(i64::MAX);
            let points = value.saturating_mul(counted);
            subtotal += points;
            lines.push(format!("{}: {} blocks x {value} = {points}", pretty(block), grouped(counted)));
        }
        lines.push(format!("Subtotal = {subtotal}"));
        lines.push(LINE_BREAK.to_string());

        let over: Vec<(&str, u64, u64)> = worth
            .iter()
            .filter_map(|(block, count, _)| self.values.limits.get(*block).filter(|limit| count > *limit).map(|limit| (*block, count - limit, *limit)))
            .collect();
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
        let config = Config::parse(&read("config.yml", CONFIG)).unwrap_or_else(|e| {
            warnings.push(format!("{e}; using the default settings"));
            Config::default()
        });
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
                        tell("island.level.calculating", &[]);
                        if place > 1 {
                            tell("island.level.in-queue", &[("number", &place.to_string())]);
                        }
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
                tell("island.level.calculating", &[]);
                if self.calculate(bentobox, call.platform, &island, asker, false).is_none() {
                    tell("island.level.in-progress", &[]);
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
    use bentobox_core::BlockPos;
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
        assert_eq!(grouped(-1234567), "-1,234,567");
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
