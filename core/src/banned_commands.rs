//! Commands players may not use: visitors on islands, and anyone who is falling.

use crate::bentobox::BentoBox;
use crate::flags::Flag;
use crate::gamemode::GameMode;
use crate::platform::PlayerHandle;
use crate::ranks::RanksManager;
use crate::visits::block_at;

/// True if `typed` starts with the words of `banned`, in any case.
fn is_banned(banned: &str, typed: &[&str]) -> bool {
    let banned: Vec<&str> = banned.split_whitespace().collect();
    !banned.is_empty() && banned.len() <= typed.len() && banned.iter().zip(typed).all(|(banned, typed)| banned.eq_ignore_ascii_case(typed))
}

impl<G: GameMode> BentoBox<G> {
    /// Why a player may not use a command where they are, if they may not: the message to
    /// show them. `command` is what they typed, with its slash or without.
    /// Operators and holders of `mod.bypassprotect` may use any.
    pub async fn command_refused<U: PlayerHandle>(&self, player: &U, command: &str) -> Option<String> {
        let (settings, world, id) = (self.game_mode.settings(), player.world(), player.id());
        if !settings.has_world(&world) {
            return None;
        }
        let switched_off = self.no_bypass.lock().unwrap().contains(&id);
        if !switched_off && (player.is_op() || player.has_permission(&self.permission_node("mod.bypassprotect")).await) {
            return None;
        }
        let typed: Vec<&str> = command.trim_start().trim_start_matches('/').split_whitespace().collect();
        let language = player.locale();
        let at_home = self.protected_island_at(&world, block_at(player.position())).is_some_and(|island| island.rank_of(&id) >= RanksManager::MEMBER_RANK);
        if !at_home && settings.visitor_banned_commands.iter().any(|banned| is_banned(banned, &typed)) {
            let why = self.tr(&language, "protection.command-is-banned", &[]);
            return Some(self.tr(&language, "protection.protected", &[("description", &why)]));
        }
        // As in Java BentoBox, only the first word counts here.
        let falling = settings.falling_banned_commands.iter().any(|banned| typed.first().is_some_and(|word| banned.eq_ignore_ascii_case(word)));
        (falling && self.world_flag(Flag::PreventTeleportWhenFalling) && player.is_falling())
            .then(|| self.tr(&language, "protection.flags.PREVENT_TELEPORT_WHEN_FALLING.hint", &[]))
    }
}
