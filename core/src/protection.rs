//! What fire and explosions may do in a game mode's worlds. What players may do is in
//! [`BentoBox::check`].

use crate::flags::{Flag, ON};
use crate::{BentoBox, BlockPos, GameMode, Island};

/// The entities whose explosions the `TNT_DAMAGE` setting is about.
fn is_tnt(kind: &str) -> bool {
    matches!(kind, "tnt" | "tnt_minecart" | "sulfur_cube")
}

impl<G: GameMode> BentoBox<G> {
    /// The island whose protected area holds `pos`.
    pub fn protected_island_at(&self, world: &str, pos: BlockPos) -> Option<Island> {
        self.island_at(world, pos).filter(|island| island.on_island(pos.x, pos.z))
    }

    /// Whether fire may do what `flag` is about at `pos`. An island's setting counts in all
    /// of its space, as in Java.
    pub fn fire_may(&self, world: &str, pos: BlockPos, flag: Flag) -> bool {
        if !self.game_mode.settings().has_world(world) {
            return true;
        }
        self.island_at(world, pos).map_or_else(|| self.island_default(flag) >= ON, |island| self.setting_on(&island, flag))
    }

    /// Whether the island at `pos`, if there is one, lets a setting's explosions do damage.
    fn blast_may(&self, world: &str, pos: BlockPos, flag: Flag) -> bool {
        self.protected_island_at(world, pos).is_none_or(|island| self.setting_on(&island, flag))
    }

    /// Takes the blocks an explosion must leave alone out of its list: fixed blocks always,
    /// others by the settings for what exploded. Returns true if any were removed. `kind`
    /// is the entity that exploded at `at`.
    pub fn spare_from_blast(&self, world: &str, kind: &str, at: BlockPos, blocks: &mut Vec<BlockPos>) -> bool {
        if !self.game_mode.settings().has_world(world) {
            return false;
        }
        let before = blocks.len();
        match kind {
            "creeper" if !self.world_flag(Flag::CreeperDamage) => blocks.clear(),
            "creeper" => blocks.retain(|pos| self.blast_may(world, *pos, Flag::CreeperBlockDamage)),
            _ if is_tnt(kind) && !self.blast_may(world, at, Flag::TntDamage) => blocks.clear(),
            _ if is_tnt(kind) => blocks.retain(|pos| self.blast_may(world, *pos, Flag::TntDamage)),
            _ => {}
        }
        self.remove_fixed_blocks(world, blocks);
        blocks.len() != before
    }

    /// Whether the explosion of a `kind` of entity may hurt what is at `pos`.
    pub fn blast_may_hurt(&self, world: &str, kind: &str, pos: BlockPos) -> bool {
        !is_tnt(kind) || !self.game_mode.settings().has_world(world) || self.blast_may(world, pos, Flag::TntDamage)
    }
}
