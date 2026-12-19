//! The player command's subcommands: go, sethome, reset and team.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::bentobox::BentoBox;
use crate::gamemode::GameMode;
use crate::island::Island;
use crate::platform::{Platform, PlayerHandle};
use crate::ranks::RanksManager;
use crate::storage;
use crate::types::PlayerId;

/// The player command's subcommands, for the platform to register and tab-complete.
pub const PLAYER_SUBCOMMANDS: [&str; 4] = ["go", "sethome", "reset", "team"];

pub(crate) const PLAYERS: &str = "Players";

/// A player's last known name, kept so that offline team members can be named.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PlayerRecord {
    pub unique_id: PlayerId,
    pub player_name: String,
}

/// An invitation to join a team, waiting for an answer. Invitations are not saved.
#[derive(Clone, Debug)]
pub(crate) struct Invite {
    pub island_id: String,
    pub inviter: PlayerId,
}

/// A refusal: the message to show the player.
type Refusal = String;

impl<G: GameMode> BentoBox<G> {
    /// Runs the player command. `args` are the words after the command name.
    pub async fn command<P: Platform>(self: &Arc<Self>, platform: &P, player: &P::Player, args: &[&str]) {
        self.remember(player);
        let result = match args {
            [] | ["go"] => {
                self.island_command(platform, player);
                Ok(())
            }
            ["sethome"] => self.set_home(player),
            ["reset", rest @ ..] => self.reset(platform, player, rest).await,
            ["team", rest @ ..] => self.team(platform, player, rest).await,
            _ => Err(self.msg("general.errors.unknown-command", &[("label", &self.label())])),
        };
        if let Err(message) = result {
            player.send_message(&message);
        }
    }

    fn label(&self) -> String {
        self.game_mode.settings().player_command_aliases.first().cloned().unwrap_or_default()
    }

    /// Records the player's name for later.
    fn remember<Pl: PlayerHandle>(&self, player: &Pl) {
        let (id, name) = (player.id(), player.name());
        let mut names = self.names.lock().unwrap();
        if names.get(&id) != Some(&name) {
            let record = PlayerRecord { unique_id: id.clone(), player_name: name.clone() };
            // Losing a name only costs a nicer message later.
            let _ = storage::save(&*self.storage, PLAYERS, &id.0, &record);
            names.insert(id, name);
        }
    }

    /// The player's last known name, or their id if they have never been seen.
    pub fn name_of(&self, id: &PlayerId) -> String {
        self.names.lock().unwrap().get(id).cloned().unwrap_or_else(|| id.0.clone())
    }

    fn own_island(&self, player: &PlayerId) -> Result<Island, Refusal> {
        let found = self.islands.lock().unwrap().island_of(self.game_mode.name(), player).cloned();
        found.ok_or_else(|| self.msg("general.errors.no-island", &[]))
    }

    fn owned_island(&self, player: &PlayerId) -> Result<Island, Refusal> {
        let island = self.own_island(player)?;
        if island.owner.as_ref() == Some(player) { Ok(island) } else { Err(self.msg("general.errors.not-owner", &[])) }
    }

    fn save_island(&self, island: Island) -> Result<(), Refusal> {
        let saved = self.islands.lock().unwrap().save(island);
        saved.map_err(|e| self.msg("general.errors.general", &[("error", &e.to_string())]))
    }

    fn set_home<Pl: PlayerHandle>(&self, player: &Pl) -> Result<(), Refusal> {
        let mut island = self.own_island(&player.id())?;
        let at = player.position();
        let (x, z) = (at[0].floor() as i32, at[2].floor() as i32);
        if player.world() != island.world || !island.on_island(x, z) {
            return Err(self.msg("commands.island.sethome.must-be-on-your-island", &[]));
        }
        island.homes.insert(String::new(), at);
        self.save_island(island)?;
        player.send_message(&self.msg("commands.island.sethome.home-set", &[]));
        Ok(())
    }

    /// Removes an island for good: its blocks (as far as the game mode can), then its record.
    async fn remove_island<P: Platform>(&self, platform: &P, island: &Island) -> Result<(), Refusal> {
        if let Some(world) = platform.world(&island.world) {
            self.game_mode.remove_island(&world, island).await;
        }
        let deleted = self.islands.lock().unwrap().delete_island(&island.unique_id);
        deleted.map_err(|e| self.msg("general.errors.general", &[("error", &e.to_string())]))
    }

    async fn reset<P: Platform>(self: &Arc<Self>, platform: &P, player: &P::Player, args: &[&str]) -> Result<(), Refusal> {
        let island = self.owned_island(&player.id())?;
        if island.members.len() > 1 {
            return Err(self.msg("commands.island.reset.kick-team-first", &[]));
        }
        if args != ["confirm"] {
            return Err(self.msg("commands.island.reset.confirm", &[("label", &self.label())]));
        }
        self.remove_island(platform, &island).await?;
        // With no island left, the island command makes a new one.
        self.island_command(platform, player);
        Ok(())
    }

    async fn team<P: Platform>(self: &Arc<Self>, platform: &P, player: &P::Player, args: &[&str]) -> Result<(), Refusal> {
        let id = player.id();
        match args {
            [] => {
                let island = self.own_island(&id)?;
                player.send_message(&self.msg("commands.island.team.info.header", &[]));
                let mut members: Vec<_> = island.members.iter().collect();
                members.sort_by_key(|(_, rank)| -**rank);
                for (member, rank) in members {
                    let rank = self.msg(&format!("ranks.{}", RanksManager::name(*rank)), &[]);
                    player.send_message(&self.msg(
                        "commands.island.team.info.member",
                        &[("name", &self.name_of(member)), ("rank", &rank)],
                    ));
                }
                Ok(())
            }
            ["invite", name] => {
                let island = self.owned_island(&id)?;
                let max = self.game_mode.settings().max_team_size;
                if island.members.len() >= max {
                    return Err(self.msg("commands.island.team.invite.errors.island-is-full", &[]));
                }
                let Some(target) = platform.player_by_name(name) else {
                    return Err(self.msg("general.errors.offline-player", &[("name", name)]));
                };
                self.remember(&target);
                let target_id = target.id();
                if target_id == id {
                    return Err(self.msg("commands.island.team.invite.errors.cannot-invite-self", &[]));
                }
                if island.members.contains_key(&target_id) {
                    return Err(self.msg("commands.island.team.invite.errors.already-on-team", &[]));
                }
                self.invites.lock().unwrap().insert(target_id, Invite { island_id: island.unique_id, inviter: id });
                player.send_message(&self.msg("commands.island.team.invite.invitation-sent", &[("name", &target.name())]));
                target.send_message(&self.msg(
                    "commands.island.team.invite.name-has-invited-you",
                    &[("name", &player.name()), ("label", &self.label())],
                ));
                Ok(())
            }
            ["accept", rest @ ..] => {
                let no_invite = || self.msg("commands.island.team.invite.errors.none-invited-you", &[]);
                let invite = self.invites.lock().unwrap().get(&id).cloned().ok_or_else(no_invite)?;
                let mut island = self.islands.lock().unwrap().get(&invite.island_id).cloned().ok_or_else(no_invite)?;
                if island.members.len() >= self.game_mode.settings().max_team_size {
                    return Err(self.msg("commands.island.team.invite.errors.island-is-full", &[]));
                }
                // Joining a team means giving up your own island.
                if let Ok(old) = self.own_island(&id) {
                    if old.owner.as_ref() != Some(&id) || old.members.len() > 1 {
                        return Err(self.msg("commands.island.team.invite.errors.you-have-a-team", &[]));
                    }
                    if rest != ["confirm"] {
                        return Err(self.msg("commands.island.team.invite.accept.confirm", &[("label", &self.label())]));
                    }
                    self.remove_island(platform, &old).await?;
                }
                self.invites.lock().unwrap().remove(&id);
                island.members.insert(id.clone(), RanksManager::MEMBER_RANK);
                self.save_island(island)?;
                player.send_message(&self.msg("commands.island.team.invite.accept.you-joined-island", &[]));
                if let Some(inviter) = platform.player(&invite.inviter) {
                    inviter.send_message(&self.msg(
                        "commands.island.team.invite.accept.name-joined-your-island",
                        &[("name", &player.name())],
                    ));
                }
                self.island_command(platform, player);
                Ok(())
            }
            ["reject"] => {
                let Some(invite) = self.invites.lock().unwrap().remove(&id) else {
                    return Err(self.msg("commands.island.team.invite.errors.none-invited-you", &[]));
                };
                player.send_message(&self.msg("commands.island.team.invite.reject.you-rejected-invite", &[]));
                if let Some(inviter) = platform.player(&invite.inviter) {
                    inviter.send_message(&self.msg(
                        "commands.island.team.invite.reject.name-rejected-your-invite",
                        &[("name", &player.name())],
                    ));
                }
                Ok(())
            }
            ["leave"] => {
                let mut island = self.own_island(&id)?;
                if island.owner.as_ref() == Some(&id) {
                    return Err(self.msg("commands.island.team.leave.cannot-leave", &[]));
                }
                island.members.remove(&id);
                let owner = island.owner.clone();
                self.save_island(island)?;
                player.send_message(&self.msg("commands.island.team.leave.success", &[]));
                if let Some(owner) = owner.and_then(|o| platform.player(&o)) {
                    owner.send_message(&self.msg("commands.island.team.leave.left-your-island", &[("name", &player.name())]));
                }
                Ok(())
            }
            ["kick", name] => {
                let mut island = self.owned_island(&id)?;
                let found = island.members.keys().find(|m| self.name_of(m).eq_ignore_ascii_case(name)).cloned();
                let Some(target) = found else {
                    return Err(self.msg("general.errors.not-in-team", &[("name", name)]));
                };
                if target == id {
                    return Err(self.msg("commands.island.team.kick.cannot-kick", &[]));
                }
                island.members.remove(&target);
                self.save_island(island)?;
                player.send_message(&self.msg("commands.island.team.kick.success", &[("name", &self.name_of(&target))]));
                if let Some(kicked) = platform.player(&target) {
                    kicked.send_message(&self.msg("commands.island.team.kick.player-kicked", &[("name", &player.name())]));
                }
                Ok(())
            }
            _ => Err(self.msg("commands.island.team.usage", &[("label", &self.label())])),
        }
    }
}
