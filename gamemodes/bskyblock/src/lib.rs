//! BSkyBlock: the classic island in the sky, with a nether and an end of its own.
//!
//! A port of Java BentoBox's BSkyBlock game mode. Its islands are built from the same
//! blueprint and bundle files, which are written to `bskyblock/blueprints` in the plugin's
//! data folder on first run and can be changed there. The messages are Java's locale files.

use bentobox_core::{AddonSet, Env, GameMode, Island, PlatformError, Reloadable, WorldAccess, WorldSettings};
use serde::{Deserialize, Serialize};

/// `bskyblock/config.toml` in the plugin data folder.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Config {
    pub world: WorldSettings,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            world: WorldSettings {
                friendly_name: "BSkyBlock".into(),
                world_name: "bskyblock_world".into(),
                distance_between_islands: 400,
                protection_range: 50,
                start_x: 0,
                start_z: 0,
                island_height: 80,
                player_command_aliases: ["island", "is", "skyblock", "sb"].map(String::from).to_vec(),
                admin_command_aliases: ["bsbadmin", "bsb", "skyblockadmin", "sbadmin", "sba"].map(String::from).to_vec(),
                max_team_size: 4,
                max_homes: 1,
                nether_generate: true,
                nether_islands: true,
                end_generate: true,
                end_islands: true,
                default_game_mode: "SURVIVAL".into(),
                ..Default::default()
            },
        }
    }
}

static LOCALES: include_dir::Dir<'_> = include_dir::include_dir!("$CARGO_MANIFEST_DIR/locales");
static BLUEPRINTS: include_dir::Dir<'_> = include_dir::include_dir!("$CARGO_MANIFEST_DIR/blueprints");

/// The game mode, with no addons.
pub type BSkyBlock = BSkyBlockWith<()>;

/// The game mode with the addons `A`.
pub struct BSkyBlockWith<A: AddonSet> {
    /// The addons are the framework's to keep: this only names their types.
    addons: std::marker::PhantomData<fn() -> A>,
    config: Reloadable<Config>,
}

impl<A: AddonSet> BSkyBlockWith<A> {
    fn read(env: &Env) -> Result<Config, String> {
        bentobox_core::gamemode::load_config(&env.data_dir.join("bskyblock").join("config.toml"))
    }

    pub fn new(config: Config) -> Self {
        Self { addons: std::marker::PhantomData, config: Reloadable::new(config) }
    }
}

impl<A: AddonSet> GameMode for BSkyBlockWith<A> {
    type Addons = A;

    const NAME: &'static str = "BSkyBlock";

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
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use bentobox_core::PlayerHandle;
    use bentobox_core::testing::{FakePlatform, FakePlayer, FakeWorld, block_on};
    use bentobox_core::{BentoBox, BlockPos, Click, MemoryStorage, Root};

    use super::*;

    const WORLD: &str = "bskyblock_world";
    const NETHER: &str = "bskyblock_world_nether";

    fn setup() -> (Arc<BentoBox<BSkyBlock>>, FakePlatform, FakeWorld, FakeWorld) {
        let env = Env { data_dir: "unused".into(), storage: Arc::new(MemoryStorage::default()), minecraft_version: "26.4".into() };
        let bentobox = Arc::new(BentoBox::<BSkyBlock>::load(&env).unwrap());
        let (world, nether) = (FakeWorld::default(), FakeWorld::default());
        let platform = FakePlatform::with_world(world.clone());
        platform.worlds.borrow_mut().insert(NETHER.into(), nether.clone());
        (bentobox, platform, world, nether)
    }

    fn run(bentobox: &Arc<BentoBox<BSkyBlock>>, platform: &FakePlatform, player: &FakePlayer, args: &[&str]) -> String {
        block_on(bentobox.command(platform, player, Root::Player, args));
        platform.run_ticks();
        bentobox_core::text::to_plain(&player.last_message())
    }

    #[test]
    fn default_config_survives_a_toml_round_trip() {
        let text = toml::to_string_pretty(&Config::default()).unwrap();
        assert_eq!(toml::from_str::<Config>(&text).unwrap(), Config::default());
    }

    #[test]
    fn the_shipped_blueprints_and_bundles_all_load() {
        let (bentobox, ..) = setup();
        assert_eq!(bentobox.blueprints.warnings, Vec::<String>::new());
        let bundles: Vec<&str> = bentobox.blueprints.bundles().iter().map(|bundle| bundle.unique_id.as_str()).collect();
        assert_eq!(bundles, ["default", "double_island", "harder_island", "classic-island"]);
        for bundle in bundles {
            for environment in bentobox_core::Environment::ALL {
                assert!(bentobox.blueprints.blueprint(bundle, environment).is_some(), "{bundle} has a blueprint for {environment:?}");
            }
        }
    }

    #[test]
    fn the_default_bundle_builds_an_island_with_its_chest_sign_and_cow() {
        let (bentobox, platform, world, _) = setup();
        let alice = platform.join("alice");
        assert_eq!(run(&bentobox, &platform, &alice, &["create", "nothing"]), "That blueprint has not been loaded yet.");
        assert_eq!(run(&bentobox, &platform, &alice, &["create", "default"]), "Done! Your island is ready and waiting for you!");

        // The middle of the world is left alone: the end's dragon lives there.
        let island = bentobox.own_island(&PlayerHandle::id(&alice)).unwrap();
        let (x, z) = (island.center.x, island.center.z);
        assert_eq!((x, island.center.y, z), (0, 80, 800));
        // The blueprint's bedrock is the island's centre.
        let block = |x, y, z| world.blocks.borrow().get(&BlockPos::new(x, y, z)).cloned().unwrap_or_default();
        assert_eq!(block(x, 80, z), "minecraft:bedrock");
        assert!(world.blocks.borrow().len() > 150, "the whole island is there");
        // Blocks keep their state, and old names are brought up to date.
        assert!(world.blocks.borrow().values().any(|b| b.starts_with("minecraft:chest[facing=south")));
        assert!(world.blocks.borrow().values().any(|b| b.starts_with("minecraft:oak_sign[rotation=8")));
        // The chest has its starting items, each in its slot.
        let chests = world.containers.borrow();
        let items = chests.values().next().expect("a chest was filled");
        assert!(items.iter().any(|item| item.item == "minecraft:lava_bucket" && item.slot == 0));
        assert!(items.iter().any(|item| item.item == "minecraft:sugar_cane"));
        // The welcome sign carries the game mode's text and the owner's name.
        let signs = world.signs.borrow();
        let sign: Vec<String> = signs.values().next().expect("a sign was written").iter().map(|line| bentobox_core::text::to_plain(line)).collect();
        assert_eq!(sign, ["BSkyBlock", "Welcome!", "alice", "Do not fall! <3"]);
        assert_eq!(signs.len(), 1, "the spawn sign is not built");
        assert_eq!(*world.entities.borrow(), [([1.5, 85.0, 799.5], "minecraft:cow".to_string(), Some("MooMoo".to_string()))]);

        // The player arrives where the spawn sign was.
        let spawn = island.spawn_points.get("NORMAL").copied().expect("the blueprint has a spawn sign");
        assert_eq!(*alice.at.borrow(), Some((WORLD.to_string(), spawn)));
        assert_eq!(block(spawn[0].floor() as i32, spawn[1] as i32, spawn[2].floor() as i32), "minecraft:air");
        assert_eq!((island.bundle.as_deref(), island.built_in.as_slice()), (Some("default"), ["NORMAL".to_string()].as_slice()));
        assert_eq!(run(&bentobox, &platform, &alice, &["create"]), "You already have an island!");
    }

    #[test]
    fn reload_reads_the_config_the_locales_and_the_blueprints_again() {
        let data_dir = std::env::temp_dir().join(format!("bentobox-bskyblock-test-{}-reload", std::process::id()));
        let _ = std::fs::remove_dir_all(&data_dir);
        std::fs::create_dir_all(&data_dir).unwrap();
        let env = Env { data_dir: data_dir.clone(), storage: Arc::new(MemoryStorage::default()), minecraft_version: "26.4".into() };
        let bentobox = Arc::new(BentoBox::<BSkyBlock>::load(&env).unwrap());
        let platform = FakePlatform::with_world(FakeWorld::default());
        let admin = platform.join_admin("admin");
        assert_eq!((bentobox.game_mode.settings().max_homes, bentobox.blueprints.bundles().len()), (1, 4));

        // An admin edits the config and a locale file and takes a bundle away.
        let config = data_dir.join("bskyblock/config.toml");
        let text = std::fs::read_to_string(&config).unwrap();
        assert!(text.contains("max-homes = 1"), "{text}");
        std::fs::write(&config, text.replace("max-homes = 1", "max-homes = 5")).unwrap();
        let locale = data_dir.join("locales/BSkyBlock/en-US.yml");
        let text = std::fs::read_to_string(&locale).unwrap();
        std::fs::write(&locale, text.replace("Welcome!", "Hello there")).unwrap();
        std::fs::remove_file(data_dir.join("bskyblock/blueprints/harder_island.json")).unwrap();

        block_on(bentobox.command(&platform, &admin, Root::Admin, &["reload"]));
        let heard = bentobox_core::text::to_plain(&admin.heard());
        assert!(heard.contains("Settings reloaded") && heard.contains("Languages reloaded"), "{heard}");
        assert_eq!((bentobox.game_mode.settings().max_homes, bentobox.blueprints.bundles().len()), (5, 3));
        assert_eq!(bentobox.tr("en-US", "bskyblock.sign.line1", &[]), "Hello there");

        // A file with a mistake is reported, and what was loaded stays.
        std::fs::write(&config, "[world\nmax-homes = ").unwrap();
        block_on(bentobox.command(&platform, &admin, Root::Admin, &["reload"]));
        assert!(bentobox_core::text::to_plain(&admin.last_message()).contains("config.toml"), "{}", admin.last_message());
        assert_eq!(bentobox.game_mode.settings().max_homes, 5);
        let _ = std::fs::remove_dir_all(&data_dir);
    }

    #[test]
    fn a_new_player_picks_a_bundle_from_a_panel() {
        let (bentobox, platform, world, _) = setup();
        let alice = platform.join("alice");
        run(&bentobox, &platform, &alice, &[]);
        assert!(world.blocks.borrow().is_empty(), "nothing is built before the player has chosen");
        let panel = platform.panels.borrow().get(&PlayerHandle::id(&alice)).cloned().expect("the panel is open");
        let names: Vec<String> =
            panel.items.iter().filter(|item| item.id.starts_with("bundle:")).map(|item| bentobox_core::text::to_plain(&item.name)).collect();
        assert_eq!(names, ["The Original SkyBlock", "Double Island", "Harder Island", "Classic L Island"]);
        let harder = panel.items.iter().find(|item| item.id == "bundle:harder_island").unwrap();
        assert!(bentobox.panel_click(&platform, &PlayerHandle::id(&alice), harder.slot, Click::Left));
        platform.run_ticks();
        assert_eq!(bentobox.own_island(&PlayerHandle::id(&alice)).unwrap().bundle.as_deref(), Some("harder_island"));
        assert!(world.blocks.borrow().values().any(|b| b == "minecraft:snow_block" || b.starts_with("minecraft:ice") || b.starts_with("minecraft:snow")));
    }

    #[test]
    fn a_nether_portal_leads_to_the_islands_nether_and_back() {
        let (bentobox, platform, _, nether) = setup();
        let alice = platform.join("alice");
        run(&bentobox, &platform, &alice, &["create", "default"]);
        let home = alice.at.borrow().clone();

        // The nether part is built the first time someone goes there.
        assert!(nether.blocks.borrow().is_empty());
        assert!(bentobox.use_portal(&platform, &alice, "minecraft:nether_portal"));
        platform.run_ticks();
        let island = bentobox.own_island(&PlayerHandle::id(&alice)).unwrap();
        let spawn = island.spawn_points.get("NETHER").copied().expect("the nether blueprint has a spawn sign");
        assert_eq!(*alice.at.borrow(), Some((NETHER.to_string(), spawn)));
        assert_eq!(nether.blocks.borrow().get(&island.center).map(String::as_str), Some("minecraft:bedrock"));
        assert_eq!(nether.spawners.borrow().len(), 3);
        assert!(nether.spawners.borrow().values().any(|mob| mob == "minecraft:blaze"));
        assert!(nether.entities.borrow().iter().any(|(_, mob, _)| mob == "minecraft:zombified_piglin"));
        let mobs = nether.entities.borrow().len();

        // The island is the same one there: its owner may build, a stranger may not.
        let bob = platform.join("bob");
        let check = |player: &FakePlayer| bentobox.check(NETHER, island.center, &PlayerHandle::id(player), "en-US", false, bentobox_core::Flag::BreakBlocks);
        assert_eq!(check(&alice), Ok(()));
        assert!(check(&bob).is_err());

        // Back through the portal, and in again: nothing is built twice.
        assert!(bentobox.use_portal(&platform, &alice, "minecraft:nether_portal"));
        platform.run_ticks();
        assert_eq!(*alice.at.borrow(), home);
        assert!(bentobox.use_portal(&platform, &alice, "minecraft:nether_portal"));
        platform.run_ticks();
        assert_eq!(nether.entities.borrow().len(), mobs);

        // Other worlds' portals are none of the game mode's business.
        *bob.at.borrow_mut() = Some(("world".into(), [0.0, 64.0, 0.0]));
        assert!(!bentobox.use_portal(&platform, &bob, "minecraft:nether_portal"));
    }
}
