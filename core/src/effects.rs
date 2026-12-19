//! Things a game mode can ask the framework to do in the world.
//!
//! A game mode never talks to the server. Its hooks return [`Effect`]s and the framework
//! carries them out, so every game mode gets holograms, biomes and whatever is added here
//! in the same way. The services behind them ([`BentoBox::show_hologram`] and friends)
//! can also be called directly.

use std::sync::Arc;

use crate::bentobox::BentoBox;
use crate::gamemode::GameMode;
use crate::platform::{Platform, WorldAccess};
use crate::types::BlockPos;

/// One thing to do in a world.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// Shows floating text (MiniMessage or legacy colour codes, `\n` for a new line) at a
    /// spot, replacing any hologram already there. It is removed after `ticks` server
    /// ticks, or stays until replaced or removed if `ticks` is `None`.
    Hologram { at: [f64; 3], text: String, ticks: Option<u64> },
    /// Removes the hologram at a spot.
    RemoveHologram { at: [f64; 3] },
    /// Plays a sound, e.g. `minecraft:entity.zombie.ambient`, to everyone near a spot.
    Sound { at: [f64; 3], sound: String, volume: f32, pitch: f32 },
    /// Sets the biome in the cube reaching `radius` blocks from `center` in every direction.
    Biome { center: BlockPos, radius: i32, biome: String },
}

/// Biomes are stored in cells of this many blocks on each side.
const BIOME_CELL: i32 = 4;

/// The identity of a hologram: its world and its position to a hundredth of a block.
fn hologram_key(world: &str, at: [f64; 3]) -> String {
    format!("{world}:{:.2}:{:.2}:{:.2}", at[0], at[1], at[2])
}

impl<G: GameMode> BentoBox<G> {
    /// Carries out effects in a world. The chunks concerned must be loaded.
    pub async fn apply<P: Platform>(self: &Arc<Self>, platform: &P, world: &str, effects: Vec<Effect>) {
        for effect in effects {
            match effect {
                Effect::Hologram { at, text, ticks } => self.show_hologram(platform, world, at, &text, ticks).await,
                Effect::RemoveHologram { at } => self.remove_hologram(platform, world, at),
                Effect::Sound { at, sound, volume, pitch } => {
                    if let Some(world) = platform.world(world) {
                        world.play_sound(at, &sound, volume, pitch);
                    }
                }
                Effect::Biome { center, radius, biome } => {
                    if let Some(world) = platform.world(world) {
                        set_biome_around(&world, center, radius, &biome);
                    }
                }
            }
        }
    }

    /// Shows a hologram. See [`Effect::Hologram`].
    pub async fn show_hologram<P: Platform>(
        self: &Arc<Self>,
        platform: &P,
        world_name: &str,
        at: [f64; 3],
        text: &str,
        ticks: Option<u64>,
    ) {
        let Some(world) = platform.world(world_name) else { return };
        world.remove_text(at);
        if text.trim().is_empty() || world.show_text(at, text).await.is_err() {
            self.holograms.lock().unwrap().0.remove(&hologram_key(world_name, at));
            return;
        }
        let key = hologram_key(world_name, at);
        let token = {
            let mut holograms = self.holograms.lock().unwrap();
            holograms.1 += 1;
            let token = holograms.1;
            holograms.0.insert(key.clone(), token);
            token
        };
        let Some(ticks) = ticks else { return };
        let (bentobox, world_name) = (self.clone(), world_name.to_string());
        platform.run_later(
            ticks,
            Box::new(move |platform: P| {
                Box::pin(async move {
                    // Only remove the hologram this timer was set for, not a newer one.
                    if bentobox.holograms.lock().unwrap().0.get(&key) == Some(&token) {
                        bentobox.remove_hologram(&platform, &world_name, at);
                    }
                })
            }),
        );
    }

    /// Removes the hologram at a spot, if its chunk is loaded.
    pub fn remove_hologram<P: Platform>(&self, platform: &P, world: &str, at: [f64; 3]) {
        self.holograms.lock().unwrap().0.remove(&hologram_key(world, at));
        if let Some(world) = platform.world(world) {
            world.remove_text(at);
        }
    }
}

/// Sets the biome of every cell touching the cube around `center`. Returns how many cells
/// were set; none if the platform cannot set biomes or does not know this one.
pub fn set_biome_around<W: WorldAccess>(world: &W, center: BlockPos, radius: i32, biome: &str) -> usize {
    let cells = |c: i32| ((c - radius).div_euclid(BIOME_CELL)..=(c + radius).div_euclid(BIOME_CELL)).map(|cell| cell * BIOME_CELL);
    let mut set = 0;
    for x in cells(center.x) {
        for y in cells(center.y) {
            for z in cells(center.z) {
                if !world.set_biome(BlockPos::new(x, y, z), biome) {
                    return set;
                }
                set += 1;
            }
        }
    }
    set
}
