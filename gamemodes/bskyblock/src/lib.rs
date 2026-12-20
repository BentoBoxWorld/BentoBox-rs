//! BSkyBlock: the classic island in the sky, with a nether and an end of its own.
//!
//! A port of Java BentoBox's BSkyBlock game mode. Its islands are built from the same
//! blueprint and bundle files, which are written to `bskyblock/blueprints` in the plugin's
//! data folder on first run and can be changed there. The messages are Java's locale files.

use bentobox_core::{AddonSet, Env, GameMode, Island, PlatformError, Reloadable, WorldAccess, WorldSettings};
use serde::{Deserialize, Serialize};

/// `bskyblock/config.toml` in the plugin data folder.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, bentobox_core::config::ConfigComments)]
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
                hidden_flags: bentobox_core::flags::HIDDEN.map(String::from).to_vec(),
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
        setup_with(|_| {})
    }

    /// As [`setup`], with a config of one's own.
    fn setup_with(change: impl FnOnce(&mut Config)) -> (Arc<BentoBox<BSkyBlock>>, FakePlatform, FakeWorld, FakeWorld) {
        // Loading writes the config, blueprints and locales: not into the source tree.
        // Each test has a folder of its own, as tests run side by side.
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let number = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let data_dir = std::env::temp_dir().join(format!("bentobox-bskyblock-test-{}-{number}", std::process::id()));
        let mut config = Config::default();
        change(&mut config);
        std::fs::create_dir_all(data_dir.join("bskyblock")).unwrap();
        std::fs::write(data_dir.join("bskyblock/config.toml"), toml::to_string(&config).unwrap()).unwrap();
        let env = Env { data_dir, storage: Arc::new(MemoryStorage::default()), minecraft_version: "26.4".into(), blocks: Default::default() };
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
        // As the file is written: with a comment over the settings.
        let text = bentobox_core::config::to_commented_toml(&Config::default()).unwrap();
        assert!(text.contains("\n# Friendly name for this world."), "{text}");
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
        let env = Env { data_dir: data_dir.clone(), storage: Arc::new(MemoryStorage::default()), minecraft_version: "26.4".into(), blocks: Default::default() };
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

    /// A game with its files in a folder of its own, and an admin standing in the world.
    fn on_disk(test: &str) -> (std::path::PathBuf, Arc<BentoBox<BSkyBlock>>, FakePlatform, FakeWorld, FakePlayer) {
        let data_dir = std::env::temp_dir().join(format!("bentobox-bskyblock-test-{}-{test}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data_dir);
        std::fs::create_dir_all(&data_dir).unwrap();
        let env = Env { data_dir: data_dir.clone(), storage: Arc::new(MemoryStorage::default()), minecraft_version: "26.4".into(), blocks: Default::default() };
        let bentobox = Arc::new(BentoBox::<BSkyBlock>::load(&env).unwrap());
        let world = FakeWorld::default();
        let platform = FakePlatform::with_world(world.clone());
        let admin = platform.join_admin("admin");
        (data_dir, bentobox, platform, world, admin)
    }

    fn admin_run(bentobox: &Arc<BentoBox<BSkyBlock>>, platform: &FakePlatform, admin: &FakePlayer, at: [f64; 3], args: &[&str]) -> String {
        *admin.at.borrow_mut() = Some((WORLD.into(), at));
        block_on(bentobox.command(platform, admin, Root::Admin, args));
        platform.run_ticks();
        bentobox_core::text::to_plain(&admin.last_message())
    }

    /// A blueprint's blocks by where they are from its bedrock, with names brought up to
    /// date and states in order, and what each holds. Air is left out.
    fn laid_out(blueprint: &bentobox_core::Blueprint) -> std::collections::BTreeMap<[i32; 3], (String, Vec<String>, Vec<bentobox_core::ChestItem>)> {
        let bedrock = blueprint.bedrock.expect("a bedrock");
        let mut out = std::collections::BTreeMap::new();
        for (at, block) in blueprint.blocks.iter().chain(&blueprint.attached) {
            let mut spec = bentobox_core::BlockSpec::parse(&block.block_data);
            spec.name = spec.name.replace("minecraft:sign", "minecraft:oak_sign");
            spec.properties.sort();
            let place: [i32; 3] = std::array::from_fn(|i| (at[i] - bedrock[i]) as i32);
            if spec.name == "minecraft:air" {
                out.remove(&place);
            } else {
                out.insert(place, (spec.id(), block.sign_lines.clone(), bentobox_core::Blueprint::items(block).0));
            }
        }
        out
    }

    #[test]
    fn an_island_pasted_copied_and_saved_reads_back_as_it_was() {
        let (data_dir, bentobox, platform, world, admin) = on_disk("copy");
        let folder = data_dir.join("bskyblock/blueprints");
        let run = |at: [f64; 3], args: &[&str]| admin_run(&bentobox, &platform, &admin, at, args);

        // Nothing to paste or save yet, and the commands say so.
        assert_eq!(run([0.5, 100.0, 0.5], &["blueprint", "paste"]), "Copy first!");
        assert_eq!(run([0.5, 100.0, 0.5], &["bp", "copy"]), "Set pos1 and pos2 first!");
        assert_eq!(run([0.5, 100.0, 0.5], &["blueprint", "load", "nothing"]), "Could not load that file!");
        let listed = run([0.5, 100.0, 0.5], &["blueprint", "list"]);
        assert!(admin.heard().contains("These blueprints are available for loading:") && listed == "nether-island", "{}", admin.heard());

        // The shipped island is loaded and pasted as it was copied: signs and all.
        assert_eq!(run([0.5, 100.0, 0.5], &["blueprint", "load", "island"]), "Success!");
        assert_eq!(run([0.5, 100.0, 0.5], &["blueprint", "paste"]), "Success!");
        let signs: Vec<String> = world.signs.borrow().values().map(|lines| lines[0].clone()).collect();
        assert!(signs.contains(&"[spawn_here]".to_string()) && signs.contains(&"[start]".to_string()), "{signs:?}");
        assert_eq!(world.entities.borrow().len(), 1);

        // The paste left the corners around what it built. Copy it from somewhere else:
        // 169 blocks and the place the cow stands.
        assert_eq!(run([40.5, 90.0, -7.5], &["blueprint", "copy"]), "Copied 170 blocks to clipboard");
        assert!(admin.heard().contains("Copying blocks..."), "{}", admin.heard());
        assert_eq!(admin.action_bars.borrow().last().map(|bar| bentobox_core::text::to_plain(bar)), Some("Copied 100%".to_string()));
        assert_eq!(run([40.5, 90.0, -7.5], &["blueprint", "save", "My:Island"]), "Success!");
        let file = std::fs::read(folder.join("my_island.blueprint")).expect("the blueprint was saved under a safe name");
        assert_eq!(file.first(), Some(&b'{'), "Java now saves a blueprint as plain JSON");

        // What was saved is the island that was shipped.
        let shipped = bentobox_core::Blueprint::read(include_bytes!("../blueprints/island.blu")).unwrap();
        let saved = bentobox_core::Blueprint::read(&file).unwrap();
        assert_eq!((saved.name.as_str(), saved.display_name.as_deref()), ("my_island", Some("My:Island")));
        let (was, is) = (laid_out(&shipped), laid_out(&saved));
        assert_eq!(was.len(), 169);
        assert_eq!(is, was);
        let chest = is.values().find(|(block, ..)| block.starts_with("minecraft:chest")).expect("the chest");
        assert!(chest.2.iter().any(|item| item.item == "minecraft:ice" && item.count == 2 && item.slot == 10), "{:?}", chest.2);
        let signs: Vec<&str> = is.values().filter_map(|(_, lines, _)| lines.first().map(String::as_str)).collect();
        assert_eq!(signs, ["[spawn_here]", "[start]"]);
        assert_eq!(saved.attached.len(), 3, "signs and the torch are built last");
        // The cow is where it was, by the bedrock.
        let by_bedrock = |blueprint: &bentobox_core::Blueprint| {
            let (bedrock, (at, mobs)) = (blueprint.bedrock.unwrap(), blueprint.entities[0].clone());
            ([at[0] - bedrock[0], at[1] - bedrock[1], at[2] - bedrock[2]], mobs)
        };
        assert_eq!(by_bedrock(&saved), by_bedrock(&shipped));
        assert_eq!(by_bedrock(&saved).1[0].custom_name.as_deref(), Some("MooMoo"));
        // Both corners are counted, as Java counts them now (the shipped file says 6, 10, 6).
        assert_eq!((saved.x_size, saved.y_size, saved.z_size), (7, 11, 7));

        // Saving over a blueprint, deleting one and renaming one are asked for twice.
        assert!(run([40.5, 90.0, -7.5], &["blueprint", "save", "my:island"]).contains("confirm"), "{}", admin.heard());
        assert_eq!(run([40.5, 90.0, -7.5], &["blueprint", "save", "my:island"]), "Success!");
        assert!(run([0.0; 3], &["blueprint", "rename", "my_island", "Mine"]).contains("confirm"));
        assert!(run([0.0; 3], &["blueprint", "rename", "my_island", "Mine"]).contains("Filename now is mine."), "{}", admin.heard());
        assert!(folder.join("mine.blueprint").is_file() && !folder.join("my_island.blueprint").exists());
        assert_eq!(run([0.0; 3], &["blueprint", "delete", "my_island"]), "my_island does not exist.");
        assert!(run([0.0; 3], &["blueprint", "remove", "mine"]).contains("confirm"));
        assert_eq!(run([0.0; 3], &["blueprint", "remove", "mine"]), "Successfully deleted blueprint mine.");
        assert!(!folder.join("mine.blueprint").exists());
        let _ = std::fs::remove_dir_all(&data_dir);
    }

    #[test]
    fn an_island_is_made_from_a_blueprint_an_admin_built_and_saved() {
        let (data_dir, bentobox, platform, world, admin) = on_disk("design");
        let folder = data_dir.join("bskyblock/blueprints");
        let run = |at: [f64; 3], args: &[&str]| admin_run(&bentobox, &platform, &admin, at, args);

        // The admin builds a small island by hand, far from where islands go.
        let (x, y, z) = (5000, 70, 5000);
        world.loaded.borrow_mut().push((x >> 4, z >> 4));
        let build = |dx: i32, dy: i32, dz: i32, block: &str| block_on(world.set_block(BlockPos::new(x + dx, y + dy, z + dz), block)).unwrap();
        for (dx, dz) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            build(dx, 0, dz, "minecraft:stone");
        }
        build(0, 1, 0, "minecraft:bedrock");
        build(1, 1, 0, "minecraft:barrel[facing=up,open=false]");
        build(0, 1, 1, "minecraft:spawner");
        build(1, 1, 1, "minecraft:oak_sign[rotation=4,waterlogged=false]");
        build(1, 2, 1, "minecraft:water[level=0]");
        let gift = bentobox_core::ChestItem {
            slot: 3,
            item: "minecraft:diamond_pickaxe".into(),
            count: 1,
            enchantments: vec![("minecraft:fortune".into(), 3)],
            name: Some("§6§lOld §r§x§1§2§A§B§3§FFaithful".into()),
            lore: vec!["§7It's seen better days".into()],
            damage: 12,
            ..Default::default()
        };
        block_on(world.fill_container(BlockPos::new(x + 1, y + 1, z), std::slice::from_ref(&gift)));
        world.set_spawner(BlockPos::new(x, y + 1, z + 1), "minecraft:zombie");
        let lines = |text: [&str; 4]| text.map(String::from).to_vec();
        world.set_sign(BlockPos::new(x + 1, y + 1, z + 1), &lines(["[start]", "", "", ""]), &lines(["§2§lMade by", "[name]", "", ""]), (false, true));
        // A blue lamb with a name stands on the stone, a little above the block's floor.
        let lamb = bentobox_core::EntityDetail {
            adult: Some(false),
            color: Some("light_blue".into()),
            glowing: Some(true),
            gravity: Some(true),
            silent: Some(false),
            ..Default::default()
        };
        block_on(world.spawn_entity_with([f64::from(x) + 0.3, f64::from(y) + 2.25, f64::from(z) + 0.7], "minecraft:sheep", Some("§bBaa"), &lamb));

        // No bedrock in the box: it can be copied but not saved.
        let at = |dx: i32, dy: i32, dz: i32| [f64::from(x + dx) + 0.5, f64::from(y + dy), f64::from(z + dz) + 0.5];
        assert_eq!(run(at(0, 0, 0), &["blueprint", "pos1"]), format!("Position 1 set at {x},{y},{z}"));
        assert_eq!(run(at(0, 0, 0), &["blueprint", "pos2"]), "Set a different location - this pos is already set!");
        assert_eq!(run(at(1, 0, 1), &["blueprint", "pos2"]), format!("Position 2 set at {},{y},{}", x + 1, z + 1));
        assert_eq!(run(at(0, 3, 0), &["blueprint", "copy"]), "Copied 4 blocks to clipboard");
        assert_eq!(run(at(0, 3, 0), &["blueprint", "save", "tiny"]), "At least one bedrock block must be in a blueprint!");

        // The whole of it, without the water and without the air.
        assert_eq!(run(at(1, 2, 1), &["blueprint", "pos2"]), format!("Position 2 set at {},{},{}", x + 1, y + 2, z + 1));
        // The origin is the block the admin is looking at.
        assert_eq!(run(at(0, 3, 0), &["blueprint", "origin"]), "Look at block within 20 blocks to set");
        admin.looking_at.set(Some(BlockPos::new(x, y + 1, z)));
        assert_eq!(run(at(0, 3, 0), &["blueprint", "origin"]), "Success!");
        // 8 blocks and the place the lamb stands.
        assert_eq!(run(at(0, 3, 0), &["blueprint", "copy", "nowater"]), "Copied 9 blocks to clipboard");
        // A bundle names the blueprint, so the save makes it one that players can choose.
        let bundle =
            r#"{"uniqueId":"tiny","icon":"STONE","displayName":"Tiny","description":[],"requirePermission":false,"blueprints":{"NORMAL":"tiny"},"slot":9}"#;
        std::fs::write(folder.join("tiny.json"), bundle).unwrap();
        assert_eq!(run(at(0, 3, 0), &["blueprint", "save", "tiny"]), "Success!");
        let saved = bentobox_core::Blueprint::read(&std::fs::read(folder.join("tiny.blueprint")).unwrap()).unwrap();
        // Places are measured from the block the admin looked at: the bedrock.
        assert_eq!(saved.bedrock, Some([0.0, 0.0, 0.0]));
        // The lamb is saved the way Java BentoBox writes one.
        let file = String::from_utf8(std::fs::read(folder.join("tiny.blueprint")).unwrap()).unwrap();
        for part in [
            r#""type":"SHEEP""#,
            r#""customName":"§bBaa""#,
            r#""adult":false"#,
            r#""color":"LIGHT_BLUE""#,
            r#""glowing":true"#,
            r#""gravity":true"#,
            r#""y":0.25"#,
        ] {
            assert!(file.contains(part), "{part} in {file}");
        }
        assert!(file.contains("§2§lMade by") && file.contains("Damage: 12"), "{file}");
        assert_eq!((saved.blocks.len(), saved.attached.len()), (8, 1));

        // A player makes an island from it.
        let alice = platform.join("alice");
        block_on(bentobox.command(&platform, &alice, Root::Player, &["create", "tiny"]));
        platform.run_ticks();
        assert_eq!(bentobox_core::text::to_plain(&alice.last_message()), "Done! Your island is ready and waiting for you!");
        let center = bentobox.own_island(&PlayerHandle::id(&alice)).unwrap().center;
        let block = |dx: i32, dy: i32, dz: i32| world.get_block(BlockPos::new(center.x + dx, center.y + dy, center.z + dz));
        assert_eq!(block(0, 0, 0), "minecraft:bedrock");
        assert_eq!(block(1, -1, 1), "minecraft:stone");
        assert_eq!(block(1, 0, 0), "minecraft:barrel[facing=up,open=false]");
        assert_eq!(block(1, 0, 1), "minecraft:oak_sign[rotation=4,waterlogged=false]");
        assert_eq!(block(1, 1, 1), "minecraft:air", "the water was left out");
        let here = |dx: i32, dy: i32, dz: i32| BlockPos::new(center.x + dx, center.y + dy, center.z + dz);
        assert_eq!(world.containers.borrow().get(&here(1, 0, 0)), Some(&vec![gift]));
        assert_eq!(world.spawners.borrow().get(&here(0, 0, 1)).map(String::as_str), Some("minecraft:zombie"));
        // The welcome sign has the game mode's text on the front and the owner on the back.
        assert_eq!(world.signs.borrow().get(&here(1, 0, 1)).map(|lines| bentobox_core::text::to_plain(&lines[2])), Some("alice".to_string()));
        assert_eq!(world.sign_backs.borrow().get(&here(1, 0, 1)), Some(&(lines(["§2§lMade by", "alice", "", ""]), (false, true))));
        // The lamb is on the new island as it was on the old: in the middle of its block.
        let entities = world.entities.borrow();
        let (n, (spot, kind, name)) = entities.iter().enumerate().next_back().unwrap();
        assert_eq!((kind.as_str(), name.as_deref()), ("minecraft:sheep", Some("§bBaa")));
        assert_eq!(*spot, [f64::from(center.x) + 0.5, f64::from(center.y) + 1.25, f64::from(center.z) + 0.5]);
        assert_eq!(world.entity_details.borrow().get(&n), Some(&lamb));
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
    fn a_home_set_in_the_nether_is_gone_back_to() {
        let (bentobox, platform, _, _nether) = setup();
        let alice = platform.join("alice");
        run(&bentobox, &platform, &alice, &["create", "default"]);
        let overworld = alice.at.borrow().clone();
        assert!(bentobox.use_portal(&platform, &alice, "minecraft:nether_portal"));
        platform.run_ticks();
        let there = alice.at.borrow().clone().unwrap();
        assert_eq!(there.0, NETHER);

        // A home in the nether is asked about first, as in Java BentoBox.
        alice.messages.borrow_mut().clear();
        run(&bentobox, &platform, &alice, &["sethome"]);
        let heard = bentobox_core::text::to_plain(&alice.heard());
        assert!(heard.contains("Are you sure you want to set your home in the Nether?"), "{heard}");
        let island = || bentobox.own_island(&PlayerHandle::id(&alice)).unwrap();
        assert!(island().homes.is_empty());
        run(&bentobox, &platform, &alice, &["sethome"]);
        assert_eq!(island().homes.get(""), Some(&there.1));
        assert_eq!(island().home_environment(""), bentobox_core::Environment::Nether);

        // Out through the portal, which leads to where the island starts and not to a
        // home in another world; then `go` takes them to the home, in the nether.
        assert!(bentobox.use_portal(&platform, &alice, "minecraft:nether_portal"));
        platform.run_ticks();
        assert_eq!(*alice.at.borrow(), overworld);
        run(&bentobox, &platform, &alice, &["go"]);
        assert_eq!(*alice.at.borrow(), Some(there));
        // A player who dies in the overworld is not sent to coordinates meant for the nether.
        let respawn = bentobox.respawn_point(WORLD, &PlayerHandle::id(&alice)).unwrap();
        assert_eq!(Some(respawn), overworld);
    }

    #[test]
    fn pvp_is_set_apart_for_the_nether_and_the_end() {
        let (bentobox, platform, _, _nether) = setup();
        let alice = platform.join("alice");
        run(&bentobox, &platform, &alice, &["create", "default"]);
        let mut island = bentobox.own_island(&PlayerHandle::id(&alice)).unwrap();
        let bob = PlayerHandle::id(&platform.join("bob"));
        let hurt = |world: &str| block_on(bentobox.check_hurt(world, island.center, &bob, "en-US", &async |_| false, "minecraft:player"));
        assert!(bentobox_core::text::to_plain(&hurt(NETHER).unwrap_err()).contains("PVP disabled in the Nether"));
        assert!(bentobox_core::text::to_plain(&hurt("bskyblock_world_the_end").unwrap_err()).contains("PVP disabled in the End"));

        // Turned on for the nether, it is still off in the overworld and the end.
        island.flags.insert("PVP_NETHER".into(), bentobox_core::flags::ON);
        bentobox.islands.lock().unwrap().save(island.clone()).unwrap();
        assert_eq!(hurt(NETHER), Ok(()));
        assert!(hurt(WORLD).is_err() && hurt("bskyblock_world_the_end").is_err());

        // Both are in the settings panel of a game mode with islands in those worlds.
        run(&bentobox, &platform, &alice, &["settings"]);
        let shown = || platform.panels.borrow()[&PlayerHandle::id(&alice)].clone();
        let tab = shown().items.iter().find(|item| item.id == "tab:SETTING").unwrap().slot;
        assert!(bentobox.panel_click(&platform, &PlayerHandle::id(&alice), tab, Click::Left));
        platform.run_ticks();
        let nether_pvp = shown().items.into_iter().find(|item| item.id == "PVP_NETHER").expect("nether PVP is listed");
        assert_eq!((nether_pvp.icon.as_str(), bentobox_core::text::to_plain(&nether_pvp.name)), ("minecraft:iron_axe", "Nether PVP".to_string()));
        assert!(shown().items.iter().any(|item| item.id == "PVP_END" && item.icon == "minecraft:end_crystal"));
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
        let check = |player: &FakePlayer| {
            block_on(bentobox.check(NETHER, island.center, &PlayerHandle::id(player), "en-US", &async |_| false, bentobox_core::Flag::BreakBlocks))
        };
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

    #[test]
    fn a_nether_without_islands_is_one_all_players_share() {
        let (bentobox, platform, _, nether) = setup_with(|config| config.world.nether_islands = false);
        let alice = platform.join("alice");
        run(&bentobox, &platform, &alice, &["create", "default"]);
        let home = alice.at.borrow().clone();
        // Lava where it would look first, and firm ground a little further on.
        nether
            .blocks
            .borrow_mut()
            .extend([(BlockPos::new(9, 40, 9), "minecraft:lava".to_string()), (BlockPos::new(6, 70, 9), "minecraft:netherrack".to_string())]);
        let blocks = nether.blocks.borrow().len();

        assert!(bentobox.use_portal(&platform, &alice, "minecraft:nether_portal"));
        platform.run_ticks();
        assert_eq!(*alice.at.borrow(), Some((NETHER.to_string(), [6.5, 71.0, 9.5])));
        assert_eq!(nether.blocks.borrow().len(), blocks, "no island is built there");
        // Protection has no say there, and those who die there go home.
        assert!(!bentobox.game_mode.settings().has_world(NETHER) && bentobox.game_mode.settings().owns_world(NETHER));
        assert_eq!(bentobox.respawn_point(NETHER, &PlayerHandle::id(&alice)).map(|(world, _)| world), home.as_ref().map(|(world, _)| world.clone()));
        // Any portal there leads home.
        assert!(bentobox.use_portal(&platform, &alice, "minecraft:nether_portal"));
        platform.run_ticks();
        assert_eq!(*alice.at.borrow(), home);
    }

    #[test]
    fn a_portal_to_a_world_the_game_mode_does_not_have_goes_nowhere() {
        let (bentobox, platform, ..) = setup_with(|config| config.world.nether_generate = false);
        let alice = platform.join("alice");
        run(&bentobox, &platform, &alice, &["create", "default"]);
        let home = alice.at.borrow().clone();
        assert!(bentobox.use_portal(&platform, &alice, "minecraft:nether_portal"), "the server must not use it either");
        platform.run_ticks();
        assert_eq!(*alice.at.borrow(), home);
    }
}
