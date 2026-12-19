//! Removing what players built on an island that has been deleted or reset.
//!
//! As in Java BentoBox, the island's chunks are deleted so that they generate afresh, a
//! few per tick, and the work is saved so that it carries on after a restart.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use serde::{Deserialize, Serialize};

use crate::bentobox::BentoBox;
use crate::gamemode::GameMode;
use crate::island::Island;
use crate::platform::{Platform, WorldAccess};
use crate::storage;

/// Storage table of islands whose chunks are still to be deleted.
pub(crate) const DELETIONS: &str = "IslandDeletion";
/// How many chunks to deal with in one tick.
const CHUNKS_PER_TICK: usize = 50;
/// How long to wait before trying again for chunks that were in use (10 seconds).
const RETRY_TICKS: u64 = 200;

/// The saved part: which chunks belonged to the island.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Deletion {
    pub unique_id: String,
    pub world: String,
    pub min_chunk: (i32, i32),
    pub max_chunk: (i32, i32),
}

/// A deletion in progress.
pub(crate) struct Job {
    record: Deletion,
    /// Chunks not yet tried in this pass.
    todo: Vec<(i32, i32)>,
    /// Chunks that were in use, for the next pass.
    retry: Vec<(i32, i32)>,
}

impl From<Deletion> for Job {
    fn from(record: Deletion) -> Self {
        let (min, max) = (record.min_chunk, record.max_chunk);
        let todo = (min.0..=max.0).flat_map(|x| (min.1..=max.1).map(move |z| (x, z))).collect();
        Self { record, todo, retry: Vec::new() }
    }
}

impl<G: GameMode> BentoBox<G> {
    /// Carries on with deletions left unfinished when the server last stopped. Call once
    /// the server is running.
    pub fn resume_deletions<P: Platform>(self: &Arc<Self>, platform: &P) {
        if !self.deletions.lock().unwrap().is_empty() {
            self.keep_deleting(platform, 1);
        }
    }

    /// Queues the chunks of a removed island for deletion.
    pub(crate) fn delete_chunks_of<P: Platform>(self: &Arc<Self>, platform: &P, island: &Island) {
        let (x, z, range) = (island.center.x, island.center.z, island.range);
        // The island's space in the game world, and in the nether and the end if it has
        // been built there.
        for environment in crate::Environment::ALL {
            let built = environment == crate::Environment::Normal || island.built_in.iter().any(|built| built == environment.id());
            let Some(world) = self.game_mode.settings().world_for(environment).filter(|_| built) else { continue };
            let unique_id = match environment {
                crate::Environment::Normal => island.unique_id.clone(),
                _ => format!("{}_{}", island.unique_id, environment.id()),
            };
            let record =
                Deletion { unique_id, world, min_chunk: ((x - range) >> 4, (z - range) >> 4), max_chunk: ((x + range - 1) >> 4, (z + range - 1) >> 4) };
            // If this cannot be saved the deletion still runs, but would not survive a restart.
            let _ = storage::save(&*self.storage, DELETIONS, &record.unique_id, &record);
            self.deletions.lock().unwrap().push_back(record.into());
        }
        self.keep_deleting(platform, 1);
    }

    fn keep_deleting<P: Platform>(self: &Arc<Self>, platform: &P, ticks: u64) {
        if ticks == 1 && self.deleting.swap(true, Ordering::SeqCst) {
            return; // Already running.
        }
        let bentobox = self.clone();
        platform.run_later(ticks, Box::new(move |platform: P| Box::pin(async move { bentobox.deletion_tick(&platform).await })));
    }

    async fn deletion_tick<P: Platform>(self: &Arc<Self>, platform: &P) {
        let job = self.deletions.lock().unwrap().pop_front();
        let Some(mut job) = job else {
            self.deleting.store(false, Ordering::SeqCst);
            return;
        };
        // Without its world nothing can be done now; the saved record brings it back next start.
        let Some(world) = platform.world(&job.record.world) else {
            return self.keep_deleting(platform, 2);
        };
        let now = job.todo.len().saturating_sub(CHUNKS_PER_TICK);
        for (x, z) in job.todo.split_off(now) {
            if !world.delete_chunk(x, z).await {
                job.retry.push((x, z));
            }
        }
        let wait = if !job.todo.is_empty() {
            2
        } else if job.retry.is_empty() {
            let _ = self.storage.delete(DELETIONS, &job.record.unique_id);
            return self.keep_deleting(platform, 2);
        } else {
            // Chunks near players stay loaded; try those again later.
            job.todo = std::mem::take(&mut job.retry);
            RETRY_TICKS
        };
        self.deletions.lock().unwrap().push_back(job);
        self.keep_deleting(platform, wait);
    }
}
