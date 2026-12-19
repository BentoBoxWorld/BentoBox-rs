//! Limits that come from the owner's permissions and are kept on the island: team, coop
//! and trusted sizes, homes and the protection range.
//!
//! As in Java BentoBox, a permission that ends in a number sets the limit, for example
//! `bskyblock.team.maxsize.8`. The owner's permissions are read when the owner joins and
//! whenever a limit is about to be used while they are online. What was read is saved on
//! the island, so the limit holds while the owner is away.

use std::sync::Arc;

use crate::BentoBox;
use crate::commands::{Action, Fail, RankChange};
use crate::gamemode::GameMode;
use crate::island::Island;
use crate::platform::{Platform, PlayerHandle};
use crate::ranks::RanksManager;
use crate::types::PlayerId;

/// The largest number looked for in a permission for a team, coop or trusted size or a
/// number of homes. The server cannot list a player's permissions, so each number is
/// asked for in turn, and a permission for more than this is not seen.
pub const PERMISSION_VALUE_CAP: usize = 100;

/// One of the limits a permission can set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limit {
    TeamSize,
    CoopSize,
    TrustedSize,
    Homes,
}

impl Limit {
    pub const ALL: [Limit; 4] = [Limit::TeamSize, Limit::CoopSize, Limit::TrustedSize, Limit::Homes];

    /// The permission without the game mode in front or the number behind.
    pub fn permission(self) -> &'static str {
        match self {
            Limit::TeamSize => "team.maxsize",
            Limit::CoopSize => "coop.maxsize",
            Limit::TrustedSize => "trust.maxsize",
            Limit::Homes => "island.maxhomes",
        }
    }

    /// The limit on how many players may hold a rank, if the rank has one.
    pub fn for_rank(rank: i32) -> Option<Limit> {
        match rank {
            RanksManager::MEMBER_RANK => Some(Limit::TeamSize),
            RanksManager::COOP_RANK => Some(Limit::CoopSize),
            RanksManager::TRUSTED_RANK => Some(Limit::TrustedSize),
            _ => None,
        }
    }

    fn on_island(self, island: &mut Island) -> &mut Option<usize> {
        match self {
            Limit::TeamSize => &mut island.max_team_size,
            Limit::CoopSize => &mut island.max_coop_size,
            Limit::TrustedSize => &mut island.max_trusted_size,
            Limit::Homes => &mut island.max_homes,
        }
    }
}

impl<G: GameMode> BentoBox<G> {
    /// The number a player's permissions give for `prefix`, e.g. `team.maxsize`: the
    /// highest N from 1 to `cap` for which they hold `<game mode>.<prefix>.N`, or
    /// `default` if they hold none. As in Java BentoBox's `User.getPermissionValue`, the
    /// console and a player who holds `<prefix>.*` get the default.
    ///
    /// The numbers are asked for one at a time from the top down, so this costs up to
    /// `cap` + 1 permission checks.
    pub async fn permission_value<U: PlayerHandle>(&self, player: &U, prefix: &str, default: usize, cap: usize) -> usize {
        if !player.is_player() {
            return default;
        }
        let node = self.permission_node(prefix.trim_end_matches('.'));
        // A star, or a wildcard above it that gives every number at once, is no number.
        if player.has_permission(&format!("{node}.*")).await {
            return default;
        }
        for number in (1..=cap).rev() {
            if player.has_permission(&format!("{node}.{number}")).await {
                return number;
            }
        }
        default
    }

    fn world_limit(&self, limit: Limit) -> usize {
        let settings = self.game_mode.settings();
        match limit {
            Limit::TeamSize => settings.max_team_size,
            Limit::CoopSize => settings.max_coop_size,
            Limit::TrustedSize => settings.max_trusted_size,
            Limit::Homes => settings.max_homes,
        }
    }

    /// The most players an island may have of a rank: the team for the member rank (the
    /// owner included), and the coop and trusted ranks. Other ranks have no limit.
    pub fn max_members(&self, island: &Island, rank: i32) -> usize {
        match Limit::for_rank(rank) {
            Some(Limit::TeamSize) => self.max_team_size(island),
            Some(Limit::CoopSize) => island.max_coop_size.unwrap_or(self.world_limit(Limit::CoopSize)),
            Some(Limit::TrustedSize) => island.max_trusted_size.unwrap_or(self.world_limit(Limit::TrustedSize)),
            _ => usize::MAX,
        }
    }

    /// Refuses a change of rank that would put more coop or trusted players on the
    /// island than it may have, with Java BentoBox's messages.
    pub(crate) fn check_room_for_rank(&self, island: &Island, new_rank: Option<i32>) -> Result<(), Fail> {
        // Java BentoBox asks for `coop.is-full`, but its locale files have the text under
        // `uncoop`, so that is where it is read from.
        let key = match new_rank {
            Some(RanksManager::COOP_RANK) => "commands.island.team.uncoop.is-full",
            Some(RanksManager::TRUSTED_RANK) => "commands.island.team.trust.is-full",
            _ => return Ok(()),
        };
        let rank = new_rank.unwrap_or_default();
        let holders = island.members.values().filter(|r| **r == rank).count();
        if holders >= self.max_members(island, rank) { Err(Fail::key(key, &[])) } else { Ok(()) }
    }

    /// Brings limits kept on an island up to date with its owner's permissions, if the
    /// owner is online. As in Java BentoBox the permission wins over what the island had,
    /// and the island keeps the number after the permission has gone.
    pub async fn refresh_limits<P: Platform>(&self, platform: &P, island_id: &str, limits: &[Limit]) {
        let Some(island) = self.islands.lock().unwrap().get(island_id).cloned() else { return };
        let Some(owner) = island.owner.as_ref().and_then(|owner| platform.player(owner)) else { return };
        let mut read = Vec::new();
        for limit in limits {
            let mut copy = island.clone();
            let now = limit.on_island(&mut copy).unwrap_or(self.world_limit(*limit));
            let value = self.permission_value(&owner, limit.permission(), now, PERMISSION_VALUE_CAP).await;
            read.push((*limit, (value != self.world_limit(*limit)).then_some(value)));
        }
        // The island may have changed while the permissions were being read.
        let Some(mut island) = self.islands.lock().unwrap().get(island_id).cloned() else { return };
        let mut changed = false;
        for (limit, value) in read {
            let kept = limit.on_island(&mut island);
            changed |= *kept != value;
            *kept = value;
        }
        if changed && let Err(error) = self.islands.lock().unwrap().save(island) {
            platform.log(true, &format!("Could not save an island's limits: {error}"));
        }
    }

    /// Before a command that uses a limit: reads the limit from the owner's permissions.
    pub(crate) async fn refresh_limits_for<P: Platform, U: PlayerHandle>(&self, platform: &P, user: &U, action: Action) {
        let limit = match action {
            Action::SetHome => Limit::Homes,
            Action::Team | Action::TeamInvite | Action::TeamAccept => Limit::TeamSize,
            Action::TeamRank(RankChange::Coop) => Limit::CoopSize,
            Action::TeamRank(RankChange::Trust) => Limit::TrustedSize,
            _ => return,
        };
        let id = user.id();
        // Accepting an invitation is about the island the player was invited to.
        let island = match action {
            Action::TeamAccept => self.invites.lock().unwrap().get(&id).map(|invite| invite.island_id.clone()),
            _ => self.island_of(&id).map(|island| island.unique_id),
        };
        if let Some(island) = island {
            self.refresh_limits(platform, &island, &[limit]).await;
        }
    }

    /// When a player joins: the islands they own take their limits and their protection
    /// range from the player's permissions. Runs a tick later, as the join is not
    /// finished while its callback runs.
    pub(crate) fn refresh_limits_on_join<P: Platform>(self: &Arc<Self>, platform: &P, player: &PlayerId) {
        let (bentobox, id) = (self.clone(), player.clone());
        platform.run_later(
            1,
            Box::new(move |platform: P| {
                Box::pin(async move {
                    let Some(player) = platform.player(&id) else { return };
                    let name = bentobox.game_mode.name();
                    let owned: Vec<String> = {
                        let islands = bentobox.islands.lock().unwrap();
                        islands.all().filter(|i| i.game_mode == name && i.owner.as_ref() == Some(&id)).map(|i| i.unique_id.clone()).collect()
                    };
                    for island in owned {
                        bentobox.refresh_limits(&platform, &island, &Limit::ALL).await;
                        bentobox.refresh_range(&platform, &player, &island).await;
                    }
                })
            }),
        );
    }

    /// Sets an island's protection range from its owner's `island.range.N` permission.
    /// As in Java BentoBox the range can go up or down, never past the island's distance,
    /// and the owner is told when it changes.
    async fn refresh_range<P: Platform>(&self, platform: &P, owner: &P::Player, island_id: &str) {
        let Some(island) = self.islands.lock().unwrap().get(island_id).cloned() else { return };
        let (before, distance) = (island.protection_range, island.range);
        let cap = usize::try_from(distance).unwrap_or(0);
        let now = usize::try_from(before).unwrap_or(0);
        let range = self.permission_value(owner, "island.range", now, cap).await;
        let range = i32::try_from(range).unwrap_or(distance).min(distance);
        if range == before || range < 1 {
            return;
        }
        let Some(mut island) = self.islands.lock().unwrap().get(island_id).cloned() else { return };
        island.protection_range = range;
        if let Err(error) = self.islands.lock().unwrap().save(island) {
            platform.log(true, &format!("Could not save an island's protection range: {error}"));
            return;
        }
        self.tell(owner, "commands.admin.setrange.range-updated", &[("number", &range.to_string())]);
        platform.log(false, &format!("Island protection range changed from {before} to {range} for {} due to permission.", owner.name()));
    }
}
