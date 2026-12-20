//! OneBlock: every island starts as a single "magic" block that comes back each time it
//! is broken.

pub mod phases;

use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::{Arc, Mutex};

use bentobox_core::storage::{self, Storage};
use bentobox_core::{
    AddonSet, BentoBox, BlockPos, BlockSpec, BossSpec, BreakOutcome, Button, ButtonTemplate, Click, CommandCall, CommandSpec, Completes, Effect, Env, Fail,
    GameMode, HIDE_ACTION_BAR, HIDE_BAR, Island, IslandStatus, MobSpec, Panel, Platform, PlatformError, PlayerHandle, PlayerId, PlayerReset, Reloadable,
    Replacement, Root, StatusBar, WorldAccess, WorldSettings,
    flags::{Flag, OwnFlag},
    ranks::RanksManager,
};
use phases::{Entry, Finale, Phase, Phases, Requirement};
use serde::{Deserialize, Serialize};

const TABLE: &str = "OneBlockIslands";
/// The name the setcount command's cool down is kept under.
const SET_COUNT_COOLDOWN: &str = "OneBlock:setcount";

/// `oneblock/config.toml` in the plugin data folder.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, bentobox_core::config::ConfigComments)]
#[serde(default, rename_all = "kebab-case")]
pub struct Config {
    /// Display holograms
    pub holograms: bool,
    /// Hologram position - the offset to the magic block where holograms will appear
    pub hologram_offset: String,
    /// Duration in seconds that phase holograms will exist after being displayed, if used.
    /// If set to 0, then holograms will persist until cleared some other way.
    pub hologram_duration: u64,
    /// Magic block mob warning
    /// Players might be able to hear hostile mobs up to this many blocks away
    /// Minimum is 0 (no warning), max is 5
    pub mob_warning: usize,
    /// Whether spawned mobs that need water to survive will spawn in a generated water block
    pub water_mob_protection: bool,
    /// Clear blocks when spawning mobs.
    /// Mobs break blocks when they spawn is to prevent players from building a box around the magic block,
    /// having the mob spawn, and then die by suffocation, i.e., it's a cheat prevention.
    pub mobs_clear_blocks: bool,
    /// Particles that drift into the magic block all the time, so that it can be told
    /// apart from other blocks. Empty for none.
    pub magic_block_particle: String,
    /// Particles that fly off the magic block when a player hits it. Empty for none.
    pub magic_block_hit_particle: String,
    /// Phase finales
    /// A phase whose file has a finale section ends with a boss that must be defeated
    /// before the magic block moves on to the next phase. Set to false to turn all finales off.
    pub phase_finales: bool,
    /// Enables the bossbar and its command to show progress.
    pub bossbar: bool,
    /// Enables the action bar and its command to show progress.
    pub actionbar: bool,
    /// How long a player must wait until they can use the setCount command again. In minutes.
    /// This is the command that is run from the phases panel.
    pub set_count_cooldown: u64,
    pub world: WorldSettings,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            holograms: true,
            hologram_offset: "0.5, 1.1, 0.5".into(),
            hologram_duration: 10,
            mob_warning: 5,
            water_mob_protection: true,
            mobs_clear_blocks: true,
            magic_block_particle: "minecraft:enchant".into(),
            magic_block_hit_particle: "minecraft:electric_spark".into(),
            phase_finales: true,
            bossbar: true,
            actionbar: true,
            set_count_cooldown: 5,
            world: WorldSettings {
                friendly_name: "OneBlock".into(),
                world_name: "oneblock_world".into(),
                distance_between_islands: 400,
                protection_range: 50,
                start_x: 0,
                start_z: 0,
                island_height: 120,
                player_command_aliases: vec!["ob".into(), "oneblock".into()],
                admin_command_aliases: vec!["oba".into()],
                max_team_size: 4,
                max_homes: 1,
                on_join_reset: PlayerReset::default(),
                on_leave_reset: PlayerReset { inventory: true, ..PlayerReset::default() },
                name_min_length: 4,
                name_max_length: 20,
                name_uniqueness: false,
                default_game_mode: "SURVIVAL".into(),
                hidden_flags: bentobox_core::flags::HIDDEN.map(String::from).to_vec(),
                flags: bentobox_core::flags::world_defaults().into_iter().map(|(id, on)| (id.clone(), on && id != "OBSIDIAN_SCOOPING")).collect(),
                nether_generate: true,
                nether_islands: false,
                end_generate: true,
                end_islands: false,
                ..Default::default()
            },
        }
    }
}

/// Java AOneBlock's default hologram offset.
const DEFAULT_HOLOGRAM_OFFSET: [f64; 3] = [0.5, 1.1, 0.5];
/// How far from the magic block a phase's biome reaches, as in Java AOneBlock.
const BIOME_RADIUS: i32 = 4;

/// Leaves made to stay: they are placed with no log near, and would decay.
fn make_persistent(block: String) -> String {
    let (id, states) = block.split_once('[').unwrap_or((&block, ""));
    if !id.ends_with("_leaves") || states.contains("persistent=") {
        return block;
    }
    match states.trim_end_matches(']') {
        "" => format!("{id}[persistent=true]"),
        states => format!("{id}[{states},persistent=true]"),
    }
}

/// Who may break the magic block, whatever the island says about other blocks.
static MAGIC_BLOCK_FLAG: OwnFlag = OwnFlag {
    id: "MAGIC_BLOCK",
    icon: "minecraft:grass_block",
    kind: bentobox_core::flags::FlagKind::Protection,
    mode: bentobox_core::flags::Mode::Basic,
    default: RanksManager::COOP_RANK,
    ranks: (RanksManager::VISITOR_RANK, RanksManager::OWNER_RANK),
    outside_islands: false,
    game_modes: &["OneBlock"],
};

fn biome(center: BlockPos, biome: Option<&String>) -> Option<Effect> {
    biome.map(|biome| Effect::Biome { center, radius: BIOME_RADIUS, biome: biome.clone() })
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// How a boss's health grows with the players on the island (half again for each one after
/// the first, up to four) and shrinks with fights lost (a tenth each, down to half), as in
/// Java AOneBlock.
fn health_factor(players: usize, fails: u32) -> f64 {
    let extra = players.clamp(1, 4) - 1;
    let mercy = (1.0 - 0.1 * f64::from(fails)).max(0.5);
    (1.0 + 0.5 * extra as f64) * mercy
}

/// How many blocks from the end of a phase the bell tolls for its boss.
const BELL_AT: u64 = 5;

/// `minecraft:grass_block` as `Grass Block`.
fn pretty(id: &str) -> String {
    let id = id.split('[').next().unwrap_or(id);
    let name = id.rsplit(':').next().unwrap_or(id);
    let word = |w: &str| w.chars().take(1).flat_map(char::to_uppercase).chain(w.chars().skip(1)).collect::<String>();
    name.split('_').map(word).collect::<Vec<_>>().join(" ")
}

/// A report of what a phase's blocks hold and how likely each thing is.
fn sanity(phase: &Phase) -> Vec<String> {
    let total: u64 = phase.pool.iter().map(|(_, weight)| weight).sum();
    let mut lines = vec![format!("{} ({} blocks from {}): total weight {total}", phase.name, phase.length, phase.start)];
    let mut pool: Vec<&(Entry, u64)> = phase.pool.iter().collect();
    pool.sort_by_key(|entry| std::cmp::Reverse(entry.1));
    for (entry, weight) in pool {
        let what = match entry {
            Entry::Block(block) => block.trim_start_matches("minecraft:").to_string(),
            Entry::Chest => "chest".to_string(),
            Entry::ChestWith(item) => format!("chest with {}", item.trim_start_matches("minecraft:")),
            Entry::Mob { entity, .. } => format!("mob {}", entity.trim_start_matches("minecraft:")),
        };
        lines.push(format!("  {what}: {:.2}%", *weight as f64 * 100.0 / total.max(1) as f64));
    }
    for (rarity, items) in &phase.chests {
        lines.push(format!("  {rarity:?} chests: {} kinds of item", items.len()));
    }
    if total == 0 {
        lines.push("  Nothing can be chosen in this phase: it has no blocks or mobs!".to_string());
    }
    lines
}

/// How many blocks ahead random blocks are picked, as in Java AOneBlock.
const MAX_LOOK_AHEAD: usize = 5;

/// The hostile mobs Java AOneBlock warns about.
const WARNING_MOBS: &[&str] = &[
    "blaze",
    "cave_spider",
    "creeper",
    "drowned",
    "elder_guardian",
    "enderman",
    "endermite",
    "evoker",
    "ghast",
    "guardian",
    "husk",
    "illusioner",
    "piglin",
    "piglin_brute",
    "zombified_piglin",
    "pillager",
    "ravager",
    "shulker",
    "silverfish",
    "skeleton",
    "spider",
    "stray",
    "vex",
    "vindicator",
    "witch",
    "wither",
    "warden",
    "wither_skeleton",
    "zoglin",
    "zombie",
    "zombie_villager",
];

/// The sound that warns of a mob, if it is one players are warned about.
fn warning_sound(entity: &str) -> Option<String> {
    let mob = entity.strip_prefix("minecraft:").unwrap_or(entity);
    WARNING_MOBS.contains(&mob).then(|| match mob {
        "creeper" => "minecraft:entity.creeper.primed".to_string(),
        "cave_spider" => "minecraft:entity.spider.ambient".to_string(),
        _ => format!("minecraft:entity.{mob}.ambient"),
    })
}

/// OneBlock's own record for an island.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OneBlockIsland {
    pub unique_id: String,
    /// Position in the phases: blocks broken since the count last wrapped round.
    pub block_number: u64,
    /// Every magic block ever broken here.
    #[serde(default)]
    pub lifetime: u64,
    #[serde(default)]
    pub phase_name: String,
    /// When the island last changed phase, in milliseconds since the Unix epoch.
    #[serde(default)]
    pub last_phase_change_time: u64,
    /// The phase whose boss stands between the island and the next phase. Empty for none.
    #[serde(default)]
    pub finale_pending: String,
    /// Fights lost against the pending boss. Each makes the next one easier.
    #[serde(default)]
    pub finale_fails: u32,
    /// The phases whose boss the island has beaten at least once.
    #[serde(default)]
    pub defeated_finales: std::collections::BTreeSet<String>,
}

pub struct OneBlockWith<A: AddonSet> {
    /// The addons are the framework's to keep: this only names their types.
    addons: std::marker::PhantomData<fn() -> A>,
    config: Reloadable<Config>,
    phases: Reloadable<Phases>,
    storage: Arc<dyn Storage>,
    islands: Mutex<HashMap<String, OneBlockIsland>>,
    /// Each island's coming random blocks, picked ahead of time. Not saved.
    queues: Mutex<HashMap<String, VecDeque<Entry>>>,
    /// State of the random number generator.
    rng: Mutex<u64>,
}

/// Java AOneBlock's locale files.
static LOCALES: include_dir::Dir<'_> = include_dir::include_dir!("$CARGO_MANIFEST_DIR/locales");

/// The phase files shipped with the plugin, copied to the data folder on first run.
static RESOURCES: include_dir::Dir<'_> = include_dir::include_dir!("$CARGO_MANIFEST_DIR/resources");

fn write_resources(dir: &include_dir::Dir<'_>, to: &Path) -> std::io::Result<()> {
    for file in dir.files() {
        let path = to.join(file.path());
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, file.contents())?;
    }
    dir.dirs().try_for_each(|sub| write_resources(sub, to))
}

/// One step of the splitmix64 random number generator.
fn next_random(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut x = *state;
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// OneBlock with no addons. Name the addons with [`OneBlockWith`], e.g.
/// `OneBlockWith<(Level, Warps)>`.
pub type OneBlock = OneBlockWith<()>;

impl<A: AddonSet> OneBlockWith<A> {
    /// `seed` starts the random number generator; tests pass a fixed one.
    pub fn new(config: Config, phases: Phases, storage: Arc<dyn Storage>, seed: u64) -> Result<Self, String> {
        let saved = storage::load_all::<OneBlockIsland>(&*storage, TABLE).map_err(|e| format!("loading {TABLE}: {e}"))?;
        let islands = saved.into_iter().map(|i| (i.unique_id.clone(), i)).collect();
        Ok(Self {
            addons: std::marker::PhantomData,
            config: Reloadable::new(config),
            phases: Reloadable::new(phases),
            storage,
            islands: Mutex::new(islands),
            queues: Default::default(),
            rng: Mutex::new(seed),
        })
    }

    /// The config and the phases, from the data folder.
    fn read(env: &Env) -> Result<(Config, Phases), String> {
        let dir = env.data_dir.join("oneblock");
        let config = bentobox_core::gamemode::load_config(&dir.join("config.toml"))?;
        if !dir.join("phases_index.yml").exists() {
            write_resources(&RESOURCES, &dir).map_err(|e| format!("writing the default phase files: {e}"))?;
        }
        let phases = Phases::load(|path| std::fs::read_to_string(dir.join(path)).ok(), &env.minecraft_version)?;
        Ok((config, phases))
    }

    pub fn phases(&self) -> &Phases {
        &self.phases
    }

    /// The island's position in the phases: how many magic blocks have been broken since
    /// the count last wrapped round.
    pub fn block_number(&self, island_id: &str) -> u64 {
        self.islands.lock().unwrap().get(island_id).map_or(0, |i| i.block_number)
    }

    /// Every magic block ever broken on the island.
    pub fn lifetime(&self, island_id: &str) -> u64 {
        self.islands.lock().unwrap().get(island_id).map_or(0, |i| i.lifetime)
    }

    /// Moves an island to a block count, and optionally sets its lifetime count.
    pub fn set_count(&self, island_id: &str, block_number: u64, lifetime: Option<u64>) {
        let record = {
            let mut islands = self.islands.lock().unwrap();
            let record = islands.entry(island_id.to_string()).or_insert_with(|| OneBlockIsland { unique_id: island_id.to_string(), ..Default::default() });
            record.block_number = self.phases.wrap(block_number);
            record.lifetime = lifetime.unwrap_or(record.lifetime);
            record.phase_name = self.phases.locate(record.block_number).0.name.clone();
            record.finale_fails = 0;
            self.arm(record);
            record.clone()
        };
        let _ = storage::save(&*self.storage, TABLE, &record.unique_id, &record);
    }

    /// Where an island's hologram goes.
    fn hologram_spot(&self, center: BlockPos) -> [f64; 3] {
        let parts: Vec<f64> = self.config.hologram_offset.split(',').filter_map(|p| p.trim().parse().ok()).collect();
        let offset = <[f64; 3]>::try_from(parts).unwrap_or(DEFAULT_HOLOGRAM_OFFSET);
        [f64::from(center.x) + offset[0], f64::from(center.y) + offset[1], f64::from(center.z) + offset[2]]
    }

    /// If the island is on the last block of a phase that has a boss, the boss is next.
    fn arm(&self, record: &mut OneBlockIsland) {
        let here = self.phases.locate(record.block_number).0;
        let next = self.phases.locate(self.phases.wrap(record.block_number + 1)).0;
        let armed = self.config.phase_finales && here.finale.is_some() && next.name != here.name;
        record.finale_pending = if armed { here.name.clone() } else { String::new() };
    }

    /// The boss the island must beat before it can leave its phase.
    fn pending_finale(&self, record: &OneBlockIsland) -> Option<&Finale> {
        if !self.config.phase_finales || record.finale_pending.is_empty() || record.finale_pending != record.phase_name {
            return None;
        }
        self.phases.phases.iter().find(|p| p.name == record.finale_pending)?.finale.as_ref()
    }

    /// Changes an island's record and saves it.
    fn update(&self, island_id: &str, change: impl FnOnce(&mut OneBlockIsland)) {
        let record = {
            let mut islands = self.islands.lock().unwrap();
            let Some(record) = islands.get_mut(island_id) else { return };
            change(record);
            record.clone()
        };
        let _ = storage::save(&*self.storage, TABLE, &record.unique_id, &record);
    }

    /// The boss fight that ends a phase, for the framework to run.
    fn boss_spec(&self, island: &Island, record: &OneBlockIsland, finale: &Finale, players: usize) -> BossSpec {
        let center = island.center;
        BossSpec {
            tag: record.finale_pending.clone(),
            boss: MobSpec {
                kind: finale.boss.clone(),
                name: finale.name.clone(),
                health: finale.health,
                health_factor: health_factor(players, record.finale_fails),
                scale: finale.scale,
                damage: finale.damage,
                speed: finale.speed,
            },
            minions: finale.minions.clone(),
            home: [f64::from(center.x) + 0.5, f64::from(center.y) + 1.0, f64::from(center.z) + 0.5],
            void_respawn: finale.void_respawn,
            start_message: "aoneblock.finale.start".into(),
            defeated_message: "aoneblock.finale.defeated".into(),
            retreat_message: "aoneblock.finale.retreat".into(),
        }
    }

    /// Fills in the placeholders OneBlock knows in a phase's commands. The framework fills
    /// in `[player]` and `[owner]`.
    fn fill_commands(island: &Island, commands: &[String], phase: &str, blocks: u64) -> Vec<String> {
        let fill = |c: &String| {
            c.replace("[island]", island.name.as_deref().unwrap_or(""))
                .replace("[phase]", phase)
                .replace("[blocks]", &blocks.to_string())
                // No Bank or economy to ask yet. The framework fills in `[level]`.
                .replace("[bank-balance]", "0.0")
                .replace("[eco-balance]", "0.0")
        };
        commands.iter().map(fill).collect()
    }

    /// The menu of phases, laid out by the `phases_panel` template, which is Java
    /// AOneBlock's: three rows of seven phases inside a border, with arrows at the sides
    /// when there are more pages. Its button types are `PHASE`, `PREVIOUS` and `NEXT`. The
    /// phase the player's island is in shimmers.
    /// `can_set` is whether the player may use the setcount command, which is what a
    /// click on a phase runs.
    fn phases_panel(&self, bentobox: &BentoBox<Self>, language: &str, player: &PlayerId, can_set: bool, page: usize) -> Panel {
        let per_page = bentobox.template("phases_panel").map_or(0, |t| t.count("PHASE")).max(1);
        let tr = |key: &str, vars: &[(&str, &str)]| bentobox.tr(language, &format!("aoneblock.gui.{key}"), vars);
        let island = bentobox.own_island(player).ok();
        let current = island.as_ref().map(|island| self.phases.locate(self.block_number(&island.unique_id)).0.name.clone());
        // As in Java AOneBlock: an owner who may use setcount can go back to any phase the
        // island has reached.
        let reached = island
            .filter(|island| can_set && island.owner.as_ref() == Some(player))
            .and_then(|island| self.islands.lock().unwrap().get(&island.unique_id).map(|r| r.lifetime));
        let phases = &self.phases.phases;
        let pages = phases.len().div_ceil(per_page).max(1);
        let page = page.min(pages - 1);
        let phase_button = |phase: &Phase| {
            let is_current = current.as_deref() == Some(phase.name.as_str());
            let item = self.phase_button(bentobox, language, phase).glowing(is_current);
            // The template's tooltip says what a click does.
            if reached.is_some_and(|lifetime| lifetime > phase.start) && !is_current { item.id(&format!("phase:{}", phase.start)) } else { item }
        };
        let turn = |button: &ButtonTemplate, which: &str, to: usize| {
            let number = (to + 1).to_string();
            let mut arrow = Button::new("minecraft:arrow", &tr(&format!("buttons.{which}.name"), &[]))
                .describe(&tr(&format!("buttons.{which}.description"), &[("number", &number)]))
                .var("number", &number)
                .id(&format!("page:{to}"));
            // `indexing` shows the page it leads to as the size of the stack.
            if button.data("indexing") == Some("true") {
                arrow.count = u8::try_from(to + 1).unwrap_or(64).min(64);
            }
            arrow
        };
        bentobox.build_panel("phases_panel", "phases", &page.to_string(), language, &[], |button, nth| match button.kind().as_str() {
            "PHASE" => phases.get(page * per_page + nth).map(&phase_button),
            "PREVIOUS" if page > 0 => Some(turn(button, "previous", page - 1)),
            "NEXT" if page + 1 < pages => Some(turn(button, "next", page + 1)),
            _ => None,
        })
    }

    /// A phase's button in the phases panel: where it starts, its biome, the permissions
    /// it asks for and its blocks.
    fn phase_button(&self, bentobox: &BentoBox<Self>, language: &str, phase: &Phase) -> Button {
        let tr = |key: &str, vars: &[(&str, &str)]| bentobox.tr(language, &format!("aoneblock.gui.buttons.phase.{key}"), vars);
        let icon = phase.icon.clone().or_else(|| match &phase.first_block {
            Some(Entry::Block(block)) => Some(BlockSpec::parse(block).name),
            _ => None,
        });
        let mut item = Button::new(icon.as_deref().unwrap_or("minecraft:grass_block"), &tr("name", &[("phase", &phase.name)]))
            .describe(&tr("starting-block", &[("number", &phase.start.to_string())]))
            .var("phase", &phase.name);
        if let Some(biome) = &phase.biome {
            item = item.describe(&tr("biome", &[("biome", &pretty(biome))]));
        }
        for requirement in &phase.requirements {
            if let Requirement::Permission(permission) = requirement {
                item = item.describe(&tr("permission", &[("permission", permission)]));
            }
        }
        // The blocks of the phase, wrapped to lines of about the width Java uses.
        let mut blocks: Vec<String> =
            phase.pool.iter().filter_map(|(entry, _)| if let Entry::Block(block) = entry { Some(pretty(block)) } else { None }).collect();
        blocks.sort();
        blocks.dedup();
        let wrap_at = bentobox_core::text::to_plain(&tr("wrap-at", &[])).trim().parse().unwrap_or(50);
        let mut line = tr("blocks-prefix", &[]);
        let mut width = bentobox_core::text::to_plain(&line).chars().count();
        for (i, name) in blocks.iter().enumerate() {
            let piece = tr("blocks", &[("name", name)]);
            let piece = if i + 1 == blocks.len() { piece.replacen(", ", "", 1) } else { piece };
            let piece_width = name.chars().count() + 2;
            if width + piece_width > wrap_at && width > 0 {
                item = item.describe(&line);
                (line, width) = (String::new(), 0);
            }
            line.push_str(&piece);
            width += piece_width;
        }
        if blocks.is_empty() { item } else { item.describe(&line) }
    }

    /// `phases`: players get the menu; the console gets a list.
    async fn phases_command<P: Platform, U: PlayerHandle>(&self, bentobox: &BentoBox<Self>, call: &CommandCall<'_, P, U>) -> Result<(), Fail> {
        if call.user.is_player() {
            if let Some(player) = call.platform.player(&call.user.id()) {
                let can_set = player.has_permission(&bentobox.permission_node("island.setcount")).await;
                let panel = self.phases_panel(bentobox, &player.locale(), &player.id(), can_set, 0);
                bentobox.open_panel(call.platform, &player, panel).await;
            }
            return Ok(());
        }
        bentobox.tell(call.user, "aoneblock.commands.phases.title", &[]);
        let language = call.user.locale();
        for phase in &self.phases.phases {
            // Java shows these two as an item's name and description in a panel.
            let name = bentobox.tr(&language, "aoneblock.commands.phases.name-syntax", &[("name", &phase.name)]);
            let blocks = bentobox.tr(&language, "aoneblock.commands.phases.description-syntax", &[("number", &phase.start.to_string())]);
            call.user.send_message(&format!("{name} <gray>-</gray> {blocks}"));
        }
        Ok(())
    }

    /// `bossbar` and `actionbar`: each turns one part of the progress display off or on
    /// for the player.
    async fn display_command<P: Platform, U: PlayerHandle>(&self, name: &str, bentobox: &BentoBox<Self>, call: &CommandCall<'_, P, U>) -> Result<(), Fail> {
        let (setting, on) = if name == "bossbar" { (HIDE_BAR, self.config.bossbar) } else { (HIDE_ACTION_BAR, self.config.actionbar) };
        if !on {
            return Err(Fail::key("aoneblock.actionbar.not-active", &[]));
        }
        let id = call.user.id();
        let hide = bentobox.player_meta(&id, setting).as_deref() != Some("true");
        bentobox.set_player_meta(&id, setting, hide.then_some("true"));
        bentobox.tell(call.user, &format!("aoneblock.commands.island.{name}.status_{}", if hide { "off" } else { "on" }), &[]);
        if let Ok(island) = bentobox.own_island(&id) {
            bentobox.show_status(call.platform, &island, None).await;
        }
        Ok(())
    }

    /// `respawn-block`: puts the magic block back if something has taken it away.
    async fn respawn_block_command<P: Platform, U: PlayerHandle>(&self, bentobox: &BentoBox<Self>, call: &CommandCall<'_, P, U>) -> Result<(), Fail> {
        let island = bentobox.own_island(&call.user.id())?;
        let chunk = (island.center.x >> 4, island.center.z >> 4);
        let world = call.platform.world(&island.world).filter(|world| world.chunks_loaded(chunk, chunk));
        let Some(world) = world else {
            return Err(Fail::key("general.errors.wrong-world", &[]));
        };
        let center = island.center;
        if matches!(world.get_block(center).as_str(), "minecraft:air" | "minecraft:bedrock" | "minecraft:void_air" | "minecraft:cave_air") {
            let next = self.replacement(&island, self.block_number(&island.unique_id));
            let block = if next.contents.is_empty() && !next.block.is_empty() { next.block } else { "minecraft:grass_block".into() };
            world.set_block(center, &block).await.map_err(|e| Fail::key("general.errors.general", &[("error", &e.0)]))?;
            bentobox.tell(call.user, "aoneblock.commands.respawn-block.block-respawned", &[]);
        } else {
            let at = [f64::from(center.x) + 0.5, f64::from(center.y) + 0.5, f64::from(center.z) + 0.5];
            world.spawn_particles(at, "minecraft:happy_villager", 40, [0.6, 0.6, 0.6], 0.0);
            bentobox.tell(call.user, "aoneblock.commands.respawn-block.block-exist", &[]);
        }
        Ok(())
    }

    /// `sanity`: the chance of each thing in each phase, or in the phases whose names
    /// match.
    fn sanity_command<P: Platform, U: PlayerHandle>(&self, bentobox: &BentoBox<Self>, call: &CommandCall<'_, P, U>) -> Result<(), Fail> {
        let wanted = call.args.first().map(|name| name.to_ascii_lowercase());
        let matches = |phase: &&Phase| wanted.as_ref().is_none_or(|wanted| phase.name.to_ascii_lowercase().contains(wanted));
        let phases: Vec<&Phase> = self.phases.phases.iter().filter(matches).collect();
        if phases.is_empty() {
            return Err(Fail::key("aoneblock.commands.admin.setchest.unknown-phase", &[]));
        }
        for line in phases.into_iter().flat_map(sanity) {
            if call.user.is_player() { call.platform.log(false, &line) } else { call.user.send_message(&line) }
        }
        if call.user.is_player() {
            bentobox.tell(call.user, "aoneblock.commands.admin.sanity.see-console", &[]);
        }
        Ok(())
    }

    /// The player's `setcount`: an owner may go back to a count their island has already
    /// reached.
    async fn island_setcount_command<P: Platform, U: PlayerHandle>(
        &self,
        bentobox: &BentoBox<Self>,
        call: &CommandCall<'_, P, U>,
        count: &str,
    ) -> Result<(), Fail> {
        let id = call.user.id();
        let island = bentobox.own_island(&id)?;
        if island.owner.as_ref() != Some(&id) {
            return Err(Fail::key("general.errors.not-owner", &[]));
        }
        let count: u64 = count.parse().map_err(|_| Fail::key("general.errors.must-be-positive-number", &[("number", count)]))?;
        let lifetime = self.islands.lock().unwrap().get(&island.unique_id).map_or(0, |r| r.lifetime);
        if count > lifetime {
            return Err(Fail::key("aoneblock.commands.island.setcount.too-high", &[("number", &lifetime.to_string())]));
        }
        let now = call.platform.now_ms();
        bentobox.check_cooldown(call.skips_cooldowns, now, SET_COUNT_COOLDOWN, &id.0, None)?;
        bentobox.set_cooldown(now, SET_COUNT_COOLDOWN, &id.0, None, self.config.set_count_cooldown * 60);
        self.set_count(&island.unique_id, count, None);
        bentobox.tell(call.user, "aoneblock.commands.island.setcount.set", &[("number", &count.to_string())]);
        bentobox.show_status(call.platform, &island, Some(&id)).await;
        Ok(())
    }

    fn hologram(&self, center: BlockPos, text: &str) -> Option<Effect> {
        let ticks = (self.config.hologram_duration > 0).then(|| self.config.hologram_duration * 20);
        (self.config.holograms && !text.trim().is_empty()).then(|| Effect::Hologram { at: self.hologram_spot(center), text: text.to_string(), ticks })
    }

    /// The commands to run when an island leaves the phase called `old` (if there is one)
    /// for `new`, with the placeholders OneBlock knows filled in. The framework fills in
    /// `[player]` and `[owner]`.
    fn phase_commands(&self, island: &Island, old: &str, new: &Phase, first_time: bool) -> Vec<Effect> {
        let fill = |commands: &[String], phase: &str| Self::fill_commands(island, commands, phase, new.start);
        let effect = |commands: Vec<String>, what: String| Effect::Commands { owner: island.owner.clone(), commands, what };
        let mut effects = Vec::new();
        if let Some(old) = self.phases.phases.iter().find(|p| p.name == old) {
            effects.push(effect(fill(&old.end_commands, &old.name), format!("end of {}", old.name)));
            if first_time {
                effects.push(effect(fill(&old.end_commands_first_time, &old.name), format!("first time completing {}", old.name)));
            }
        }
        effects.push(effect(fill(&new.start_commands, &new.name), format!("start of {}", new.name)));
        effects.retain(|e| !matches!(e, Effect::Commands { commands, .. } if commands.is_empty()));
        effects
    }

    /// What a break brings that makes `block_number` the island's count.
    fn replacement(&self, island: &Island, block_number: u64) -> Replacement {
        self.next(island, block_number).0
    }

    /// As [`replacement`](Self::replacement), and whether the break counts. A mob that
    /// leaves the magic block as it is has no block, and does not count, as in Java
    /// AOneBlock. One the phase file puts at a position does count: it would come for ever.
    fn next(&self, island: &Island, block_number: u64) -> (Replacement, bool) {
        let center = island.center;
        let mut queues = self.queues.lock().unwrap();
        let queue = queues.entry(island.unique_id.clone()).or_default();
        let selection = {
            let mut rng = self.rng.lock().unwrap();
            self.phases.select_ahead(block_number, queue, MAX_LOOK_AHEAD, || next_random(&mut rng))
        };
        let mut out = Replacement { lift_drops: true, contents: selection.chest, ..Default::default() };
        // Players hear the hostile mobs that are about to appear.
        let block = [f64::from(center.x) + 0.5, f64::from(center.y) + 0.5, f64::from(center.z) + 0.5];
        for entry in queue.iter().take(self.config.mob_warning.min(MAX_LOOK_AHEAD)) {
            if let Entry::Mob { entity, .. } = entry
                && let Some(sound) = warning_sound(entity)
            {
                out.effects.push(Effect::Sound { at: block, sound, volume: 1.0, pitch: 1.0 });
            }
        }
        let mut counts = true;
        match selection.entry {
            Entry::Block(block) => out.block = make_persistent(block),
            Entry::Chest | Entry::ChestWith(_) => out.block = "minecraft:chest".into(),
            Entry::Mob { entity, underlying } => {
                counts = underlying.is_some() || selection.fixed;
                out.block = make_persistent(underlying.unwrap_or_default());
                let (clear_blocks, water) = (self.config.mobs_clear_blocks, self.config.water_mob_protection);
                out.effects.push(Effect::Mob { at: [block[0], block[1] + 0.5, block[2]], kind: entity, clear_blocks, water });
                // The sound Java AOneBlock plays when a mob appears.
                out.effects.push(Effect::Sound { at: block, sound: "minecraft:entity.enderman.teleport".into(), volume: 1.0, pitch: 2.0 });
            }
        }
        out.effects.extend(selection.phase.holograms.get(&selection.position).and_then(|text| self.hologram(center, text)));
        // The last blocks before a boss are forewarned by a heartbeat that rises in pitch,
        // then a bell.
        let to_go = selection.phase.length.saturating_sub(selection.position);
        if let Some(finale) = selection.phase.finale.as_ref().filter(|f| self.config.phase_finales && (1..=f.warning).contains(&to_go)) {
            let nearness = 1.0 - to_go as f32 / finale.warning as f32;
            let above = [block[0], block[1] + 0.5, block[2]];
            out.effects.push(Effect::Sound { at: block, sound: "minecraft:entity.warden.heartbeat".into(), volume: 2.0, pitch: 0.5 + 1.5 * nearness });
            let count = 5 + (20.0 * nearness).round() as u32;
            out.effects.push(Effect::Particles { at: above, particle: "minecraft:raid_omen".into(), count, spread: [0.5, 0.2, 0.5], speed: 0.0 });
            if to_go == BELL_AT.min(finale.warning) {
                out.effects.push(Effect::Sound { at: block, sound: "minecraft:block.bell.resonate".into(), volume: 2.0, pitch: 0.8 });
            }
        }
        if selection.position == 0 {
            out.title = Some(format!("&a{}", selection.phase.name));
            out.effects.extend(biome(center, selection.phase.biome.as_ref()));
        }
        (out, counts)
    }
}

impl<A: AddonSet> GameMode for OneBlockWith<A> {
    type Addons = A;

    const NAME: &'static str = "OneBlock";

    fn settings(&self) -> &WorldSettings {
        &self.config.world
    }

    fn reload(&self, env: &Env) -> Result<(), String> {
        let (config, phases) = Self::read(env)?;
        self.config.set(config);
        self.phases.set(phases);
        // Blocks picked ahead of time came from the old phases.
        self.queues.lock().unwrap().clear();
        Ok(())
    }

    fn load(env: &Env) -> Result<Self, String> {
        let (config, phases) = Self::read(env)?;
        // RandomState is seeded by the system, which makes it a dependency-free seed source.
        let seed = std::hash::BuildHasher::hash_one(&std::collections::hash_map::RandomState::new(), 0u8);
        Self::new(config, phases, env.storage.clone(), seed)
    }

    async fn create_island<W: WorldAccess>(&self, world: &W, island: &Island) -> Result<(), PlatformError> {
        // The first block must be something to stand on, whatever the phase file says.
        let first = self.replacement(island, 0);
        let block = if first.contents.is_empty() && !first.block.is_empty() { first.block } else { "minecraft:grass_block".into() };
        world.set_block(island.center, &block).await
    }

    fn on_island_created(&self, bentobox: &BentoBox<Self>, island: &Island, language: &str) -> Vec<Effect> {
        let welcome = bentobox.tr(language, "aoneblock.island.starting-hologram", &[]);
        let first = self.phases.phases.first();
        let mut effects: Vec<Effect> = self.hologram(island.center, &welcome).into_iter().collect();
        effects.extend(biome(island.center, first.and_then(|p| p.biome.as_ref())));
        effects
    }

    fn island_status(&self, bentobox: &BentoBox<Self>, island: &Island, language: &str) -> IslandStatus {
        let record = self.islands.lock().unwrap().get(&island.unique_id).cloned().unwrap_or_default();
        let tr = |key: &str, vars: &[(&str, &str)]| bentobox.tr(language, &format!("aoneblock.{key}"), vars);
        let bar = |title: String, progress: f32| {
            self.config.bossbar.then(|| StatusBar { title, progress, color: tr("bossbar.color", &[]), style: tr("bossbar.style", &[]) })
        };
        // With a boss to beat there is no progress to show: its own bar is up during the
        // fight, and before it the players are told what hitting the block will do.
        if let Some(finale) = self.pending_finale(&record) {
            if bentobox.boss_on(&island.unique_id).is_some() {
                return IslandStatus::default();
            }
            let pending = tr("finale.pending", &[("name", &bentobox_core::text::to_plain(&finale.name))]);
            return IslandStatus { bar: bar(pending.clone(), 1.0), action_bar: self.config.actionbar.then_some(pending) };
        }
        let (phase, done) = self.phases.locate(record.block_number);
        let total = phase.length.max(1);
        let percent = done as f64 * 100.0 / total as f64;
        let numbers = [done.to_string(), total.to_string(), (total - done.min(total)).to_string(), format!("{}%", percent.round())];
        let vars = [("done", numbers[0].as_str()), ("total", &numbers[1]), ("togo", &numbers[2]), ("percent-done", &numbers[3]), ("phase-name", &phase.name)];
        IslandStatus {
            bar: bar(tr("bossbar.status", &vars), (percent / 100.0) as f32),
            action_bar: self.config.actionbar.then(|| tr("actionbar.status", &vars)),
        }
    }

    fn on_island_ambient(&self, island: &Island) -> Vec<Effect> {
        // Glyphs drift into the magic block, as they do into an enchanting table.
        let particle = self.config.magic_block_particle.clone();
        let at = [f64::from(island.center.x) + 0.5, f64::from(island.center.y) + 1.2, f64::from(island.center.z) + 0.5];
        let mut effects = Vec::new();
        if !particle.is_empty() {
            effects.push(Effect::Particles { at, particle, count: 6, spread: [0.4, 0.3, 0.4], speed: 0.6 });
        }
        // With no duration, holograms are meant to stay until replaced.
        if self.config.holograms && self.config.hologram_duration > 0 {
            effects.push(Effect::StaleHologram { at: self.hologram_spot(island.center) });
        }
        effects
    }

    fn on_block_damage(&self, island: &Island, pos: BlockPos) -> Vec<Effect> {
        let particle = self.config.magic_block_hit_particle.clone();
        if pos != island.center || particle.is_empty() {
            return Vec::new();
        }
        let at = [f64::from(pos.x) + 0.5, f64::from(pos.y) + 0.5, f64::from(pos.z) + 0.5];
        vec![Effect::Particles { at, particle, count: 14, spread: [0.45, 0.45, 0.45], speed: 0.3 }]
    }

    fn is_fixed_block(&self, island: &Island, pos: BlockPos) -> bool {
        pos == island.center
    }

    async fn remove_island<W: WorldAccess>(&self, world: &W, island: &Island) {
        // Take the magic block away at once so that the old island cannot be played on.
        // The framework then deletes the island's chunks.
        let chunk = (island.center.x >> 4, island.center.z >> 4);
        if world.chunks_loaded(chunk, chunk) {
            let _ = world.set_block(island.center, "minecraft:air").await;
        }
        self.islands.lock().unwrap().remove(&island.unique_id);
        self.queues.lock().unwrap().remove(&island.unique_id);
        let _ = self.storage.delete(TABLE, &island.unique_id);
    }

    fn commands(&self, root: Root) -> Vec<CommandSpec> {
        match root {
            Root::Player => vec![
                CommandSpec::game_mode("count", "count", true, "count", "aoneblock.commands.count"),
                // As in Java AOneBlock, these two are for operators unless the permission is given.
                CommandSpec::game_mode("phases", "phases", false, "phases", "aoneblock.commands.phases").for_ops(),
                CommandSpec::game_mode("setcount", "island.setcount", true, "island-setcount", "aoneblock.commands.island.setcount").for_ops(),
                CommandSpec::game_mode("bossbar", "island.bossbar", true, "bossbar", "aoneblock.commands.island.bossbar"),
                CommandSpec::game_mode("actionbar", "island.actionbar", true, "actionbar", "aoneblock.commands.island.actionbar"),
                CommandSpec::game_mode("respawnblock", "respawn-block", true, "respawn-block", "aoneblock.commands.respawn-block"),
            ],
            Root::Admin => vec![
                CommandSpec::game_mode("setcount", "admin.setcount", false, "setcount", "aoneblock.commands.admin.setcount").completing(&[Completes::Players]),
                CommandSpec::game_mode("sanity", "admin.sanity", false, "sanity", "aoneblock.commands.admin.sanity"),
            ],
        }
    }

    async fn command<P: Platform, U: PlayerHandle>(&self, name: &'static str, bentobox: &BentoBox<Self>, call: &CommandCall<'_, P, U>) -> Result<(), Fail> {
        let tell = |key: &str, vars: &[(&str, &str)]| bentobox.tell(call.user, &format!("aoneblock.commands.{key}"), vars);
        match (name, call.args) {
            ("count", []) => {
                let island = bentobox.own_island(&call.user.id())?;
                let number = self.block_number(&island.unique_id);
                let phase = &self.phases.locate(number).0.name;
                tell("count.info", &[("number", &number.to_string()), ("name", phase)]);
                Ok(())
            }
            ("phases", []) => self.phases_command(bentobox, call).await,
            ("bossbar" | "actionbar", []) => self.display_command(name, bentobox, call).await,
            ("respawn-block", []) => self.respawn_block_command(bentobox, call).await,
            ("sanity", names) if names.len() <= 1 => self.sanity_command(bentobox, call),
            ("island-setcount", [count]) => self.island_setcount_command(bentobox, call, count).await,
            ("setcount", [player, count, lifetime @ ..]) if lifetime.len() <= 1 => {
                let number = |text: &str| text.parse::<u64>().map_err(|_| Fail::key("general.errors.must-be-positive-number", &[("number", text)]));
                let count = number(count)?;
                let lifetime = lifetime.first().map(|l| number(l)).transpose()?;
                let island = bentobox.island_of_named(player)?;
                self.set_count(&island.unique_id, count, lifetime);
                tell("admin.setcount.set", &[("name", player), ("number", &count.to_string())]);
                if let Some(lifetime) = lifetime {
                    tell("admin.setcount.set-lifetime", &[("name", player), ("number", &lifetime.to_string())]);
                }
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
        vec![("phases_panel", include_str!("../panels/phases_panel.yml"))]
    }

    fn flags(&self) -> Vec<&'static OwnFlag> {
        vec![&MAGIC_BLOCK_FLAG]
    }

    fn mobs_named(&self) -> Vec<(String, String)> {
        let mut named = Vec::new();
        for phase in &self.phases.phases {
            let entries = phase.pool.iter().map(|(entry, _)| entry).chain(phase.fixed.values()).chain(&phase.first_block);
            let mobs = entries.filter_map(|entry| if let Entry::Mob { entity, .. } = entry { Some(entity) } else { None });
            let finale = phase.finale.iter().flat_map(|f| std::iter::once(&f.boss).chain(f.minions.iter().map(|(kind, _)| kind)));
            named.extend(mobs.chain(finale).map(|mob| (phase.name.clone(), mob.clone())));
        }
        named
    }

    fn break_flag(&self, island: &Island, pos: BlockPos) -> Option<Flag> {
        (pos == island.center).then_some(Flag::Own(&MAGIC_BLOCK_FLAG))
    }

    fn load_warnings(&self) -> Vec<String> {
        self.phases.warnings.clone()
    }

    async fn may_break<P: Platform, U: PlayerHandle>(
        &self,
        bentobox: &Arc<BentoBox<Self>>,
        platform: &P,
        island: &Island,
        pos: BlockPos,
        player: Option<&U>,
    ) -> Result<(), String> {
        if pos != island.center {
            return Ok(());
        }
        // Is the next block the start of a phase the island is not in yet?
        let record = self.islands.lock().unwrap().get(&island.unique_id).cloned().unwrap_or_default();
        let phase = self.phases.locate(self.phases.wrap(record.block_number + 1)).0;
        if phase.name == record.phase_name {
            return Ok(());
        }
        // The old phase's boss, if it has one, must be defeated first.
        if let Some(finale) = self.pending_finale(&record) {
            let waive = |this: &Self| this.update(&island.unique_id, |r| (r.finale_pending, r.finale_fails) = (String::new(), 0));
            if platform.world(&island.world).is_some_and(|w| w.is_peaceful()) {
                // No boss can exist in a peaceful world.
                waive(self);
            } else if let Some(name) = bentobox.boss_on(&island.unique_id) {
                let language = player.map_or_else(|| bentobox_core::locale::DEFAULT_LANGUAGE.to_string(), PlayerHandle::locale);
                return Err(bentobox.tr(&language, "aoneblock.finale.defeat-boss", &[("name", &name)]));
            } else {
                // Only a player can summon the boss.
                let Some(player) = player else { return Err(String::new()) };
                let players = bentobox.fighters(platform, island).len();
                let spec = self.boss_spec(island, &record, finale, players);
                if bentobox.start_boss(platform, island, spec, Some(&player.id())).await {
                    return Err(String::new());
                }
                // A boss that cannot be made does not hold the island back.
                waive(self);
            }
        }
        if phase.requirements.is_empty() {
            return Ok(());
        }
        // As in Java AOneBlock, only a player can meet requirements.
        let Some(player) = player else { return Err(String::new()) };
        let refuse = |key: &str, var: (&str, &str)| Err(bentobox.tr(&player.locale(), &format!("aoneblock.phase.{key}"), &[var]));
        for requirement in &phase.requirements {
            match requirement {
                Requirement::Permission(permission) => {
                    if !player.has_permission(permission).await {
                        return refuse("insufficient-permission", ("name", permission));
                    }
                }
                Requirement::Cooldown(seconds) => {
                    let waited = now_ms().saturating_sub(record.last_phase_change_time) / 1000;
                    if waited < *seconds {
                        return refuse("cooldown", ("number", &(seconds - waited).to_string()));
                    }
                }
                Requirement::Level(needed) => {
                    let level = bentobox.request("level", island).and_then(|level| level.parse::<i64>().ok());
                    if level.is_some_and(|level| level < *needed) {
                        return refuse("insufficient-level", ("number", &needed.to_string()));
                    }
                }
            }
        }
        Ok(())
    }

    async fn on_panel_click<P: Platform>(&self, bentobox: &Arc<BentoBox<Self>>, platform: &P, player: &P::Player, panel: &Panel, id: &str, _click: Click) {
        if panel.name != "phases" {
            return;
        }
        let page = if let Some(page) = id.strip_prefix("page:") {
            // The arrows.
            page.parse().unwrap_or(0)
        } else if let Some(start) = id.strip_prefix("phase:") {
            // A phase: the same as the setcount command.
            bentobox.command(platform, player, Root::Player, &["setcount", start]).await;
            panel.context.parse().unwrap_or(0)
        } else {
            return;
        };
        let can_set = player.has_permission(&bentobox.permission_node("island.setcount")).await;
        let panel = self.phases_panel(bentobox, &player.locale(), &player.id(), can_set, page);
        bentobox.open_panel(platform, player, panel).await;
    }

    fn on_boss_defeated(&self, _bentobox: &BentoBox<Self>, island: &Island, tag: &str, _killer: Option<&PlayerId>) -> Vec<Effect> {
        let mut first_time = false;
        self.update(&island.unique_id, |record| {
            first_time = record.defeated_finales.insert(tag.to_string());
            (record.finale_pending, record.finale_fails) = (String::new(), 0);
        });
        let Some(phase) = self.phases.phases.iter().find(|p| p.name == tag) else { return Vec::new() };
        let Some(finale) = &phase.finale else { return Vec::new() };
        let center = island.center;
        let top = [f64::from(center.x) + 0.5, f64::from(center.y) + 1.0, f64::from(center.z) + 0.5];
        let mut effects: Vec<Effect> = finale.drops.iter().map(|(item, count)| Effect::Drop { at: top, item: item.clone(), count: *count }).collect();
        effects.push(Effect::Sound { at: top, sound: "minecraft:ui.toast.challenge_complete".into(), volume: 2.0, pitch: 1.0 });
        effects.push(Effect::Particles { at: top, particle: "minecraft:totem_of_undying".into(), count: 80, spread: [0.5, 1.0, 0.5], speed: 0.4 });
        let mut run = |commands: &[String], what: String| {
            if !commands.is_empty() {
                let commands = Self::fill_commands(island, commands, tag, phase.start);
                effects.push(Effect::Commands { owner: island.owner.clone(), commands, what });
            }
        };
        run(&finale.commands, format!("defeating the boss of {tag}"));
        if first_time {
            run(&finale.first_time_commands, format!("first time defeating the boss of {tag}"));
        }
        effects
    }

    fn on_boss_retreated(&self, island: &Island, _tag: &str, player_died: bool) {
        // Each lost fight makes the next one easier.
        if player_died {
            self.update(&island.unique_id, |record| record.finale_fails += 1);
        }
    }

    fn on_block_break(&self, island: &Island, pos: BlockPos) -> BreakOutcome {
        if pos != island.center {
            return BreakOutcome::Allow;
        }
        let number = self.phases.wrap(self.block_number(&island.unique_id) + 1);
        let (mut replacement, counts) = self.next(island, number);
        if !counts {
            return BreakOutcome::Keep(replacement.effects);
        }
        let mut commands = Vec::new();
        let record = {
            let mut islands = self.islands.lock().unwrap();
            let record =
                islands.entry(island.unique_id.clone()).or_insert_with(|| OneBlockIsland { unique_id: island.unique_id.clone(), ..Default::default() });
            record.block_number = number;
            record.lifetime += 1;
            let phase = self.phases.locate(record.block_number).0;
            if record.phase_name != phase.name {
                // Only the first time round does the count keep up with the lifetime count.
                let first_time = record.block_number >= record.lifetime;
                commands = self.phase_commands(island, &record.phase_name, phase, first_time);
                record.phase_name = phase.name.clone();
                record.last_phase_change_time = now_ms();
            }
            // If that was the last block of the phase, its boss is next.
            self.arm(record);
            record.clone()
        };
        // A failed save only loses the count for this one block; the game goes on.
        let _ = storage::save(&*self.storage, TABLE, &record.unique_id, &record);
        replacement.effects.extend(commands);
        if replacement.block.is_empty() { BreakOutcome::Keep(replacement.effects) } else { BreakOutcome::Replace(replacement) }
    }
}

#[cfg(test)]
mod tests {
    use bentobox_core::testing::{FakePlatform, FakePlayer, FakeWorld, block_on};
    use bentobox_core::{Hurt, MemoryStorage, PlayerId, RanksManager};

    use super::*;

    fn island() -> Island {
        Island {
            unique_id: "OneBlock_1_0_0".into(),
            game_mode: "OneBlock".into(),
            world: "oneblock_world".into(),
            owner: Some(PlayerId("alice".into())),
            members: [(PlayerId("alice".into()), RanksManager::OWNER_RANK)].into(),
            center: BlockPos::new(0, 120, 0),
            range: 400,
            protection_range: 50,
            name: None,
            created_date: 1,
            homes: Default::default(),
            home_worlds: Default::default(),
            flags: Default::default(),
            max_homes: None,
            max_team_size: None,
            max_coop_size: None,
            max_trusted_size: None,
            spawn: false,
            spawn_points: Default::default(),
            bundle: None,
            built_in: Vec::new(),
        }
    }

    fn shipped_phases() -> Phases {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("resources");
        Phases::load(|path| std::fs::read_to_string(dir.join(path)).ok(), "26.4").unwrap()
    }

    fn oneblock(storage: Arc<MemoryStorage>) -> OneBlock {
        OneBlock::new(Config::default(), shipped_phases(), storage, 42).unwrap()
    }

    fn broken(ob: &OneBlock, island: &Island) -> Replacement {
        loop {
            match ob.on_block_break(island, island.center) {
                BreakOutcome::Replace(r) => return r,
                BreakOutcome::Keep(_) => {}
                other => panic!("expected a replacement, got {other:?}"),
            }
        }
    }

    #[test]
    fn a_mob_leaves_the_magic_block_and_does_not_count() {
        let ob = oneblock(Arc::new(MemoryStorage::default()));
        let island = island();
        ob.set_count(&island.unique_id, 30, None);
        let cow = |underlying| Entry::Mob { entity: "minecraft:cow".into(), underlying };
        let stone = || Entry::Block("minecraft:stone".into());
        let queue = [cow(None), cow(Some("minecraft:dirt".into())), stone(), stone(), stone(), stone()];
        ob.queues.lock().unwrap().insert(island.unique_id.clone(), queue.into());
        let is_cow = |e: &Effect| matches!(e, Effect::Mob { at: [0.5, 121.0, 0.5], kind, clear_blocks: true, water: true } if kind == "minecraft:cow");

        let BreakOutcome::Keep(effects) = ob.on_block_break(&island, island.center) else { panic!("the block was taken") };
        assert!(effects.iter().any(is_cow), "{effects:?}");
        assert_eq!((ob.block_number(&island.unique_id), ob.lifetime(&island.unique_id)), (30, 0));
        // One with a block of its own takes the place of the magic block, and counts.
        let BreakOutcome::Replace(new) = ob.on_block_break(&island, island.center) else { panic!("the block was kept") };
        assert!(new.block == "minecraft:dirt" && new.effects.iter().any(is_cow), "{new:?}");
        assert_eq!((ob.block_number(&island.unique_id), ob.lifetime(&island.unique_id)), (31, 1));
    }

    #[test]
    fn magic_block_follows_the_plains_phase_and_counts_up() {
        let storage = Arc::new(MemoryStorage::default());
        let ob = oneblock(storage.clone());
        let island = island();
        // Plains fixes positions 1 and 2 as grass and 3 to 5 as oak logs.
        let first: Vec<_> = (0..5).map(|_| broken(&ob, &island).block).collect();
        assert_eq!(first, ["minecraft:grass_block", "minecraft:grass_block", "minecraft:oak_log", "minecraft:oak_log", "minecraft:oak_log"]);
        let mut chests = 0;
        let mut mobs = 0;
        while ob.block_number(&island.unique_id) < 699 {
            let r = match ob.on_block_break(&island, island.center) {
                BreakOutcome::Replace(r) => r,
                BreakOutcome::Keep(_) => {
                    mobs += 1;
                    continue;
                }
                other => panic!("{other:?}"),
            };
            assert!(r.lift_drops && r.title.is_none());
            assert!(r.block.starts_with("minecraft:"));
            chests += usize::from(r.block == "minecraft:chest");
        }
        // Chests are 200 and mobs 665 of 12115 in the pool: expect roughly 11 and 38.
        assert!((2..40).contains(&chests), "{chests} chests");
        assert!((10..90).contains(&mobs), "{mobs} mobs");
        assert_eq!(ob.block_number(&island.unique_id), 699);

        // Block 700 starts the Underground phase and announces it.
        let r = broken(&ob, &island);
        assert_eq!(r.title.as_deref(), Some("&aUnderground"));

        // The count is saved.
        let again = oneblock(storage);
        assert_eq!(again.block_number(&island.unique_id), 700);
        assert_eq!(again.lifetime(&island.unique_id), 700);
    }

    #[test]
    fn the_count_wraps_after_the_last_phase_but_lifetime_keeps_going() {
        let storage = Arc::new(MemoryStorage::default());
        let last = shipped_phases().total_length() - 1;
        storage::save(
            &*storage,
            TABLE,
            "OneBlock_1_0_0",
            &OneBlockIsland { unique_id: "OneBlock_1_0_0".into(), block_number: last, lifetime: last, ..Default::default() },
        )
        .unwrap();
        let ob = oneblock(storage);
        let island = island();
        let r = broken(&ob, &island);
        assert_eq!(ob.block_number(&island.unique_id), 0);
        assert_eq!(ob.lifetime(&island.unique_id), last + 1);
        assert_eq!(r.title.as_deref(), Some("&aPlains"));
    }

    #[test]
    fn set_count_moves_the_island_through_the_phases() {
        let storage = Arc::new(MemoryStorage::default());
        let ob = oneblock(storage.clone());
        let island = island();
        ob.set_count(&island.unique_id, 699, Some(5000));
        assert_eq!(broken(&ob, &island).title.as_deref(), Some("&aUnderground"));
        let again = oneblock(storage);
        assert_eq!((again.block_number(&island.unique_id), again.lifetime(&island.unique_id)), (700, 5001));
    }

    #[test]
    fn every_added_command_has_help_text_in_every_shipped_language_file() {
        let ob = oneblock(Arc::new(MemoryStorage::default()));
        let mut locales = bentobox_core::Locales::default();
        for (language, text) in ob.locales() {
            locales.add(language, text).unwrap();
        }
        assert!(locales.languages().len() > 10, "{:?}", locales.languages());
        for root in [Root::Player, Root::Admin] {
            for spec in ob.commands(root) {
                assert!(locales.has(&format!("{}.description", spec.locale_key())));
            }
        }
        let info = locales.get("en_us", "aoneblock.commands.count.info", &[("number", "10"), ("name", "Plains")]);
        assert_eq!(bentobox_core::text::to_plain(&info), "You are on block 10 in the Plains phase");
    }

    #[test]
    fn phases_bring_their_hologram_and_biome() {
        let ob = oneblock(Arc::new(MemoryStorage::default()));
        let island = island();
        let (phase, _) = ob.phases.locate(0);
        let (line, text) = phase.holograms.iter().next().expect("the first phase has a hologram");
        let spot = [f64::from(island.center.x) + 0.5, f64::from(island.center.y) + 1.1, f64::from(island.center.z) + 0.5];

        let at_line = ob.replacement(&island, phase.start + line);
        assert!(at_line.effects.contains(&Effect::Hologram { at: spot, text: text.clone(), ticks: Some(200) }));
        let start = ob.replacement(&island, phase.start);
        let biome = Effect::Biome { center: island.center, radius: 4, biome: phase.biome.clone().unwrap() };
        assert!(start.effects.contains(&biome), "{:?}", start.effects);
        // A hostile mob waiting in the queue is heard before it appears.
        ob.queues.lock().unwrap().get_mut(&island.unique_id).unwrap()[1] = Entry::Mob { entity: "minecraft:creeper".into(), underlying: None };
        let warned = ob.replacement(&island, phase.start + 30);
        let sound = "minecraft:entity.creeper.primed".to_string();
        assert!(warned.effects.iter().any(|e| matches!(e, Effect::Sound { sound: s, .. } if *s == sound)), "{:?}", warned.effects);
        ob.queues.lock().unwrap().clear();
        // Blocks with neither leave the world alone.
        let plain = (1..50).map(|n| ob.replacement(&island, phase.start + n)).find(|r| r.effects.is_empty());
        assert!(plain.is_some());
    }

    #[test]
    fn changing_phase_runs_the_old_phases_end_commands_then_the_new_ones_start_commands() {
        let ob = oneblock(Arc::new(MemoryStorage::default()));
        let island = island();
        let mut phases = ob.phases.phases.clone();
        phases[0].end_commands = vec!["say [phase] done at [blocks]".into()];
        phases[0].end_commands_first_time = vec!["give [player] diamond".into()];
        phases[1].start_commands = vec!["say welcome to [phase], level [level]".into()];
        let ob = OneBlock { phases: Reloadable::new(Phases { phases, ..(*ob.phases).clone() }), ..ob };
        let (first, second) = (ob.phases.phases[0].clone(), ob.phases.phases[1].clone());

        let commands = |first_time| {
            let effects = ob.phase_commands(&island, &first.name, &second, first_time);
            effects
                .into_iter()
                .map(|e| match e {
                    Effect::Commands { commands, .. } => commands.join("; "),
                    other => panic!("{other:?}"),
                })
                .collect::<Vec<_>>()
        };
        let (end, start) = (format!("say {} done at {}", first.name, second.start), format!("say welcome to {}, level [level]", second.name));
        assert_eq!(commands(true), [end.clone(), "give [player] diamond".to_string(), start.clone()]);
        assert_eq!(commands(false), [end, start.clone()]);
        // A new island has no phase to end.
        let fresh = ob.phase_commands(&island, "", &second, true);
        assert_eq!(fresh.len(), 1);
    }

    /// A player for tests: holds the permissions listed, hears messages.
    #[derive(Default)]
    struct Tester {
        permissions: Vec<&'static str>,
    }

    impl PlayerHandle for Tester {
        async fn has_permission(&self, node: &str) -> bool {
            self.permissions.contains(&node)
        }
        fn id(&self) -> PlayerId {
            PlayerId("tester".into())
        }
        fn name(&self) -> String {
            "tester".into()
        }
        fn send_message(&self, _message: &str) {}
        fn position(&self) -> [f64; 3] {
            [0.0; 3]
        }
        fn world(&self) -> String {
            String::new()
        }
    }

    #[test]
    fn a_phase_with_requirements_holds_the_island_at_the_end_of_the_one_before() {
        let storage = Arc::new(MemoryStorage::default());
        let ob = oneblock(storage.clone());
        let mut phases = ob.phases.phases.clone();
        phases[1].requirements = vec![Requirement::Permission("ready.for.battle".into()), Requirement::Cooldown(60)];
        // Plains ends with a boss, which is another test's business.
        let config = Config { phase_finales: false, ..Default::default() };
        let ob = OneBlock::new(config, Phases { phases, ..(*ob.phases).clone() }, storage.clone(), 1).unwrap();
        let (bentobox, platform, _alice, _made) = loaded("requirements");
        let island = island();
        let last_of_first = ob.phases.phases[1].start - 1;
        let may = |ob: &OneBlock, player: Option<&Tester>| {
            let result = block_on(ob.may_break(&bentobox, &platform, &island, island.center, player));
            result.map_err(|m| bentobox_core::text::to_plain(&m))
        };

        // Within a phase nothing is asked.
        ob.set_count(&island.unique_id, 5, None);
        assert_eq!(may(&ob, None), Ok(()));
        // At the last block of the phase, the next phase's requirements apply.
        ob.set_count(&island.unique_id, last_of_first, None);
        let (plain, ready) = (Tester::default(), Tester { permissions: vec!["ready.for.battle"] });
        assert_eq!(may(&ob, Some(&plain)), Err("You can proceed no further until you obtain the ready.for.battle permission!".into()));
        assert_eq!(may(&ob, None), Err(String::new()), "nobody to ask");
        // With the permission, the cooldown since the last change of phase still holds.
        ob.islands.lock().unwrap().get_mut(&island.unique_id).unwrap().last_phase_change_time = now_ms() - 30_000;
        let wait = may(&ob, Some(&ready)).unwrap_err();
        assert!(wait == "Next phase will be available in 30 seconds!" || wait == "Next phase will be available in 29 seconds!", "{wait}");
        ob.islands.lock().unwrap().get_mut(&island.unique_id).unwrap().last_phase_change_time = now_ms() - 61_000;
        assert_eq!(may(&ob, Some(&ready)), Ok(()));
        // Other blocks are never held.
        assert_eq!(block_on(ob.may_break(&bentobox, &platform, &island, BlockPos::new(3, 120, 3), None::<&Tester>)), Ok(()));
    }

    /// OneBlock loaded into the framework with its shipped phases, a fake server, and a
    /// player who has made an island and stands on it.
    fn loaded(test: &str) -> (Arc<BentoBox<OneBlock>>, FakePlatform, FakePlayer, Island) {
        // Loading writes the phase and locale files, so give it a folder to throw away.
        let data_dir = std::env::temp_dir().join(format!("bentobox-oneblock-test-{}-{test}", std::process::id()));
        let env = Env { data_dir: data_dir.clone(), storage: Arc::new(MemoryStorage::default()), minecraft_version: "26.4".into(), blocks: Default::default() };
        let bentobox = Arc::new(BentoBox::<OneBlock>::load(&env).unwrap());
        let _ = std::fs::remove_dir_all(&data_dir);
        let platform = FakePlatform::with_world(FakeWorld::default());
        let alice = platform.join("alice");
        bentobox.island_command(&platform, &alice);
        platform.run_ticks();
        let island = bentobox.own_island(&alice.id()).ok().unwrap();
        (bentobox, platform, alice, island)
    }

    #[test]
    fn the_magic_block_is_for_those_the_island_lets_break_it() {
        let (bb, platform, alice, mut island) = loaded("magic-block-flag");
        let bob = platform.join("bob");
        assert!(mine(&bb, &platform, &alice, &island).is_ok());
        let refused = mine(&bb, &platform, &bob, &island).unwrap_err();
        assert!(refused.contains("Your rank cannot break the magic block!"), "{refused}");
        // A coop player may, though the island's other blocks are not theirs to break.
        island.members.insert(bob.id(), RanksManager::COOP_RANK);
        bb.islands.lock().unwrap().save(island.clone()).unwrap();
        assert!(mine(&bb, &platform, &bob, &island).is_ok());
        let other = BlockPos::new(island.center.x, island.center.y + 1, island.center.z);
        assert_eq!(bb.break_flag(&island.world, other), Flag::BreakBlocks);
        assert!(may(&bb, &bob, &island.world, other).is_err() && may(&bb, &alice, &island.world, other).is_ok());
        // And closed to all but the owner.
        island.flags.insert("MAGIC_BLOCK".into(), RanksManager::OWNER_RANK);
        bb.islands.lock().unwrap().save(island.clone()).unwrap();
        assert!(mine(&bb, &platform, &alice, &island).is_ok() && mine(&bb, &platform, &bob, &island).is_err());
    }

    #[test]
    fn leaves_are_placed_to_stay() {
        let stay = |block: &str| make_persistent(block.to_string());
        assert_eq!(stay("minecraft:oak_leaves"), "minecraft:oak_leaves[persistent=true]");
        assert_eq!(stay("minecraft:oak_leaves[distance=3]"), "minecraft:oak_leaves[distance=3,persistent=true]");
        assert_eq!(stay("minecraft:oak_leaves[persistent=false]"), "minecraft:oak_leaves[persistent=false]");
        assert_eq!(stay("minecraft:oak_log"), "minecraft:oak_log");
    }

    /// Asks the flag that guards a block whether a player may break it.
    fn may(bb: &BentoBox<OneBlock>, player: &FakePlayer, world: &str, pos: BlockPos) -> Result<(), String> {
        let holds = async |node: &str| player.has_permission(node).await;
        let result = block_on(bb.check(world, pos, &player.id(), &player.locale(), &holds, bb.break_flag(world, pos)));
        result.map_err(|m| bentobox_core::text::to_plain(&m))
    }

    /// Mines the magic block as a player would: asks first, then breaks.
    fn mine(bb: &Arc<BentoBox<OneBlock>>, platform: &FakePlatform, player: &FakePlayer, island: &Island) -> Result<Replacement, String> {
        may(bb, player, &island.world, island.center)?;
        block_on(bb.may_break(platform, &island.world, island.center, Some(player))).map_err(|m| bentobox_core::text::to_plain(&m))?;
        loop {
            match bb.block_break(&island.world, island.center) {
                BreakOutcome::Replace(r) => return Ok(r),
                BreakOutcome::Keep(_) => {}
                other => panic!("expected a replacement, got {other:?}"),
            }
        }
    }

    #[test]
    fn a_phase_with_a_finale_ends_with_a_boss_that_must_be_beaten() {
        let (bb, platform, alice, island) = loaded("finale");
        let world = platform.world.clone().unwrap();
        let id = &island.unique_id;
        let last_of_plains = bb.game_mode.phases.phases[1].start - 1;
        let record = || bb.game_mode.islands.lock().unwrap()[id].clone();
        let sounds = |r: &Replacement| -> Vec<String> {
            r.effects.iter().filter_map(|e| if let Effect::Sound { sound, .. } = e { Some(sound.clone()) } else { None }).collect()
        };

        // The last blocks are forewarned by a heartbeat, and a bell five from the end.
        bb.game_mode.set_count(id, last_of_plains - 25, None);
        assert!(!sounds(&mine(&bb, &platform, &alice, &island).unwrap()).iter().any(|s| s.contains("heartbeat")));
        bb.game_mode.set_count(id, last_of_plains - 5, None);
        let heard = sounds(&mine(&bb, &platform, &alice, &island).unwrap());
        assert!(heard.iter().any(|s| s.contains("warden.heartbeat")) && heard.iter().any(|s| s.contains("bell")), "{heard:?}");

        // Mining the last block arms the boss; the next hit summons it instead of mining.
        bb.game_mode.set_count(id, last_of_plains - 1, None);
        mine(&bb, &platform, &alice, &island).unwrap();
        assert_eq!(record().finale_pending, "Plains");
        assert_eq!(mine(&bb, &platform, &alice, &island), Err(String::new()));
        let mobs = world.mobs.borrow().clone();
        assert_eq!(mobs.len(), 3, "the boss and two zombies");
        assert!(mobs[0].boss && mobs[0].spec.kind == "minecraft:giant" && mobs[0].health == 100.0, "{:?}", mobs[0]);
        assert_eq!(mobs[0].target, Some(alice.id()));
        assert_eq!(mobs[0].pos, [0.5, f64::from(island.center.y) + 1.0, 0.5]);
        assert!(alice.heard().contains("The Colossus rises from the magic block!"), "{}", alice.heard());
        assert_eq!(platform.bars.borrow().values().next().unwrap().2, vec![alice.id()]);
        assert_eq!(*world.lightning.borrow(), 1);
        // The block stays sealed, and only players can hurt the boss.
        assert_eq!(mine(&bb, &platform, &alice, &island), Err("The magic block is sealed until The Colossus is defeated!".into()));
        assert_eq!(record().block_number, last_of_plains);
        assert!(bb.boss_hurt(&platform, 0, Hurt::Other));
        assert!(!bb.boss_hurt(&platform, 0, Hurt::Player(alice.id())));
        // A boss that wanders off the island is brought back, and the bar follows its health.
        world.mobs.borrow_mut()[0].pos = [900.0, 100.0, 0.0];
        world.mobs.borrow_mut()[0].health = 25.0;
        block_on(bb.tick_bosses(&platform));
        assert_eq!(world.mobs.borrow()[0].pos[0], 0.5);
        assert_eq!(platform.bars.borrow().values().next().unwrap().1, 0.25);

        // Killing it drops the loot, clears the minions and opens the next phase.
        world.mobs.borrow_mut()[0].alive = false;
        bb.mob_died(&platform, 0);
        platform.run_ticks();
        assert_eq!(*world.drops.borrow(), ["8 minecraft:iron_ingot", "8 minecraft:bread"]);
        assert!(world.mobs.borrow().iter().all(|m| !m.alive));
        assert!(platform.bars.borrow().is_empty());
        assert!(alice.last_message().contains("The Colossus has been defeated!"), "{}", alice.last_message());
        assert!(record().defeated_finales.contains("Plains") && record().finale_pending.is_empty());
        mine(&bb, &platform, &alice, &island).unwrap();
        assert_eq!(record().phase_name, "Underground");
    }

    #[test]
    fn a_boss_that_turns_into_a_zombie_is_brought_back_as_hurt_as_it_was() {
        let (bb, platform, alice, island) = loaded("zombified");
        let world = platform.world.clone().unwrap();
        // Alice being there keeps the chunk loaded.
        world.loaded.borrow_mut().push((0, 0));
        let spec = |kind: &str| bentobox_core::BossSpec {
            boss: bentobox_core::MobSpec { kind: kind.into(), health: 100.0, ..Default::default() },
            minions: vec![("minecraft:zombie".into(), 1)],
            home: [0.5, 121.0, 0.5],
            ..Default::default()
        };
        assert!(block_on(bb.start_boss(&platform, &island, spec("minecraft:piglin_brute"), Some(&alice.id()))));
        assert!(bb.is_fight_mob(0) && bb.is_fight_mob(1) && !bb.is_fight_mob(2));
        // Its own blasts, and any fireball while it lasts, leave the island alone.
        assert!(bb.is_fight_blast(&island.world, 0, "creeper", [0.0; 3]) && bb.is_fight_blast(&island.world, 77, "fireball", [0.0; 3]));
        assert!(!bb.is_fight_blast(&island.world, 77, "creeper", [0.0; 3]) && !bb.is_fight_blast("world", 77, "fireball", [0.0; 3]));
        world.mobs.borrow_mut()[0].health = 40.0;
        block_on(bb.tick_bosses(&platform));

        // The server puts a zombie in its place.
        world.mobs.borrow_mut()[0].alive = false;
        let zombie = bentobox_core::MobSpec { kind: "minecraft:zombified_piglin".into(), ..Default::default() };
        block_on(world.spawn_mob([1.5, 121.0, 0.5], &zombie, false));
        block_on(bb.tick_bosses(&platform));
        let alive: Vec<(String, f32)> = world.mobs.borrow().iter().filter(|m| m.alive).map(|m| (m.spec.kind.clone(), m.health)).collect();
        assert_eq!(alive, [("minecraft:zombie".to_string(), 20.0), ("minecraft:piglin_brute".to_string(), 40.0)]);
        assert!(bb.boss_on(&island.unique_id).is_some());

        // Any other boss that vanishes has left.
        block_on(bb.stop_boss(&platform, &island.unique_id));
        assert!(block_on(bb.start_boss(&platform, &island, spec("minecraft:husk"), None)));
        block_on(bb.tick_bosses(&platform));
        world.mobs.borrow_mut().iter_mut().for_each(|m| m.alive = false);
        block_on(bb.tick_bosses(&platform));
        assert!(bb.boss_on(&island.unique_id).is_none());
    }

    #[test]
    fn the_phases_menu_lists_every_phase_over_two_pages() {
        let (bb, platform, alice, _island) = loaded("phases-menu");
        let plain = |text: &str| bentobox_core::text::to_plain(text);
        block_on(bb.command(&platform, &alice, Root::Player, &["phases"]));
        let shown = || platform.panels.borrow()[&alice.id()].clone();
        assert_eq!((plain(&shown().title), shown().rows, shown().items.len()), ("OneBlock Phases".to_string(), 5, 45));
        // Plains is first, inside the border, and shimmers because Alice is in it.
        let plains = shown().items[10].clone();
        assert_eq!((plain(&plains.name), plains.icon.as_str(), plains.glow), ("Plains".to_string(), "minecraft:grass_block", true));
        let lore: Vec<String> = plains.lore.iter().map(|l| plain(l)).collect();
        assert_eq!(lore[0], "Starts after breaking 0 blocks.");
        assert_eq!(lore[1], "Biome: Plains");
        assert!(lore[2].starts_with("Blocks in phase - ") && lore.len() > 3, "{lore:?}");
        assert!(lore.iter().all(|l| l.chars().count() <= 52), "{lore:?}");
        assert!(!lore.last().unwrap().ends_with(','), "{lore:?}");
        assert_eq!(shown().items[0].icon, "minecraft:black_stained_glass_pane");
        assert!(!shown().items[11].glow);
        // All the shipped phases fit on one page, so there are no arrows.
        let count = bb.game_mode.phases.phases.len();
        assert!(count <= 21, "{count} phases");
        let shown_phases = shown().items.iter().filter(|i| i.icon != "minecraft:black_stained_glass_pane").count();
        assert_eq!(shown_phases, count);
        assert!(shown().items.iter().all(|i| i.id.is_empty()));
        // With more phases than fit there is a second page, and arrows to turn to it.
        let mut many = shipped_phases();
        let extra: Vec<Phase> = (0..12).map(|i| Phase { name: format!("Extra {i}"), ..many.phases[0].clone() }).collect();
        many.phases.extend(extra);
        let total = many.phases.len();
        let ob = OneBlock::new(Config::default(), many, Arc::new(MemoryStorage::default()), 1).unwrap();
        let first = ob.phases_panel(&bb, "en_us", &alice.id(), false, 0);
        assert_eq!(first.items[18].icon, "minecraft:black_stained_glass_pane", "no page before the first");
        assert_eq!((plain(&first.items[26].name), first.items[26].id.as_str()), ("Next Page".to_string(), "page:1"));
        // The arrow is the template's, with the page it leads to as its count and the
        // template's tooltip under its description.
        assert_eq!((first.items[26].icon.as_str(), first.items[26].count), ("minecraft:tipped_arrow", 2));
        assert_eq!(plain(first.items[26].lore.last().unwrap()), "Click to view next page.");
        block_on(ob.on_panel_click(&bb, &platform, &alice, &first, "page:1", Click::Left));
        let second = shown();
        assert_eq!(second.context, "1");
        assert_eq!((plain(&second.items[18].name), second.items[18].id.as_str()), ("Previous Page".to_string(), "page:0"));
        assert_eq!(second.items[26].icon, "minecraft:black_stained_glass_pane", "no page after the last");
        let phases_on = |panel: &Panel| panel.items.iter().filter(|i| i.icon != "minecraft:black_stained_glass_pane" && !i.icon.ends_with("arrow")).count();
        assert_eq!((phases_on(&first), phases_on(&second)), (21, total - 21));
    }

    #[test]
    fn progress_shows_in_a_bar_and_above_the_hotbar_and_can_be_turned_off() {
        let (bb, platform, alice, island) = loaded("status");
        let plain = |text: &str| bentobox_core::text::to_plain(text);
        let bar = || platform.bars.borrow().get(&format!("status:{}", island.unique_id)).cloned();
        bb.game_mode.set_count(&island.unique_id, 70, None);
        // The adapter shows the status after each break, with who broke the block.
        block_on(bb.show_status_at(&platform, &island.world, island.center, Some(&alice.id())));
        let (title, progress, viewers) = bar().unwrap();
        assert_eq!((plain(&title), progress, viewers), ("Phase blocks 70 / 700".to_string(), 0.1, vec![alice.id()]));
        assert_eq!(plain(alice.action_bars.borrow().last().unwrap()), "Phase: Plains | Blocks: 70 / 700 | Progression: 10%");

        // Each player can turn the two off for themselves.
        block_on(bb.command(&platform, &alice, Root::Player, &["bossbar"]));
        assert_eq!(alice.last_message(), "Bossbar turned off");
        assert_eq!(bar().unwrap().2, Vec::<PlayerId>::new());
        block_on(bb.command(&platform, &alice, Root::Player, &["actionbar"]));
        let lines = alice.action_bars.borrow().len();
        block_on(bb.show_status_at(&platform, &island.world, island.center, Some(&alice.id())));
        assert_eq!(alice.action_bars.borrow().len(), lines);
        block_on(bb.command(&platform, &alice, Root::Player, &["bossbar"]));
        assert_eq!(alice.last_message(), "Bossbar turned on");
        assert_eq!(bar().unwrap().2, vec![alice.id()]);

        // With the boss next, the bar says so; during the fight the boss's bar is alone.
        bb.game_mode.set_count(&island.unique_id, 699, None);
        block_on(bb.ambient(&platform));
        assert_eq!(plain(&bar().unwrap().0), "Phase boss: The Colossus - hit the magic block to face it");
        assert_eq!(mine(&bb, &platform, &alice, &island), Err(String::new()));
        block_on(bb.ambient(&platform));
        assert!(bar().is_none() && platform.bars.borrow().len() == 1);
        // The bar goes when the last player leaves the island.
        block_on(bb.stop_boss(&platform, &island.unique_id));
        block_on(bb.ambient(&platform));
        assert!(bar().is_some());
        *alice.at.borrow_mut() = Some(("world".into(), [0.0, 64.0, 0.0]));
        block_on(bb.ambient(&platform));
        assert!(bar().is_none());
    }

    #[test]
    fn the_magic_block_can_be_put_back_and_phases_checked() {
        let (bb, platform, alice, island) = loaded("respawn");
        let said = |args: &[&str]| {
            block_on(bb.command(&platform, &alice, Root::Player, args));
            alice.last_message()
        };
        // Far from the island its chunk is not loaded and nothing can be done.
        assert_eq!(said(&["respawnblock"]), "You are not in the right world to do that!");
        let world = platform.world.clone().unwrap();
        world.loaded.borrow_mut().push((island.center.x >> 4, island.center.z >> 4));
        assert_eq!(said(&["respawnblock"]), "Block exists, did not require respawning. I marked it for you.");
        assert!(format!("{:?}", world.particles.borrow()).contains("happy_villager"));
        block_on(world.set_block(island.center, "minecraft:air")).unwrap();
        assert_eq!(said(&["respawnblock"]), "Block respawned.");
        assert_ne!(world.get_block(island.center), "minecraft:air");

        let console = FakePlayer { id: "console", admin: true, console: true, ..Default::default() };
        block_on(bb.command(&platform, &console, Root::Admin, &["sanity", "plains"]));
        let report = console.heard();
        assert!(report.starts_with("Plains (700 blocks from 0): total weight"), "{report}");
        assert!(report.contains("  grass_block: ") && report.contains("Common chests:"), "{report}");
        assert!(!report.contains("Underground"));
        block_on(bb.command(&platform, &console, Root::Admin, &["sanity", "nowhere"]));
        assert_eq!(console.last_message(), "Unknown phase. Use tab-complete to see them");
    }

    #[test]
    fn the_owner_can_go_back_to_a_count_the_island_has_reached() {
        let (bb, platform, alice, island) = loaded("setcount");
        let said = |args: &[&str]| {
            block_on(bb.command(&platform, &alice, Root::Player, args));
            alice.last_message()
        };
        bb.game_mode.set_count(&island.unique_id, 900, Some(900));
        assert_eq!(said(&["setcount", "1000"]), "The maximum you can set is 900!");
        assert_eq!(said(&["setcount", "lots"]), "lots is not a valid positive number.");
        assert_eq!(said(&["setcount", "10"]), "Count set to 10.");
        assert_eq!(bb.game_mode.block_number(&island.unique_id), 10);
        assert!(said(&["setcount", "20"]).starts_with("You must wait 300s"), "{}", alice.last_message());
        // The phases menu offers the phases reached, other than the one the island is in.
        bb.clear_cooldown(SET_COUNT_COOLDOWN, &alice.id().0, None);
        block_on(bb.command(&platform, &alice, Root::Player, &["phases"]));
        let shown = || platform.panels.borrow()[&alice.id()].clone();
        assert_eq!((shown().items[10].id.as_str(), shown().items[11].id.as_str()), ("", "phase:700"));
        assert!(bb.panel_click(&platform, &alice.id(), 11, Click::Left));
        platform.run_ticks();
        assert_eq!(bb.game_mode.block_number(&island.unique_id), 700);
        assert!(shown().items[11].glow && shown().items[10].id == "phase:0");
    }

    #[test]
    fn a_boss_leaves_when_nobody_is_left_and_is_weaker_next_time() {
        let (bb, platform, alice, island) = loaded("retreat");
        let world = platform.world.clone().unwrap();
        let id = &island.unique_id;
        bb.game_mode.set_count(id, bb.game_mode.phases.phases[1].start - 1, None);
        assert_eq!(mine(&bb, &platform, &alice, &island), Err(String::new()));
        // Alice dies and respawns elsewhere; ten seconds later the boss gives up.
        bb.player_died(&island.world, alice.position());
        *alice.at.borrow_mut() = Some(("world".into(), [0.0, 64.0, 0.0]));
        for _ in 0..19 {
            block_on(bb.tick_bosses(&platform));
        }
        assert!(bb.boss_on(id).is_some());
        block_on(bb.tick_bosses(&platform));
        assert!(bb.boss_on(id).is_none() && world.mobs.borrow().iter().all(|m| !m.alive));
        assert_eq!(bb.game_mode.islands.lock().unwrap()[id].finale_fails, 1);
        // Back on the island, hitting the block summons it again, a tenth weaker, and
        // stronger for a second player.
        *alice.at.borrow_mut() = Some((island.world.clone(), [0.5, 121.0, 0.5]));
        let bob = platform.join("bob");
        *bob.at.borrow_mut() = Some((island.world.clone(), [3.5, 121.0, 0.5]));
        assert_eq!(mine(&bb, &platform, &alice, &island), Err(String::new()));
        assert_eq!(world.mobs.borrow().last().map(|m| m.spec.kind.clone()), Some("minecraft:zombie".into()));
        let boss = world.mobs.borrow().iter().rfind(|m| m.boss).cloned().unwrap();
        assert_eq!(boss.health, 135.0, "100 x 1.5 for two players x 0.9 for one lost fight");
        // In a peaceful world there is no boss to beat.
        block_on(bb.stop_boss(&platform, id));
        let peaceful = FakePlatform { world: Some(FakeWorld { peaceful: true, ..world.clone() }), ..platform.clone() };
        assert!(mine(&bb, &peaceful, &alice, &island).is_ok());
    }

    #[test]
    fn other_blocks_break_normally() {
        let ob = oneblock(Arc::new(MemoryStorage::default()));
        let island = island();
        assert_eq!(ob.on_block_break(&island, BlockPos::new(0, 121, 0)), BreakOutcome::Allow);
        assert_eq!(ob.block_number(&island.unique_id), 0);
    }

    #[test]
    fn default_config_survives_a_toml_round_trip() {
        // As the file is written: with a comment over the settings.
        let text = bentobox_core::config::to_commented_toml(&Config::default()).unwrap();
        assert!(text.contains("\n# Friendly name for this world."), "{text}");
        assert_eq!(toml::from_str::<Config>(&text).unwrap(), Config::default());
        // A partial file keeps OneBlock's own defaults for everything it leaves out.
        let partial: Config = bentobox_core::gamemode::parse_config("[world]\nisland-height = 80\n").unwrap();
        assert_eq!(partial.world.island_height, 80);
        assert_eq!(partial.world.world_name, "oneblock_world");
        assert_eq!(partial.world.player_command_aliases, ["ob", "oneblock"]);
    }
}
