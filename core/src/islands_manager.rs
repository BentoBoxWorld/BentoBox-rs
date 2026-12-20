use std::collections::HashMap;
use std::io;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::gamemode::WorldSettings;
use crate::grid;
use crate::island::Island;
use crate::ranks::RanksManager;
use crate::storage::{self, Storage};
use crate::types::{BlockPos, PlayerId};

const ISLANDS: &str = "Island";
const GRIDS: &str = "IslandGrid";

/// The last grid position handed out for one game mode.
#[derive(Serialize, Deserialize)]
struct GridState {
    last: Option<(i32, i32)>,
}

/// Holds every island and keeps storage in step.
pub struct IslandsManager {
    storage: Arc<dyn Storage>,
    islands: HashMap<String, Island>,
    /// (world, centre x, centre z) to island id.
    by_center: HashMap<(String, i32, i32), String>,
    last: HashMap<String, Option<(i32, i32)>>,
    /// For each island made this session: the grid state before it, so a failed build can undo.
    before: HashMap<String, Option<(i32, i32)>>,
}

impl IslandsManager {
    /// Loads every saved island.
    pub fn load(storage: Arc<dyn Storage>) -> io::Result<Self> {
        let mut m = Self { storage, islands: HashMap::new(), by_center: HashMap::new(), last: HashMap::new(), before: HashMap::new() };
        for island in storage::load_all::<Island>(&*m.storage, ISLANDS)? {
            m.index(island);
        }
        Ok(m)
    }

    fn index(&mut self, island: Island) {
        self.by_center.insert((island.world.clone(), island.center.x, island.center.z), island.unique_id.clone());
        self.islands.insert(island.unique_id.clone(), island);
    }

    pub fn len(&self) -> usize {
        self.islands.len()
    }

    pub fn is_empty(&self) -> bool {
        self.islands.is_empty()
    }

    /// Every island.
    pub fn all(&self) -> impl Iterator<Item = &Island> {
        self.islands.values()
    }

    pub fn get(&self, id: &str) -> Option<&Island> {
        self.islands.get(id)
    }

    /// The island the player owns or is a team member of in this game mode.
    pub fn island_of(&self, game_mode: &str, player: &PlayerId) -> Option<&Island> {
        self.islands.values().find(|i| i.game_mode == game_mode && i.is_team_member(player))
    }

    /// The island whose grid square holds this column.
    pub fn island_at(&self, world: &str, x: i32, z: i32, settings: &WorldSettings) -> Option<&Island> {
        let spacing = settings.distance_between_islands * 2;
        let (cx, cz) = grid::center_for(x, z, spacing, (settings.start_x, settings.start_z));
        let id = self.by_center.get(&(world.to_string(), cx, cz))?;
        self.islands.get(id).filter(|i| i.in_island_space(x, z))
    }

    /// Makes and saves a new island for `owner` on the next free grid position.
    pub fn create_island(&mut self, game_mode: &str, settings: &WorldSettings, owner: PlayerId, now_ms: u64) -> io::Result<Island> {
        if !self.last.contains_key(game_mode) {
            let saved = storage::load::<GridState>(&*self.storage, GRIDS, game_mode)?;
            self.last.insert(game_mode.to_string(), saved.and_then(|g| g.last));
        }
        let before = self.last[game_mode];
        let spacing = settings.distance_between_islands * 2;
        let mut at = match before {
            Some(last) => grid::next_grid_location(last, spacing),
            None => (settings.start_x, settings.start_z),
        };
        while self.by_center.contains_key(&(settings.world_name.clone(), at.0, at.1)) || settings.in_the_dragons_arena(at.0, at.1) {
            at = grid::next_grid_location(at, spacing);
        }
        let mut island = Island {
            unique_id: format!("{game_mode}_{now_ms:x}_{}_{}", at.0, at.1).replace('-', "m"),
            game_mode: game_mode.to_string(),
            world: settings.world_name.clone(),
            owner: Some(owner.clone()),
            members: Default::default(),
            center: BlockPos::new(at.0, settings.island_height, at.1),
            range: settings.distance_between_islands,
            protection_range: settings.protection_range.min(settings.distance_between_islands),
            name: None,
            created_date: now_ms,
            homes: Default::default(),
            home_worlds: Default::default(),
            flags: Default::default(),
            max_homes: None,
            max_team_size: None,
            max_coop_size: None,
            max_trusted_size: None,
            spawn: false,
            spawn_points: Default::default(),
            bundle: None,
            built_in: Vec::new(),
        };
        island.members.insert(owner, RanksManager::OWNER_RANK);
        storage::save(&*self.storage, ISLANDS, &island.unique_id, &island)?;
        storage::save(&*self.storage, GRIDS, game_mode, &GridState { last: Some(at) })?;
        self.last.insert(game_mode.to_string(), Some(at));
        self.before.insert(island.unique_id.clone(), before);
        self.index(island.clone());
        Ok(island)
    }

    /// True if `island` was made in this session and was the first ever in its game mode.
    pub fn is_first_ever(&self, island: &Island) -> bool {
        self.before.get(&island.unique_id) == Some(&None)
    }

    /// Saves changes made to an island.
    pub fn save(&mut self, island: Island) -> io::Result<()> {
        storage::save(&*self.storage, ISLANDS, &island.unique_id, &island)?;
        self.index(island);
        Ok(())
    }

    /// Removes an island's record. Its grid position is not reused.
    pub fn delete_island(&mut self, id: &str) -> io::Result<()> {
        if let Some(island) = self.islands.remove(id) {
            self.by_center.remove(&(island.world, island.center.x, island.center.z));
        }
        self.storage.delete(ISLANDS, id)
    }

    /// Undoes [`create_island`](Self::create_island) for an island whose blocks were never
    /// built, and frees its grid position if no later island has been made.
    pub fn abandon_island(&mut self, island: &Island) -> io::Result<()> {
        let at = Some((island.center.x, island.center.z));
        if let Some(before) = self.before.remove(&island.unique_id)
            && self.last.get(&island.game_mode) == Some(&at)
        {
            self.last.insert(island.game_mode.clone(), before);
            storage::save(&*self.storage, GRIDS, &island.game_mode, &GridState { last: before })?;
        }
        self.delete_island(&island.unique_id)
    }
}
