//! Acid: what the sea and the rain do to players, mobs and dropped items.
//!
//! The rules are Java AcidIsland's (`AcidEffect` and `AcidTask`). They are checked once
//! a second for everyone and everything in the game mode's worlds.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use bentobox_core::flags::Flag;
use bentobox_core::types::{BlockSpec, Environment};
use bentobox_core::{BentoBox, BlockPos, GameMode, MobId, Platform, PlayerHandle, PlayerId, WorldAccess};
use serde::{Deserialize, Serialize};

/// The `[acid]` part of the config, laid out as Java AcidIsland's `acid:` section.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, bentobox_core::config::ConfigComments)]
#[serde(default, rename_all = "kebab-case")]
pub struct AcidSettings {
    /// Acid can damage ops or not
    pub damage_op: bool,
    /// Acid can damage chickens - best to leave false because they like to swim
    pub damage_chickens: bool,
    pub damage: AcidDamage,
}

impl Default for AcidSettings {
    fn default() -> Self {
        Self { damage_op: true, damage_chickens: false, damage: AcidDamage::default() }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, bentobox_core::config::ConfigComments)]
#[serde(default, rename_all = "kebab-case")]
pub struct AcidDamage {
    pub acid: WaterDamage,
    /// Damage from acid rain (and snow, if toggled on).
    pub rain: f64,
    /// Damage from acid snow
    pub snow: bool,
    /// Delay before acid or acid rain starts burning
    /// This can give time for conduit power to kick in
    pub delay: u64,
    /// Potion effects from going into acid water.
    /// You can list multiple effects.
    /// Available effects are:
    ///    BLINDNESS
    ///    CONFUSION
    ///    HUNGER
    ///    POISON
    ///    SLOW
    ///    SLOW_DIGGING
    ///    WEAKNESS
    pub effects: Vec<String>,
    /// Acid effect duration in seconds
    pub acid_effect_duration: u32,
    /// Potion effects from going into acid rain and snow.
    /// You can list multiple effects.
    /// Available effects are:
    ///    BLINDNESS
    ///    CONFUSION
    ///    HUNGER
    ///    POISON
    ///    SLOW
    ///    SLOW_DIGGING
    ///    WEAKNESS
    pub rain_effects: Vec<String>,
    /// Rain effect duration in seconds
    pub rain_effect_duration: u32,
    pub protection: Protection,
}

impl Default for AcidDamage {
    fn default() -> Self {
        Self {
            acid: WaterDamage::default(),
            rain: 1.0,
            snow: false,
            delay: 2,
            effects: vec!["CONFUSION".into(), "BLINDNESS".into()],
            acid_effect_duration: 30,
            rain_effects: Vec::new(),
            rain_effect_duration: 10,
            protection: Protection::default(),
        }
    }
}

/// Health points the acid takes each second, and how long a dropped item lasts in it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, bentobox_core::config::ConfigComments)]
#[serde(default, rename_all = "kebab-case")]
pub struct WaterDamage {
    /// Damage that a player will experience in acid. 10 is half their health typically. 5 would be easier.
    pub player: f64,
    /// Damage that monsters experience from acid. Some monsters have armor or natural armor so will take less damage.
    pub monster: f64,
    /// Damage animals experience from acid
    pub animal: f64,
    /// Destroy items after this many seconds in acid. 0 = do not destroy items
    pub item: u64,
}

impl Default for WaterDamage {
    fn default() -> Self {
        Self { player: 10.0, monster: 5.0, animal: 5.0, item: 0 }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, bentobox_core::config::ConfigComments)]
#[serde(default, rename_all = "kebab-case")]
pub struct Protection {
    /// If player wears a helmet then they will not suffer from acid rain
    pub helmet: bool,
    /// If player wears any set of full armor, they will not suffer from acid damage
    pub full_armor: bool,
}

/// The status effects acid may give, as Java AcidIsland limits them.
const EFFECTS: [&str; 9] = ["nausea", "blindness", "hunger", "slowness", "mining_fatigue", "weakness", "poison", "darkness", "unluck"];
/// With one of these a player is safe from acid and rain.
const IMMUNE_EFFECTS: [&str; 2] = ["minecraft:water_breathing", "minecraft:conduit_power"];
/// Mobs the acid does not hurt: they live in water.
const IMMUNE_MOBS: [&str; 20] = [
    "polar_bear",
    "turtle",
    "drowned",
    "guardian",
    "elder_guardian",
    "axolotl",
    "cod",
    "salmon",
    "tropical_fish",
    "pufferfish",
    "squid",
    "glow_squid",
    "dolphin",
    "tadpole",
    "frog",
    "nautilus",
    "zombie_nautilus",
    "fish",
    "water_mob",
    "copper_golem",
];
const SOUND: &str = "minecraft:entity.creeper.primed";
/// The top of the world, for looking for a roof where the server keeps no height map.
const SKY: i32 = 320;

/// The name of a status effect as Minecraft has it. Bukkit's old names are known too.
fn effect_id(name: &str) -> String {
    let name = name.rsplit(':').next().unwrap_or(name).to_lowercase();
    match name.as_str() {
        "confusion" => "nausea".into(),
        "slow" => "slowness".into(),
        "slow_digging" => "mining_fatigue".into(),
        _ => name,
    }
}

/// A player in the acid or the rain.
struct Exposed {
    /// When it starts to burn.
    burns_at: u64,
    /// How much of the damage the player's `protection.*.N` permission leaves, from 0
    /// to 1. Read once, when they get wet: the server can only be asked one number at a
    /// time.
    share: f64,
}

/// Who and what is in the acid right now.
#[derive(Default)]
pub struct Acid {
    burning: Mutex<HashMap<PlayerId, Exposed>>,
    wet: Mutex<HashMap<PlayerId, Exposed>>,
    /// Dropped items in the acid, and when each fell in.
    items: Mutex<HashMap<(Environment, MobId), u64>>,
    /// The sulfur vents woken so far.
    vents: bentobox_core::vents::Vents,
}

fn block_of(at: [f64; 3]) -> BlockPos {
    BlockPos::new(at[0].floor() as i32, at[1].floor() as i32, at[2].floor() as i32)
}

fn name_at<W: WorldAccess>(world: &W, pos: BlockPos) -> String {
    BlockSpec::parse(&world.get_block(pos)).name
}

fn is_acid(block: &str) -> bool {
    matches!(block, "minecraft:water" | "minecraft:bubble_column")
}

impl Acid {
    /// One second of acid: burns the players, mobs and items that are in it.
    pub async fn burn<G: GameMode, P: Platform>(&self, settings: &AcidSettings, bentobox: &Arc<BentoBox<G>>, platform: &P) {
        let world_settings = bentobox.game_mode.settings();
        let now = platform.now_ms();
        let damage = &settings.damage;
        // The vents near players start to bubble and erupt.
        if let Some(sea) = world_settings.sea(Environment::Normal) {
            for player in platform.online_players() {
                if world_settings.environment_of(&player.world()) == Some(Environment::Normal)
                    && let Some(world) = platform.world(&player.world())
                {
                    self.vents.wake_near(&world, &sea, block_of(player.position())).await;
                }
            }
        }
        let mut seen = Vec::new();
        if damage.rain > 0.0 || damage.acid.player > 0.0 {
            for player in platform.online_players() {
                let Some(environment) = world_settings.environment_of(&player.world()) else { continue };
                let Some(world) = platform.world(&player.world()) else { continue };
                if self.is_exempt(settings, bentobox, &player).await {
                    continue;
                }
                seen.push(player.id());
                self.rain(settings, bentobox, platform, &world, environment, &player, now).await;
                self.water(settings, bentobox, &world, &player, now).await;
            }
        }
        // Those who left, died or changed game mode are dry again.
        self.burning.lock().unwrap().retain(|id, _| seen.contains(id));
        self.wet.lock().unwrap().retain(|id, _| seen.contains(id));

        for environment in Environment::ALL {
            let world = world_settings.world_for(environment).and_then(|name| platform.world(&name));
            if let Some(world) = world {
                self.burn_creatures(settings, &world, environment, now).await;
            }
        }
    }

    /// True for players acid never touches: see Java's `isExemptFromAcid`.
    async fn is_exempt<G: GameMode, U: PlayerHandle>(&self, settings: &AcidSettings, bentobox: &BentoBox<G>, player: &U) -> bool {
        if player.is_dead() || player.game_mode() != "SURVIVAL" {
            return true;
        }
        if player.is_op() {
            return !settings.damage_op;
        }
        player.has_permission(&bentobox.permission_node("mod.noburn")).await
    }

    /// What is left of the damage after the player's `protection.<kind>.N` permission,
    /// which takes N percent off.
    async fn share<G: GameMode, U: PlayerHandle>(bentobox: &BentoBox<G>, player: &U, kind: &str) -> f64 {
        let percent = bentobox.permission_value(player, &format!("protection.{kind}"), 0, 100).await.min(100);
        (100 - percent) as f64 / 100.0
    }

    /// How much of the damage the player's armour takes, from their armour points: a
    /// full set of diamond takes 0.8 of it. The armour is worn a little each time.
    async fn armor_takes<U: PlayerHandle>(player: &U) -> f64 {
        let reduced = player.armor_points() * 0.04;
        player.wear_armor(1).await;
        reduced
    }

    #[allow(clippy::too_many_arguments)]
    async fn rain<G: GameMode, P: Platform>(
        &self,
        settings: &AcidSettings,
        bentobox: &BentoBox<G>,
        platform: &P,
        world: &P::World,
        environment: Environment,
        player: &P::Player,
        now: u64,
    ) {
        let damage = &settings.damage;
        let id = player.id();
        // It is the game world's weather that counts, and only there does it rain.
        let raining = damage.rain > 0.0 && environment == Environment::Normal && world.is_raining();
        if !raining || self.is_safe_from_rain(settings, world, player).await {
            self.wet.lock().unwrap().remove(&id);
            return;
        }
        let known = self.wet.lock().unwrap().get(&id).map(|wet| (wet.burns_at, wet.share));
        let (burns_at, share) = match known {
            Some(known) => known,
            None => {
                let wet = Exposed { burns_at: now + damage.delay * 1000, share: Self::share(bentobox, player, "rain").await };
                let known = (wet.burns_at, wet.share);
                self.wet.lock().unwrap().insert(id, wet);
                known
            }
        };
        if burns_at > now {
            return;
        }
        let _ = platform;
        let protection = damage.rain * Self::armor_takes(player).await;
        let total = (damage.rain - protection).max(0.0) * share;
        Self::apply(world, player, total, &damage.rain_effects, damage.rain_effect_duration).await;
    }

    async fn water<G: GameMode, W: WorldAccess, U: PlayerHandle>(&self, settings: &AcidSettings, bentobox: &BentoBox<G>, world: &W, player: &U, now: u64) {
        let damage = &settings.damage;
        let id = player.id();
        if damage.acid.player <= 0.0 || self.is_safe_from_acid(settings, world, player).await {
            self.burning.lock().unwrap().remove(&id);
            return;
        }
        let known = self.burning.lock().unwrap().get(&id).map(|burn| (burn.burns_at, burn.share));
        let (burns_at, share) = match known {
            Some(known) => known,
            None => {
                let burn = Exposed { burns_at: now + damage.delay * 1000, share: Self::share(bentobox, player, "acid").await };
                let known = (burn.burns_at, burn.share);
                self.burning.lock().unwrap().insert(id, burn);
                known
            }
        };
        if burns_at > now {
            return;
        }
        let protection = damage.acid.player * Self::armor_takes(player).await;
        let total = (damage.acid.player - protection).max(0.0) * share;
        Self::apply(world, player, total, &damage.effects, damage.acid_effect_duration).await;
    }

    /// Gives the effects and takes the health, with the hiss Java AcidIsland makes.
    async fn apply<W: WorldAccess, U: PlayerHandle>(world: &W, player: &U, total: f64, effects: &[String], seconds: u32) {
        for effect in effects.iter().map(|effect| effect_id(effect)).filter(|effect| EFFECTS.contains(&effect.as_str())) {
            player.add_effect(&format!("minecraft:{effect}"), seconds, 1).await;
        }
        if total > 0.0 {
            player.hurt(total as f32).await;
            world.play_sound(player.position(), SOUND, 3.0, 3.0);
        }
    }

    /// True if the acid cannot reach the player: see Java's `isSafeFromAcid`.
    async fn is_safe_from_acid<W: WorldAccess, U: PlayerHandle>(&self, settings: &AcidSettings, world: &W, player: &U) -> bool {
        let feet = block_of(player.position());
        let at_feet = name_at(world, feet);
        let in_acid = is_acid(&at_feet)
            || (at_feet == "minecraft:snow" && settings.damage.snow)
            || name_at(world, BlockPos::new(feet.x, feet.y + 1, feet.z)) == "minecraft:water";
        if !in_acid {
            return true;
        }
        // On a boat. The name is looked at without `minecraft:`, which has a raft in it.
        let afloat = |vehicle: String| {
            let kind = vehicle.rsplit(':').next().unwrap_or_default();
            kind.ends_with("boat") || kind.ends_with("raft")
        };
        if player.vehicle().is_some_and(afloat) {
            return true;
        }
        if settings.damage.protection.full_armor && player.armor().await.iter().all(Option::is_some) {
            return true;
        }
        IMMUNE_EFFECTS.iter().any(|effect| player.has_effect(effect))
    }

    /// True if the rain cannot reach the player: see Java's `isSafeFromRain`.
    async fn is_safe_from_rain<W: WorldAccess, U: PlayerHandle>(&self, settings: &AcidSettings, world: &W, player: &U) -> bool {
        if IMMUNE_EFFECTS.iter().any(|effect| player.has_effect(effect)) {
            return true;
        }
        if settings.damage.protection.helmet {
            let [helmet, ..] = player.armor().await;
            if helmet.is_some_and(|helmet| helmet.contains("helmet")) {
                return true;
            }
        }
        // Under a roof: anything two blocks or more above their feet.
        let feet = block_of(player.position());
        // As Java does, the blocks themselves are looked at. The height map only says
        // where to stop looking, with a block to spare: it is not exact about leaves.
        let top = world.top_block_y(feet.x, feet.z).map_or(SKY, |top| (top + 2).min(SKY));
        (feet.y + 2..top).any(|y| name_at(world, BlockPos::new(feet.x, y, feet.z)) != "minecraft:air")
    }

    /// Burns the mobs in the water and dissolves the items: Java's `AcidTask`.
    async fn burn_creatures<W: WorldAccess>(&self, settings: &AcidSettings, world: &W, environment: Environment, now: u64) {
        let damage = &settings.damage.acid;
        if damage.monster <= 0.0 && damage.animal <= 0.0 && damage.item == 0 {
            return;
        }
        let mut items_in_water = Vec::new();
        for creature in world.creatures() {
            let kind = creature.kind.trim_start_matches("minecraft:");
            if name_at(world, block_of(creature.at)) != "minecraft:water" {
                continue;
            }
            if kind == "item" {
                if damage.item > 0 {
                    items_in_water.push(creature.id);
                    let fell_in = *self.items.lock().unwrap().entry((environment, creature.id)).or_insert(now);
                    if now > fell_in + damage.item * 1000 {
                        world.play_sound(creature.at, SOUND, 3.0, 3.0);
                        world.remove_mob(creature.id);
                    }
                }
                continue;
            }
            if IMMUNE_MOBS.contains(&kind) {
                continue;
            }
            let hurt = match Flag::for_hurting(kind) {
                Some(Flag::HurtMonsters) => damage.monster,
                Some(Flag::HurtAnimals) if kind != "chicken" || settings.damage_chickens => damage.animal,
                _ => 0.0,
            };
            if hurt > 0.0 {
                world.hurt_mob(creature.id, hurt as f32).await;
            }
        }
        // An item that is out of the water again starts afresh.
        self.items.lock().unwrap().retain(|(of, id), _| *of != environment || items_in_water.contains(id));
    }
}
