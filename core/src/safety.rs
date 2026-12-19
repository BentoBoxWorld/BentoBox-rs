//! Finding somewhere safe to stand, for teleports to places players built.

use crate::platform::WorldAccess;
use crate::types::BlockPos;

/// A block name without `minecraft:`.
fn bare(name: &str) -> &str {
    name.trim_start_matches("minecraft:")
}

/// True if a player can stand inside this block.
pub fn is_passable(block: &str) -> bool {
    let block = bare(block);
    matches!(block, "air" | "cave_air" | "void_air" | "short_grass" | "tall_grass" | "fern" | "snow" | "torch" | "wall_torch")
        || block.ends_with("_sign")
        || block.ends_with("_carpet")
        || block.ends_with("_button")
        || block.ends_with("_pressure_plate")
}

/// True if a player can stand on this block without harm.
pub fn is_safe_ground(block: &str) -> bool {
    let block = bare(block);
    !is_passable(block)
        && !matches!(
            block,
            "lava"
                | "water"
                | "fire"
                | "soul_fire"
                | "cactus"
                | "magma_block"
                | "campfire"
                | "soul_campfire"
                | "sweet_berry_bush"
                | "powder_snow"
                | "pointed_dripstone"
                | "wither_rose"
        )
        && !block.ends_with("_trapdoor")
}

/// True if a player can safely stand with their feet in the block at `feet`: two
/// passable blocks over safe ground. The chunk must be loaded.
pub fn safe_to_stand<W: WorldAccess>(world: &W, feet: BlockPos) -> bool {
    let at = |dy: i32| world.get_block(BlockPos::new(feet.x, feet.y + dy, feet.z));
    is_passable(&at(0)) && is_passable(&at(1)) && is_safe_ground(&at(-1))
}

/// Where a player can safely stand at `pos` or beside it, or up to three blocks lower:
/// two passable blocks over safe ground. The chunk must be loaded. The answer is the
/// middle of the block's floor.
pub fn safe_spot_near<W: WorldAccess>(world: &W, pos: BlockPos) -> Option<[f64; 3]> {
    for down in 0..=3 {
        for (dx, dz) in [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)] {
            let feet = BlockPos::new(pos.x + dx, pos.y - down, pos.z + dz);
            if safe_to_stand(world, feet) {
                return Some([f64::from(feet.x) + 0.5, f64::from(feet.y), f64::from(feet.z) + 0.5]);
            }
        }
    }
    None
}
