//! Sulfur vents: potent sulfur over magma, just under the surface of a sea, which bubbles,
//! gasses and erupts as a geyser. Java AcidIsland's `SulfurVentPopulator`.
//!
//! Which chunk has a vent, and its shape, follow from the chunk's place alone, so the
//! generator and whoever looks for the vents afterwards agree.

use std::collections::HashSet;
use std::sync::Mutex;

use crate::BlockSpec;
use crate::gamemode::Sea;
use crate::platform::WorldAccess;
use crate::sea::hash;
use crate::types::BlockPos;

/// How far the cap is under the surface. 4 or less, for the gas to reach the air; it
/// also sets how high the geyser goes.
const VENT_DEPTH: i32 = 3;
const SIDES: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];
/// A cap as it is written: with water over it and magma under it, it erupts now and then.
pub const CAP: &str = "minecraft:potent_sulfur[potent_sulfur_state=dormant]";
const CAP_NAME: &str = "minecraft:potent_sulfur";
const MAGMA: &str = "minecraft:magma_block";
const SULFUR: &str = "minecraft:sulfur";
/// Waterlogged, so that it leaves no pocket of air in the sea.
const SPIKE: &str = "minecraft:sulfur_spike[waterlogged=true]";
/// Vents are woken in the chunks this near to a player.
const WAKE_CHUNKS: i32 = 3;
/// The bottom of the overworld, which is where vents are.
const BOTTOM: i32 = -64;

/// Numbers that follow from a chunk's place, in place of Java's `Random`.
struct Dice(u32);

impl Dice {
    fn below(&mut self, limit: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) % limit
    }

    fn flip(&mut self) -> bool {
        self.below(2) == 0
    }
}

fn cap(blocks: &mut Vec<(BlockPos, &'static str)>, x: i32, y: i32, z: i32) {
    blocks.extend([(BlockPos::new(x, y, z), CAP), (BlockPos::new(x, y - 1, z), MAGMA), (BlockPos::new(x, y - 2, z), SULFUR)]);
}

/// The blocks of the vent in a chunk, if it has one: none unless the sea is water with
/// room under it. They all lie within the chunk.
pub fn vent_blocks(chunk_x: i32, chunk_z: i32, sea: &Sea) -> Vec<(BlockPos, &'static str)> {
    let mut blocks = Vec::new();
    let y = sea.height - VENT_DEPTH;
    let mut dice = Dice(hash(chunk_x, chunk_z, 0xF200) | 1);
    if sea.block != "minecraft:water" || y - 4 <= BOTTOM || dice.below(100) >= sea.vent_chance.min(100) {
        return blocks;
    }
    // One block in from the edge, so that the shoulders stay in the chunk.
    let (x, z) = ((chunk_x << 4) + 1 + dice.below(14) as i32, (chunk_z << 4) + 1 + dice.below(14) as i32);
    let sulfur = |blocks: &mut Vec<_>, x: i32, y: i32, z: i32| blocks.push((BlockPos::new(x, y, z), SULFUR));
    cap(&mut blocks, x, y, z);
    match dice.below(4) {
        // A slim chimney with one shoulder.
        0 => {
            let (dx, dz) = SIDES[dice.below(4) as usize];
            sulfur(&mut blocks, x + dx, y - 1, z + dz);
        }
        // A mound with a ragged skirt.
        1 => {
            for (dx, dz) in SIDES {
                if dice.below(4) < 3 {
                    sulfur(&mut blocks, x + dx, y - 1, z + dz);
                }
                sulfur(&mut blocks, x + dx, y - 2, z + dz);
            }
            for (dx, dz) in [(-1, -1), (-1, 1), (1, -1), (1, 1)] {
                if dice.flip() {
                    sulfur(&mut blocks, x + dx, y - 2, z + dz);
                }
            }
        }
        // Two caps, one a step down, joined at their corners.
        2 => {
            let (dx, dz) = (if dice.flip() { 1 } else { -1 }, if dice.flip() { 1 } else { -1 });
            cap(&mut blocks, x + dx, y - 1, z + dz);
            sulfur(&mut blocks, x + dx, y - 2, z);
            sulfur(&mut blocks, x, y - 2, z + dz);
        }
        // A crag with spikes.
        _ => {
            for (dx, dz) in SIDES {
                if dice.flip() {
                    sulfur(&mut blocks, x + dx, y - 1, z + dz);
                    if dice.flip() {
                        blocks.push((BlockPos::new(x + dx, y, z + dz), SPIKE));
                    }
                }
            }
        }
    }
    blocks
}

/// The vents that have been woken since the server started.
///
/// A cap written by the world generator is only a block: the server gives it what makes
/// it bubble and erupt when the block is placed in a loaded world. So each vent near a
/// player is placed again, once. A vent a player has taken apart is left alone.
#[derive(Default)]
pub struct Vents {
    woken: Mutex<HashSet<(i32, i32)>>,
}

impl Vents {
    /// Wakes the vents in the chunks around `at`, which should be where a player is.
    pub async fn wake_near<W: WorldAccess>(&self, world: &W, sea: &Sea, at: BlockPos) {
        if sea.vent_chance == 0 {
            return;
        }
        let (cx, cz) = (at.x >> 4, at.z >> 4);
        let around = (-WAKE_CHUNKS..=WAKE_CHUNKS).flat_map(|x| (-WAKE_CHUNKS..=WAKE_CHUNKS).map(move |z| (cx + x, cz + z)));
        let asleep: Vec<(i32, i32)> = {
            let woken = self.woken.lock().unwrap();
            around.filter(|chunk| !woken.contains(chunk)).collect()
        };
        for chunk in asleep {
            let caps: Vec<BlockPos> = vent_blocks(chunk.0, chunk.1, sea).into_iter().filter(|(_, block)| *block == CAP).map(|(pos, _)| pos).collect();
            let mut done = true;
            for pos in caps {
                // Not a cap: the chunk is not loaded yet, or the vent is gone.
                let is_cap = BlockSpec::parse(&world.get_block(pos)).name == CAP_NAME;
                done &= is_cap && world.set_block(pos, &sea.block).await.is_ok() && world.set_block(pos, CAP).await.is_ok();
            }
            if done {
                self.woken.lock().unwrap().insert(chunk);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{FakeWorld, block_on};

    fn sea(vent_chance: u32) -> Sea {
        Sea { height: 64, block: "minecraft:water".into(), floor: true, biome: "minecraft:sulfur_caves".into(), vent_chance }
    }

    #[test]
    fn vents_follow_the_chance_and_stay_in_their_chunk_under_the_surface() {
        let chunks = || (-20..20).flat_map(|x| (-20..20).map(move |z| (x, z)));
        assert!(chunks().all(|(x, z)| vent_blocks(x, z, &sea(0)).is_empty()));
        let some = chunks().filter(|(x, z)| !vent_blocks(*x, *z, &sea(10)).is_empty()).count();
        assert!((80..=240).contains(&some), "about a tenth of 1600 chunks have a vent, not {some}");
        let mut shapes = HashSet::new();
        for (x, z) in chunks() {
            let blocks = vent_blocks(x, z, &sea(100));
            assert_eq!(blocks, vent_blocks(x, z, &sea(100)), "a chunk's vent is always the same");
            assert_eq!(blocks[0], (BlockPos::new(blocks[0].0.x, 61, blocks[0].0.z), CAP), "the cap is three under the surface");
            assert_eq!(blocks[1], (BlockPos::new(blocks[0].0.x, 60, blocks[0].0.z), MAGMA), "magma is under the cap");
            assert!(blocks.iter().all(|(pos, _)| pos.x >> 4 == x && pos.z >> 4 == z && pos.y <= 61));
            shapes.insert((blocks.iter().filter(|(_, block)| *block == CAP).count(), blocks.iter().any(|(_, block)| *block == SPIKE)));
        }
        assert!(shapes.contains(&(2, false)) && shapes.contains(&(1, true)), "twins and crags with spikes are among them");
        // Not in a sea of lava, nor one too shallow.
        assert!(vent_blocks(0, 0, &Sea { block: "minecraft:lava".into(), ..sea(100) }).is_empty());
        assert!(vent_blocks(0, 0, &Sea { height: -58, ..sea(100) }).is_empty());
    }

    #[test]
    fn a_vent_near_a_player_is_placed_again_once_and_not_if_it_was_taken_apart() {
        let (world, vents, sea) = (FakeWorld::default(), Vents::default(), sea(100));
        let caps = |chunk: i32| vent_blocks(chunk, 0, &sea).into_iter().filter(|(_, block)| *block == CAP).map(|(pos, _)| pos).collect::<Vec<_>>();
        let (near, gone) = (caps(0)[0], caps(1)[0]);
        for x in -3..=3 {
            for z in -3..=3 {
                world.loaded.borrow_mut().push((x, z));
                for (pos, block) in vent_blocks(x, z, &sea) {
                    world.blocks.borrow_mut().insert(pos, block.to_string());
                }
            }
        }
        world.blocks.borrow_mut().insert(gone, "minecraft:water".into());
        block_on(vents.wake_near(&world, &sea, BlockPos::new(8, 64, 8)));
        assert_eq!(world.blocks.borrow()[&near], CAP, "the cap is put back");
        assert_eq!(world.blocks.borrow()[&gone], "minecraft:water", "the vent that is gone is left alone");
        // A woken vent is not woken again: it would start its wait anew.
        let erupting = "minecraft:potent_sulfur[potent_sulfur_state=erupting]";
        world.blocks.borrow_mut().insert(near, erupting.into());
        block_on(vents.wake_near(&world, &sea, BlockPos::new(8, 64, 8)));
        assert_eq!(world.blocks.borrow()[&near], erupting);
    }
}
