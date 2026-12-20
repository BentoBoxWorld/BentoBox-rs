//! Mobs that are removed if they leave the island they came to life on.

use std::sync::Arc;

use crate::bosses::MobId;
use crate::flags::{ANIMALS, Flag, MONSTERS, VILLAGERS};
use crate::panels::{Panel, PanelItem};
use crate::platform::{Platform, PlayerHandle, WorldAccess};
use crate::{BentoBox, BlockPos, GameMode};

/// The name of the panel that says which mobs are limited.
pub(crate) const LIMITED_MOBS: &str = "bentobox:geo_limit_mobs";
/// Mobs on one page of it. The row below has the arrows.
const PAGE: usize = 45;

/// A limited mob, and the island it belongs to.
#[derive(Clone, Debug)]
pub(crate) struct HomeMob {
    id: MobId,
    world: String,
    island: String,
}

fn bare(kind: &str) -> String {
    kind.trim_start_matches("minecraft:").to_ascii_lowercase()
}

fn block_at(at: [f64; 3]) -> BlockPos {
    BlockPos::new(at[0].floor() as i32, at[1].floor() as i32, at[2].floor() as i32)
}

impl<G: GameMode> BentoBox<G> {
    /// The kinds of mob that may not leave their island, e.g. `ghast`.
    pub fn limited_mobs(&self) -> Vec<String> {
        let saved = self.world_flags.read().unwrap().geo_limit_mobs.clone();
        saved.unwrap_or_else(|| self.game_mode.settings().geo_limit_settings.iter().map(|kind| bare(kind)).collect())
    }

    /// Call when a mob comes to life. One of a limited kind belongs to the island whose
    /// space it is in, as in Java.
    pub fn mob_spawned(&self, world: &str, id: MobId, kind: &str, at: [f64; 3]) {
        if !self.game_mode.settings().has_world(world) || !self.limited_mobs().contains(&bare(kind)) {
            return;
        }
        if let Some(island) = self.island_at(world, block_at(at)) {
            self.home_mobs.lock().unwrap().push(HomeMob { id, world: world.to_string(), island: island.unique_id });
        }
    }

    /// Removes the limited mobs that are outside the protected area of their island. Call
    /// once a second.
    pub fn keep_mobs_home<P: Platform>(&self, platform: &P) {
        let mut mobs = std::mem::take(&mut *self.home_mobs.lock().unwrap());
        mobs.retain(|mob| {
            let Some(world) = platform.world(&mob.world) else { return false };
            // Gone, or dead.
            let Some(state) = world.mob(mob.id) else { return false };
            let home = self.protected_island_at(&mob.world, block_at(state.pos)).is_some_and(|island| island.unique_id == mob.island);
            if !home {
                world.remove_mob(mob.id);
            }
            home
        });
        self.home_mobs.lock().unwrap().append(&mut mobs);
    }

    /// Shows an admin which mobs are limited.
    pub(crate) async fn open_limited_mobs<P: Platform>(&self, platform: &P, player: &P::Player, page: usize) {
        let language = player.locale();
        let limited = self.limited_mobs();
        let mut kinds: Vec<&str> = MONSTERS.iter().chain(ANIMALS).chain(VILLAGERS).copied().collect();
        kinds.sort_unstable();
        let pages = kinds.len().div_ceil(PAGE);
        let page = page.min(pages - 1);
        let mut items: Vec<PanelItem> = kinds
            .iter()
            .skip(page * PAGE)
            .take(PAGE)
            .enumerate()
            .map(|(slot, kind)| {
                let on = limited.iter().any(|limited| limited == kind);
                let (icon, state) = if on { ("minecraft:green_shulker_box", "setting-active") } else { ("minecraft:red_shulker_box", "setting-disabled") };
                PanelItem::new(slot as u32, icon, &crate::items::pretty(kind))
                    .lore(&self.tr(&language, &format!("protection.panel.flag-item.{state}"), &[]))
                    .id(&format!("{page}:{kind}"))
            })
            .collect();
        let mut turn = |slot: usize, key: &str, to: usize| {
            items.push(
                PanelItem::new((PAGE + slot) as u32, "minecraft:arrow", &self.tr(&language, &format!("protection.panel.{key}"), &[])).id(&format!("{to}:")),
            );
        };
        if page > 0 {
            turn(0, "previous", page - 1);
        }
        if page + 1 < pages {
            turn(8, "next", page + 1);
        }
        let panel =
            Panel { name: LIMITED_MOBS.into(), title: self.tr(&language, "protection.flags.GEO_LIMIT_MOBS.name", &[]), rows: 6, items, ..Default::default() };
        self.open_panel(platform, player, panel).await;
    }

    /// A click in that panel: `id` is the page to show, and the mob to change, if any.
    pub(crate) async fn limited_mobs_click<P: Platform>(self: &Arc<Self>, platform: &P, player: &P::Player, id: &str) {
        let node = self.permission_node("admin.settings");
        if !player.has_permission(&node).await {
            return self.tell(player, "general.errors.no-permission", &[("permission", &node)]);
        }
        let Some((page, kind)) = id.split_once(':') else { return };
        if !kind.is_empty() {
            let mut limited = self.limited_mobs();
            let before = limited.len();
            limited.retain(|limited| limited != kind);
            if limited.len() == before {
                limited.push(kind.to_string());
            }
            if let Err(error) = self.change_world_flags(|w| w.geo_limit_mobs = Some(limited)) {
                return self.tell(player, "general.errors.general", &[("error", &error.to_string())]);
            }
        }
        self.open_limited_mobs(platform, player, page.parse().unwrap_or(0)).await;
    }
}

/// Whether a flag opens a panel of its own, and is neither on nor off.
pub(crate) fn opens_a_panel(flag: Flag) -> bool {
    matches!(flag, Flag::InvincibleVisitors | Flag::GeoLimitMobs)
}
