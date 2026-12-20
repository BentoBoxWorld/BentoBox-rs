//! Players coming onto islands and leaving them: who is kept out, and what they are told.

use crate::flags::Flag;
use crate::platform::{Platform, PlayerHandle};
use crate::ranks::RanksManager;
use crate::{BentoBox, BlockPos, GameMode, Island, PlayerId};

pub(crate) fn block_at(at: [f64; 3]) -> BlockPos {
    BlockPos::new(at[0].floor() as i32, at[1].floor() as i32, at[2].floor() as i32)
}

impl<G: GameMode> BentoBox<G> {
    /// Whether a player may walk from one place to another in a world, or is kept out of
    /// the island there, which they are told once. A player who is already where they may
    /// not be can move: they are sent away by [`player_is_at`](Self::player_is_at).
    pub async fn may_walk<U: PlayerHandle>(&self, player: &U, world: &str, from: BlockPos, to: BlockPos) -> bool {
        if from.x == to.x && from.z == to.z {
            return true;
        }
        let Some(island) = self.protected_island_at(world, to) else {
            self.kept_out.lock().unwrap().remove(&player.id());
            return true;
        };
        if self.protected_island_at(world, from).is_some_and(|old| old.unique_id == island.unique_id) {
            return true;
        }
        let Some(why) = self.refused_on(&island, player).await else {
            self.kept_out.lock().unwrap().remove(&player.id());
            return true;
        };
        if self.kept_out.lock().unwrap().insert(player.id()) {
            self.tell(player, why, &[]);
        }
        false
    }

    /// Call when a player has moved to another block or world, and now and then. Sends
    /// them off an island they are banned from or that is locked to them, and tells them
    /// which island they have left and entered. Returns false if they were sent away.
    pub async fn player_is_at<P: Platform>(self: &std::sync::Arc<Self>, platform: &P, player: &P::Player, at: [f64; 3]) -> bool {
        if self.game_mode.settings().has_world(&player.world()) {
            self.reset_owed(player).await;
        }
        self.give_back_kept(platform, player).await;
        let id = player.id();
        let island = self.protected_island_at(&player.world(), block_at(at));
        if let Some(island) = &island {
            if let Some(why) = self.refused_on(island, player).await {
                self.tell(player, why, &[]);
                self.send_away(platform, player).await;
                return false;
            }
            if self.locked_out(island, &id) {
                // Let in all the same, and told so once, when they arrive.
                if self.lock_bypassed.lock().unwrap().insert(id.clone()) {
                    self.tell(player, "protection.locked-island-bypass", &[]);
                }
            } else {
                self.lock_bypassed.lock().unwrap().remove(&id);
            }
        }
        self.now_visiting(player, island);
        true
    }

    fn now_visiting<U: PlayerHandle>(&self, player: &U, island: Option<Island>) {
        let id = player.id();
        let now = island.as_ref().map(|island| island.unique_id.clone());
        let before = {
            let mut visiting = self.visiting.lock().unwrap();
            let before = visiting.get(&id).cloned();
            if before == now {
                return;
            }
            match &now {
                Some(now) => visiting.insert(id, now.clone()),
                None => visiting.remove(&id),
            };
            before
        };
        if !self.world_flag(Flag::EnterExitMessages) {
            return;
        }
        let left = before.and_then(|before| self.islands.lock().unwrap().get(&before).cloned());
        for (island, what) in [(left, "now-leaving"), (island, "now-entering")] {
            if let Some(island) = island {
                self.tell_of_island(player, &island, what);
            }
        }
    }

    /// Tells a player the name of an island they have entered or left. One that has neither
    /// owner nor name is passed over in silence.
    fn tell_of_island<U: PlayerHandle>(&self, player: &U, island: &Island, what: &str) {
        let key = |what: &str| format!("protection.flags.ENTER_EXIT_MESSAGES.{what}");
        let name = match (&island.name, &island.owner) {
            (Some(name), _) => name.clone(),
            (None, Some(owner)) => self.tr(&player.locale(), &key("island"), &[("name", &self.name_of(owner))]),
            (None, None) => return,
        };
        let yours = if island.is_team_member(&player.id()) { "-your-island" } else { "" };
        self.tell(player, &key(&format!("{what}{yours}")), &[("name", &name)]);
    }

    /// True if a player with no island to respawn on is off every island in one of the game
    /// mode's worlds, where there may be nothing to stand on. The server lets whoever dies
    /// there respawn at the ordinary spawn's place, but in that world.
    pub fn respawned_nowhere(&self, world: &str, at: [f64; 3], player: &PlayerId) -> bool {
        // The server can respawn a player twice: by the second time they are on their way.
        if self.busy.lock().unwrap().contains(player) {
            return false;
        }
        self.game_mode.settings().has_world(world) && self.island_of(player).is_none() && self.protected_island_at(world, block_at(at)).is_none()
    }

    /// Forgets where a player was, when they log off.
    pub(crate) fn stop_visiting(&self, player: &PlayerId) {
        self.visiting.lock().unwrap().remove(player);
        self.kept_out.lock().unwrap().remove(player);
        self.lock_bypassed.lock().unwrap().remove(player);
    }

    /// True if the player is on an island they have no part in. As in Java, coop and
    /// trusted players are not visitors.
    pub fn is_visitor(&self, island: &Island, player: &PlayerId) -> bool {
        island.rank_of(player) < RanksManager::COOP_RANK
    }
}
