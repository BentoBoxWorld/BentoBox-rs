//! The roof of an islands' nether: bedrock and netherrack with glowstone hanging from it.

use std::collections::HashMap;

use crate::sea::hash;

const BEDROCK: &str = "minecraft:bedrock";
const NETHERRACK: &str = "minecraft:netherrack";
const GLOWSTONE: &str = "minecraft:glowstone";

/// The roof's blocks for one chunk, the same for every chunk as in Java BSkyBlock: the
/// column, how far below the top of the world (from 1), and the block. Java makes a new
/// roof at every start, which leaves seams; this one is always the same.
pub fn nether_roof() -> Vec<([i32; 3], &'static str)> {
    let chance = |x: i32, down: i32, z: i32, salt: u32| hash(x * 31 + down, z, salt) % 100;
    let mut roof = HashMap::new();
    for (x, z) in (0..16).flat_map(|x| (0..16).map(move |z| (x, z))) {
        roof.insert([x, 1, z], BEDROCK);
        for down in 2..8 {
            if chance(x, down, z, 0xB0) < 50 {
                roof.insert([x, down, z], if down < 5 { BEDROCK } else { NETHERRACK });
            }
        }
        if chance(x, 8, z, 0x610) >= 12 {
            continue;
        }
        let mut glow = |x: i32, down: i32, z: i32| roof.insert([x, down, z], GLOWSTONE);
        glow(x, 8, z);
        match hash(x, z, 0x611) % 4 {
            1 if x < 14 && z < 14 => {
                glow(x + 1, 8, z + 1);
                glow(x + 2, 8, z + 2);
                glow(x + 1, 8, z + 2);
            }
            2 => (0..(hash(x, z, 0x612) % 5) as i32).for_each(|i| {
                glow(x, 8 + i, z);
            }),
            3 if x > 3 && z > 3 => {
                for (xx, zz) in (0..3).flat_map(|xx| (0..3).map(move |zz| (xx, zz))) {
                    glow(x - xx, 8 + (hash(x - xx, z - zz, 0x613) % 2) as i32, z - zz);
                }
            }
            _ => {}
        }
    }
    roof.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_roof_is_whole_and_has_some_glowstone() {
        let roof = nether_roof();
        assert_eq!(roof.iter().filter(|([_, down, _], block)| *down == 1 && *block == BEDROCK).count(), 256);
        assert!(roof.iter().all(|([x, down, z], _)| (0..16).contains(x) && (0..16).contains(z) && (1..=12).contains(down)));
        let glow = roof.iter().filter(|(_, block)| *block == GLOWSTONE).count();
        assert!((10..200).contains(&glow), "{glow}");
    }
}
