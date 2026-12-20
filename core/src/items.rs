//! Reading items, enchantments and entities as Bukkit and Java BentoBox write them, so
//! that their data files can be used as they are.

use serde_yaml_ng::Value;

use crate::gamemode::ChestItem;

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

fn as_str(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// Reads a Bukkit item stack in YAML form: `type` and `amount` (or `id` and `count`), and
/// `meta` with enchantments, a potion or a name. The slot is left at 0. The flag is false
/// if the stack holds something that is not understood, which is left out.
pub fn bukkit_item(stack: &Value) -> Option<(ChestItem, bool)> {
    // Bukkit has written item stacks two ways: `type`/`amount` and `id`/`count`.
    let item = stack.get("type").or_else(|| stack.get("id")).and_then(as_str)?;
    let count = stack.get("amount").or_else(|| stack.get("count")).and_then(as_u64).unwrap_or(1);
    let mut out = ChestItem { item: material_id(&item), count: count.clamp(1, 99) as u8, ..Default::default() };
    let mut understood = stack.get("components").is_none();
    if let Some(meta) = stack.get("meta") {
        understood &= item_meta(meta, &mut out);
    }
    Some((out, understood))
}

/// Reads an item as Java BentoBox saves one in its database: the YAML of an item stack
/// under the key `is`.
pub fn bukkit_item_text(text: &str) -> Option<(ChestItem, bool)> {
    let root: Value = serde_yaml_ng::from_str(text).ok()?;
    bukkit_item(root.get("is").unwrap_or(&root))
}

/// The data version written with an item: Minecraft 1.21.4's. Bukkit reads an item's
/// name as that version knew it and refuses one from a version newer than its own.
const ITEM_DATA_VERSION: u32 = 4189;

/// Writes an item as Java BentoBox saves one, so that [`bukkit_item_text`] and Bukkit
/// both read it back: the opposite of [`bukkit_item_text`].
pub fn item_as_bukkit_text(item: &ChestItem) -> String {
    use std::fmt::Write;
    let upper = |id: &str| id.rsplit(':').next().unwrap_or(id).to_ascii_uppercase();
    let mut out = format!("is:\n  ==: org.bukkit.inventory.ItemStack\n  v: {ITEM_DATA_VERSION}\n  type: {}\n", upper(&item.item));
    if item.count > 1 {
        let _ = writeln!(out, "  amount: {}", item.count);
    }
    let bare = item.enchantments.is_empty() && item.stored_enchantments.is_empty() && item.potion.is_none() && item.name.is_none();
    if bare && item.lore.is_empty() && item.damage == 0 && !item.unbreakable {
        return out;
    }
    // Bukkit keeps a name or a line as chat JSON. In YAML a single quote is doubled.
    let chat = |text: &str| {
        let json = if text.contains('§') { crate::text::legacy_to_json(text, None) } else { serde_json::json!({ "text": text }).to_string() };
        json.replace('\'', "''")
    };
    let kind = if !item.stored_enchantments.is_empty() {
        "ENCHANTED"
    } else if item.potion.is_some() {
        "POTION"
    } else {
        "UNSPECIFIC"
    };
    let _ = writeln!(out, "  meta:\n    ==: ItemMeta\n    meta-type: {kind}");
    if let Some(name) = &item.name {
        let _ = writeln!(out, "    display-name: '{}'", chat(name));
    }
    if !item.lore.is_empty() {
        let _ = writeln!(out, "    lore:");
        for line in &item.lore {
            let _ = writeln!(out, "    - '{}'", chat(line));
        }
    }
    for (key, levels) in [("enchants", &item.enchantments), ("stored-enchants", &item.stored_enchantments)] {
        if !levels.is_empty() {
            let _ = writeln!(out, "    {key}:");
            for (id, level) in levels {
                let _ = writeln!(out, "      {}: {level}", upper(id));
            }
        }
    }
    if let Some(potion) = &item.potion {
        let _ = writeln!(out, "    potion-type: {}", material_id(potion));
    }
    if item.unbreakable {
        let _ = writeln!(out, "    Unbreakable: true");
    }
    if item.damage > 0 {
        let _ = writeln!(out, "    Damage: {}", item.damage);
    }
    out
}

/// Reads a Bukkit `ItemMeta` into `item`. Returns false if it holds something that is
/// not understood, which is then left out.
fn item_meta(meta: &Value, item: &mut ChestItem) -> bool {
    let Value::Mapping(map) = meta else { return false };
    let enchants = |v: &Value| match v {
        Value::Mapping(m) => m.iter().filter_map(|(k, level)| Some((enchantment_id(&as_str(k)?), as_u64(level)? as u32))).collect(),
        _ => Vec::new(),
    };
    let mut understood = true;
    for (key, value) in map {
        match as_str(key).as_deref() {
            Some("==" | "meta-type" | "repair-cost") => {}
            Some("enchants") => item.enchantments = enchants(value),
            Some("stored-enchants") => item.stored_enchantments = enchants(value),
            Some("potion-type") => item.potion = as_str(value).map(|p| material_id(&p)),
            Some("display-name") => item.name = as_str(value).map(|n| crate::text::component_to_legacy(&n)),
            Some("lore") => match value {
                Value::Sequence(lines) => item.lore = lines.iter().filter_map(as_str).map(|line| crate::text::component_to_legacy(&line)).collect(),
                _ => understood = false,
            },
            Some("Damage") => item.damage = as_u64(value).unwrap_or(0) as u32,
            Some("Unbreakable") => item.unbreakable = as_str(value).as_deref() == Some("true"),
            _ => understood = false,
        }
    }
    understood
}

/// Which items a player is asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemMatch {
    /// What the items must be like. Its count and slot do not matter.
    pub item: ChestItem,
    /// True if any item of the kind will do, whatever its name, enchantments and wear.
    /// A potion must still be the same potion.
    pub any_data: bool,
}

impl ItemMatch {
    /// Any item of a kind, e.g. `minecraft:bucket`.
    pub fn any(id: &str) -> Self {
        Self { item: ChestItem { item: id.to_string(), ..Default::default() }, any_data: true }
    }

    /// True if an item is one of those asked for. `other_data` says it holds something
    /// that [`ChestItem`] has no place for, such as what is in a shulker box.
    pub fn matches(&self, item: &ChestItem, other_data: bool) -> bool {
        let want = &self.item;
        if item.item != want.item {
            return false;
        }
        if self.any_data {
            let is_potion =
                matches!(want.item.as_str(), "minecraft:potion" | "minecraft:splash_potion" | "minecraft:lingering_potion" | "minecraft:tipped_arrow");
            return !is_potion || item.potion == want.potion;
        }
        let sorted = |levels: &[(String, u32)]| {
            let mut levels = levels.to_vec();
            levels.sort();
            levels
        };
        !other_data
            && item.potion == want.potion
            && item.name == want.name
            && item.lore == want.lore
            && item.damage == want.damage
            && item.unbreakable == want.unbreakable
            && sorted(&item.enchantments) == sorted(&want.enchantments)
            && sorted(&item.stored_enchantments) == sorted(&want.stored_enchantments)
    }
}

/// What to call an item: its own name, or the name of its kind, and the potion or the
/// enchantments that set it apart: `Potion (Healing)`.
pub fn describe(item: &ChestItem) -> String {
    let name = item.name.as_deref().map_or_else(|| pretty(&item.item), crate::text::to_plain);
    let levels = item.enchantments.iter().chain(&item.stored_enchantments).map(|(id, level)| format!("{} {level}", pretty(id)));
    let details: Vec<String> = item.potion.iter().map(|potion| pretty(potion)).chain(levels).collect();
    if details.is_empty() { name } else { format!("{name} ({})", details.join(", ")) }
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

/// Bukkit's entity names where they differ from Minecraft's ids: `PIG_ZOMBIE` to
/// `minecraft:zombified_piglin`.
pub fn entity_id(bukkit: &str) -> String {
    let lower = bukkit.trim().to_ascii_lowercase();
    let lower = lower.strip_prefix("minecraft:").unwrap_or(&lower);
    let id = match lower {
        "pig_zombie" => "zombified_piglin",
        "mushroom_cow" => "mooshroom",
        "snowman" => "snow_golem",
        "ender_crystal" => "end_crystal",
        "primed_tnt" => "tnt",
        "dropped_item" => "item",
        "experience_orb" => "experience_orb",
        "minecart_chest" => "chest_minecart",
        "minecart_furnace" => "furnace_minecart",
        "minecart_tnt" => "tnt_minecart",
        "minecart_hopper" => "hopper_minecart",
        "fishing_hook" => "fishing_bobber",
        "lightning" => "lightning_bolt",
        other => other,
    };
    format!("minecraft:{id}")
}

/// A name for people from an id: `minecraft:iron_golem` to `Iron Golem`.
pub fn pretty(id: &str) -> String {
    let bare = id.rsplit(':').next().unwrap_or(id);
    let mut out = String::new();
    for word in bare.split('_').filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        let mut chars = word.chars();
        if let Some(first) = chars.next() {
            out.extend(first.to_uppercase());
            out.push_str(&chars.as_str().to_lowercase());
        }
    }
    out
}

/// The item that stands for a block where one is shown, e.g. in a panel. Most blocks have
/// an item of their name; the rest get the one a player would know them by.
pub fn item_for_block(block: &str) -> String {
    let block = block.trim_start_matches("minecraft:");
    let item = match block {
        "water" | "bubble_column" => "water_bucket",
        "lava" => "lava_bucket",
        "powder_snow" => "powder_snow_bucket",
        "fire" => "flint_and_steel",
        "soul_fire" => "soul_torch",
        "nether_portal" => "purple_stained_glass_pane",
        "end_portal" | "end_gateway" => "black_stained_glass_pane",
        "tripwire" => "string",
        "redstone_wire" => "redstone",
        "piston_head" | "moving_piston" => "piston",
        "tall_seagrass" => "seagrass",
        "kelp_plant" => "kelp",
        "cocoa" => "cocoa_beans",
        "frosted_ice" => "ice",
        "sweet_berry_bush" => "sweet_berries",
        "cave_vines" | "cave_vines_plant" => "glow_berries",
        "weeping_vines_plant" => "weeping_vines",
        "twisting_vines_plant" => "twisting_vines",
        "big_dripleaf_stem" => "big_dripleaf",
        "bamboo_sapling" => "bamboo",
        "carrots" => "carrot",
        "potatoes" => "potato",
        "beetroots" => "beetroot_seeds",
        "torchflower_crop" => "torchflower_seeds",
        "pitcher_crop" => "pitcher_pod",
        "pumpkin_stem" | "attached_pumpkin_stem" => "pumpkin_seeds",
        "melon_stem" | "attached_melon_stem" => "melon_seeds",
        _ if block.ends_with("candle_cake") => "cake",
        _ if block.starts_with("potted_") => "flower_pot",
        _ if block.ends_with("_cauldron") => "cauldron",
        // On a wall or on the floor, it is the same item.
        _ if block.starts_with("wall_") => &block[5..],
        _ if block.contains("_wall_") => return format!("minecraft:{}", block.replace("_wall_", "_")),
        _ => block,
    };
    format!("minecraft:{item}")
}

/// The text of a display name, which Bukkit saves as chat JSON such as `{"text":"Hoe"}`.
pub fn plain_text(name: &str) -> String {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_without_an_item_of_their_name_are_shown_as_another() {
        for (block, item) in [
            ("minecraft:stone", "stone"),
            ("brick_wall", "brick_wall"),
            ("wall_torch", "torch"),
            ("oak_wall_hanging_sign", "oak_hanging_sign"),
            ("potted_fern", "flower_pot"),
            ("red_candle_cake", "cake"),
        ] {
            assert_eq!(item_for_block(block), format!("minecraft:{item}"));
        }
    }

    #[test]
    fn reads_items_as_java_bentobox_saves_them() {
        let (item, understood) = bukkit_item_text("is:\n  ==: org.bukkit.inventory.ItemStack\n  v: 1976\n  type: COBBLESTONE\n  amount: 64\n").unwrap();
        assert_eq!((item.item.as_str(), item.count, understood), ("minecraft:cobblestone", 64, true));
        let text = "is:\n  ==: org.bukkit.inventory.ItemStack\n  v: 1976\n  type: STONE_PICKAXE\n  meta:\n    ==: ItemMeta\n    meta-type: UNSPECIFIC\n    enchants:\n      DURABILITY: 3\n      DIG_SPEED: 5\n";
        let (item, understood) = bukkit_item_text(text).unwrap();
        assert!(understood);
        assert_eq!(item.count, 1);
        assert_eq!(item.enchantments, vec![("minecraft:unbreaking".to_string(), 3), ("minecraft:efficiency".to_string(), 5)]);
        // Items are written the way they are read.
        let plain = ChestItem { item: "minecraft:ice".into(), count: 2, ..Default::default() };
        assert_eq!(item_as_bukkit_text(&plain), "is:\n  ==: org.bukkit.inventory.ItemStack\n  v: 4189\n  type: ICE\n  amount: 2\n");
        let fancy = ChestItem {
            item: "minecraft:diamond_hoe".into(),
            count: 1,
            enchantments: vec![("minecraft:unbreaking".into(), 3)],
            name: Some("Bob's \"hoe\": #1".into()),
            ..Default::default()
        };
        let book =
            ChestItem { item: "minecraft:enchanted_book".into(), count: 1, stored_enchantments: vec![("minecraft:mending".into(), 1)], ..Default::default() };
        let potion = ChestItem { item: "minecraft:potion".into(), count: 3, potion: Some("minecraft:long_weakness".into()), ..Default::default() };
        // A worn, named and described tool keeps its colours, its wear and its lines.
        let worn = ChestItem {
            item: "minecraft:iron_pickaxe".into(),
            count: 1,
            name: Some("§6§lOld §r§x§1§2§A§B§3§FFaithful".into()),
            lore: vec!["§7It's seen better days".into(), "plain: line".into()],
            damage: 37,
            unbreakable: true,
            ..Default::default()
        };
        let text = item_as_bukkit_text(&worn);
        assert!(text.contains("    Damage: 37\n") && text.contains("    Unbreakable: true\n"), "{text}");
        assert!(text.contains("    lore:\n    - '{\"extra\":[{\"color\":\"gray\",\"text\":\"It''s seen better days\"}],\"text\":\"\"}'\n"), "{text}");
        for item in [plain, fancy, book, potion, worn] {
            assert_eq!(bukkit_item_text(&item_as_bukkit_text(&item)), Some((item, true)));
        }
        assert_eq!(entity_id("PIG_ZOMBIE"), "minecraft:zombified_piglin");
        assert_eq!(entity_id("IRON_GOLEM"), "minecraft:iron_golem");
        assert_eq!(pretty("minecraft:iron_golem"), "Iron Golem");
    }
}
