//! What a player has and is, as something that can be kept and given back.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::nbt::Nbt;
use crate::resets::PlayerReset;

/// Items by slot; empty slots are left out.
pub type Items = BTreeMap<u8, Nbt>;

/// The slots of a player's inventory, numbered as Bukkit does: 0 to 35 the hotbar and main
/// inventory, then boots, leggings, chestplate and helmet, then the off hand.
pub const FIRST_ARMOR_SLOT: u8 = 36;
pub const OFF_HAND_SLOT: u8 = 40;

/// Which parts of a player's state are meant.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct StateParts {
    pub inventory: bool,
    pub ender_chest: bool,
    pub health: bool,
    pub food: bool,
    pub experience: bool,
    pub game_mode: bool,
    pub advancements: bool,
    pub statistics: bool,
}

impl StateParts {
    pub const ALL: StateParts =
        StateParts { inventory: true, ender_chest: true, health: true, food: true, experience: true, game_mode: true, advancements: true, statistics: true };
}

/// A player's state. A part that was not saved is `None`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlayerState {
    /// Main inventory, armour and off hand.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inventory: Option<Items>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ender_chest: Option<Items>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub health: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub food: Option<i32>,
    /// The level, and the points gained towards the next.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub experience: Option<(i32, i32)>,
    /// As Java BentoBox's config writes it, e.g. `SURVIVAL`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game_mode: Option<String>,
    /// The criteria met of each advancement that has any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub advancements: Option<BTreeMap<String, Vec<String>>>,
    /// The general statistics that are not zero.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub statistics: Option<BTreeMap<String, i32>>,
}

impl PlayerState {
    /// Takes over every part that `newer` has.
    pub fn absorb(&mut self, newer: PlayerState) {
        fn take<T>(old: &mut Option<T>, new: Option<T>) {
            if new.is_some() {
                *old = new;
            }
        }
        take(&mut self.inventory, newer.inventory);
        take(&mut self.ender_chest, newer.ender_chest);
        take(&mut self.health, newer.health);
        take(&mut self.food, newer.food);
        take(&mut self.experience, newer.experience);
        take(&mut self.game_mode, newer.game_mode);
        take(&mut self.advancements, newer.advancements);
        take(&mut self.statistics, newer.statistics);
    }

    /// Resets parts of it. Health and food that are not there are full when given back.
    pub fn reset(&mut self, what: &PlayerReset) {
        if what.inventory {
            self.inventory = Some(Items::new());
        }
        if what.ender_chest {
            self.ender_chest = Some(Items::new());
        }
        if what.experience {
            self.experience = Some((0, 0));
        }
        if what.health {
            self.health = None;
        }
        if what.hunger {
            self.food = None;
        }
    }

    /// The health to give back to a player who can have `max`: never more than that, and
    /// full for one who was saved while dead, who would otherwise die again on arrival.
    pub fn health_for(&self, max: f32) -> f32 {
        self.health.filter(|health| *health > 0.0).map_or(max, |health| health.min(max))
    }

    /// The items of both inventories.
    pub fn items(&self) -> impl Iterator<Item = &Nbt> {
        self.inventory.iter().chain(&self.ender_chest).flat_map(BTreeMap::values)
    }

    /// True if both hold the same items in the same slots.
    pub fn same_items(&self, other: &PlayerState) -> bool {
        self.inventory == other.inventory && self.ender_chest == other.ender_chest
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn health_given_back_is_never_fatal_nor_above_the_maximum() {
        let with = |health| PlayerState { health, ..Default::default() }.health_for(20.0);
        assert_eq!((with(Some(7.5)), with(Some(0.0)), with(Some(-1.0)), with(Some(40.0)), with(None)), (7.5, 20.0, 20.0, 20.0, 20.0));
    }

    #[test]
    fn absorbing_keeps_the_parts_that_were_not_saved() {
        let mut old = PlayerState { food: Some(3), health: Some(4.0), ..Default::default() };
        old.absorb(PlayerState { food: Some(9), ..Default::default() });
        assert_eq!((old.food, old.health), (Some(9), Some(4.0)));
    }
}
