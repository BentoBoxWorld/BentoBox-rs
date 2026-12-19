use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use crate::commands::{Root, CommandSpec, Invite, PLAYERS, Pending, PlayerRecord};
use crate::flags::Flag;
use crate::gamemode::{BreakOutcome, Env, GameMode};
use crate::islands_manager::IslandsManager;
use crate::locale::Locale;
use crate::island::Island;
use crate::platform::{Platform, PlayerHandle, WorldAccess};
use crate::storage::Storage;
use crate::types::{BlockPos, PlayerId};

/// The framework: islands, locale and one game mode.
pub struct BentoBox<G: GameMode> {
    pub islands: Mutex<IslandsManager>,
    pub game_mode: G,
    pub locale: Locale,
    /// Players whose island command is still in progress.
    busy: Mutex<HashSet<PlayerId>>,
    pub(crate) storage: Arc<dyn Storage>,
    /// Last known names of players.
    pub(crate) names: Mutex<HashMap<PlayerId, String>>,
    /// Team invitations waiting for an answer, by invited player.
    pub(crate) invites: Mutex<HashMap<PlayerId, Invite>>,
    /// Commands waiting to be confirmed, by sender.
    pub(crate) pending: Mutex<HashMap<PlayerId, Pending>>,
    pub(crate) player_commands: CommandSpec,
    pub(crate) admin_commands: CommandSpec,
}

/// How long to wait for an island's chunk before giving up (10 seconds).
const MAX_CHUNK_WAIT_TICKS: u32 = 200;

/// A player on their way to an island, waiting for its chunk.
struct Arrival {
    island: Island,
    is_new: bool,
    /// True if no island had ever been made in this game mode before this one.
    first_ever: bool,
    player: PlayerId,
    tries: u32,
}

impl<G: GameMode> BentoBox<G> {
    /// Loads saved islands and the game mode.
    pub fn load(env: &Env) -> Result<Self, String> {
        let storage: Arc<dyn Storage> = env.storage.clone();
        let names = crate::storage::load_all::<PlayerRecord>(&*storage, PLAYERS)
            .map_err(|e| format!("loading player names: {e}"))?
            .into_iter()
            .map(|p| (p.unique_id, p.player_name))
            .collect();
        let game_mode = G::load(env)?;
        let mut locale = Locale::en_us();
        if let Some(extra) = game_mode.locale() {
            locale.merge(Locale::from_toml(extra).map_err(|e| format!("the game mode's locale: {e}"))?);
        }
        Ok(Self {
            storage: storage.clone(),
            names: Mutex::new(names),
            invites: Mutex::new(HashMap::new()),
            pending: Mutex::new(HashMap::new()),
            player_commands: CommandSpec::player_root().extended(game_mode.commands(Root::Player)),
            admin_commands: CommandSpec::admin_root().extended(game_mode.commands(Root::Admin)),
            islands: Mutex::new(IslandsManager::load(storage).map_err(|e| format!("loading islands: {e}"))?),
            game_mode,
            locale,
            busy: Mutex::new(HashSet::new()),
        })
    }

    /// The locale's message for `key`, with `[name]` placeholders filled in.
    pub fn msg(&self, key: &str, vars: &[(&str, &str)]) -> String {
        self.locale.get(key, vars)
    }

    /// The player command with no arguments: go to your island, making it first if needed.
    ///
    /// This returns at once. The island's chunk is requested here and the rest happens in
    /// later callbacks, once the chunk has loaded.
    pub fn island_command<P: Platform, U: PlayerHandle>(self: &Arc<Self>, platform: &P, player: &U) {
        if let Err(error) = self.start_go_or_create(platform, player) {
            player.send_message(&self.msg("general.errors.general", &[("error", &error)]));
        }
    }

    fn start_go_or_create<P: Platform, U: PlayerHandle>(self: &Arc<Self>, platform: &P, player: &U) -> Result<(), String> {
        let gm = self.game_mode.name();
        let settings = self.game_mode.settings();
        let id = player.id();
        let Some(world) = platform.world(&settings.world_name) else {
            return Err(self.msg("general.errors.no-world", &[("gamemode", &settings.friendly_name)]));
        };
        if !self.busy.lock().unwrap().insert(id.clone()) {
            player.send_message(&self.msg("commands.island.create.already-creating", &[]));
            return Ok(());
        }
        let existing = self.islands.lock().unwrap().island_of(gm, &id).cloned();
        let (island, is_new, first_ever) = match existing {
            Some(island) => (island, false, false),
            None => {
                player.send_message(&self.msg("commands.island.create.creating-island", &[]));
                let mut islands = self.islands.lock().unwrap();
                let made = islands.create_island(gm, settings, id.clone(), platform.now_ms());
                match made {
                    Ok(island) => {
                        let first_ever = islands.is_first_ever(&island);
                        (island, true, first_ever)
                    }
                    Err(e) => {
                        self.busy.lock().unwrap().remove(&id);
                        return Err(e.to_string());
                    }
                }
            }
        };
        let chunk = (island.center.x >> 4, island.center.z >> 4);
        world.request_chunks(chunk, chunk);
        self.finish_later(platform, Arrival { island, is_new, first_ever, player: id, tries: 0 });
        Ok(())
    }

    fn finish_later<P: Platform>(self: &Arc<Self>, platform: &P, arrival: Arrival) {
        let this = self.clone();
        platform.run_later(1, Box::new(move |platform: P| Box::pin(async move { this.finish(platform, arrival).await })));
    }

    /// Second half of the island command, run on later ticks until the chunk is loaded.
    async fn finish<P: Platform>(self: &Arc<Self>, platform: P, mut arrival: Arrival) {
        let island = &arrival.island;
        let chunk = (island.center.x >> 4, island.center.z >> 4);
        let player = platform.player(&arrival.player);
        let result = match platform.world(&island.world) {
            None => Err("the world was unloaded".to_string()),
            Some(world) if !world.chunks_loaded(chunk, chunk) => {
                if arrival.tries < MAX_CHUNK_WAIT_TICKS {
                    arrival.tries += 1;
                    return self.finish_later(&platform, arrival);
                }
                world.release_chunks(chunk, chunk);
                Err(format!("the island's chunk did not load within {} seconds", MAX_CHUNK_WAIT_TICKS / 20))
            }
            Some(world) => {
                let built = async {
                    if arrival.is_new {
                        self.game_mode.create_island(&world, island).await?;
                        // Whoever makes the very first island in a new world arrives in
                        // daylight. After that the clock is left alone.
                        if arrival.first_ever {
                            world.set_time_of_day(1000);
                        }
                    }
                    if let Some(player) = &player {
                        let home = island.homes.get("").copied().unwrap_or_else(|| self.game_mode.spawn_point(island));
                        platform.teleport(player, &island.world, home).await?;
                    }
                    Ok::<(), crate::PlatformError>(())
                }
                .await;
                world.release_chunks(chunk, chunk);
                built.map_err(|e| e.0)
            }
        };
        self.busy.lock().unwrap().remove(&arrival.player);
        let settings = self.game_mode.settings();
        let message = match result {
            Ok(()) => {
                let key = if arrival.is_new { "commands.island.create.done" } else { "commands.island.go.teleport" };
                self.msg(key, &[("gamemode", &settings.friendly_name)])
            }
            Err(error) => {
                if arrival.is_new {
                    // Do not leave a record for an island that was never built.
                    let _ = self.islands.lock().unwrap().abandon_island(island);
                }
                self.msg("general.errors.general", &[("error", &error)])
            }
        };
        if let Some(player) = &player {
            player.send_message(&message);
        }
    }

    /// Checks whether `player` may do what `flag` guards at `pos`. On refusal the error is
    /// the message to show them. `bypass` is for operators.
    ///
    /// Outside the game world everything is allowed. Inside it, players may only act within
    /// the protected area of an island where their rank is high enough.
    pub fn check(&self, world: &str, pos: BlockPos, player: &PlayerId, bypass: bool, flag: Flag) -> Result<(), String> {
        if bypass || world != self.game_mode.settings().world_name {
            return Ok(());
        }
        match self.island_at(world, pos) {
            Some(island) if island.on_island(pos.x, pos.z) => {
                if island.is_allowed(player, flag) {
                    Ok(())
                } else {
                    let what = self.msg(&format!("protection.flags.{}.hint", flag.id()), &[]);
                    Err(self.msg("protection.protected", &[("description", &what)]))
                }
            }
            _ => Err(self.msg("protection.world-protected", &[("gamemode", &self.game_mode.settings().friendly_name)])),
        }
    }

    /// Takes fixed blocks out of a list of blocks about to be destroyed or moved. Returns
    /// true if any were removed.
    pub fn remove_fixed_blocks(&self, world: &str, blocks: &mut Vec<BlockPos>) -> bool {
        let before = blocks.len();
        blocks.retain(|pos| !self.is_fixed_block(world, *pos));
        blocks.len() != before
    }

    /// Decides what happens when a block is broken.
    pub fn block_break(&self, world: &str, pos: BlockPos) -> BreakOutcome {
        let settings = self.game_mode.settings();
        if world != settings.world_name {
            return BreakOutcome::Allow;
        }
        let island = self.islands.lock().unwrap().island_at(world, pos.x, pos.z, settings).cloned();
        match island {
            Some(island) => self.game_mode.on_block_break(&island, pos),
            None => BreakOutcome::Allow,
        }
    }

    fn island_at(&self, world: &str, pos: BlockPos) -> Option<Island> {
        let settings = self.game_mode.settings();
        if world != settings.world_name {
            return None;
        }
        self.islands.lock().unwrap().island_at(world, pos.x, pos.z, settings).cloned()
    }

    /// True if the block at `pos` must not fall, be pushed or be destroyed by the world.
    pub fn is_fixed_block(&self, world: &str, pos: BlockPos) -> bool {
        self.island_at(world, pos).is_some_and(|island| self.game_mode.is_fixed_block(&island, pos))
    }

    /// Where a player who died in `died_in` should respawn: on their island, if they died
    /// in the game mode's world and have one. `None` leaves the server's choice alone.
    pub fn respawn_point(&self, died_in: &str, player: &PlayerId) -> Option<(String, [f64; 3])> {
        if died_in != self.game_mode.settings().world_name {
            return None;
        }
        let islands = self.islands.lock().unwrap();
        let island = islands.island_of(self.game_mode.name(), player)?;
        let home = island.homes.get("").copied().unwrap_or_else(|| self.game_mode.spawn_point(island));
        Some((island.world.clone(), home))
    }
}
