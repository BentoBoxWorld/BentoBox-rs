//! What a player can have reset, and when.

/// What parts of a player's data are being reset.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlayerReset {
    /// Player's inventory, armour and off hand.
    pub inventory: bool,
    /// Player's ender chest.
    pub ender_chest: bool,
    /// Player's experience points.
    pub experience: bool,
    /// Player's health.
    pub health: bool,
    /// Player's food/hunger level.
    pub hunger: bool,
}
