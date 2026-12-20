use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ranks::RanksManager;
use crate::types::{BlockPos, Environment, PlayerId};

/// One island. Field names follow Java BentoBox's JSON where they have an equivalent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Island {
    pub unique_id: String,
    /// Name of the game mode that owns this island, e.g. `OneBlock`.
    pub game_mode: String,
    pub world: String,
    pub owner: Option<PlayerId>,
    /// Every player with a rank on this island, the owner included.
    #[serde(default)]
    pub members: BTreeMap<PlayerId, i32>,
    pub center: BlockPos,
    /// Half the side of the island's grid square (the island distance).
    pub range: i32,
    /// Half the side of the protected square around the centre.
    pub protection_range: i32,
    #[serde(default)]
    pub name: Option<String>,
    /// Milliseconds since the Unix epoch.
    #[serde(default)]
    pub created_date: u64,
    /// Named homes as `[x, y, z]`. The default home has the empty name.
    #[serde(default)]
    pub homes: BTreeMap<String, [f64; 3]>,
    /// The world of each home that is not in the island's overworld part, by the home's
    /// name: `NETHER` or `THE_END`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub home_worlds: BTreeMap<String, String>,
    /// Lowest rank allowed per flag id, where the island differs from the default.
    #[serde(default)]
    pub flags: BTreeMap<String, i32>,
    /// The most homes this island may have, where an admin has set it apart from the
    /// world's setting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_homes: Option<usize>,
    /// The largest team this island may have, where an admin has set it apart from the
    /// world's setting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_team_size: Option<usize>,
    /// The most coop players and the most trusted players this island may have, where
    /// the owner's permissions set them apart from the world's settings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_coop_size: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_trusted_size: Option<usize>,
    /// True for the world's spawn island, which has no owner or team.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub spawn: bool,
    /// Where players arrive when they have no home to go to, by `NORMAL`, `NETHER` and
    /// `THE_END`: where the blueprint or an admin says.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub spawn_points: BTreeMap<String, [f64; 3]>,
    /// The blueprint bundle the island was made from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle: Option<String>,
    /// The worlds the island has been built in, by `NORMAL`, `NETHER` and `THE_END`. The
    /// nether and end parts are built when a player first goes there.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub built_in: Vec<String>,
}

impl Island {
    /// True if the column is inside this island's grid square.
    pub fn in_island_space(&self, x: i32, z: i32) -> bool {
        (x - self.center.x).abs() < self.range && (z - self.center.z).abs() < self.range
    }

    /// True if the column is inside the protected area.
    pub fn on_island(&self, x: i32, z: i32) -> bool {
        (x - self.center.x).abs() <= self.protection_range && (z - self.center.z).abs() <= self.protection_range
    }

    /// The player's rank here. Players with no entry are visitors.
    pub fn rank_of(&self, player: &PlayerId) -> i32 {
        self.members.get(player).copied().unwrap_or(RanksManager::VISITOR_RANK)
    }

    /// The team: the owner and everyone of member rank and above. Trusted and coop
    /// players have a rank here but are not in the team.
    pub fn team(&self) -> impl Iterator<Item = &PlayerId> {
        self.members.iter().filter(|(_, rank)| **rank >= RanksManager::MEMBER_RANK).map(|(player, _)| player)
    }

    /// Which of the island's worlds a home is in. A home that is not known is taken to
    /// be in the overworld.
    pub fn home_environment(&self, home: &str) -> Environment {
        let world = self.home_worlds.get(home).map(String::as_str);
        Environment::ALL.into_iter().find(|environment| Some(environment.id()) == world).unwrap_or(Environment::Normal)
    }

    /// Sets a home, new or not, in one of the island's worlds.
    pub fn set_home(&mut self, home: &str, at: [f64; 3], environment: Environment) {
        self.homes.insert(home.to_string(), at);
        if environment == Environment::Normal {
            self.home_worlds.remove(home);
        } else {
            self.home_worlds.insert(home.to_string(), environment.id().to_string());
        }
    }

    /// Takes a home away, and gives where it was.
    pub fn remove_home(&mut self, home: &str) -> Option<([f64; 3], Environment)> {
        let environment = self.home_environment(home);
        self.home_worlds.remove(home);
        self.homes.remove(home).map(|at| (at, environment))
    }

    /// True for the owner and team members (member rank and above).
    pub fn is_team_member(&self, player: &PlayerId) -> bool {
        self.rank_of(player) >= RanksManager::MEMBER_RANK
    }
}
