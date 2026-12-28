//! AcidIsland: an island in a sea of acid.
//!
//! A port of Java BentoBox's AcidIsland game mode. The game world is a sea; its water
//! burns players, mobs and dropped items, and so can the rain. Islands are built from
//! Java's blueprint and bundle files, written to `acidisland/blueprints` in the plugin's
//! data folder on first run. The messages are Java's locale files.

use std::sync::Arc;

use bentobox_core::{AddonSet, BentoBox, Env, GameMode, Island, Platform, PlatformError, Reloadable, WorldAccess, WorldSettings};
use serde::{Deserialize, Serialize};

mod acid;

pub use acid::{AcidDamage, AcidSettings, Protection, WaterDamage};

/// `acidisland/config.toml` in the plugin data folder.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, bentobox_core::config::ConfigComments)]
#[serde(default, rename_all = "kebab-case")]
pub struct Config {
    pub acid: AcidSettings,
    pub world: WorldSettings,
}

/// What Java AcidIsland's config lets players do between islands, where there are
/// shipwrecks and ocean ruins to find, on top of what every game mode allows there.
const ALLOWED_AT_SEA: [&str; 26] = [
    "HURT_ANIMALS",
    "HURT_VILLAGERS",
    "CONTAINER",
    "FURNACE",
    "BREWING",
    "ITEM_FRAME",
    "LECTERN",
    "JUKEBOX",
    "COMPOSTER",
    "HIVE",
    "FLOWER_POT",
    "ANVIL",
    "CRAFTING",
    "ENCHANTING",
    "GRINDSTONE",
    "LOOM",
    "DOOR",
    "GATE",
    "TRAPDOOR",
    "LEVER",
    "BUTTON",
    "NOTE_BLOCK",
    "BELL_RINGING",
    "TRADING",
    "FLINT_AND_STEEL",
    "TNT_PRIMING",
];

impl Default for Config {
    fn default() -> Self {
        Self {
            acid: AcidSettings::default(),
            world: WorldSettings {
                friendly_name: "AcidIsland".into(),
                world_name: "acidisland_world".into(),
                distance_between_islands: 64,
                protection_range: 50,
                start_x: 0,
                start_z: 0,
                island_height: 60,
                player_command_aliases: ["ai", "acidisland"].map(String::from).to_vec(),
                admin_command_aliases: ["acid"].map(String::from).to_vec(),
                max_team_size: 4,
                max_homes: 1,
                remove_mobs_whitelist: ["enderman", "zombie_villager", "wither", "zombified_piglin"].map(String::from).to_vec(),
                geo_limit_settings: Vec::new(),
                hidden_flags: bentobox_core::flags::HIDDEN.map(String::from).to_vec(),
                flags: {
                    let mut flags = bentobox_core::flags::world_defaults();
                    flags.extend(ALLOWED_AT_SEA.map(|flag| (flag.to_string(), true)));
                    flags
                },
                nether_generate: true,
                nether_islands: true,
                end_generate: true,
                end_islands: true,
                default_game_mode: "SURVIVAL".into(),
                sea_height: 64,
                water_block: "WATER".into(),
                ocean_floor: true,
                nether_sea_height: 54,
                nether_water_block: "WATER".into(),
                end_sea_height: 54,
                end_water_block: "WATER".into(),
                default_biome: "minecraft:sulfur_caves".into(),
                default_nether_biome: "minecraft:nether_wastes".into(),
                default_end_biome: "minecraft:the_end".into(),
                sulfur_vent_chance: 10,
                ..Default::default()
            },
        }
    }
}

static LOCALES: bentobox_embed::Folder = bentobox_embed::embed!("locales");
static BLUEPRINTS: bentobox_embed::Folder = bentobox_embed::embed!("blueprints");

/// The game mode, with no addons.
pub type AcidIsland = AcidIslandWith<()>;

/// The game mode with the addons `A`.
pub struct AcidIslandWith<A: AddonSet> {
    /// The addons are the framework's to keep: this only names their types.
    addons: std::marker::PhantomData<fn() -> A>,
    config: Reloadable<Config>,
    acid: acid::Acid,
}

impl<A: AddonSet> AcidIslandWith<A> {
    fn read(env: &Env) -> Result<Config, String> {
        bentobox_core::gamemode::load_config(&env.data_dir.join("acidisland").join("config.toml"))
    }

    pub fn new(config: Config) -> Self {
        Self { addons: std::marker::PhantomData, config: Reloadable::new(config), acid: acid::Acid::default() }
    }
}

impl<A: AddonSet> GameMode for AcidIslandWith<A> {
    type Addons = A;

    const NAME: &'static str = "AcidIsland";

    fn settings(&self) -> &WorldSettings {
        &self.config.world
    }

    fn load(env: &Env) -> Result<Self, String> {
        Ok(Self::new(Self::read(env)?))
    }

    fn reload(&self, env: &Env) -> Result<(), String> {
        self.config.set(Self::read(env)?);
        Ok(())
    }

    fn water_unsafe(&self) -> bool {
        true
    }

    /// Islands come from blueprints. This is what is built if every blueprint has been
    /// taken away: one block to stand on.
    async fn create_island<W: WorldAccess>(&self, world: &W, island: &Island) -> Result<(), PlatformError> {
        world.set_block(island.center, "minecraft:bedrock").await
    }

    fn blueprints(&self) -> Vec<(&'static str, &'static [u8])> {
        BLUEPRINTS.files().filter_map(|file| Some((file.path().file_name()?.to_str()?, file.contents()))).collect()
    }

    fn locales(&self) -> Vec<(&'static str, &'static str)> {
        let files = LOCALES.files().filter(|f| f.path().extension().is_some_and(|e| e == "yml"));
        files.filter_map(|f| Some((f.path().file_stem()?.to_str()?, f.contents_utf8()?))).collect()
    }

    fn permissions(&self) -> Vec<(&'static str, &'static str, bool)> {
        vec![("mod.noburn", "are not burned by acid, unless they are operators", false)]
    }

    /// Lava running down into the acid sea makes no stone, as in Java AcidIsland: the
    /// sea could otherwise be paved over. Only in the overworld, and only while the acid
    /// hurts.
    fn refuses_block_forming(&self, world: &str, replaced: &str, above: &str) -> Option<&'static str> {
        let acid = self.config.acid.damage.acid.player > 0.0 && world == self.config.world.world_name;
        (acid && replaced == "minecraft:water" && above == "minecraft:lava").then_some("minecraft:entity.creeper.primed")
    }

    async fn every_second<P: Platform>(&self, bentobox: &Arc<BentoBox<Self>>, platform: &P) {
        self.acid.burn(&self.config.acid, bentobox, platform).await;
    }
}

#[cfg(test)]
mod tests;
