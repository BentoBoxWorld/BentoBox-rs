//! What the world as a whole says about flags: world settings, the defaults for islands
//! that have not chosen, what is allowed outside islands, and the flags admins have
//! hidden from players. The world's config gives the starting values; what admins change
//! in the settings panel is saved in the database and wins.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::addons::AddonSet;
use crate::flags::{Flag, FlagKind, OFF, ON};
use crate::gamemode::GameMode;
use crate::island::Island;
use crate::types::PlayerId;
use crate::{BentoBox, Fail, PlayerHandle, RanksManager};

const TABLE: &str = "WorldFlags";

/// The saved record: only what admins changed in the panel.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct WorldFlags {
    /// World settings, and the protection flags allowed outside islands.
    pub flags: BTreeMap<String, bool>,
    /// The lowest rank allowed, for islands that have not set their own.
    pub default_island_flags: BTreeMap<String, i32>,
    /// Whether a setting is on, for islands that have not set their own.
    pub default_island_settings: BTreeMap<String, bool>,
    /// True for a flag hidden from players, false for one shown that the config hides.
    pub hidden: BTreeMap<String, bool>,
    /// The kinds of damage visitors are safe from, once an admin has changed them.
    pub invincible_visitors: Option<Vec<String>>,
    /// The mobs that may not leave their island, once an admin has changed them.
    pub geo_limit_mobs: Option<Vec<String>>,
    /// When an admin last reset everyone's resets, in milliseconds since the Unix epoch.
    /// Players last seen before then start again from none.
    pub reset_epoch: u64,
}

impl<G: GameMode> BentoBox<G> {
    pub(crate) fn load_world_flags(storage: &dyn crate::Storage, game_mode: &str) -> WorldFlags {
        crate::storage::load(storage, TABLE, game_mode).ok().flatten().unwrap_or_default()
    }

    pub(crate) fn change_world_flags(&self, change: impl FnOnce(&mut WorldFlags)) -> std::io::Result<()> {
        let mut flags = self.world_flags.write().unwrap();
        change(&mut flags);
        crate::storage::save(&*self.storage, TABLE, self.game_mode.name(), &*flags)
    }

    /// Every flag there is in this game mode: BentoBox's, the game mode's own and its
    /// addons'.
    pub fn flags(&self) -> Vec<Flag> {
        let own = self.game_mode.flags().into_iter().chain(self.addons.flags());
        Flag::ALL.into_iter().chain(own.filter(|own| own.is_for(self.game_mode.name())).map(Flag::Own)).collect()
    }

    /// The flag with this id, in any case.
    pub fn flag(&self, id: &str) -> Option<Flag> {
        self.flags().into_iter().find(|flag| flag.id().eq_ignore_ascii_case(id))
    }

    /// Whether a world setting is on, or a protection flag is allowed outside islands.
    pub fn world_flag(&self, flag: Flag) -> bool {
        let saved = self.world_flags.read().unwrap().flags.get(flag.id()).copied();
        saved.or_else(|| self.game_mode.settings().flags.get(flag.id()).copied()).unwrap_or(match flag.kind() {
            FlagKind::WorldSetting => flag.default_rank() == ON,
            _ => flag.allowed_outside_islands(),
        })
    }

    /// Whether a player may teleport by command: not while they fall in one of the game
    /// mode's worlds, if its `PREVENT_TELEPORT_WHEN_FALLING` is on.
    pub fn may_teleport<U: PlayerHandle>(&self, player: &U) -> Result<(), Fail> {
        let falling = self.world_flag(Flag::PreventTeleportWhenFalling) && self.game_mode.settings().has_world(&player.world()) && player.is_falling();
        if falling { Err(Fail::key("protection.flags.PREVENT_TELEPORT_WHEN_FALLING.hint", &[])) } else { Ok(()) }
    }

    /// Why a player may not go to an island by teleport, if they may not: they are banned
    /// from it, or it is locked to them.
    pub async fn refused_on<U: PlayerHandle>(&self, island: &Island, player: &U) -> Option<&'static str> {
        if island.rank_of(&player.id()) == RanksManager::BANNED_RANK && !player.has_permission(&self.permission_node("mod.bypassban")).await {
            return Some("commands.island.ban.you-are-banned");
        }
        if self.locked_out(island, &player.id()) && !player.has_permission(&self.permission_node("mod.bypasslock")).await {
            return Some("protection.locked");
        }
        None
    }

    pub fn set_world_flag(&self, flag: Flag, on: bool) -> std::io::Result<()> {
        self.change_world_flags(|w| {
            w.flags.insert(flag.id().into(), on);
        })
    }

    /// The value of a flag for an island that has not set its own.
    pub fn island_default(&self, flag: Flag) -> i32 {
        let settings = self.game_mode.settings();
        let saved = self.world_flags.read().unwrap();
        let on_off = |on: bool| if on { ON } else { OFF };
        match flag.kind() {
            FlagKind::Setting => saved
                .default_island_settings
                .get(flag.id())
                .or_else(|| settings.default_island_settings.get(flag.id()))
                .map(|on| on_off(*on))
                .unwrap_or_else(|| flag.default_rank()),
            _ => saved
                .default_island_flags
                .get(flag.id())
                .or_else(|| settings.default_island_flags.get(flag.id()))
                .copied()
                .unwrap_or_else(|| flag.default_rank()),
        }
    }

    pub fn set_island_default(&self, flag: Flag, value: i32) -> std::io::Result<()> {
        self.change_world_flags(|w| match flag.kind() {
            FlagKind::Setting => {
                w.default_island_settings.insert(flag.id().into(), value >= ON);
            }
            _ => {
                w.default_island_flags.insert(flag.id().into(), value);
            }
        })
    }

    /// The value of a flag on an island: for a protection flag the lowest rank allowed,
    /// for a setting [`ON`] or [`OFF`].
    pub fn flag_value(&self, island: &Island, flag: Flag) -> i32 {
        island.flags.get(flag.id()).copied().unwrap_or_else(|| self.island_default(flag))
    }

    /// True if `player` may do what the protection flag guards on the island.
    pub fn allowed(&self, island: &Island, player: &PlayerId, flag: Flag) -> bool {
        island.rank_of(player) >= self.flag_value(island, flag)
    }

    /// True if the setting is on for the island.
    pub fn setting_on(&self, island: &Island, flag: Flag) -> bool {
        self.flag_value(island, flag) >= ON
    }

    /// True if the island is locked to the player: their rank is below the one the
    /// island's `LOCK` flag asks for. Nobody is locked out of their own team's island.
    pub fn locked_out(&self, island: &Island, player: &PlayerId) -> bool {
        let rank = island.rank_of(player);
        rank > RanksManager::BANNED_RANK && rank < self.flag_value(island, Flag::Lock)
    }

    /// True if admins have hidden the flag from players, in the panel or the config.
    pub fn is_hidden(&self, flag: Flag) -> bool {
        let saved = self.world_flags.read().unwrap().hidden.get(flag.id()).copied();
        saved.unwrap_or_else(|| flag.hidden_by_default() || self.game_mode.settings().hidden_flags.iter().any(|h| h.eq_ignore_ascii_case(flag.id())))
    }

    pub fn set_hidden(&self, flag: Flag, hidden: bool) -> std::io::Result<()> {
        self.change_world_flags(|w| {
            w.hidden.insert(flag.id().into(), hidden);
        })
    }
}
