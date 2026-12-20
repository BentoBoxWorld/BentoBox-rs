//! What visitors are spared on islands, and the monsters cleared away for a player who
//! comes home.

use std::sync::Arc;

use crate::flags::{Flag, MONSTERS};
use crate::panels::{Panel, PanelItem};
use crate::platform::{Platform, PlayerHandle, WorldAccess};
use crate::player_state::{FIRST_ARMOR_SLOT, Items, PlayerState, StateParts};
use crate::{BentoBox, BlockPos, GameMode, PlayerId};

/// How long a visitor caught at the bottom of the world is held before being taken back:
/// longer than other players' games take to finish moving them.
const HOLD_TICKS: u64 = 5;

/// The kinds of damage visitors are safe from unless the config says otherwise, by the
/// names of Bukkit's `DamageCause`.
pub const INVINCIBLE_VISITORS: [&str; 24] = [
    "BLOCK_EXPLOSION",
    "CONTACT",
    "CUSTOM",
    "DROWNING",
    "ENTITY_ATTACK",
    "ENTITY_EXPLOSION",
    "FALL",
    "FALLING_BLOCK",
    "FIRE",
    "FIRE_TICK",
    "LAVA",
    "LIGHTNING",
    "MAGIC",
    "POISON",
    "PROJECTILE",
    "STARVATION",
    "SUFFOCATION",
    "THORNS",
    "WITHER",
    "DRAGON_BREATH",
    "FLY_INTO_WALL",
    "HOT_FLOOR",
    "CRAMMING",
    "VOID",
];

/// The kinds of damage on the panel: those this server deals.
const CAUSES: [&str; 27] = [
    "BLOCK_EXPLOSION",
    "CONTACT",
    "CRAMMING",
    "CUSTOM",
    "DRAGON_BREATH",
    "DROWNING",
    "DRYOUT",
    "ENTITY_ATTACK",
    "ENTITY_EXPLOSION",
    "FALL",
    "FALLING_BLOCK",
    "FIRE",
    "FIRE_TICK",
    "FLY_INTO_WALL",
    "FREEZE",
    "HOT_FLOOR",
    "KILL",
    "LAVA",
    "LIGHTNING",
    "MAGIC",
    "PROJECTILE",
    "SONIC_BOOM",
    "STARVATION",
    "SUFFOCATION",
    "THORNS",
    "VOID",
    "WITHER",
];

/// The panel of the kinds of damage.
pub(crate) const VISITORS: &str = "bentobox:invincible_visitors";

/// Where what visitors had on them when they died is kept until they are back.
const KEPT: &str = "VisitorInventories";

/// What a visitor keeps.
const KEPT_PARTS: StateParts =
    StateParts { inventory: true, experience: true, ender_chest: false, health: false, food: false, game_mode: false, advancements: false, statistics: false };

fn block_at(at: [f64; 3]) -> BlockPos {
    BlockPos::new(at[0].floor() as i32, at[1].floor() as i32, at[2].floor() as i32)
}

/// Puts `kept` into the empty slots of `now`: each thing in its own slot, or else in any of
/// the inventory's. Returns what there is no room for.
fn put_back(now: &mut Items, kept: Items) -> Items {
    let mut homeless = Items::new();
    for (slot, item) in kept {
        if let std::collections::btree_map::Entry::Vacant(place) = now.entry(slot) {
            place.insert(item);
        } else {
            homeless.insert(slot, item);
        }
    }
    let mut left = Items::new();
    for (slot, item) in homeless {
        match (0..FIRST_ARMOR_SLOT).find(|free| !now.contains_key(free)) {
            Some(free) => drop(now.insert(free, item)),
            None => drop(left.insert(slot, item)),
        }
    }
    left
}

impl<G: GameMode> BentoBox<G> {
    /// The kinds of damage visitors are safe from.
    pub fn invincible_visitors(&self) -> Vec<String> {
        let saved = self.world_flags.read().unwrap().invincible_visitors.clone();
        saved.unwrap_or_else(|| self.game_mode.settings().invincible_visitors.iter().map(|cause| cause.to_uppercase()).collect())
    }

    /// Whether a player is spared a kind of damage, by its name in Bukkit, because they are
    /// a visitor where they are. Not where players may fight.
    pub fn visitor_is_spared(&self, world: &str, at: [f64; 3], player: &PlayerId, cause: &str) -> bool {
        let Some(environment) = self.game_mode.settings().environment_of(world) else { return false };
        let pos = block_at(at);
        let island = self.protected_island_at(world, pos);
        if island.as_ref().is_some_and(|island| !self.is_visitor(island, player)) {
            return false;
        }
        let pvp = Flag::pvp_in(environment);
        let fighting = island.map_or_else(|| self.island_default(pvp) >= crate::flags::ON, |island| self.setting_on(&island, pvp));
        !fighting && self.invincible_visitors().iter().any(|spared| spared == cause)
    }

    /// Catches a visitor safe from the void as they leave the bottom of the world: they are
    /// to be held there, and are taken back a few ticks later. Returns whether to hold them.
    ///
    /// Not at once: other players' games are still moving the falling body along its last
    /// steps for a few ticks, and would carry it back down after the teleport, leaving only
    /// its name to be seen through the floor.
    pub fn catch_at_bottom<P: Platform>(self: &Arc<Self>, platform: &P, player: &P::Player) -> bool {
        let id = player.id();
        if self.busy.lock().unwrap().contains(&id) || self.caught.lock().unwrap().contains(&id) {
            return true;
        }
        let world = player.world();
        let somewhere = self.island_at(&world, block_at(player.position())).is_some() || self.island_of(&id).is_some();
        if self.game_mode.settings().environment_of(&world).is_none() || !somewhere {
            return false;
        }
        self.caught.lock().unwrap().insert(id.clone());
        let this = self.clone();
        platform.run_later(
            HOLD_TICKS,
            Box::new(move |platform: P| {
                Box::pin(async move {
                    if let Some(player) = platform.player(&id) {
                        this.save_from_void(&platform, &player);
                    }
                    this.caught.lock().unwrap().remove(&id);
                })
            }),
        );
        true
    }

    /// Whether a visitor is being held at the bottom of the world: every step they take
    /// is to be refused until they are taken back.
    pub fn is_caught(&self, player: &PlayerId) -> bool {
        self.caught.lock().unwrap().contains(player)
    }

    /// Takes a visitor who fell into the void back to the island they fell from, or home if
    /// there is none there. Returns false if there is nowhere to take them.
    pub fn save_from_void<P: Platform>(self: &Arc<Self>, platform: &P, player: &P::Player) -> bool {
        if self.busy.lock().unwrap().contains(&player.id()) {
            return true;
        }
        let world = player.world();
        let Some(environment) = self.game_mode.settings().environment_of(&world) else { return false };
        if let Some(island) = self.island_at(&world, block_at(player.position())) {
            self.take_to_start(platform, player, island, environment);
        } else if let Some(island) = self.island_of(&player.id()) {
            self.travel(platform, player, island, environment, "");
        } else {
            return false;
        }
        true
    }

    // ----- the panel -------------------------------------------------------------------

    /// Shows an admin what visitors are safe from.
    pub(crate) async fn open_invincible_visitors<P: Platform>(&self, platform: &P, player: &P::Player) {
        let language = player.locale();
        let spared = self.invincible_visitors();
        let mut causes: Vec<(String, &str)> = CAUSES
            .iter()
            .map(|cause| {
                let key = format!("enums.DamageCause.{cause}");
                (if self.locales.has(&key) { self.tr(&language, &key, &[]) } else { cause.to_string() }, *cause)
            })
            .collect();
        causes.sort();
        let items = causes.iter().enumerate().map(|(slot, (name, cause))| {
            let safe = spared.iter().any(|s| s == cause);
            let (icon, state) = if safe { ("minecraft:green_shulker_box", "setting-active") } else { ("minecraft:red_shulker_box", "setting-disabled") };
            PanelItem::new(slot as u32, icon, name).lore(&self.tr(&language, &format!("protection.panel.flag-item.{state}"), &[])).id(cause)
        });
        let panel = Panel {
            name: VISITORS.into(),
            title: self.tr(&language, "protection.flags.INVINCIBLE_VISITORS.name", &[]),
            rows: CAUSES.len().div_ceil(9) as u8,
            items: items.collect(),
            ..Default::default()
        };
        self.open_panel(platform, player, panel).await;
    }

    pub(crate) async fn invincible_visitors_click<P: Platform>(&self, platform: &P, player: &P::Player, cause: &str) {
        if !player.has_permission(&self.permission_node("admin.settings")).await {
            return self.tell(player, "general.errors.no-permission", &[("permission", &self.permission_node("admin.settings"))]);
        }
        let mut spared = self.invincible_visitors();
        let before = spared.len();
        spared.retain(|s| s != cause);
        if spared.len() == before {
            spared.push(cause.to_string());
        }
        if let Err(error) = self.change_world_flags(|w| w.invincible_visitors = Some(spared)) {
            return self.tell(player, "general.errors.general", &[("error", &error.to_string())]);
        }
        self.open_invincible_visitors(platform, player).await;
    }

    // ----- monsters --------------------------------------------------------------------

    /// Throws back the monsters round a player who has come to an island of theirs, or
    /// removes them if the config says so. Those with a name are left alone.
    pub fn clear_monsters<W: WorldAccess>(&self, world: &W, world_name: &str, player: &PlayerId, at: [f64; 3]) {
        let settings = self.game_mode.settings();
        let theirs = self.protected_island_at(world_name, block_at(at)).is_some_and(|island| !self.is_visitor(&island, player));
        if !theirs || !self.world_flag(Flag::RemoveMobs) {
            return;
        }
        let spared = |kind: &str| settings.remove_mobs_whitelist.iter().any(|w| w.trim_start_matches("minecraft:").eq_ignore_ascii_case(kind));
        let kinds: Vec<String> = MONSTERS.iter().filter(|kind| !spared(kind)).map(|kind| format!("minecraft:{kind}")).collect();
        let kinds: Vec<&str> = kinds.iter().map(String::as_str).collect();
        let reach = settings.clear_radius;
        for mob in world.find_entities_in(at.map(|n| n - reach), at.map(|n| n + reach), &kinds) {
            if world.mob_is_named(mob.id) || self.is_fight_mob(mob.id) || self.is_boss(mob.id) {
                continue;
            }
            if settings.teleport_remove_mobs {
                world.remove_mob(mob.id);
                continue;
            }
            let mut away = [mob.at[0] - at[0], mob.at[1] - at[1], mob.at[2] - at[2]];
            let distance = away.iter().map(|n| n * n).sum::<f64>().sqrt();
            let power = (settings.flingback - distance).max(1.0);
            if distance * distance < 3.0 {
                // On top of them.
                away[0] += 0.5;
                away[2] += 0.5;
            }
            // Java's lift, and its push when they are on top of the player, are random up to 1.
            away[1] += 0.5;
            world.play_sound(mob.at, "minecraft:entity.illusioner.hurt", 1.0, 5.0);
            world.fling_mob(mob.id, away.map(|n| n * power));
        }
    }

    // ----- keeping what they carry -----------------------------------------------------

    /// Call when a player dies. A visitor whose things are to be kept has them put away,
    /// and the server must then drop nothing: returns true. If they cannot be put away,
    /// they are dropped as usual.
    pub async fn keeps_inventory<P: Platform>(&self, platform: &P, player: &P::Player) -> bool {
        if !self.world_flag(Flag::VisitorKeepInventory) {
            return false;
        }
        let (world, id) = (player.world(), player.id());
        let visiting = self.protected_island_at(&world, block_at(player.position())).is_some_and(|island| self.is_visitor(&island, &id));
        if !visiting {
            return false;
        }
        let saved = match player.save_state(&KEPT_PARTS).await {
            Ok(mut state) => {
                // What is still waiting from another time comes too.
                if let Ok(Some(old)) = crate::storage::load::<PlayerState>(&*self.storage, KEPT, &id.0) {
                    let left = put_back(state.inventory.get_or_insert_default(), old.inventory.unwrap_or_default());
                    if !left.is_empty() {
                        platform.log(true, &format!("{} things of {} are lost: there was no room for them", left.len(), player.name()));
                    }
                }
                crate::storage::save(&*self.storage, KEPT, &id.0, &state).map_err(|e| e.to_string())
            }
            Err(error) => Err(error),
        };
        match saved {
            Ok(()) => {
                self.kept.lock().unwrap().insert(id);
                true
            }
            Err(error) => {
                platform.log(true, &format!("What {} had cannot be kept: {error}", player.name()));
                false
            }
        }
    }

    /// Gives a player who is back in the game mode's worlds what was put away when they
    /// died. What there is no room for waits.
    pub(crate) async fn give_back_kept<P: Platform>(&self, platform: &P, player: &P::Player) {
        let id = player.id();
        if !self.kept.lock().unwrap().contains(&id) || player.is_dead() || !self.game_mode.settings().has_world(&player.world()) {
            return;
        }
        // Taken off the list first: this is called again before it is done.
        self.kept.lock().unwrap().remove(&id);
        let mut wait = false;
        let kept = match crate::storage::load::<PlayerState>(&*self.storage, KEPT, &id.0) {
            Ok(Some(kept)) => kept,
            Ok(None) => return,
            Err(error) => return platform.log(true, &format!("What {} had cannot be read: {error}", player.name())),
        };
        match player.save_state(&KEPT_PARTS).await {
            Ok(mut now) => {
                let left = put_back(now.inventory.get_or_insert_default(), kept.inventory.unwrap_or_default());
                now.experience = now.experience.max(kept.experience);
                let done = if left.is_empty() {
                    self.storage.delete(KEPT, &id.0)
                } else {
                    wait = true;
                    crate::storage::save(&*self.storage, KEPT, &id.0, &PlayerState { inventory: Some(left), ..Default::default() })
                };
                match done {
                    Ok(()) => player.restore_state(&now, &KEPT_PARTS).await,
                    // Better later than twice.
                    Err(error) => {
                        wait = true;
                        platform.log(true, &format!("What {} had cannot be given back yet: {error}", player.name()));
                    }
                }
            }
            Err(error) => {
                wait = true;
                platform.log(true, &format!("What {} had cannot be given back yet: {error}", player.name()));
            }
        }
        if wait {
            self.kept.lock().unwrap().insert(id);
        }
    }

    /// Remembers that something is waiting for a player who joins.
    pub(crate) fn look_for_kept(&self, id: &PlayerId) {
        if matches!(self.storage.read(KEPT, &id.0), Ok(Some(_))) {
            self.kept.lock().unwrap().insert(id.clone());
        }
    }
}
