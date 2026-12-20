//! What players lose, and the commands that are run for them, when they join an island,
//! leave one or respawn: Java BentoBox's `island.reset` and `island.commands`.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::addons::AddonSet;
use crate::bentobox::BentoBox;
use crate::flags::Flag;
use crate::gamemode::GameMode;
use crate::platform::{Platform, PlayerHandle};
use crate::player_state::{PlayerState, StateParts};
use crate::types::PlayerId;

/// What parts of a player's data are being reset.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, crate::config::ConfigComments)]
#[serde(rename_all = "kebab-case", default)]
pub struct PlayerReset {
    /// Reset inventory - if true, the player's inventory will be cleared.
    pub inventory: bool,
    /// Reset Ender Chest - if true, the player's Ender Chest will be cleared.
    pub ender_chest: bool,
    /// Reset experience points - if true, the player's experience will be reset.
    #[serde(rename = "exp")]
    pub experience: bool,
    /// Reset health - if true, the player's health will be reset.
    pub health: bool,
    /// Reset hunger - if true, the player's hunger will be reset.
    pub hunger: bool,
}

impl PlayerReset {
    fn is_nothing(&self) -> bool {
        *self == Self::default()
    }

    fn parts(&self) -> StateParts {
        StateParts {
            inventory: self.inventory,
            ender_chest: self.ender_chest,
            experience: self.experience,
            health: self.health,
            food: self.hunger,
            ..StateParts::default()
        }
    }
}

/// A server may respawn a player twice for one death. Respawns this close are the same.
const SAME_RESPAWN_MS: u64 = 1000;

impl<G: GameMode> BentoBox<G> {
    /// Resets a player wherever they are. An addon that keeps apart what players have in
    /// each game may see to one who is not in this game's worlds. Without one, whoever is
    /// online is reset there and then, and the inventories of whoever is not are cleared
    /// when they are next in one of this game's worlds.
    pub async fn reset_player<P: Platform>(&self, platform: &P, id: &PlayerId, what: PlayerReset) {
        if what.is_nothing() {
            return;
        }
        let player = platform.player(id);
        let in_world = player.as_ref().is_some_and(|player| self.game_mode.settings().has_world(&player.world()));
        if self.addons.on_player_reset(self, id, in_world, &what) {
            return;
        }
        match player {
            Some(player) => Self::reset_now(&player, what).await,
            None => {
                let owed = PlayerReset { inventory: what.inventory, ender_chest: what.ender_chest, ..PlayerReset::default() };
                if !owed.is_nothing() {
                    self.change_player(id, |record| {
                        let old = record.pending_reset.unwrap_or_default();
                        record.pending_reset =
                            Some(PlayerReset { inventory: old.inventory || owed.inventory, ender_chest: old.ender_chest || owed.ender_chest, ..owed });
                    });
                }
            }
        }
    }

    async fn reset_now<U: PlayerHandle>(player: &U, what: PlayerReset) {
        // Nobody is brought back to life by having their health reset.
        let parts = PlayerReset { health: what.health && !player.is_dead(), ..what }.parts();
        player.restore_state(&PlayerState::default(), &parts).await;
    }

    /// Clears what a player lost while they were offline. For one who is in one of this
    /// game's worlds, or about to be back there.
    pub(crate) async fn reset_owed<U: PlayerHandle>(&self, player: &U) {
        let id = player.id();
        let owed = self.players.lock().unwrap().get(&id).and_then(|record| record.pending_reset);
        if let Some(owed) = owed {
            self.change_player(&id, |record| record.pending_reset = None);
            Self::reset_now(player, owed).await;
        }
    }

    /// A player has a new island, or is now on a team.
    pub(crate) async fn joined_island<P: Platform>(self: &Arc<Self>, platform: &P, id: &PlayerId, owner: Option<&PlayerId>) {
        let settings = self.game_mode.settings();
        self.reset_player(platform, id, settings.on_join_reset).await;
        self.run_island_commands(platform, id, owner, &settings.on_join_commands, "join").await;
    }

    /// A player has left an island's team, been kicked from it, or reset the island.
    pub(crate) async fn left_island<P: Platform>(self: &Arc<Self>, platform: &P, id: &PlayerId, owner: Option<&PlayerId>, kicked: bool) {
        let settings = self.game_mode.settings();
        self.run_island_commands(platform, id, owner, &settings.on_leave_commands, "leave").await;
        let what = settings.on_leave_reset;
        self.reset_player(platform, id, PlayerReset { inventory: what.inventory && !(kicked && settings.kicked_keep_inventory), ..what }).await;
    }

    /// Call once a player who died in the world `died_in` has respawned.
    pub async fn respawned<P: Platform>(self: &Arc<Self>, platform: &P, id: &PlayerId, died_in: &str) {
        let settings = self.game_mode.settings();
        if !settings.has_world(died_in) || !self.world_flag(Flag::IslandRespawn) {
            return;
        }
        let now = platform.now_ms();
        let before = self.respawned.lock().unwrap().insert(id.clone(), now);
        if before.is_some_and(|before| now.saturating_sub(before) < SAME_RESPAWN_MS) {
            return;
        }
        let owner = self.island_of(id).and_then(|island| island.owner);
        self.run_island_commands(platform, id, owner.as_ref(), &settings.on_respawn_commands, "respawn").await;
    }

    async fn run_island_commands<P: Platform>(self: &Arc<Self>, platform: &P, id: &PlayerId, owner: Option<&PlayerId>, commands: &[String], what: &str) {
        // Such a command may be one of ours that leads here again.
        for failed in Box::pin(self.run_commands(platform, Some(id), owner, commands)).await {
            platform.log(true, &format!("Could not execute {what} command for {}: {failed}", self.name_of(id)));
        }
    }
}
