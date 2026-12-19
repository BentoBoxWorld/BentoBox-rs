//! OneBlock: every island starts as a single "magic" block that comes back each time it
//! is broken.

pub mod phases;

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use bentobox_core::storage::{self, Storage};
use bentobox_core::{
    BlockPos, BreakOutcome, Env, GameMode, Island, PlatformError, Replacement, WorldAccess, WorldSettings,
};
use phases::{Entry, Phases};
use serde::{Deserialize, Serialize};

const TABLE: &str = "OneBlockIslands";

/// `oneblock/config.toml` in the plugin data folder.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub world: WorldSettings,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            world: WorldSettings {
                friendly_name: "OneBlock".into(),
                world_name: "oneblock_world".into(),
                distance_between_islands: 400,
                protection_range: 50,
                start_x: 0,
                start_z: 0,
                island_height: 120,
                player_command_aliases: vec!["ob".into(), "oneblock".into()],
                admin_command_aliases: vec!["oba".into()],
                max_team_size: 4,
            },
        }
    }
}

/// OneBlock's own record for an island.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OneBlockIsland {
    pub unique_id: String,
    /// Position in the phases: blocks broken since the count last wrapped round.
    pub block_number: u64,
    /// Every magic block ever broken here.
    #[serde(default)]
    pub lifetime: u64,
    #[serde(default)]
    pub phase_name: String,
}

pub struct OneBlock {
    config: Config,
    phases: Phases,
    storage: Arc<dyn Storage>,
    islands: Mutex<HashMap<String, OneBlockIsland>>,
    /// State of the random number generator.
    rng: Mutex<u64>,
}

/// The phase files shipped with the plugin, copied to the data folder on first run.
static RESOURCES: include_dir::Dir<'_> = include_dir::include_dir!("$CARGO_MANIFEST_DIR/resources");

fn write_resources(dir: &include_dir::Dir<'_>, to: &Path) -> std::io::Result<()> {
    for file in dir.files() {
        let path = to.join(file.path());
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, file.contents())?;
    }
    dir.dirs().try_for_each(|sub| write_resources(sub, to))
}

/// One step of the splitmix64 random number generator.
fn next_random(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut x = *state;
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

impl OneBlock {
    /// `seed` starts the random number generator; tests pass a fixed one.
    pub fn new(config: Config, phases: Phases, storage: Arc<dyn Storage>, seed: u64) -> Result<Self, String> {
        let saved = storage::load_all::<OneBlockIsland>(&*storage, TABLE).map_err(|e| format!("loading {TABLE}: {e}"))?;
        let islands = saved.into_iter().map(|i| (i.unique_id.clone(), i)).collect();
        Ok(Self { config, phases, storage, islands: Mutex::new(islands), rng: Mutex::new(seed) })
    }

    pub fn phases(&self) -> &Phases {
        &self.phases
    }

    /// The island's position in the phases: how many magic blocks have been broken since
    /// the count last wrapped round.
    pub fn block_number(&self, island_id: &str) -> u64 {
        self.islands.lock().unwrap().get(island_id).map_or(0, |i| i.block_number)
    }

    /// Every magic block ever broken on the island.
    pub fn lifetime(&self, island_id: &str) -> u64 {
        self.islands.lock().unwrap().get(island_id).map_or(0, |i| i.lifetime)
    }

    fn replacement(&self, block_number: u64) -> Replacement {
        let selection = {
            let mut rng = self.rng.lock().unwrap();
            self.phases.select(block_number, || next_random(&mut rng))
        };
        let mut out = Replacement { lift_drops: true, contents: selection.chest, ..Default::default() };
        match selection.entry {
            Entry::Block(block) => out.block = block,
            Entry::Chest | Entry::ChestWith(_) => out.block = "minecraft:chest".into(),
            Entry::Mob { entity, underlying } => {
                out.block = underlying;
                out.spawn = Some(entity);
            }
        }
        if selection.position == 0 {
            out.title = Some(format!("&a{}", selection.phase.name));
        }
        out
    }
}

impl GameMode for OneBlock {
    fn name(&self) -> &str {
        "OneBlock"
    }

    fn settings(&self) -> &WorldSettings {
        &self.config.world
    }

    fn load(env: &Env) -> Result<Self, String> {
        let dir = env.data_dir.join("oneblock");
        let config = bentobox_core::gamemode::load_config(&dir.join("config.toml"))?;
        if !dir.join("phases_index.yml").exists() {
            write_resources(&RESOURCES, &dir).map_err(|e| format!("writing the default phase files: {e}"))?;
        }
        let phases = Phases::load(|path| std::fs::read_to_string(dir.join(path)).ok(), &env.minecraft_version)?;
        // RandomState is seeded by the system, which makes it a dependency-free seed source.
        let seed = std::hash::BuildHasher::hash_one(&std::collections::hash_map::RandomState::new(), 0u8);
        Self::new(config, phases, env.storage.clone(), seed)
    }

    async fn create_island<W: WorldAccess>(&self, world: &W, island: &Island) -> Result<(), PlatformError> {
        // The first block must be something to stand on, whatever the phase file says.
        let first = self.replacement(0);
        let block = if first.contents.is_empty() && first.spawn.is_none() { first.block } else { "minecraft:grass_block".into() };
        world.set_block(island.center, &block).await
    }

    fn is_fixed_block(&self, island: &Island, pos: BlockPos) -> bool {
        pos == island.center
    }

    async fn remove_island<W: WorldAccess>(&self, world: &W, island: &Island) {
        // Take the magic block away so that the old island cannot be played on. Whatever
        // the player built around it stays.
        let chunk = (island.center.x >> 4, island.center.z >> 4);
        if world.chunks_loaded(chunk, chunk) {
            let _ = world.set_block(island.center, "minecraft:air").await;
        }
        self.islands.lock().unwrap().remove(&island.unique_id);
        let _ = self.storage.delete(TABLE, &island.unique_id);
    }

    fn load_warnings(&self) -> Vec<String> {
        self.phases.warnings.clone()
    }

    fn on_block_break(&self, island: &Island, pos: BlockPos) -> BreakOutcome {
        if pos != island.center {
            return BreakOutcome::Allow;
        }
        let record = {
            let mut islands = self.islands.lock().unwrap();
            let record = islands
                .entry(island.unique_id.clone())
                .or_insert_with(|| OneBlockIsland { unique_id: island.unique_id.clone(), ..Default::default() });
            record.block_number = self.phases.wrap(record.block_number + 1);
            record.lifetime += 1;
            record.phase_name = self.phases.locate(record.block_number).0.name.clone();
            record.clone()
        };
        // A failed save only loses the count for this one block; the game goes on.
        let _ = storage::save(&*self.storage, TABLE, &record.unique_id, &record);
        BreakOutcome::Replace(self.replacement(record.block_number))
    }
}

#[cfg(test)]
mod tests {
    use bentobox_core::{MemoryStorage, PlayerId, RanksManager};

    use super::*;

    fn island() -> Island {
        Island {
            unique_id: "OneBlock_1_0_0".into(),
            game_mode: "OneBlock".into(),
            world: "oneblock_world".into(),
            owner: Some(PlayerId("alice".into())),
            members: [(PlayerId("alice".into()), RanksManager::OWNER_RANK)].into(),
            center: BlockPos::new(0, 120, 0),
            range: 400,
            protection_range: 50,
            name: None,
            created_date: 1,
            homes: Default::default(),
            flags: Default::default(),
        }
    }

    fn shipped_phases() -> Phases {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("resources");
        Phases::load(|path| std::fs::read_to_string(dir.join(path)).ok(), "26.4").unwrap()
    }

    fn oneblock(storage: Arc<MemoryStorage>) -> OneBlock {
        OneBlock::new(Config::default(), shipped_phases(), storage, 42).unwrap()
    }

    fn broken(ob: &OneBlock, island: &Island) -> Replacement {
        match ob.on_block_break(island, island.center) {
            BreakOutcome::Replace(r) => r,
            other => panic!("expected a replacement, got {other:?}"),
        }
    }

    #[test]
    fn magic_block_follows_the_plains_phase_and_counts_up() {
        let storage = Arc::new(MemoryStorage::default());
        let ob = oneblock(storage.clone());
        let island = island();
        // Plains fixes positions 1 and 2 as grass and 3 to 5 as oak logs.
        let first: Vec<_> = (0..5).map(|_| broken(&ob, &island).block).collect();
        assert_eq!(
            first,
            ["minecraft:grass_block", "minecraft:grass_block", "minecraft:oak_log", "minecraft:oak_log", "minecraft:oak_log"]
        );
        let mut chests = 0;
        let mut mobs = 0;
        for _ in 5..699 {
            let r = broken(&ob, &island);
            assert!(r.lift_drops && r.title.is_none());
            assert!(r.block.starts_with("minecraft:"));
            chests += usize::from(r.block == "minecraft:chest");
            mobs += usize::from(r.spawn.is_some());
        }
        // Chests are 200 and mobs 665 of 12115 in the pool: expect roughly 11 and 38.
        assert!((2..40).contains(&chests), "{chests} chests");
        assert!((10..90).contains(&mobs), "{mobs} mobs");
        assert_eq!(ob.block_number(&island.unique_id), 699);

        // Block 700 starts the Underground phase and announces it.
        let r = broken(&ob, &island);
        assert_eq!(r.title.as_deref(), Some("&aUnderground"));

        // The count is saved.
        let again = oneblock(storage);
        assert_eq!(again.block_number(&island.unique_id), 700);
        assert_eq!(again.lifetime(&island.unique_id), 700);
    }

    #[test]
    fn the_count_wraps_after_the_last_phase_but_lifetime_keeps_going() {
        let storage = Arc::new(MemoryStorage::default());
        let last = shipped_phases().total_length() - 1;
        storage::save(
            &*storage,
            TABLE,
            "OneBlock_1_0_0",
            &OneBlockIsland { unique_id: "OneBlock_1_0_0".into(), block_number: last, lifetime: last, phase_name: String::new() },
        )
        .unwrap();
        let ob = oneblock(storage);
        let island = island();
        let r = broken(&ob, &island);
        assert_eq!(ob.block_number(&island.unique_id), 0);
        assert_eq!(ob.lifetime(&island.unique_id), last + 1);
        assert_eq!(r.title.as_deref(), Some("&aPlains"));
    }

    #[test]
    fn other_blocks_break_normally() {
        let ob = oneblock(Arc::new(MemoryStorage::default()));
        let island = island();
        assert_eq!(ob.on_block_break(&island, BlockPos::new(0, 121, 0)), BreakOutcome::Allow);
        assert_eq!(ob.block_number(&island.unique_id), 0);
    }

    #[test]
    fn default_config_survives_a_toml_round_trip() {
        let text = toml::to_string_pretty(&Config::default()).unwrap();
        assert_eq!(toml::from_str::<Config>(&text).unwrap(), Config::default());
        // A partial file keeps OneBlock's own defaults for everything it leaves out.
        let partial: Config = bentobox_core::gamemode::parse_config("[world]\nisland-height = 80\n").unwrap();
        assert_eq!(partial.world.island_height, 80);
        assert_eq!(partial.world.world_name, "oneblock_world");
        assert_eq!(partial.world.player_command_aliases, ["ob", "oneblock"]);
    }
}
