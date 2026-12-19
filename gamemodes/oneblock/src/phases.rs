//! Phases: what the magic block turns into as the block count goes up.
//!
//! Reads the same files as Java OneBlock: `phases_index.yml`, and in `phases/` one
//! `<name>.yml` plus an optional `<name>_chests.yml` per phase. Parts of the Java format
//! that are not supported yet are skipped and reported in [`Phases::warnings`].

use std::collections::{BTreeMap, VecDeque};

pub use bentobox_core::ChestItem;
use bentobox_core::BlockSpec;
use serde_yaml_ng::Value;

/// Something the magic block can become.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    /// A block id such as `minecraft:stone`.
    Block(String),
    /// A chest filled from the phase's chest tables.
    Chest,
    /// A chest holding one of this item.
    ChestWith(String),
    /// A mob spawned on top of the magic block, which becomes `underlying`.
    Mob { entity: String, underlying: String },
}

/// Chest rarities, with Java OneBlock's fixed chances out of 100.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rarity {
    Common,
    Uncommon,
    Rare,
    Epic,
}

impl Rarity {
    const ALL: [(Rarity, u64); 4] =
        [(Rarity::Common, 62), (Rarity::Uncommon, 25), (Rarity::Rare, 9), (Rarity::Epic, 4)];

    fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_uppercase().as_str() {
            "COMMON" => Some(Self::Common),
            "UNCOMMON" => Some(Self::Uncommon),
            "RARE" => Some(Self::Rare),
            "EPIC" => Some(Self::Epic),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Phase {
    pub name: String,
    /// Block count at which this phase starts.
    pub start: u64,
    pub length: u64,
    pub first_block: Option<Entry>,
    /// Guaranteed entries by position within the phase.
    pub fixed: BTreeMap<u64, Entry>,
    /// Hologram text by position within the phase. Read but not shown yet.
    pub holograms: BTreeMap<u64, String>,
    pub biome: Option<String>,
    /// The item that stands for the phase in menus.
    pub icon: Option<String>,
    /// The weighted pool: blocks, mobs and chests together.
    pub pool: Vec<(Entry, u64)>,
    pub chests: Vec<(Rarity, Vec<ChestItem>)>,
    pub start_commands: Vec<String>,
    pub end_commands: Vec<String>,
    /// Run only the first time an island completes the phase.
    pub end_commands_first_time: Vec<String>,
    /// What must hold before an island may start this phase.
    pub requirements: Vec<Requirement>,
    /// The boss to defeat before the island can leave this phase.
    pub finale: Option<Finale>,
}

impl Phase {
    fn total_weight(&self) -> u64 {
        self.pool.iter().map(|e| e.1).sum()
    }
}

/// What the magic block becomes next.
#[derive(Clone, Debug, PartialEq)]
pub struct Selection<'a> {
    pub phase: &'a Phase,
    /// Position within the phase, from 0.
    pub position: u64,
    pub entry: Entry,
    /// Contents, when the entry is a chest.
    pub chest: Vec<ChestItem>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Phases {
    pub phases: Vec<Phase>,
    /// Where the block count jumps to after the last phase.
    pub goto_at_end: u64,
    /// Things in the files that were skipped or not understood.
    pub warnings: Vec<String>,
}

/// The boss that ends a phase. Numbers at 0 keep what the mob has by itself.
#[derive(Clone, Debug, PartialEq)]
pub struct Finale {
    /// Entity type of the boss.
    pub boss: String,
    /// Display name, as MiniMessage or with legacy codes.
    pub name: String,
    pub health: f64,
    pub scale: f64,
    pub damage: f64,
    pub speed: f64,
    /// True if a boss knocked into the void comes back; false lets the void kill it.
    pub void_respawn: bool,
    /// How many blocks before the end of the phase the omen starts. 0 for none.
    pub warning: u64,
    /// Mobs that come with the boss: entity type and how many.
    pub minions: Vec<(String, u32)>,
    /// Items dropped when the boss dies: item and how many.
    pub drops: Vec<(String, u32)>,
    /// Commands run every time the boss is defeated, and only the first time.
    pub commands: Vec<String>,
    pub first_time_commands: Vec<String>,
}

/// Something that must hold before an island may start a phase.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Requirement {
    /// The player breaking the block has this permission.
    Permission(String),
    /// This many seconds have passed since the island last changed phase.
    Cooldown(u64),
    /// The island's level is at least this. Needs the Level addon: without it the
    /// requirement is met.
    Level(i64),
}

/// `GRASS_BLOCK` or `minecraft:grass_block` to `minecraft:grass_block`.
pub fn material_id(name: &str) -> String {
    let lower = name.trim().to_ascii_lowercase();
    if lower.contains(':') { lower } else { format!("minecraft:{lower}") }
}

fn as_u64(v: &Value) -> Option<u64> {
    match v {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn as_f64(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn as_str(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// Compares dotted versions such as `1.21.6` and `26.3`. Missing parts count as 0.
fn version_at_least(server: &str, required: &str) -> bool {
    let parts = |s: &str| s.split(|c: char| !c.is_ascii_digit()).filter_map(|p| p.parse::<u64>().ok()).collect::<Vec<_>>();
    let (s, r) = (parts(server), parts(required));
    for i in 0..s.len().max(r.len()) {
        let (a, b) = (s.get(i).copied().unwrap_or(0), r.get(i).copied().unwrap_or(0));
        if a != b {
            return a > b;
        }
    }
    true
}

struct Loader<'a> {
    server_version: &'a str,
    warnings: Vec<String>,
}

impl Loader<'_> {
    fn warn(&mut self, file: &str, what: impl std::fmt::Display) {
        self.warnings.push(format!("{file}: {what}"));
    }

    /// True if a `requiredMinecraftVersion` on `v` rules this server out.
    fn too_old(&self, v: &Value) -> bool {
        v.get("requiredMinecraftVersion").and_then(as_str).is_some_and(|r| !version_at_least(self.server_version, &r))
    }

    fn block_entry(name: &str) -> Entry {
        let upper = name.trim().to_ascii_uppercase();
        if upper == "CHEST" {
            Entry::Chest
        } else if let Some(item) = upper.strip_prefix("CHEST_WITH_") {
            Entry::ChestWith(material_id(item))
        } else {
            Entry::Block(material_id(name))
        }
    }

    /// A `blocks:` or `mobs:` map of NAME to weight, or to `{weight, requiredMinecraftVersion}`.
    fn weighted(&mut self, file: &str, section: Option<&Value>, mob: bool, pool: &mut Vec<(Entry, u64)>) {
        let Some(Value::Mapping(map)) = section else { return };
        for (key, value) in map {
            let Some(name) = as_str(key) else { continue };
            if self.too_old(value) {
                continue;
            }
            let weight = as_u64(value).or_else(|| value.get("weight").and_then(as_u64));
            match weight {
                Some(w) if w > 0 => {
                    let entry = if mob {
                        Entry::Mob { entity: material_id(&name), underlying: "minecraft:stone".into() }
                    } else {
                        Self::block_entry(&name)
                    };
                    pool.push((entry, w));
                }
                _ => self.warn(file, format!("{name}: weight must be a whole number of 1 or more")),
            }
        }
    }

    /// `custom-blocks:`: mobs, and blocks in a given state. A block's NBT is not used.
    fn custom(&mut self, file: &str, section: Option<&Value>, pool: &mut Vec<(Entry, u64)>) {
        let Some(Value::Sequence(list)) = section else { return };
        for item in list {
            let kind = item.get("type").and_then(as_str).unwrap_or_default();
            let weight = item.get("probability").and_then(as_u64).unwrap_or(0);
            let mob = item.get("mob").and_then(as_str);
            match (kind.as_str(), mob) {
                ("mob", Some(mob)) if weight > 0 => {
                    let underlying = item.get("underlying-block").and_then(as_str).unwrap_or_else(|| "STONE".into());
                    pool.push((Entry::Mob { entity: material_id(&mob), underlying: material_id(&underlying) }, weight));
                }
                ("block" | "block-data", _) if weight > 0 => match item.get("data").and_then(as_str) {
                    Some(data) => {
                        let block = BlockSpec::parse(&data);
                        if block.nbt.is_some() {
                            self.warn(file, format!("custom block {}: its NBT data is not supported and is left out", block.name));
                        }
                        pool.push((Entry::Block(block.id()), weight));
                    }
                    None => self.warn(file, "a custom-blocks entry of type 'block' has no data; skipped"),
                },
                _ => self.warn(file, format!("custom-blocks entry of type '{kind}' is not supported yet; skipped")),
            }
        }
    }

    fn phase(&mut self, file: &str, body: &Value, name: String, start: u64, length: u64) -> Phase {
        let mut phase = Phase { name, start, length, ..Default::default() };
        if let Some(n) = body.get("name").and_then(as_str) {
            phase.name = n;
        }
        phase.first_block = body.get("firstBlock").and_then(as_str).map(|b| Self::block_entry(&b));
        phase.icon = body.get("icon").and_then(as_str).map(|i| material_id(&i));
        phase.biome = body.get("biome").and_then(as_str).map(|b| material_id(&b));
        if let Some(Value::Mapping(map)) = body.get("fixedBlocks") {
            for (key, value) in map {
                match (as_u64(key), as_str(value)) {
                    (Some(pos), Some(block)) => {
                        phase.fixed.insert(pos, Self::block_entry(&block));
                    }
                    _ => self.warn(file, "a fixedBlocks entry is not 'position: BLOCK'; skipped"),
                }
            }
        }
        if let Some(Value::Mapping(map)) = body.get("holograms") {
            for (key, value) in map {
                if let (Some(pos), Some(text)) = (as_u64(key), as_str(value)) {
                    phase.holograms.insert(pos, text);
                }
            }
        }
        let commands = |key: &str| match body.get(key) {
            Some(Value::Sequence(list)) => list.iter().filter_map(as_str).collect(),
            _ => Vec::new(),
        };
        phase.start_commands = commands("start-commands");
        phase.end_commands = commands("end-commands");
        phase.end_commands_first_time = commands("end-commands-first-time");
        self.weighted(file, body.get("blocks"), false, &mut phase.pool);
        self.weighted(file, body.get("mobs"), true, &mut phase.pool);
        self.custom(file, body.get("custom-blocks"), &mut phase.pool);
        if let Some(Value::Mapping(map)) = body.get("requirements") {
            for (key, value) in map {
                let key = as_str(key).unwrap_or_default();
                match (key.as_str(), value) {
                    ("permission", value) => phase.requirements.extend(as_str(value).map(Requirement::Permission)),
                    ("cooldown", Value::Number(n)) => phase.requirements.extend(n.as_u64().map(Requirement::Cooldown)),
                    ("level", Value::Number(n)) => phase.requirements.extend(n.as_i64().map(Requirement::Level)),
                    ("bank-balance" | "economy-balance", _) => {
                        self.warn(file, format!("requirement '{key}' needs an addon that does not exist yet; ignored"));
                    }
                    _ => self.warn(file, format!("unknown requirement '{key}'; ignored")),
                }
            }
        }
        if let Some(finale) = body.get("finale") {
            phase.finale = self.finale(file, finale);
        }
        if phase.pool.is_empty() && phase.fixed.is_empty() && phase.first_block.is_none() {
            self.warn(file, "phase has no blocks");
        }
        phase
    }

    fn finale(&mut self, file: &str, finale: &Value) -> Option<Finale> {
        if finale.get("mythic-boss").is_some() || finale.get("mythic-minions").is_some() {
            self.warn(file, "the finale's MythicMobs mobs are not supported; using 'boss' and 'minions' alone");
        }
        let Some(boss) = finale.get("boss").and_then(as_str) else {
            self.warn(file, "the finale has no 'boss'; ignored");
            return None;
        };
        let number = |key: &str, default: f64| finale.get(key).and_then(as_f64).filter(|n| *n >= 0.0).unwrap_or(default);
        let counted = |key: &str| -> Vec<(String, u32)> {
            let Some(Value::Mapping(map)) = finale.get(key) else { return Vec::new() };
            let pair = |(name, count): (&Value, &Value)| Some((material_id(&as_str(name)?), u32::try_from(as_u64(count)?).ok()?));
            map.iter().filter_map(pair).filter(|(_, count)| *count > 0).collect()
        };
        let commands = |key: &str| match finale.get(key) {
            Some(Value::Sequence(list)) => list.iter().filter_map(as_str).collect(),
            _ => Vec::new(),
        };
        Some(Finale {
            boss: material_id(&boss),
            name: finale.get("name").and_then(as_str).unwrap_or_default(),
            health: number("health", 100.0),
            scale: number("scale", 1.0),
            damage: number("damage", 0.0),
            speed: number("speed", 0.0),
            void_respawn: !matches!(finale.get("void-respawn"), Some(Value::Bool(false))),
            warning: finale.get("warning").and_then(as_u64).unwrap_or(20),
            minions: counted("minions"),
            drops: counted("drops"),
            commands: commands("commands"),
            first_time_commands: commands("first-time-commands"),
        })
    }

    fn chests(&mut self, file: &str, body: &Value, phase: &mut Phase) {
        let Some(Value::Mapping(chests)) = body.get("chests") else { return };
        let mut unsupported = 0;
        for chest in chests.values() {
            let rarity = chest.get("rarity").and_then(as_str).and_then(|r| Rarity::parse(&r)).unwrap_or(Rarity::Common);
            let mut items = Vec::new();
            if let Some(Value::Mapping(contents)) = chest.get("contents") {
                for (slot, stack) in contents {
                    // Bukkit has written item stacks two ways: `type`/`amount` and `id`/`count`.
                    let item = stack.get("type").or_else(|| stack.get("id")).and_then(as_str);
                    let count = stack.get("amount").or_else(|| stack.get("count")).and_then(as_u64).unwrap_or(1);
                    let (Some(slot), Some(item)) = (as_u64(slot), item) else { continue };
                    let mut out = ChestItem {
                        slot: slot as u32,
                        item: material_id(&item),
                        count: count.clamp(1, 99) as u8,
                        ..Default::default()
                    };
                    if stack.get("components").is_some() {
                        unsupported += 1;
                    }
                    if let Some(meta) = stack.get("meta") {
                        unsupported += usize::from(!Self::item_meta(meta, &mut out));
                    }
                    items.push(out);
                }
            }
            phase.chests.push((rarity, items));
        }
        if unsupported > 0 {
            self.warn(file, format!("{unsupported} chest items have extra data that is not applied yet"));
        }
    }

    /// Reads a Bukkit `ItemMeta` into `item`. Returns false if it holds something that is
    /// not understood, which is then left out.
    fn item_meta(meta: &Value, item: &mut ChestItem) -> bool {
        let Value::Mapping(map) = meta else { return false };
        let enchants = |v: &Value| match v {
            Value::Mapping(m) => {
                m.iter().filter_map(|(k, level)| Some((enchantment_id(&as_str(k)?), as_u64(level)? as u32))).collect()
            }
            _ => Vec::new(),
        };
        let mut understood = true;
        for (key, value) in map {
            match as_str(key).as_deref() {
                Some("==" | "meta-type" | "repair-cost") => {}
                Some("enchants") => item.enchantments = enchants(value),
                Some("stored-enchants") => item.stored_enchantments = enchants(value),
                Some("potion-type") => item.potion = as_str(value).map(|p| material_id(&p)),
                Some("display-name") => item.name = as_str(value).map(|n| plain_text(&n)),
                _ => understood = false,
            }
        }
        understood
    }
}

/// Bukkit's enchantment names where they differ from Minecraft's ids.
pub fn enchantment_id(bukkit: &str) -> String {
    let lower = bukkit.trim().to_ascii_lowercase();
    let lower = lower.strip_prefix("minecraft:").unwrap_or(&lower);
    let id = match lower {
        "protection_environmental" => "protection",
        "protection_fire" => "fire_protection",
        "protection_fall" => "feather_falling",
        "protection_explosions" => "blast_protection",
        "protection_projectile" => "projectile_protection",
        "oxygen" => "respiration",
        "water_worker" => "aqua_affinity",
        "damage_all" => "sharpness",
        "damage_undead" => "smite",
        "damage_arthropods" => "bane_of_arthropods",
        "loot_bonus_mobs" => "looting",
        "sweeping" => "sweeping_edge",
        "dig_speed" => "efficiency",
        "durability" => "unbreaking",
        "loot_bonus_blocks" => "fortune",
        "arrow_damage" => "power",
        "arrow_knockback" => "punch",
        "arrow_fire" => "flame",
        "arrow_infinite" => "infinity",
        "luck" => "luck_of_the_sea",
        other => other,
    };
    format!("minecraft:{id}")
}

/// The text of a display name, which Bukkit saves as chat JSON such as `{"text":"Hoe"}`.
fn plain_text(name: &str) -> String {
    fn collect(v: &serde_json::Value, out: &mut String) {
        match v {
            serde_json::Value::String(s) => out.push_str(s),
            serde_json::Value::Array(parts) => parts.iter().for_each(|p| collect(p, out)),
            serde_json::Value::Object(o) => {
                if let Some(text) = o.get("text") {
                    collect(text, out);
                }
                if let Some(extra) = o.get("extra") {
                    collect(extra, out);
                }
            }
            _ => {}
        }
    }
    match serde_json::from_str::<serde_json::Value>(name) {
        Ok(json @ (serde_json::Value::Object(_) | serde_json::Value::Array(_))) => {
            let mut out = String::new();
            collect(&json, &mut out);
            out
        }
        _ => name.to_string(),
    }
}

impl Phases {
    /// Loads the phase index and every phase it lists. `read` returns a file's text by
    /// its path relative to the OneBlock folder, e.g. `phases/0_plains.yml`.
    pub fn load(read: impl Fn(&str) -> Option<String>, server_version: &str) -> Result<Self, String> {
        let parse = |path: &str, text: &str| serde_yaml_ng::from_str::<Value>(text).map_err(|e| format!("{path}: {e}"));
        let index_text = read("phases_index.yml").ok_or("phases_index.yml is missing")?;
        let index = parse("phases_index.yml", &index_text)?;
        let mut loader = Loader { server_version, warnings: Vec::new() };
        let mut out = Phases { goto_at_end: index.get("gotoAtEnd").and_then(as_u64).unwrap_or(0), ..Default::default() };
        let entries = index.get("phases").and_then(Value::as_sequence).ok_or("phases_index.yml has no 'phases' list")?;
        let mut start = 0;
        for entry in entries {
            let Some(file) = entry.get("file").and_then(as_str) else {
                loader.warn("phases_index.yml", "an entry has no 'file'; skipped");
                continue;
            };
            if entry.get("enabled").and_then(Value::as_bool) == Some(false) || loader.too_old(entry) {
                continue;
            }
            let path = format!("phases/{file}.yml");
            let Some(text) = read(&path) else {
                loader.warn(&path, "file is missing; phase skipped");
                continue;
            };
            let doc = parse(&path, &text)?;
            let section = entry.get("section").and_then(as_str);
            let body = match section.as_deref().and_then(|s| doc.get(s)) {
                Some(body) => body,
                // No usable `section`: take the file's only top-level key.
                None => match doc.as_mapping().and_then(|m| m.values().next()) {
                    Some(body) => body,
                    None => {
                        loader.warn(&path, "file is empty; phase skipped");
                        continue;
                    }
                },
            };
            if loader.too_old(body) {
                continue;
            }
            let length = entry.get("length").and_then(as_u64).unwrap_or(0);
            if length == 0 {
                loader.warn("phases_index.yml", format!("{file} has no length; phase skipped"));
                continue;
            }
            let name = entry.get("name").and_then(as_str).unwrap_or_else(|| file.clone());
            let mut phase = loader.phase(&path, body, name, start, length);
            let chest_path = format!("phases/{file}_chests.yml");
            if let Some(text) = read(&chest_path) {
                let doc = parse(&chest_path, &text)?;
                if let Some(body) = section.as_deref().and_then(|s| doc.get(s)).or_else(|| doc.as_mapping().and_then(|m| m.values().next())) {
                    loader.chests(&chest_path, body, &mut phase);
                }
            }
            start += length;
            out.phases.push(phase);
        }
        if out.phases.is_empty() {
            return Err("no phases could be loaded".into());
        }
        if out.goto_at_end >= start {
            loader.warn("phases_index.yml", "gotoAtEnd is past the last phase; using 0");
            out.goto_at_end = 0;
        }
        out.warnings = loader.warnings;
        Ok(out)
    }

    /// Total blocks in one run through every phase.
    pub fn total_length(&self) -> u64 {
        self.phases.iter().map(|p| p.length).sum()
    }

    /// Brings a block count back into range: past the end it jumps to `goto_at_end`.
    pub fn wrap(&self, block_number: u64) -> u64 {
        let total = self.total_length();
        if block_number < total {
            return block_number;
        }
        let lap = total - self.goto_at_end;
        self.goto_at_end + (block_number - total) % lap
    }

    /// The phase holding this block count, and the position within it.
    pub fn locate(&self, block_number: u64) -> (&Phase, u64) {
        let n = self.wrap(block_number);
        let phase = self.phases.iter().rev().find(|p| p.start <= n).unwrap_or(&self.phases[0]);
        (phase, n - phase.start)
    }

    /// What the magic block becomes at this block count. `roll` supplies the randomness.
    pub fn select(&self, block_number: u64, roll: impl FnMut() -> u64) -> Selection<'_> {
        self.select_ahead(block_number, &mut VecDeque::new(), 0, roll)
    }

    /// One random pick from a phase's pool.
    fn random_entry(phase: &Phase, roll: &mut impl FnMut() -> u64) -> Entry {
        let total = phase.total_weight();
        if total == 0 {
            return Entry::Block("minecraft:stone".into());
        }
        let mut n = roll() % total;
        for (entry, weight) in &phase.pool {
            if n < *weight {
                return entry.clone();
            }
            n -= weight;
        }
        phase.pool[0].0.clone()
    }

    /// Like [`select`](Self::select), but random picks are made `look_ahead` blocks early
    /// and wait in `queue`, as in Java AOneBlock, so that what is coming can be known (and
    /// warned about). The queue starts afresh with each phase. Fixed blocks do not use it.
    pub fn select_ahead(
        &self,
        block_number: u64,
        queue: &mut VecDeque<Entry>,
        look_ahead: usize,
        mut roll: impl FnMut() -> u64,
    ) -> Selection<'_> {
        let (phase, position) = self.locate(block_number);
        if position == 0 {
            queue.clear();
        }
        while queue.len() < look_ahead {
            queue.push_back(Self::random_entry(phase, &mut roll));
        }
        let entry = if let Some(fixed) = phase.fixed.get(&position) {
            fixed.clone()
        } else if let (0, Some(first)) = (position, &phase.first_block) {
            first.clone()
        } else {
            queue.push_back(Self::random_entry(phase, &mut roll));
            queue.pop_front().unwrap_or_else(|| Entry::Block("minecraft:stone".into()))
        };
        let chest = match &entry {
            Entry::Chest => Self::pick_chest(phase, &mut roll),
            Entry::ChestWith(item) => vec![ChestItem { slot: 13, item: item.clone(), count: 1, ..Default::default() }],
            _ => Vec::new(),
        };
        Selection { phase, position, entry, chest }
    }

    /// Rolls a rarity, then a chest of that rarity. If the phase has none of that rarity,
    /// the nearest more common one is used.
    fn pick_chest(phase: &Phase, roll: &mut impl FnMut() -> u64) -> Vec<ChestItem> {
        let mut n = roll() % 100;
        let mut rarity = Rarity::Common;
        for (r, chance) in Rarity::ALL {
            if n < chance {
                rarity = r;
                break;
            }
            n -= chance;
        }
        let of = |r: Rarity| phase.chests.iter().filter(|c| c.0 == r).collect::<Vec<_>>();
        let mut candidates = of(rarity);
        for (r, _) in Rarity::ALL.iter().rev() {
            if candidates.is_empty() && *r < rarity {
                candidates = of(*r);
            }
        }
        if candidates.is_empty() {
            candidates = phase.chests.iter().collect();
        }
        match candidates.len() {
            0 => Vec::new(),
            len => candidates[(roll() % len as u64) as usize].1.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INDEX: &str = "
phases:
  - file: 0_plains
    section: '0'
    name: Plains
    length: 10
  - file: 10_cave
    section: '10'
    name: Cave
    length: 5
  - file: 15_future
    section: '15'
    name: Future
    length: 5
    requiredMinecraftVersion: '99.0'
  - file: 20_off
    section: '20'
    length: 5
    enabled: false
gotoAtEnd: 10
";
    const PLAINS: &str = "
'0':
  name: Plains
  biome: PLAINS
  fixedBlocks:
    0: GRASS_BLOCK
    3: CHEST_WITH_WATER_BUCKET
  holograms:
    0: '&aGood Luck!'
  blocks:
    DIRT: 3
    CHEST: 1
    DRIED_GHAST:
      weight: 100
      requiredMinecraftVersion: '99.0'
    BROKEN: 0
  mobs:
    COW: 1
  custom-blocks:
    - type: mob
      mob: BREEZE
      underlying-block: COBBLESTONE
      probability: 1
    - type: mythic-mob
      mob: Knight
      probability: 2
    - type: block
      data: 'minecraft:bee_nest[honey_level=0,facing=north]{bees:[{min_ticks_in_hive:600}]}'
      probability: 2
  finale:
    boss: GIANT
    mythic-boss: SkeletonKing
    name: '<dark_green>The Colossus'
    scale: 0.5
    damage: 4
    void-respawn: false
    minions:
      ZOMBIE: 2
    drops:
      IRON_INGOT: 8
    commands:
      - 'say [player] won'
";
    const PLAINS_CHESTS: &str = r#"
'0':
  chests:
    '1':
      contents:
        4:
          ==: org.bukkit.inventory.ItemStack
          v: 2230
          type: OAK_FENCE
          amount: 16
        7:
          ==: org.bukkit.inventory.ItemStack
          DataVersion: 4438
          id: minecraft:azalea
          count: 2
      rarity: COMMON
    '2':
      contents:
        0:
          type: ENCHANTED_BOOK
          meta:
            ==: ItemMeta
            meta-type: ENCHANTED
            stored-enchants:
              PROTECTION_FALL: 1
              MENDING: 1
        1:
          type: DIAMOND_HOE
          meta:
            ==: ItemMeta
            meta-type: UNSPECIFIC
            display-name: '{"text":"Hoe of Smiting"}'
            enchants:
              DAMAGE_UNDEAD: 2
            repair-cost: 3
        2:
          type: POTION
          meta:
            ==: ItemMeta
            meta-type: POTION
            potion-type: minecraft:long_weakness
        3:
          type: PLAYER_HEAD
          meta:
            ==: ItemMeta
            skull-owner: someone
      rarity: EPIC
"#;
    const CAVE: &str = "
'10':
  name: Cave
  firstBlock: DEEPSLATE
  blocks:
    STONE: 1
";

    fn files(path: &str) -> Option<String> {
        match path {
            "phases_index.yml" => Some(INDEX),
            "phases/0_plains.yml" => Some(PLAINS),
            "phases/0_plains_chests.yml" => Some(PLAINS_CHESTS),
            "phases/10_cave.yml" => Some(CAVE),
            "phases/15_future.yml" => Some("'15':\n  blocks:\n    STONE: 1\n"),
            _ => None,
        }
        .map(String::from)
    }

    fn load() -> Phases {
        Phases::load(files, "26.4").unwrap()
    }

    #[test]
    fn index_sets_order_lengths_and_skips_gated_and_disabled_phases() {
        let p = load();
        let summary: Vec<_> = p.phases.iter().map(|ph| (ph.name.as_str(), ph.start, ph.length)).collect();
        assert_eq!(summary, [("Plains", 0, 10), ("Cave", 10, 5)]);
        assert_eq!(p.goto_at_end, 10);
        assert_eq!(p.total_length(), 15);
    }

    #[test]
    fn blocks_mobs_and_custom_blocks_share_one_pool() {
        let p = load();
        let plains = &p.phases[0];
        assert_eq!(
            plains.pool,
            [
                (Entry::Block("minecraft:dirt".into()), 3),
                (Entry::Chest, 1),
                (Entry::Mob { entity: "minecraft:cow".into(), underlying: "minecraft:stone".into() }, 1),
                (Entry::Mob { entity: "minecraft:breeze".into(), underlying: "minecraft:cobblestone".into() }, 1),
                (Entry::Block("minecraft:bee_nest[honey_level=0,facing=north]".into()), 2),
            ]
        );
        assert_eq!(plains.biome.as_deref(), Some("minecraft:plains"));
        assert_eq!(plains.holograms[&0], "&aGood Luck!");
        let warnings = p.warnings.join("\n");
        assert!(warnings.contains("BROKEN: weight must be"), "{warnings}");
        assert!(warnings.contains("'mythic-mob' is not supported"), "{warnings}");
        // A custom block keeps its state but not its NBT.
        let nest = Entry::Block("minecraft:bee_nest[honey_level=0,facing=north]".into());
        assert!(plains.pool.contains(&(nest, 2)), "{:?}", plains.pool);
        assert!(warnings.contains("custom block minecraft:bee_nest: its NBT data is not supported"), "{warnings}");
        assert!(warnings.contains("MythicMobs mobs are not supported"), "{warnings}");
        let finale = plains.finale.as_ref().unwrap();
        assert_eq!((finale.boss.as_str(), finale.name.as_str()), ("minecraft:giant", "<dark_green>The Colossus"));
        assert_eq!((finale.health, finale.scale, finale.damage, finale.speed), (100.0, 0.5, 4.0, 0.0));
        assert_eq!((finale.void_respawn, finale.warning), (false, 20));
        assert_eq!(finale.minions, vec![("minecraft:zombie".to_string(), 2)]);
        assert_eq!(finale.drops, vec![("minecraft:iron_ingot".to_string(), 8)]);
        assert_eq!(finale.commands, vec!["say [player] won"]);
        assert!(warnings.contains("1 chest items have extra data"), "{warnings}");
        let epic = &plains.chests.iter().find(|c| c.0 == Rarity::Epic).unwrap().1;
        let enchant = |id: &str, level| (format!("minecraft:{id}"), level);
        assert_eq!(epic[0].stored_enchantments, [enchant("feather_falling", 1), enchant("mending", 1)]);
        assert_eq!(epic[1].enchantments, [enchant("smite", 2)]);
        assert_eq!(epic[1].name.as_deref(), Some("Hoe of Smiting"));
        assert_eq!(epic[2].potion.as_deref(), Some("minecraft:long_weakness"));
        assert_eq!(epic[3].item, "minecraft:player_head", "items with unknown data still appear, plain");
        assert!(!warnings.contains("DRIED_GHAST"), "version-gated entries are skipped silently");
    }

    #[test]
    fn fixed_blocks_and_first_block_beat_the_pool() {
        let p = load();
        let never = || -> u64 { panic!("fixed positions must not roll") };
        assert_eq!(p.select(0, never).entry, Entry::Block("minecraft:grass_block".into()));
        let chest = p.select(3, never);
        assert_eq!(chest.entry, Entry::ChestWith("minecraft:water_bucket".into()));
        assert_eq!(chest.chest[0].item, "minecraft:water_bucket");
        assert_eq!((chest.chest[0].slot, chest.chest.len()), (13, 1));
        let cave = p.select(10, never);
        assert_eq!((cave.phase.name.as_str(), cave.position), ("Cave", 0));
        assert_eq!(cave.entry, Entry::Block("minecraft:deepslate".into()));
    }

    #[test]
    fn the_pool_is_chosen_by_weight() {
        let p = load();
        // Pool weights: dirt 3, chest 1, cow 1, breeze 1, bee nest 2 (total 8).
        let pick = |n: u64| p.select(1, || n).entry;
        assert_eq!(pick(0), Entry::Block("minecraft:dirt".into()));
        assert_eq!(pick(2), Entry::Block("minecraft:dirt".into()));
        assert_eq!(pick(3), Entry::Chest);
        assert!(matches!(pick(4), Entry::Mob { ref entity, .. } if entity == "minecraft:cow"));
        assert!(matches!(pick(5), Entry::Mob { ref entity, .. } if entity == "minecraft:breeze"));
        assert_eq!(pick(7), Entry::Block("minecraft:bee_nest[honey_level=0,facing=north]".into()));
        assert_eq!(pick(8), Entry::Block("minecraft:dirt".into()));
    }

    #[test]
    fn chests_are_filled_by_rarity_with_a_fallback() {
        let p = load();
        // Rolls in order: pool (3 = chest), rarity (0 = common), which chest (0).
        let mut rolls = [3, 0, 0].into_iter();
        let common = p.select(1, || rolls.next().unwrap());
        assert_eq!(
            common.chest,
            [
                ChestItem { slot: 4, item: "minecraft:oak_fence".into(), count: 16, ..Default::default() },
                ChestItem { slot: 7, item: "minecraft:azalea".into(), count: 2, ..Default::default() },
            ]
        );
        // Rarity roll 99 = epic.
        let mut rolls = [3, 99, 0].into_iter();
        assert_eq!(p.select(1, || rolls.next().unwrap()).chest[0].item, "minecraft:enchanted_book");
        // Rarity roll 70 = uncommon; the phase has none, so it falls back to common.
        let mut rolls = [3, 70, 0].into_iter();
        assert_eq!(p.select(1, || rolls.next().unwrap()).chest[0].item, "minecraft:oak_fence");
    }

    #[test]
    fn after_the_last_phase_the_count_jumps_to_goto_at_end() {
        let p = load();
        assert_eq!(p.wrap(14), 14);
        assert_eq!(p.wrap(15), 10);
        assert_eq!(p.wrap(19), 14);
        assert_eq!(p.wrap(20), 10);
        assert_eq!(p.locate(15).0.name, "Cave");
    }

    #[test]
    fn versions_compare_by_number() {
        assert!(version_at_least("26.4", "26.3"));
        assert!(version_at_least("26.4", "1.21.6"));
        assert!(version_at_least("1.21.6", "1.21.6"));
        assert!(!version_at_least("1.21.5", "1.21.6"));
        assert!(!version_at_least("26.2", "26.3"));
        assert!(version_at_least("1.21", "1.21.0"));
    }

    #[test]
    fn the_shipped_phase_files_all_load() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("resources");
        let p = Phases::load(|path| std::fs::read_to_string(dir.join(path)).ok(), "26.4").unwrap();
        assert_eq!(p.phases.len(), 21, "{:?}", p.phases.iter().map(|p| &p.name).collect::<Vec<_>>());
        assert_eq!(p.phases[0].name, "Plains");
        assert_eq!(p.phases[0].length, 700);
        assert_eq!(p.phases[1].start, 700);
        assert_eq!(p.total_length(), 16_000);
        assert!(p.phases.iter().all(|ph| !ph.pool.is_empty()));
        assert!(p.phases.iter().all(|ph| !ph.chests.is_empty()));
        assert_eq!(p.select(0, || 0).entry, Entry::Block("minecraft:grass_block".into()));
        // Every warning is one of the known unsupported features, not a parse problem.
        for w in &p.warnings {
            assert!(w.contains("not supported"), "unexpected warning: {w}");
        }
    }
}
