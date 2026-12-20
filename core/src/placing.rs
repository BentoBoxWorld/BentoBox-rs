//! Putting things in a world so that they last: plants that must cling to something, and
//! mobs that need room.

use crate::gamemode::Replacement;
use crate::platform::{Bounds, PlatformError, WorldAccess};
use crate::types::{BlockPos, BlockSpec};

/// Each side of a block: its name in a block's state, and the way to the block there.
/// In the order Java AOneBlock tries them for a plant that needs a block to grow on.
const SIDES: [(&str, [i32; 3]); 6] =
    [("up", [0, 1, 0]), ("north", [0, 0, -1]), ("east", [1, 0, 0]), ("south", [0, 0, 1]), ("west", [-1, 0, 0]), ("down", [0, -1, 0])];

/// Plants that are a film on the side of another block, and the block they are given to
/// grow on when there is none.
const CLINGING: [(&str, &str); 4] = [
    ("minecraft:glow_lichen", "minecraft:moss_block"),
    ("minecraft:sculk_vein", "minecraft:sculk"),
    ("minecraft:resin_clump", "minecraft:stone"),
    ("minecraft:vine", "minecraft:moss_block"),
];

/// Mobs that die out of water, or that live in it.
const WATER_MOBS: [&str; 12] =
    ["guardian", "elder_guardian", "cod", "salmon", "pufferfish", "tropical_fish", "drowned", "dolphin", "tadpole", "squid", "axolotl", "glow_squid"];

fn beside(pos: BlockPos, way: [i32; 3]) -> BlockPos {
    BlockPos::new(pos.x + way[0], pos.y + way[1], pos.z + way[2])
}

fn is_air(block: &str) -> bool {
    matches!(block.split('[').next(), Some("minecraft:air" | "minecraft:cave_air" | "minecraft:void_air"))
}

/// Puts a replacement's block in place, with what it holds. A plant that clings to the
/// sides of other blocks is attached to what is around it. If nothing is, it gets a block
/// to grow on at `pos` and grows on the first free side of that.
pub async fn put_replacement<W: WorldAccess>(world: &W, pos: BlockPos, new: &Replacement) -> Result<(), PlatformError> {
    let spec = BlockSpec::parse(&new.block);
    let clinging = CLINGING.iter().find(|(plant, _)| *plant == spec.name && spec.properties.is_empty());
    let Some((plant, support)) = clinging else {
        world.replace_block(pos, &new.block).await?;
        if !new.contents.is_empty() {
            world.fill_container(pos, &new.contents).await;
        }
        return Ok(());
    };
    // Vines do not grow on top of things.
    let sides = || SIDES.iter().filter(|(side, _)| *side != "down" || *plant != "minecraft:vine");
    let attached = |to: &dyn Fn(&str, [i32; 3]) -> bool| {
        let state: Vec<String> = sides().map(|(side, way)| format!("{side}={}", to(side, *way))).collect();
        format!("{plant}[{}]", state.join(","))
    };
    let clings = |way: [i32; 3]| world.side_is_solid(beside(pos, way), way.map(|n| -n));
    if sides().any(|(_, way)| clings(*way)) {
        return world.replace_block(pos, &attached(&|_, way| clings(way))).await;
    }
    world.replace_block(pos, support).await?;
    for (_, way) in SIDES {
        let back = way.map(|n| -n);
        let at = beside(pos, way);
        if sides().any(|(_, side)| *side == back) && is_air(&world.get_block(at)) {
            return world.replace_block(at, &attached(&|_, side| side == back)).await;
        }
    }
    Ok(())
}

/// Makes a mob at a spot. With `clear_blocks` the blocks it would be stuck in are broken,
/// so that it cannot be made to suffocate by building round the spot. With `water` too, a
/// mob that needs water gets it. Blocks for which `keep` is true are left alone. False if
/// there is no such mob.
pub async fn make_mob<W: WorldAccess>(world: &W, at: [f64; 3], kind: &str, clear_blocks: bool, water: bool, keep: impl Fn(BlockPos) -> bool) -> bool {
    let Some(body) = world.spawn_creature(at, kind).await else { return false };
    if !clear_blocks {
        return true;
    }
    let kind = kind.strip_prefix("minecraft:").unwrap_or(kind);
    let (air, wet) = room_for(world, at, &body, water && WATER_MOBS.contains(&kind));
    for pos in air.into_iter().filter(|pos| !keep(*pos)) {
        if !is_air(&world.get_block(pos)) {
            world.break_naturally(pos).await;
        }
    }
    for pos in wet.into_iter().filter(|pos| !keep(*pos)) {
        let mut state = BlockSpec { name: world.get_block(pos), properties: world.block_properties(pos), nbt: None };
        state.name = BlockSpec::parse(&state.name).name;
        let block = match state.properties.iter_mut().find(|(key, _)| key == "waterlogged") {
            Some((_, value)) => {
                *value = "true".into();
                state.id()
            }
            None => "minecraft:water".into(),
        };
        let _ = world.set_block(pos, &block).await;
    }
    true
}

/// The blocks that must go to make room for a mob, and those that are to hold water, as
/// Java AOneBlock's `MakeSpace` works them out.
fn room_for<W: WorldAccess>(world: &W, at: [f64; 3], body: &Bounds, water: bool) -> (Vec<BlockPos>, Vec<BlockPos>) {
    let (mut air, mut wet) = (Vec::new(), Vec::new());
    let [x, _, z] = at.map(|n| n.floor() as i32);
    // The middle, and all round it for a mob wider than a block.
    let across = |middle: i32, axis: usize| {
        let width = body.max[axis] - body.min[axis];
        if width > 1.0 {
            let start = (body.min[axis] - 0.5).floor() as i32;
            (start..start + (width + 1.0).ceil() as i32).collect()
        } else {
            vec![middle]
        }
    };
    let (xs, zs): (Vec<i32>, Vec<i32>) = (across(x, 0), across(z, 2));
    let bottom = body.min[1].floor() as i32;
    for y in bottom..=bottom + (body.max[1] - body.min[1]).floor() as i32 {
        for pos in xs.iter().flat_map(|x| zs.iter().map(move |z| BlockPos::new(*x, y, *z))) {
            if world.block_bounds(pos).is_some_and(|block| block.overlaps(body)) {
                air.push(pos);
            }
            if water && BlockSpec::parse(&world.get_block(pos)).name != "minecraft:water" {
                wet.push(pos);
            }
        }
        if water {
            // Dolphins must be able to come up for air.
            air.push(BlockPos::new(x, y + 1, z));
        }
    }
    (air, wet)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{FakeWorld, block_on};

    const POS: BlockPos = BlockPos::new(0, 120, 0);
    const ON_TOP: [f64; 3] = [0.5, 121.0, 0.5];

    fn world() -> FakeWorld {
        let world = FakeWorld::default();
        world.loaded.borrow_mut().extend([(0, 0), (-1, 0), (0, -1), (-1, -1)]);
        world.blocks.borrow_mut().insert(POS, "minecraft:stone".into());
        world
    }

    fn put(world: &FakeWorld, block: &str) {
        block_on(put_replacement(world, POS, &Replacement { block: block.into(), ..Default::default() })).unwrap();
    }

    #[test]
    fn a_plant_clings_to_what_is_round_it() {
        let world = world();
        world.blocks.borrow_mut().insert(BlockPos::new(1, 120, 0), "minecraft:dirt".into());
        put(&world, "minecraft:glow_lichen");
        assert_eq!(world.get_block(POS), "minecraft:glow_lichen[up=false,north=false,east=true,south=false,west=false,down=false]");
    }

    #[test]
    fn a_plant_with_nothing_round_it_gets_a_block_to_grow_on() {
        let lichen = world();
        put(&lichen, "minecraft:glow_lichen");
        assert_eq!(lichen.get_block(POS), "minecraft:moss_block");
        assert!(lichen.get_block(BlockPos::new(0, 121, 0)).contains("down=true"));
        // A vine cannot lie on top, so it hangs on the side.
        let vine = world();
        put(&vine, "minecraft:vine");
        assert_eq!(vine.get_block(BlockPos::new(0, 121, 0)), "minecraft:air");
        assert_eq!(vine.get_block(BlockPos::new(0, 120, -1)), "minecraft:vine[up=false,north=false,east=false,south=true,west=false]");
    }

    #[test]
    fn a_mob_breaks_the_blocks_it_would_be_stuck_in() {
        let world = world();
        let at = |x, y| BlockPos::new(x, y, 0);
        for pos in [at(0, 121), at(0, 122), at(0, 123), at(1, 121)] {
            world.blocks.borrow_mut().insert(pos, "minecraft:dirt".into());
        }
        assert!(block_on(make_mob(&world, ON_TOP, "minecraft:zombie", true, true, |_| false)));
        let left = [at(0, 120), at(0, 121), at(0, 122), at(0, 123), at(1, 121)].map(|pos| world.get_block(pos));
        assert_eq!(left, ["minecraft:stone", "minecraft:air", "minecraft:air", "minecraft:dirt", "minecraft:dirt"]);
    }

    #[test]
    fn a_wide_mob_clears_the_blocks_beside_it_but_not_those_to_keep() {
        let world = world();
        let (east, west) = (BlockPos::new(1, 121, 0), BlockPos::new(-1, 121, 0));
        world.blocks.borrow_mut().extend([(east, "minecraft:dirt".to_string()), (west, "minecraft:dirt".to_string())]);
        block_on(make_mob(&world, ON_TOP, "minecraft:ravager", true, true, |pos| pos == west));
        assert_eq!((world.get_block(east), world.get_block(west)), ("minecraft:air".into(), "minecraft:dirt".into()));
    }

    #[test]
    fn a_water_mob_gets_water_with_air_above() {
        let fish = world();
        fish.blocks.borrow_mut().insert(BlockPos::new(0, 122, 0), "minecraft:dirt".into());
        block_on(make_mob(&fish, ON_TOP, "minecraft:cod", true, true, |_| false));
        assert_eq!(fish.get_block(BlockPos::new(0, 121, 0)), "minecraft:water");
        assert_eq!(fish.get_block(BlockPos::new(0, 122, 0)), "minecraft:air");
        let dry = world();
        block_on(make_mob(&dry, ON_TOP, "minecraft:cod", true, false, |_| false));
        assert_eq!(dry.get_block(BlockPos::new(0, 121, 0)), "minecraft:air");
    }
}
