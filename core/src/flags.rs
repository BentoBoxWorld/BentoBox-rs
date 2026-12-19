//! Protection flags: what a player of a given rank may do on an island.

use crate::ranks::RanksManager;

/// A protected action. Ids match Java BentoBox's flag ids.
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
}

impl Flag {
    pub const ALL: [Flag; 17] = [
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
    ];

    /// The id used in saved islands and in locale keys.
    pub fn id(self) -> &'static str {
        match self {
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
        }
    }

    /// The lowest rank allowed to do this when the island has not set its own.
    pub fn default_rank(self) -> i32 {
        match self {
            Flag::CraftingTable => RanksManager::VISITOR_RANK,
            _ => RanksManager::MEMBER_RANK,
        }
    }

    /// The flag that guards using (right-clicking) this block, if any.
    pub fn for_use_of(block: &str) -> Option<Flag> {
        let name = block.strip_prefix("minecraft:").unwrap_or(block);
        let ends = |suffix: &str| name.ends_with(suffix);
        Some(match name {
            "chest" | "trapped_chest" | "barrel" | "hopper" | "dispenser" | "dropper" | "chiseled_bookshelf"
            | "decorated_pot" | "crafter" => Flag::Container,
            "furnace" | "blast_furnace" | "smoker" => Flag::Furnace,
            "brewing_stand" => Flag::Brewing,
            "lever" => Flag::Lever,
            "beacon" => Flag::Beacon,
            "note_block" => Flag::NoteBlock,
            "jukebox" => Flag::Jukebox,
            "crafting_table" => Flag::CraftingTable,
            "anvil" | "chipped_anvil" | "damaged_anvil" => Flag::Anvil,
            _ if ends("shulker_box") || ends("_shelf") => Flag::Container,
            _ if ends("_trapdoor") => Flag::Trapdoor,
            _ if ends("_door") => Flag::Door,
            _ if ends("_fence_gate") => Flag::Gate,
            _ if ends("_button") => Flag::Button,
            _ if ends("_bed") => Flag::Bed,
            _ => return None,
        })
    }
}
