//! Finding somewhere safe to stand, for teleports to places players built.

use crate::platform::WorldAccess;
use crate::types::BlockPos;

/// A block name without `minecraft:` and without its properties.
fn bare(name: &str) -> &str {
    name.trim_start_matches("minecraft:").split('[').next().unwrap_or_default()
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
                | "anvil"
                | "barrier"
                | "end_portal"
                | "nether_portal"
                | "end_rod"
                | "flower_pot"
                | "ladder"
                | "piston_head"
                | "moving_piston"
                | "cobweb"
        )
        && !["_trapdoor", "_fence_gate", "_door", "_fence", "_banner"].iter().any(|kind| block.ends_with(kind))
}

/// True if it does a player harm to be in this block, or takes them elsewhere.
fn is_harmful_inside(block: &str) -> bool {
    matches!(bare(block), "lava" | "fire" | "soul_fire" | "end_portal" | "end_gateway" | "powder_snow" | "sweet_berry_bush" | "wither_rose")
}

/// True if a player can safely stand with their feet in the block at `feet`: two
/// passable blocks, out of water, over safe ground. The chunk must be loaded.
pub fn safe_to_stand<W: WorldAccess>(world: &W, feet: BlockPos) -> bool {
    safe_in_water_or_out(world, feet, true)
}

/// [`safe_to_stand`] where being in water may do no harm.
pub fn safe_in_water_or_out<W: WorldAccess>(world: &W, feet: BlockPos, water_unsafe: bool) -> bool {
    let at = |dy: i32| BlockPos::new(feet.x, feet.y + dy, feet.z);
    let has_room = |pos: BlockPos| {
        let block = world.get_block(pos);
        !is_harmful_inside(&block) && !(water_unsafe && bare(&block) == "water") && !world.blocks_motion(pos)
    };
    // The ground first: in a void world it is what is missing nearly everywhere.
    is_safe_ground(&world.get_block(at(-1))) && world.blocks_motion(at(-1)) && has_room(at(0)) && has_room(at(1))
}

/// How many blocks [`nearest_safe_spot`] looks at before it gives up, so that a search
/// with nothing to find does not hold the server up.
const MAX_LOOKS: u32 = 60_000;

/// The safe spot nearest to `target`, in the columns within `range` blocks that `allowed`
/// lets through, and no more than `vertical_range` above or below. Its chunks must be
/// loaded. The answer is the middle of the block's floor.
pub fn nearest_safe_spot<W: WorldAccess>(
    world: &W,
    target: BlockPos,
    (range, vertical_range): (i32, i32),
    water_unsafe: bool,
    allowed: impl Fn(i32, i32) -> bool,
) -> Option<[f64; 3]> {
    let far = |d: i32| i64::from(d) * i64::from(d);
    let mut columns: Vec<(i64, i32, i32)> =
        (-range..=range).flat_map(|dx| (-range..=range).map(move |dz| (far(dx) + far(dz), target.x + dx, target.z + dz))).collect();
    columns.sort_unstable();
    let mut best: Option<(i64, BlockPos)> = None;
    let mut looks = 0;
    for (flat, x, z) in columns {
        if best.is_some_and(|(best, _)| flat >= best) || looks > MAX_LOOKS {
            break;
        }
        if !allowed(x, z) {
            continue;
        }
        // Nothing is above a column's highest block, so its feet are there at most.
        let top = world.top_block(x, z) + 1;
        let (above, below) = ((top - target.y).min(vertical_range), vertical_range);
        // Outwards from the target's height: the first that is safe is the nearest.
        for dy in 0..=above.max(below) {
            if best.is_some_and(|(best, _)| flat + far(dy) >= best) {
                break;
            }
            let heights = [(dy <= above).then_some(target.y + dy), (dy > 0 && dy <= below).then_some(target.y - dy)];
            let mut tries = heights.into_iter().flatten().filter(|y| *y <= top && *y > world.bottom());
            let found = tries.find(|y| {
                looks += 1;
                safe_in_water_or_out(world, BlockPos::new(x, *y, z), water_unsafe)
            });
            if let Some(y) = found {
                best = Some((flat + far(dy), BlockPos::new(x, y, z)));
                break;
            }
            if target.y + dy > top && target.y - dy <= world.bottom() {
                break;
            }
        }
    }
    best.map(|(_, feet)| [f64::from(feet.x) + 0.5, f64::from(feet.y), f64::from(feet.z) + 0.5])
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
