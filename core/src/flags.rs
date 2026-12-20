//! Flags: what a player of a given rank may do on an island (protection flags), what
//! happens on an island (settings), and what happens in the whole world (world settings).
//! Ids, icons, modes and defaults are Java BentoBox's.

use crate::ranks::RanksManager;

/// What a flag is, which decides the tab it is on and what a click does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FlagKind {
    /// The lowest rank allowed to do something on an island.
    Protection,
    /// Something that is on or off for an island.
    Setting,
    /// Something that is on or off for the whole world. Admins change these.
    WorldSetting,
}

/// How much of the settings panel a player has asked to see. Basic shows the basic
/// flags, advanced those and the advanced ones, expert all of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Mode {
    Basic,
    Advanced,
    Expert,
    /// Not a mode to choose: the flags on the panel's top row, shown in every mode.
    TopRow,
}

impl Mode {
    pub fn next(self) -> Mode {
        match self {
            Mode::Basic => Mode::Advanced,
            Mode::Advanced => Mode::Expert,
            _ => Mode::Basic,
        }
    }

    /// The name used in locale keys and templates.
    pub fn id(self) -> &'static str {
        match self {
            Mode::Basic => "basic",
            Mode::Advanced => "advanced",
            Mode::Expert => "expert",
            Mode::TopRow => "top_row",
        }
    }
}

/// The value a setting is saved with when it is on, and when it is off, as Java
/// BentoBox saves them.
pub const ON: i32 = 0;
pub const OFF: i32 = -1;

/// The flags Java OneBlock and BSkyBlock hide from players: they are for admins to decide
/// about. Some are not in [`Flag`] yet.
pub const HIDDEN: [&str; 8] =
    ["TNT_DAMAGE", "BLOCK_EXPLODE_DAMAGE", "FIRE_BURNING", "FIRE_IGNITE", "FIRE_SPREAD", "LEAF_DECAY", "ENDERMAN_TELEPORT", "SHULKER_TELEPORT"];

/// What a new world's config says of the world settings, and of the protection flags that
/// let players do things outside islands.
pub fn world_defaults() -> std::collections::BTreeMap<String, bool> {
    // INVINCIBLE_VISITORS opens a panel and is neither on nor off.
    let settings = Flag::ALL
        .into_iter()
        .filter(|flag| flag.kind() == FlagKind::WorldSetting && *flag != Flag::InvincibleVisitors)
        .map(|flag| (flag, flag.default_rank() >= ON));
    let outside = Flag::ALL.into_iter().filter(|flag| flag.kind() == FlagKind::Protection && flag.allowed_outside_islands()).map(|flag| (flag, true));
    settings.chain(outside).map(|(flag, on)| (flag.id().to_string(), on)).collect()
}

/// What a new world's config says of the rank each protection flag asks for.
pub fn protection_defaults() -> std::collections::BTreeMap<String, i32> {
    let flags = Flag::ALL.into_iter().filter(|flag| flag.kind() == FlagKind::Protection);
    flags.map(|flag| (flag.id().to_string(), flag.default_rank())).collect()
}

/// What a new world's config says of the settings of islands.
pub fn setting_defaults() -> std::collections::BTreeMap<String, bool> {
    let flags = Flag::ALL.into_iter().filter(|flag| flag.kind() == FlagKind::Setting);
    flags.map(|flag| (flag.id().to_string(), flag.default_rank() >= ON)).collect()
}

/// The mobs that are monsters.
pub const MONSTERS: &[&str] = &[
    "blaze",
    "bogged",
    "breeze",
    "cave_spider",
    "creaking",
    "creeper",
    "drowned",
    "elder_guardian",
    "ender_dragon",
    "enderman",
    "endermite",
    "evoker",
    "ghast",
    "giant",
    "guardian",
    "hoglin",
    "husk",
    "illusioner",
    "magma_cube",
    "parched",
    "phantom",
    "piglin",
    "piglin_brute",
    "pillager",
    "ravager",
    "shulker",
    "silverfish",
    "skeleton",
    "slime",
    "spider",
    "stray",
    "vex",
    "vindicator",
    "warden",
    "witch",
    "wither",
    "wither_skeleton",
    "zoglin",
    "zombie",
    "zombie_villager",
    "zombified_piglin",
];

/// A flag that an addon or a game mode brings: see [`Addon::flags`](crate::Addon::flags)
/// and [`GameMode::flags`](crate::GameMode::flags). Its texts are in its owner's locale
/// files, as `protection.flags.<id>.name`, `.description` and `.hint`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OwnFlag {
    pub id: &'static str,
    /// The item shown for it, such as `minecraft:oak_sign`.
    pub icon: &'static str,
    pub kind: FlagKind,
    pub mode: Mode,
    /// The value it has until somebody changes it: for a protection flag the lowest rank
    /// allowed, for a setting [`ON`] or [`OFF`].
    pub default: i32,
    /// The lowest and highest rank a protection flag can be set to.
    pub ranks: (i32, i32),
    /// Whether a protection flag allows what it guards outside islands.
    pub outside_islands: bool,
    /// The game modes it is for, by name; none means all of them.
    pub game_modes: &'static [&'static str],
}

impl OwnFlag {
    /// A protection flag for every game mode, which any rank may be chosen for.
    pub const fn protection(id: &'static str, icon: &'static str, default: i32) -> Self {
        let ranks = (RanksManager::VISITOR_RANK, RanksManager::OWNER_RANK);
        Self { id, icon, kind: FlagKind::Protection, mode: Mode::Basic, default, ranks, outside_islands: false, game_modes: &[] }
    }

    /// A setting of an island, for every game mode.
    pub const fn setting(id: &'static str, icon: &'static str, on: bool) -> Self {
        Self { kind: FlagKind::Setting, ..Self::protection(id, icon, if on { ON } else { OFF }) }
    }

    /// A setting of the whole world, for every game mode.
    pub const fn world_setting(id: &'static str, icon: &'static str, on: bool) -> Self {
        Self { kind: FlagKind::WorldSetting, ..Self::setting(id, icon, on) }
    }

    pub fn is_for(&self, game_mode: &str) -> bool {
        self.game_modes.is_empty() || self.game_modes.iter().any(|name| name.eq_ignore_ascii_case(game_mode))
    }
}

/// A flag. Ids match Java BentoBox's flag ids.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Flag {
    BreakBlocks,
    PlaceBlocks,
    Bucket,
    Container,
    Furnace,
    Brewing,
    Door,
    Trapdoor,
    Gate,
    Button,
    Lever,
    Bed,
    Anvil,
    Beacon,
    NoteBlock,
    Jukebox,
    CraftingTable,
    Enchanting,
    Redstone,
    Cake,
    Hive,
    Lectern,
    Loom,
    Cartography,
    Stonecutting,
    Grindstone,
    Smithing,
    BellRinging,
    Composter,
    FlowerPot,
    DragonEgg,
    SignEditing,
    Candles,
    Bookshelf,
    HurtAnimals,
    HurtMonsters,
    HurtVillagers,
    ItemDrop,
    Lock,
    ChangeSettings,
    PvpOverworld,
    PvpNether,
    PvpEnd,
    IslandRespawn,
    ObsidianScooping,
    PreventTeleportWhenFalling,
    ItemFrame,
    ArmorStand,
    Trading,
    EnderPearl,
    FlintAndSteel,
    TntPriming,
    ItemPickup,
    FireBurning,
    FireSpread,
    TntDamage,
    CreeperBlockDamage,
    CreeperDamage,
    EnterExitMessages,
    InvincibleVisitors,
    RemoveMobs,
    VisitorKeepInventory,
    GeoLimitMobs,
    /// One that an addon or the game mode brings.
    Own(&'static OwnFlag),
}

impl Flag {
    /// BentoBox's own flags. [`BentoBox::flags`](crate::BentoBox::flags) has those of the
    /// game mode and its addons too.
    pub const ALL: [Flag; 63] = [
        Flag::BreakBlocks,
        Flag::PlaceBlocks,
        Flag::Bucket,
        Flag::Container,
        Flag::Furnace,
        Flag::Brewing,
        Flag::Door,
        Flag::Trapdoor,
        Flag::Gate,
        Flag::Button,
        Flag::Lever,
        Flag::Bed,
        Flag::Anvil,
        Flag::Beacon,
        Flag::NoteBlock,
        Flag::Jukebox,
        Flag::CraftingTable,
        Flag::Enchanting,
        Flag::Redstone,
        Flag::Cake,
        Flag::Hive,
        Flag::Lectern,
        Flag::Loom,
        Flag::Cartography,
        Flag::Stonecutting,
        Flag::Grindstone,
        Flag::Smithing,
        Flag::BellRinging,
        Flag::Composter,
        Flag::FlowerPot,
        Flag::DragonEgg,
        Flag::SignEditing,
        Flag::Candles,
        Flag::Bookshelf,
        Flag::HurtAnimals,
        Flag::HurtMonsters,
        Flag::HurtVillagers,
        Flag::ItemDrop,
        Flag::Lock,
        Flag::ChangeSettings,
        Flag::PvpOverworld,
        Flag::PvpNether,
        Flag::PvpEnd,
        Flag::IslandRespawn,
        Flag::ObsidianScooping,
        Flag::PreventTeleportWhenFalling,
        Flag::ItemFrame,
        Flag::ArmorStand,
        Flag::Trading,
        Flag::EnderPearl,
        Flag::FlintAndSteel,
        Flag::TntPriming,
        Flag::ItemPickup,
        Flag::FireBurning,
        Flag::FireSpread,
        Flag::TntDamage,
        Flag::CreeperBlockDamage,
        Flag::CreeperDamage,
        Flag::EnterExitMessages,
        Flag::InvincibleVisitors,
        Flag::RemoveMobs,
        Flag::VisitorKeepInventory,
        Flag::GeoLimitMobs,
    ];

    /// The id used in saved islands, in config and in locale keys.
    pub fn id(self) -> &'static str {
        match self {
            Flag::Own(own) => own.id,
            Flag::BreakBlocks => "BREAK_BLOCKS",
            Flag::PlaceBlocks => "PLACE_BLOCKS",
            Flag::Bucket => "BUCKET",
            Flag::Container => "CONTAINER",
            Flag::Furnace => "FURNACE",
            Flag::Brewing => "BREWING",
            Flag::Door => "DOOR",
            Flag::Trapdoor => "TRAPDOOR",
            Flag::Gate => "GATE",
            Flag::Button => "BUTTON",
            Flag::Lever => "LEVER",
            Flag::Bed => "BED",
            Flag::Anvil => "ANVIL",
            Flag::Beacon => "BEACON",
            Flag::NoteBlock => "NOTE_BLOCK",
            Flag::Jukebox => "JUKEBOX",
            Flag::CraftingTable => "CRAFTING",
            Flag::Enchanting => "ENCHANTING",
            Flag::Redstone => "REDSTONE",
            Flag::Cake => "CAKE",
            Flag::Hive => "HIVE",
            Flag::Lectern => "LECTERN",
            Flag::Loom => "LOOM",
            Flag::Cartography => "CARTOGRAPHY",
            Flag::Stonecutting => "STONECUTTING",
            Flag::Grindstone => "GRINDSTONE",
            Flag::Smithing => "SMITHING",
            Flag::BellRinging => "BELL_RINGING",
            Flag::Composter => "COMPOSTER",
            Flag::FlowerPot => "FLOWER_POT",
            Flag::DragonEgg => "DRAGON_EGG",
            Flag::SignEditing => "SIGN_EDITING",
            Flag::Candles => "CANDLES",
            Flag::Bookshelf => "BOOKSHELF",
            Flag::HurtAnimals => "HURT_ANIMALS",
            Flag::HurtMonsters => "HURT_MONSTERS",
            Flag::HurtVillagers => "HURT_VILLAGERS",
            Flag::ItemDrop => "ITEM_DROP",
            Flag::Lock => "LOCK",
            Flag::ChangeSettings => "CHANGE_SETTINGS",
            Flag::PvpOverworld => "PVP_OVERWORLD",
            Flag::PvpNether => "PVP_NETHER",
            Flag::PvpEnd => "PVP_END",
            Flag::IslandRespawn => "ISLAND_RESPAWN",
            Flag::ObsidianScooping => "OBSIDIAN_SCOOPING",
            Flag::PreventTeleportWhenFalling => "PREVENT_TELEPORT_WHEN_FALLING",
            Flag::ItemFrame => "ITEM_FRAME",
            Flag::ArmorStand => "ARMOR_STAND",
            Flag::Trading => "TRADING",
            Flag::EnderPearl => "ENDER_PEARL",
            Flag::FlintAndSteel => "FLINT_AND_STEEL",
            Flag::TntPriming => "TNT_PRIMING",
            Flag::ItemPickup => "ITEM_PICKUP",
            Flag::FireBurning => "FIRE_BURNING",
            Flag::FireSpread => "FIRE_SPREAD",
            Flag::TntDamage => "TNT_DAMAGE",
            Flag::CreeperBlockDamage => "CREEPER_BLOCK_DAMAGE",
            Flag::CreeperDamage => "CREEPER_DAMAGE",
            Flag::EnterExitMessages => "ENTER_EXIT_MESSAGES",
            Flag::InvincibleVisitors => "INVINCIBLE_VISITORS",
            Flag::RemoveMobs => "REMOVE_MOBS",
            Flag::VisitorKeepInventory => "VISITOR_KEEP_INVENTORY",
            Flag::GeoLimitMobs => "GEO_LIMIT_MOBS",
        }
    }

    pub fn kind(self) -> FlagKind {
        match self {
            Flag::Own(own) => own.kind,
            Flag::PvpOverworld | Flag::PvpNether | Flag::PvpEnd | Flag::FireBurning | Flag::FireSpread | Flag::TntDamage | Flag::CreeperBlockDamage => {
                FlagKind::Setting
            }
            Flag::IslandRespawn
            | Flag::ObsidianScooping
            | Flag::PreventTeleportWhenFalling
            | Flag::CreeperDamage
            | Flag::EnterExitMessages
            | Flag::InvincibleVisitors
            | Flag::RemoveMobs
            | Flag::VisitorKeepInventory
            | Flag::GeoLimitMobs => FlagKind::WorldSetting,
            _ => FlagKind::Protection,
        }
    }

    /// The lowest mode of the settings panel that shows this flag.
    pub fn mode(self) -> Mode {
        match self {
            Flag::Own(own) => own.mode,
            Flag::BreakBlocks
            | Flag::PlaceBlocks
            | Flag::Bucket
            | Flag::Container
            | Flag::Furnace
            | Flag::Door
            | Flag::Trapdoor
            | Flag::Gate
            | Flag::Anvil
            | Flag::Enchanting
            | Flag::SignEditing
            | Flag::HurtMonsters
            | Flag::ItemDrop
            | Flag::ItemPickup
            | Flag::Trading
            | Flag::PvpOverworld
            | Flag::PvpNether
            | Flag::PvpEnd => Mode::Basic,
            Flag::Brewing
            | Flag::Button
            | Flag::Lever
            | Flag::Redstone
            | Flag::Lectern
            | Flag::Composter
            | Flag::FlowerPot
            | Flag::Bookshelf
            | Flag::HurtAnimals
            | Flag::HurtVillagers
            | Flag::ItemFrame
            | Flag::ArmorStand
            | Flag::FlintAndSteel
            | Flag::FireBurning
            | Flag::FireSpread
            | Flag::TntDamage => Mode::Advanced,
            Flag::Lock | Flag::ChangeSettings => Mode::TopRow,
            _ => Mode::Expert,
        }
    }

    /// The item Java BentoBox shows for the flag.
    pub fn icon(self) -> &'static str {
        match self {
            Flag::Own(own) => own.icon,
            Flag::BreakBlocks => "minecraft:stone_pickaxe",
            Flag::PlaceBlocks => "minecraft:oak_planks",
            Flag::Bucket => "minecraft:bucket",
            Flag::Container => "minecraft:barrel",
            Flag::Furnace => "minecraft:furnace",
            Flag::Brewing => "minecraft:brewing_stand",
            Flag::Door => "minecraft:oak_door",
            Flag::Trapdoor => "minecraft:oak_trapdoor",
            Flag::Gate => "minecraft:oak_fence_gate",
            Flag::Button => "minecraft:oak_button",
            Flag::Lever => "minecraft:lever",
            Flag::Bed => "minecraft:red_bed",
            Flag::Anvil => "minecraft:anvil",
            Flag::Beacon => "minecraft:beacon",
            Flag::NoteBlock => "minecraft:note_block",
            Flag::Jukebox => "minecraft:jukebox",
            Flag::CraftingTable => "minecraft:crafting_table",
            Flag::Enchanting => "minecraft:enchanting_table",
            Flag::Redstone => "minecraft:redstone",
            Flag::Cake => "minecraft:cake",
            Flag::Hive => "minecraft:honey_bottle",
            Flag::Lectern => "minecraft:lectern",
            Flag::Loom => "minecraft:loom",
            Flag::Cartography => "minecraft:cartography_table",
            Flag::Stonecutting => "minecraft:stonecutter",
            Flag::Grindstone => "minecraft:grindstone",
            Flag::Smithing => "minecraft:smithing_table",
            Flag::BellRinging => "minecraft:bell",
            Flag::Composter => "minecraft:composter",
            Flag::FlowerPot => "minecraft:flower_pot",
            Flag::DragonEgg => "minecraft:dragon_egg",
            Flag::SignEditing => "minecraft:dark_oak_sign",
            Flag::Candles => "minecraft:candle",
            Flag::Bookshelf => "minecraft:chiseled_bookshelf",
            Flag::HurtAnimals => "minecraft:stone_sword",
            Flag::HurtMonsters => "minecraft:wooden_sword",
            Flag::HurtVillagers => "minecraft:golden_sword",
            Flag::ItemDrop => "minecraft:diamond",
            Flag::Lock => "minecraft:tripwire_hook",
            Flag::ChangeSettings => "minecraft:crafting_table",
            Flag::PvpOverworld => "minecraft:arrow",
            Flag::PvpNether => "minecraft:iron_axe",
            Flag::PvpEnd => "minecraft:end_crystal",
            Flag::IslandRespawn => "minecraft:torch",
            Flag::ObsidianScooping => "minecraft:obsidian",
            Flag::PreventTeleportWhenFalling => "minecraft:feather",
            Flag::ItemFrame => "minecraft:item_frame",
            Flag::ArmorStand => "minecraft:armor_stand",
            Flag::Trading => "minecraft:emerald",
            Flag::EnderPearl => "minecraft:ender_pearl",
            Flag::FlintAndSteel => "minecraft:flint_and_steel",
            Flag::TntPriming => "minecraft:tnt",
            Flag::ItemPickup => "minecraft:sugar_cane",
            Flag::FireBurning => "minecraft:charcoal",
            Flag::FireSpread => "minecraft:firework_star",
            Flag::TntDamage => "minecraft:tnt",
            Flag::CreeperBlockDamage => "minecraft:gunpowder",
            Flag::CreeperDamage => "minecraft:green_shulker_box",
            Flag::EnterExitMessages => "minecraft:dirt",
            Flag::InvincibleVisitors => "minecraft:diamond_chestplate",
            Flag::RemoveMobs => "minecraft:glowstone_dust",
            Flag::VisitorKeepInventory => "minecraft:totem_of_undying",
            Flag::GeoLimitMobs => "minecraft:lead",
        }
    }

    /// The value the flag has when neither the island nor the world's config gives it
    /// one: for a protection flag the lowest rank allowed, for a setting [`ON`] or
    /// [`OFF`]. These are the values of Java OneBlock's config.
    pub fn default_rank(self) -> i32 {
        match self {
            Flag::Own(own) => own.default,
            Flag::Gate
            | Flag::NoteBlock
            | Flag::CraftingTable
            | Flag::Enchanting
            | Flag::HurtMonsters
            | Flag::ItemDrop
            | Flag::ItemPickup
            | Flag::Trading
            | Flag::Lock => RanksManager::VISITOR_RANK,
            Flag::ChangeSettings => RanksManager::OWNER_RANK,
            Flag::PvpOverworld
            | Flag::PvpNether
            | Flag::PvpEnd
            | Flag::PreventTeleportWhenFalling
            | Flag::InvincibleVisitors
            | Flag::VisitorKeepInventory
            | Flag::GeoLimitMobs => OFF,
            Flag::IslandRespawn | Flag::ObsidianScooping | Flag::CreeperDamage | Flag::EnterExitMessages | Flag::RemoveMobs => ON,
            Flag::FireBurning | Flag::FireSpread | Flag::TntDamage | Flag::CreeperBlockDamage => ON,
            _ => RanksManager::MEMBER_RANK,
        }
    }

    /// Whether a protection flag lets players do what it guards outside islands, unless the
    /// world's config says otherwise.
    pub fn allowed_outside_islands(self) -> bool {
        match self {
            Flag::Own(own) => own.outside_islands,
            _ => matches!(self, Flag::ItemDrop | Flag::ItemPickup | Flag::HurtMonsters | Flag::EnderPearl),
        }
    }

    /// True if Java BentoBox hides the flag from players until an admin shows it.
    pub fn hidden_by_default(self) -> bool {
        self == Flag::CreeperBlockDamage
    }

    /// The lowest and highest rank a click can set a protection flag to.
    pub fn rank_range(self) -> (i32, i32) {
        match self {
            Flag::Own(own) => own.ranks,
            Flag::Lock => (RanksManager::VISITOR_RANK, RanksManager::MEMBER_RANK),
            Flag::ChangeSettings => (RanksManager::MEMBER_RANK, RanksManager::OWNER_RANK),
            _ => (RanksManager::VISITOR_RANK, RanksManager::OWNER_RANK),
        }
    }

    /// Seconds an island must wait before changing the setting again.
    pub fn cooldown(self) -> u64 {
        if self.is_pvp() { 60 } else { 0 }
    }

    /// True for the settings that let players hurt each other on an island.
    pub fn is_pvp(self) -> bool {
        matches!(self, Flag::PvpOverworld | Flag::PvpNether | Flag::PvpEnd)
    }

    /// The setting for players hurting each other in a world of this kind.
    pub fn pvp_in(environment: crate::Environment) -> Flag {
        match environment {
            crate::Environment::Normal => Flag::PvpOverworld,
            crate::Environment::Nether => Flag::PvpNether,
            crate::Environment::TheEnd => Flag::PvpEnd,
        }
    }

    /// The kind of world a flag is about, for the flags that are about one: they mean
    /// nothing in a game mode whose islands have no part in such a world.
    pub fn environment(self) -> Option<crate::Environment> {
        match self {
            Flag::PvpNether => Some(crate::Environment::Nether),
            Flag::PvpEnd => Some(crate::Environment::TheEnd),
            _ => None,
        }
    }

    /// The flag that guards using (right-clicking) this block, if any.
    pub fn for_use_of(block: &str) -> Option<Flag> {
        let name = block.strip_prefix("minecraft:").unwrap_or(block);
        let ends = |suffix: &str| name.ends_with(suffix);
        Some(match name {
            "chest" | "trapped_chest" | "barrel" | "hopper" | "dispenser" | "dropper" | "decorated_pot" | "crafter" => Flag::Container,
            "chiseled_bookshelf" => Flag::Bookshelf,
            "furnace" | "blast_furnace" | "smoker" | "campfire" | "soul_campfire" => Flag::Furnace,
            "brewing_stand" => Flag::Brewing,
            "lever" => Flag::Lever,
            "beacon" => Flag::Beacon,
            "note_block" => Flag::NoteBlock,
            "jukebox" => Flag::Jukebox,
            "crafting_table" => Flag::CraftingTable,
            "enchanting_table" => Flag::Enchanting,
            "anvil" | "chipped_anvil" | "damaged_anvil" => Flag::Anvil,
            "repeater" | "comparator" | "daylight_detector" => Flag::Redstone,
            "beehive" | "bee_nest" => Flag::Hive,
            "lectern" => Flag::Lectern,
            "loom" => Flag::Loom,
            "cartography_table" => Flag::Cartography,
            "stonecutter" => Flag::Stonecutting,
            "grindstone" => Flag::Grindstone,
            "smithing_table" => Flag::Smithing,
            "bell" => Flag::BellRinging,
            "composter" => Flag::Composter,
            "dragon_egg" => Flag::DragonEgg,
            "cake" => Flag::Cake,
            "flower_pot" => Flag::FlowerPot,
            _ if ends("shulker_box") || ends("_shelf") => Flag::Container,
            _ if ends("_trapdoor") => Flag::Trapdoor,
            _ if ends("_door") => Flag::Door,
            _ if ends("_fence_gate") => Flag::Gate,
            _ if ends("_button") => Flag::Button,
            _ if ends("_bed") => Flag::Bed,
            _ if ends("candle_cake") => Flag::Cake,
            _ if ends("candle") => Flag::Candles,
            _ if ends("_sign") => Flag::SignEditing,
            _ if name.starts_with("potted_") => Flag::FlowerPot,
            _ => return None,
        })
    }

    /// The flags that guard using an item on this block, all of which must allow it.
    pub fn for_item_used_on(item: &str, block: &str) -> &'static [Flag] {
        let bare = |name: &str| name.strip_prefix("minecraft:").unwrap_or(name).to_string();
        let (item, block) = (bare(item), bare(block));
        match item.as_str() {
            "flint_and_steel" | "fire_charge" if block == "tnt" => &[Flag::FlintAndSteel, Flag::TntPriming],
            "flint_and_steel" | "fire_charge" => &[Flag::FlintAndSteel],
            "armor_stand" | "end_crystal" | "item_frame" | "glow_item_frame" | "painting" | "firework_rocket" | "bone_meal" => &[Flag::PlaceBlocks],
            "ender_eye" if block == "end_portal_frame" => &[Flag::PlaceBlocks],
            "glowstone" if block == "respawn_anchor" => &[Flag::PlaceBlocks],
            "wheat_seeds" | "beetroot_seeds" | "melon_seeds" | "pumpkin_seeds" | "torchflower_seeds" | "pitcher_pod" | "carrot" | "potato"
                if block == "farmland" =>
            {
                &[Flag::PlaceBlocks]
            }
            "nether_wart" if block == "soul_sand" => &[Flag::PlaceBlocks],
            "cocoa_beans" if block.contains("jungle") => &[Flag::PlaceBlocks],
            _ if item.ends_with("bucket") && block.ends_with("cauldron") => &[Flag::Bucket],
            "glass_bottle" | "potion" if block.ends_with("cauldron") => &[Flag::Brewing],
            _ if item.ends_with("minecart") && block.ends_with("rail") => &[Flag::PlaceBlocks],
            _ if item.ends_with("_boat") || item.ends_with("_raft") => &[Flag::PlaceBlocks],
            _ => &[],
        }
    }

    /// The flag that guards what an arrow stuck in this block does to it, if it does
    /// anything: it holds down a wooden button.
    pub fn for_arrow_in(block: &str) -> Option<Flag> {
        let name = block.strip_prefix("minecraft:").unwrap_or(block);
        let of_stone = matches!(name, "stone_button" | "polished_blackstone_button");
        (name.ends_with("_button") && !of_stone).then_some(Flag::Button)
    }

    /// The flags that guard using (right-clicking) an entity, all of which must allow it.
    pub fn for_use_of_entity(entity: &str, sneaking: bool) -> &'static [Flag] {
        match entity.strip_prefix("minecraft:").unwrap_or(entity) {
            "item_frame" | "glow_item_frame" => &[Flag::PlaceBlocks, Flag::ItemFrame],
            "armor_stand" => &[Flag::ArmorStand],
            "villager" => &[Flag::Trading],
            "chest_minecart" | "hopper_minecart" => &[Flag::Container],
            "furnace_minecart" => &[Flag::Furnace],
            // Without sneaking it is for riding.
            name if sneaking && (name.ends_with("chest_boat") || name.ends_with("chest_raft")) => &[Flag::Container],
            _ => &[],
        }
    }

    /// The flags that guard breaking an entity that is a thing and not a mob, all of which
    /// must allow it.
    pub fn for_breaking_entity(entity: &str) -> &'static [Flag] {
        match entity.strip_prefix("minecraft:").unwrap_or(entity) {
            "item_frame" | "glow_item_frame" => &[Flag::BreakBlocks, Flag::ItemFrame],
            "armor_stand" => &[Flag::BreakBlocks, Flag::ArmorStand],
            "painting" | "end_crystal" | "leash_knot" => &[Flag::BreakBlocks],
            // Java has flags of their own for these two, which are not here yet.
            name if name.ends_with("minecart") || name.ends_with("_boat") || name.ends_with("_raft") => &[Flag::BreakBlocks],
            _ => &[],
        }
    }

    /// The flag that guards a player hurting this kind of mob, if any. Players are not
    /// mobs: see [`Flag::PvpOverworld`].
    pub fn for_hurting(entity: &str) -> Option<Flag> {
        let name = entity.strip_prefix("minecraft:").unwrap_or(entity);
        const ANIMALS: &[&str] = &[
            "allay",
            "armadillo",
            "axolotl",
            "bat",
            "bee",
            "camel",
            "cat",
            "chicken",
            "cod",
            "cow",
            "dolphin",
            "donkey",
            "fox",
            "frog",
            "glow_squid",
            "goat",
            "happy_ghast",
            "horse",
            "llama",
            "mooshroom",
            "mule",
            "ocelot",
            "panda",
            "parrot",
            "pig",
            "polar_bear",
            "pufferfish",
            "rabbit",
            "salmon",
            "sheep",
            "skeleton_horse",
            "sniffer",
            "squid",
            "strider",
            "tadpole",
            "trader_llama",
            "tropical_fish",
            "turtle",
            "wolf",
            "zombie_horse",
            "iron_golem",
            "snow_golem",
            "copper_golem",
        ];
        if name == "villager" || name == "wandering_trader" {
            Some(Flag::HurtVillagers)
        } else if ANIMALS.contains(&name) {
            Some(Flag::HurtAnimals)
        } else if MONSTERS.contains(&name) {
            Some(Flag::HurtMonsters)
        } else {
            None
        }
    }
}
