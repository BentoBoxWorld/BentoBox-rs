//! The floor of a sea world: how high it is in each column and what it is made of.
//!
//! Java AcidIsland shapes its ocean floor with Perlin noise and picks blocks at random.
//! Here both come from the column's coordinates alone, so a chunk is the same whenever it
//! is made and the shape can be tested.

use crate::types::Environment;

/// The floor rises to between `MIDDLE - SWING` and `MIDDLE + SWING`, as in Java.
const MIDDLE: f64 = 25.0;
const SWING: f64 = 25.0;
/// How many blocks one hill is across, roughly.
const SCALE: f64 = 30.0;

pub fn hash(x: i32, z: i32, salt: u32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (z as u32).wrapping_mul(0x85EB_CA77) ^ salt.wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^ (h >> 15)
}

/// A number from -1 to 1 for a point of the grid.
fn corner(x: i32, z: i32, octave: u32) -> f64 {
    f64::from(hash(x, z, octave)) / f64::from(u32::MAX) * 2.0 - 1.0
}

/// Smooth noise from -1 to 1: a few layers of blended grid values.
fn noise(x: f64, z: f64) -> f64 {
    let (mut total, mut size, mut weight, mut weights) = (0.0, 1.0, 1.0, 0.0);
    for octave in 0..4 {
        let (px, pz) = (x * size, z * size);
        let (x0, z0) = (px.floor(), pz.floor());
        let fade = |t: f64| t * t * (3.0 - 2.0 * t);
        let (tx, tz) = (fade(px - x0), fade(pz - z0));
        let at = |dx: i32, dz: i32| corner(x0 as i32 + dx, z0 as i32 + dz, octave);
        let near = at(0, 0) + (at(1, 0) - at(0, 0)) * tx;
        let far = at(0, 1) + (at(1, 1) - at(0, 1)) * tx;
        total += (near + (far - near) * tz) * weight;
        weights += weight;
        size *= 2.0;
        weight *= 0.5;
    }
    total / weights
}

/// The height of the first block above the sea floor in the column at `x`, `z`: the
/// floor fills everything below it. Never above `MIDDLE + SWING`.
pub fn floor_top(x: i32, z: i32) -> i32 {
    (MIDDLE + SWING * noise(f64::from(x) / SCALE, f64::from(z) / SCALE)) as i32
}

/// How many blocks of the floor's upper material lie over its lower one.
pub const FLOOR_TOP_DEPTH: i32 = 3;

/// What the sea floor is made of, as `(lower, upper)`: Java AcidIsland's two blocks for
/// each kind of world. Java mixes them at random; here the upper lies over the lower,
/// which takes a few calls a column where a mix takes one a block.
pub fn floor_blocks(environment: Environment) -> (&'static str, &'static str) {
    match environment {
        Environment::Normal => ("minecraft:sandstone", "minecraft:sand"),
        Environment::Nether => ("minecraft:netherrack", "minecraft:soul_sand"),
        Environment::TheEnd => ("minecraft:end_stone", "minecraft:end_stone"),
    }
}

/// The block on top of the overworld's sea floor at a column, in Java AcidIsland's
/// proportions. Its sulfur and cinnabar are left as the gravel and tuff Java falls back
/// to on servers without them.
pub fn floor_surface(x: i32, z: i32) -> &'static str {
    match hash(x, z, 0xF100) % 100 {
        0..55 => "minecraft:sand",
        55..70 => "minecraft:gravel",
        70..80 => "minecraft:sandstone",
        80..88 => "minecraft:tuff",
        88..93 => "minecraft:magma_block",
        93..97 => "minecraft:gravel",
        _ => "minecraft:tuff",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_floor_stays_under_the_sea_and_rolls_gently() {
        let mut heights = std::collections::BTreeSet::new();
        for x in -200..200 {
            for z in [-77, 0, 313] {
                let top = floor_top(x, z);
                assert!((0..=50).contains(&top), "{top} at {x},{z}");
                // Neighbouring columns are within a few blocks of each other.
                assert!((top - floor_top(x + 1, z)).abs() <= 6, "a cliff at {x},{z}");
                heights.insert(top);
            }
        }
        assert!(heights.len() > 10, "the floor is not flat: {heights:?}");
        // The same column is the same every time.
        assert_eq!(floor_top(12, -40), floor_top(12, -40));
    }

    #[test]
    fn the_floor_is_made_of_the_worlds_own_blocks() {
        let surface: std::collections::BTreeSet<_> = (0..500).map(|x| floor_surface(x, 3)).collect();
        assert!(surface.contains("minecraft:sand") && surface.contains("minecraft:magma_block"), "{surface:?}");
        assert_eq!(floor_blocks(Environment::Nether), ("minecraft:netherrack", "minecraft:soul_sand"));
        assert_eq!(floor_blocks(Environment::Normal), ("minecraft:sandstone", "minecraft:sand"));
    }
}

#[cfg(test)]
mod platform_tests {
    use crate::MobSpec;
    use crate::gamemode::{Sea, WorldSettings};
    use crate::platform::{ARMOR_SLOTS, PlayerHandle, WorldAccess};
    use crate::testing::{FakePlayer, FakeWorld, block_on};
    use crate::types::{BlockPos, Environment};

    #[test]
    fn a_world_has_a_sea_only_where_its_height_is_set() {
        let dry = WorldSettings::default();
        assert_eq!(Environment::ALL.map(|environment| dry.sea(environment)), [None, None, None]);

        let wet = WorldSettings {
            sea_height: 64,
            water_block: "WATER".into(),
            ocean_floor: true,
            end_sea_height: 30,
            end_water_block: "minecraft:lava".into(),
            ..dry
        };
        assert_eq!(
            wet.sea(Environment::Normal),
            Some(Sea { height: 64, block: "minecraft:water".into(), floor: true, biome: "minecraft:warm_ocean".into(), vent_chance: 0 })
        );
        assert_eq!(wet.sea(Environment::Nether), None);
        assert_eq!(
            wet.sea(Environment::TheEnd),
            Some(Sea { height: 30, block: "minecraft:lava".into(), floor: true, biome: "minecraft:the_end".into(), vent_chance: 0 })
        );
    }

    #[test]
    fn a_fake_world_has_weather_a_skyline_and_creatures_to_hurt() {
        let world = FakeWorld::default();
        assert!(!world.is_raining());
        world.raining.set(true);
        assert!(world.is_raining());

        assert_eq!(world.top_block_y(3, 4), None, "nothing in the column");
        world.blocks.borrow_mut().insert(BlockPos::new(3, 10, 4), "minecraft:stone".into());
        world.blocks.borrow_mut().insert(BlockPos::new(3, 70, 4), "minecraft:glass".into());
        world.blocks.borrow_mut().insert(BlockPos::new(3, 90, 4), "minecraft:air".into());
        assert_eq!(world.top_block_y(3, 4), Some(70));

        let spec = MobSpec { kind: "minecraft:cow".into(), health: 10.0, ..Default::default() };
        let cow = block_on(world.spawn_mob([1.5, 64.0, 2.5], &spec, false)).unwrap();
        let creatures = world.creatures();
        assert_eq!((creatures.len(), creatures[0].id, creatures[0].kind.as_str(), creatures[0].at), (1, cow, "minecraft:cow", [1.5, 64.0, 2.5]));
        block_on(world.hurt_mob(cow, 4.0));
        assert_eq!(world.mobs.borrow()[0].health, 6.0);
        block_on(world.hurt_mob(cow, 40.0));
        assert!(world.creatures().is_empty(), "it died");
    }

    #[test]
    fn a_fake_player_has_armour_health_effects_and_a_vehicle() {
        let player = FakePlayer::named("alice");
        assert_eq!(ARMOR_SLOTS.len(), 4);
        assert_eq!((player.is_op(), player.vehicle(), player.armor_points(), player.health()), (false, None, 0.0, 20.0));
        assert_eq!(block_on(player.armor()), [None, None, None, None]);
        assert!(FakePlayer { admin: true, ..FakePlayer::named("op") }.is_op());

        *player.riding.borrow_mut() = Some("minecraft:oak_boat".into());
        player.worn.borrow_mut()[0] = Some("minecraft:iron_helmet".into());
        player.armor_points.set(2.0);
        assert_eq!(player.vehicle().as_deref(), Some("minecraft:oak_boat"));
        assert_eq!(block_on(player.armor())[0].as_deref(), Some("minecraft:iron_helmet"));
        assert_eq!(player.armor_points(), 2.0);

        block_on(player.wear_armor(3));
        block_on(player.hurt(4.5));
        block_on(player.add_effect("minecraft:poison", 10, 1));
        assert_eq!((player.armor_wear.get(), player.health()), (3, 15.5));
        assert!(player.has_effect("minecraft:poison") && !player.has_effect("minecraft:blindness"));
    }
}
