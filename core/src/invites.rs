//! Invitations to join an island: as a member of its team, or as someone trusted or
//! cooped. They are saved, so a restart does not lose them, and run out after
//! `invite-expiry-hours`. A player has one at a time.

use serde::{Deserialize, Serialize};

use crate::bentobox::BentoBox;
use crate::commands::Fail;
use crate::gamemode::GameMode;
use crate::types::PlayerId;

/// The table invitations are saved in.
const INVITES: &str = "TeamInvite";

/// What the invited player becomes by accepting.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub(crate) enum InviteKind {
    Team,
    Coop,
    Trust,
}

/// An invitation waiting for an answer.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Invite {
    /// The invited player.
    pub unique_id: PlayerId,
    #[serde(rename = "type")]
    pub kind: InviteKind,
    #[serde(rename = "islandID")]
    pub island_id: String,
    pub inviter: PlayerId,
    /// When it was made, in milliseconds since 1970.
    pub created: u64,
}

impl<G: GameMode> BentoBox<G> {
    /// The invitations that were waiting when the server stopped.
    pub(crate) fn load_invites(storage: &dyn crate::storage::Storage) -> Result<std::collections::HashMap<PlayerId, Invite>, String> {
        let saved = crate::storage::load_all::<Invite>(storage, INVITES).map_err(|e| format!("loading invitations: {e}"))?;
        Ok(saved.into_iter().map(|invite| (invite.unique_id.clone(), invite)).collect())
    }

    /// The invitation a player has, if it still stands: the island is there, whoever
    /// invited them is still on its team, and it has not run out. One that does not stand
    /// is withdrawn.
    pub(crate) fn invite_of(&self, player: &PlayerId, now: u64) -> Option<Invite> {
        let invite = self.invites.lock().unwrap().get(player).cloned()?;
        let lasts = self.game_mode.settings().invite_expiry_hours * 60 * 60 * 1000;
        let expired = lasts > 0 && now.saturating_sub(invite.created) > lasts;
        let island = self.islands.lock().unwrap().get(&invite.island_id).cloned();
        if expired || !island.is_some_and(|island| island.owner.is_some() && island.is_team_member(&invite.inviter)) {
            self.remove_invite(player);
            return None;
        }
        Some(invite)
    }

    /// Invites a player, which replaces any invitation they had.
    pub(crate) fn add_invite(&self, invite: Invite) -> Result<(), Fail> {
        let saved = crate::storage::save(&*self.storage, INVITES, &invite.unique_id.0, &invite);
        self.invites.lock().unwrap().insert(invite.unique_id.clone(), invite);
        saved.map_err(|e| Fail::key("general.errors.general", &[("error", &e.to_string())]))
    }

    pub(crate) fn remove_invite(&self, player: &PlayerId) -> Option<Invite> {
        let invite = self.invites.lock().unwrap().remove(player)?;
        // If it cannot be deleted it comes back at a restart, and runs out in time.
        let _ = self.storage.delete(INVITES, &player.0);
        Some(invite)
    }
}
