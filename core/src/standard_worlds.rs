//! A game mode's nether or end without islands: an ordinary one that every player of the
//! game mode shares. Everyone arrives at the same place there, and any portal in it
//! leads back to the player's island.

use std::sync::Arc;

use crate::bentobox::BentoBox;
use crate::gamemode::{GameMode, WorldSettings};
use crate::platform::{Platform, PlayerHandle, WorldAccess};
use crate::safety::safe_to_stand;
use crate::types::{BlockPos, Environment, PlayerId};

/// Where the server puts those who arrive in the end, but in the middle of a chunk's
/// edge, so that the platform lies in one chunk.
const END_ARRIVAL: BlockPos = BlockPos::new(100, 49, 2);
/// Chunks looked through, in turn, for somewhere to arrive in the nether.
const NETHER_ARRIVALS: [(i32, i32); 5] = [(0, 0), (1, 0), (0, 1), (-1, 0), (0, -1)];
/// The heights looked at: above the lava sea and below the roof.
const NETHER_HEIGHTS: std::ops::Range<i32> = 33..118;

/// Where a portal in one of a game mode's worlds leads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortalWay {
    /// Nowhere: the game mode has no such world.
    Closed,
    /// To the same island in another of the game mode's worlds.
    Island(Environment),
    /// To the ordinary nether or end.
    Standard(Environment),
}

impl WorldSettings {
    /// The name of the game mode's nether or end if it is an ordinary one, without islands.
    pub fn standard_world(&self, environment: Environment) -> Option<String> {
        match environment {
            Environment::Normal => None,
            Environment::Nether => (self.nether_generate && !self.nether_islands).then(|| format!("{}_nether", self.world_name)),
            Environment::TheEnd => (self.end_generate && !self.end_islands).then(|| format!("{}_the_end", self.world_name)),
        }
    }

    /// Every world the game mode has, with islands or without.
    pub fn all_worlds(&self) -> Vec<String> {
        Environment::ALL.into_iter().filter_map(|e| self.world_for(e).or_else(|| self.standard_world(e))).collect()
    }

    /// True if `world` is one of the game mode's, with islands or without. Protection and
    /// the like only concern the ones with islands: see [`has_world`](Self::has_world).
    pub fn owns_world(&self, world: &str) -> bool {
        self.all_worlds().iter().any(|own| own == world)
    }
}

impl<G: GameMode> BentoBox<G> {
    /// Where a portal made of `block` in `world` leads, if `world` is the game mode's.
    pub fn portal_way(&self, world: &str, block: &str) -> Option<PortalWay> {
        let settings = self.game_mode.settings();
        let Some(from) = settings.environment_of(world) else {
            return settings.owns_world(world).then_some(PortalWay::Island(Environment::Normal));
        };
        let other = if block.contains("end_portal") || block.contains("end_gateway") { Environment::TheEnd } else { Environment::Nether };
        let to = if from == other { Environment::Normal } else { other };
        Some(if settings.world_for(to).is_some() {
            PortalWay::Island(to)
        } else if settings.standard_world(to).is_some() {
            PortalWay::Standard(to)
        } else {
            PortalWay::Closed
        })
    }

    /// Takes a player to the ordinary nether or end.
    pub(crate) fn enter_standard_world<P: Platform, U: PlayerHandle>(self: &Arc<Self>, platform: &P, player: &U, to: Environment) {
        let Some(world) = self.game_mode.settings().standard_world(to) else { return };
        if self.busy.lock().unwrap().insert(player.id()) {
            self.arrive_in_standard_world(platform, player.id(), world, to, 0);
        }
    }

    fn arrive_in_standard_world<P: Platform>(self: &Arc<Self>, platform: &P, id: PlayerId, world_name: String, to: Environment, attempt: usize) {
        let chunk = NETHER_ARRIVALS[attempt];
        let pos = if to == Environment::TheEnd { END_ARRIVAL } else { BlockPos::new(chunk.0 << 4, 64, chunk.1 << 4) };
        let this = self.clone();
        self.with_chunk(platform, &world_name.clone(), pos, move |platform: P, loaded| async move {
            let world = platform.world(&world_name).filter(|_| loaded);
            let spot = match &world {
                None => None,
                Some(world) if to == Environment::TheEnd => {
                    build_end_platform(world).await;
                    Some([f64::from(pos.x) + 0.5, f64::from(pos.y), f64::from(pos.z) + 0.5])
                }
                Some(world) => standing_spot(world, chunk),
            };
            if spot.is_none() && world.is_some() && attempt + 1 < NETHER_ARRIVALS.len() {
                return this.arrive_in_standard_world(&platform, id, world_name, to, attempt + 1);
            }
            this.busy.lock().unwrap().remove(&id);
            let Some(player) = platform.player(&id) else { return };
            let arrived = match spot {
                Some(spot) => platform.teleport(&player, &world_name, spot).await.is_ok(),
                None => false,
            };
            if !arrived {
                this.tell(&player, "general.errors.no-safe-location-found", &[]);
            }
        });
    }
}

/// The obsidian platform the server makes for those who arrive in the end.
async fn build_end_platform<W: WorldAccess>(world: &W) {
    for (dx, dz) in (-2..=2).flat_map(|dx| (-2..=2).map(move |dz| (dx, dz))) {
        let at = |dy: i32| BlockPos::new(END_ARRIVAL.x + dx, END_ARRIVAL.y + dy, END_ARRIVAL.z + dz);
        let _ = world.set_block(at(-1), "minecraft:obsidian").await;
        for dy in 0..3 {
            let _ = world.set_block(at(dy), "minecraft:air").await;
        }
    }
}

/// Somewhere safe to stand in a chunk of the nether: the lowest spot in the first column
/// that has one, looking from the middle column on.
fn standing_spot<W: WorldAccess>(world: &W, chunk: (i32, i32)) -> Option<[f64; 3]> {
    let mut columns: Vec<(i32, i32)> = (0..16).step_by(3).flat_map(|x| (0..16).step_by(3).map(move |z| (x, z))).collect();
    columns.sort_by_key(|(x, z)| (x - 8).abs() + (z - 8).abs());
    columns.into_iter().find_map(|(x, z)| {
        let (x, z) = ((chunk.0 << 4) + x, (chunk.1 << 4) + z);
        let y = NETHER_HEIGHTS.clone().find(|y| safe_to_stand(world, BlockPos::new(x, *y, z)))?;
        Some([f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5])
    })
}
