use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use bentobox_core::testing::{FakePlatform, FakePlayer, FakeWorld, block_on};
use bentobox_core::{BentoBox, BlockPos, Environment, MemoryStorage, MobSpec, PlayerHandle, Root, Sea};

use super::*;

const WORLD: &str = "acidisland_world";
const NETHER: &str = "acidisland_world_nether";
const END: &str = "acidisland_world_the_end";

struct Game {
    bentobox: Arc<BentoBox<AcidIsland>>,
    platform: FakePlatform,
    world: FakeWorld,
    nether: FakeWorld,
    data_dir: std::path::PathBuf,
}

impl Drop for Game {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.data_dir);
    }
}

/// A server with the game mode on it, with this in its config file. Empty for the
/// defaults.
fn setup(config: &str) -> Game {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let data_dir = std::env::temp_dir().join(format!("bentobox-acidisland-test-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    let _ = std::fs::remove_dir_all(&data_dir);
    if !config.is_empty() {
        std::fs::create_dir_all(data_dir.join("acidisland")).unwrap();
        std::fs::write(data_dir.join("acidisland/config.toml"), config).unwrap();
    }
    let env = Env { data_dir: data_dir.clone(), storage: Arc::new(MemoryStorage::default()), minecraft_version: "26.4".into(), blocks: Default::default() };
    let bentobox = Arc::new(BentoBox::<AcidIsland>::load(&env).unwrap());
    let (world, nether) = (FakeWorld::default(), FakeWorld::default());
    let platform = FakePlatform::with_world(FakeWorld::default());
    for (name, of) in [(WORLD, world.clone()), (NETHER, nether.clone()), (END, FakeWorld::default())] {
        platform.worlds.borrow_mut().insert(name.into(), of);
    }
    Game { bentobox, platform, world, nether, data_dir }
}

impl Game {
    /// Plays this many seconds of acid.
    fn seconds(&self, seconds: u32) {
        for _ in 0..seconds {
            self.platform.advance(1000);
            block_on(self.bentobox.game_mode.every_second(&self.bentobox, &self.platform));
        }
    }

    /// A player standing in a pool of water in the game world.
    fn swimmer(&self, name: &'static str) -> FakePlayer {
        let player = self.platform.join(name);
        self.put(&player, WORLD, [5.5, 63.0, 5.5]);
        self.world.blocks.borrow_mut().insert(BlockPos::new(5, 63, 5), "minecraft:water[level=0]".into());
        player
    }

    fn put(&self, player: &FakePlayer, world: &str, at: [f64; 3]) {
        *player.at.borrow_mut() = Some((world.to_string(), at));
    }

    fn run(&self, player: &FakePlayer, args: &[&str]) -> String {
        block_on(self.bentobox.command(&self.platform, player, Root::Player, args));
        self.platform.run_ticks();
        bentobox_core::text::to_plain(&player.last_message())
    }
}

/// What three seconds in the acid cost: the two of the delay and one burn.
fn burned(game: &Game, player: &FakePlayer) -> f32 {
    game.seconds(3);
    player.hurt.get()
}

#[test]
fn the_defaults_are_javas_and_survive_a_toml_round_trip() {
    let config = Config::default();
    let text = toml::to_string_pretty(&config).unwrap();
    assert_eq!(toml::from_str::<Config>(&text).unwrap(), config);
    // The keys are laid out as Java's config is.
    for key in ["[acid]", "damage-op = true", "damage-chickens = false", "[acid.damage]", "rain = 1.0", "delay = 2", "[acid.damage.acid]", "player = 10.0"] {
        assert!(text.contains(key), "{key} is in:\n{text}");
    }
    for key in ["[acid.damage.protection]", "full-armor = false", "sea-height = 64", "ocean-floor = true", "nether-sea-height = 54", "island-height = 60"] {
        assert!(text.contains(key), "{key} is in:\n{text}");
    }
    assert_eq!(config.acid.damage.effects, ["CONFUSION", "BLINDNESS"]);
    assert_eq!((config.acid.damage.acid.monster, config.acid.damage.acid.animal, config.acid.damage.acid.item), (5.0, 5.0, 0));
}

#[test]
fn the_world_is_a_sea_with_javas_commands() {
    let game = setup("");
    let settings = game.bentobox.game_mode.settings();
    assert_eq!((settings.friendly_name.as_str(), settings.world_name.as_str()), ("AcidIsland", WORLD));
    assert_eq!((settings.distance_between_islands, settings.protection_range, settings.island_height), (64, 50, 60));
    assert_eq!(
        (settings.player_command_aliases.as_slice(), settings.admin_command_aliases.as_slice()),
        (&["ai".to_string(), "acidisland".to_string()][..], &["acid".to_string()][..])
    );
    assert_eq!(
        settings.sea(Environment::Normal),
        Some(Sea { height: 64, block: "minecraft:water".into(), floor: true, biome: "minecraft:sulfur_caves".into(), vent_chance: 10 })
    );
    assert_eq!(
        settings.sea(Environment::Nether),
        Some(Sea { height: 54, block: "minecraft:water".into(), floor: true, biome: "minecraft:nether_wastes".into(), vent_chance: 0 })
    );
    assert_eq!(settings.sea(Environment::TheEnd).map(|sea| sea.height), Some(54));
    assert_eq!((settings.world_for(Environment::Nether).as_deref(), settings.world_for(Environment::TheEnd).as_deref()), (Some(NETHER), Some(END)));
    assert!(game.bentobox.extra_permissions().iter().any(|(node, ..)| *node == "mod.noburn"));
}

#[test]
fn a_config_file_changes_the_acid_and_the_sea() {
    let game =
        setup("[acid]\ndamage-op = false\n[acid.damage]\ndelay = 0\n[acid.damage.acid]\nplayer = 4.0\n[world]\nsea-height = 0\nwater-block = \"LAVA\"\n");
    let settings = game.bentobox.game_mode.settings();
    assert_eq!(settings.sea(Environment::Normal), None, "a sea of no height is no sea");
    assert_eq!(settings.sea(Environment::Nether).map(|sea| sea.height), Some(54), "what is not in the file keeps its default");
    let alice = game.swimmer("alice");
    game.seconds(1);
    assert_eq!(alice.hurt.get(), 4.0, "with no delay it burns at once");
}

#[test]
fn the_shipped_blueprints_and_bundles_all_load() {
    let game = setup("");
    assert_eq!(game.bentobox.blueprints.warnings, Vec::<String>::new());
    let mut bundles: Vec<&str> = game.bentobox.blueprints.bundles().iter().map(|bundle| bundle.unique_id.as_str()).collect();
    bundles.sort_unstable();
    assert_eq!(bundles, ["cherry_grove", "default", "desert_temple", "sulfur_spring"]);
    for bundle in bundles {
        assert!(game.bentobox.blueprints.blueprint(bundle, Environment::Normal).is_some(), "{bundle} has an overworld blueprint");
    }
}

#[test]
fn an_island_is_built_at_javas_height_and_its_owner_arrives_dry() {
    let game = setup("");
    let alice = game.platform.join("alice");
    assert_eq!(game.run(&alice, &["create", "default"]), "Done! Your island is ready and waiting for you!");
    let island = game.bentobox.own_island(&PlayerHandle::id(&alice)).unwrap();
    assert_eq!(island.center.y, 60);
    assert!(game.world.blocks.borrow().len() > 150, "the whole island is there");
    // Where the player is put is not water, nor is what they stand on.
    let (world, at) = alice.at.borrow().clone().expect("the player was sent to the island");
    assert_eq!(world, WORLD);
    let block = |y: i32| game.world.blocks.borrow().get(&BlockPos::new(at[0].floor() as i32, y, at[2].floor() as i32)).cloned().unwrap_or_default();
    assert!(!block(at[1] as i32).contains("water") && !block(at[1] as i32 - 1).contains("water"), "{at:?}");
    assert!(at[1] > 64.0, "above the sea: {at:?}");
    // They are not burned for standing on their island.
    game.seconds(5);
    assert_eq!(alice.hurt.get(), 0.0);
}

#[test]
fn acid_burns_after_the_delay_and_stops_out_of_the_water() {
    let game = setup("");
    let alice = game.swimmer("alice");
    game.seconds(2);
    assert_eq!(alice.hurt.get(), 0.0, "two seconds of grace");
    game.seconds(1);
    assert_eq!(alice.hurt.get(), 10.0);
    assert_eq!(*alice.effects.borrow(), ["minecraft:nausea", "minecraft:blindness"]);
    assert_eq!(game.world.sounds.borrow().last().map(String::as_str), Some("minecraft:entity.creeper.primed"));
    game.seconds(1);
    assert_eq!(alice.hurt.get(), 20.0, "and every second after");

    // On dry land it stops, and the grace starts again the next time.
    game.put(&alice, WORLD, [20.5, 70.0, 20.5]);
    game.seconds(3);
    assert_eq!(alice.hurt.get(), 20.0);
    game.put(&alice, WORLD, [5.5, 63.0, 5.5]);
    game.seconds(2);
    assert_eq!(alice.hurt.get(), 20.0);

    // Water over the head burns as water at the feet does.
    game.world.blocks.borrow_mut().insert(BlockPos::new(8, 64, 8), "minecraft:water".into());
    game.put(&alice, WORLD, [8.5, 63.0, 8.5]);
    game.seconds(1);
    assert_eq!(alice.hurt.get(), 30.0);

    // Water in another world is only water.
    let bob = game.platform.join("bob");
    game.put(&bob, "world", [5.5, 63.0, 5.5]);
    game.seconds(4);
    assert_eq!(bob.hurt.get(), 0.0);
}

#[test]
fn armour_takes_some_of_the_burn_and_is_worn_by_it() {
    let game = setup("");
    let alice = game.swimmer("alice");
    // Full diamond: 20 armour points take 0.8 of the damage.
    alice.armor_points.set(20.0);
    assert!((burned(&game, &alice) - 2.0).abs() < 0.001, "{}", alice.hurt.get());
    assert_eq!(alice.armor_wear.get(), 1);

    // A full set keeps the acid off altogether only if the config says so.
    *alice.worn.borrow_mut() = ["diamond_helmet", "diamond_chestplate", "diamond_leggings", "diamond_boots"].map(|item| Some(format!("minecraft:{item}")));
    game.seconds(1);
    assert!(alice.hurt.get() > 3.9, "{}", alice.hurt.get());

    let game = setup("[acid.damage.protection]\nfull-armor = true\n");
    let bob = game.swimmer("bob");
    *bob.worn.borrow_mut() = ["diamond_helmet", "diamond_chestplate", "diamond_leggings", "diamond_boots"].map(|item| Some(format!("minecraft:{item}")));
    assert_eq!(burned(&game, &bob), 0.0);
    assert_eq!(bob.armor_wear.get(), 0);
    // With a piece missing it is not a full set.
    bob.worn.borrow_mut()[3] = None;
    assert_eq!(burned(&game, &bob), 10.0);
}

#[test]
fn boats_potions_game_modes_and_permissions_keep_the_acid_off() {
    let game = setup("");
    let sailor = game.swimmer("sailor");
    *sailor.riding.borrow_mut() = Some("minecraft:oak_boat".into());
    let rafter = game.swimmer("rafter");
    *rafter.riding.borrow_mut() = Some("minecraft:bamboo_chest_raft".into());
    let rider = game.swimmer("rider");
    *rider.riding.borrow_mut() = Some("minecraft:horse".into());
    let diver = game.swimmer("diver");
    diver.effects.borrow_mut().push("minecraft:water_breathing".into());
    let builder = game.swimmer("builder");
    *builder.game_mode.borrow_mut() = "CREATIVE".into();
    let ghost = game.swimmer("ghost");
    *ghost.dead.borrow_mut() = true;
    let moderator = game.swimmer("moderator");
    moderator.grant("acidisland.mod.noburn");
    let half = game.swimmer("half");
    half.grant("acidisland.protection.acid.50");
    let whole = game.swimmer("whole");
    whole.grant("acidisland.protection.acid.100");
    // An operator has every permission, and is burned all the same.
    let op = game.swimmer("op");
    let op = FakePlayer { admin: true, ..op };
    *game.platform.online.borrow_mut().last_mut().unwrap() = op.clone();

    game.seconds(3);
    let hurt = |player: &FakePlayer| player.hurt.get();
    assert_eq!((hurt(&sailor), hurt(&rafter), hurt(&rider)), (0.0, 0.0, 10.0));
    assert_eq!((hurt(&diver), hurt(&builder), hurt(&ghost), hurt(&moderator)), (0.0, 0.0, 0.0, 0.0));
    assert_eq!((hurt(&half), hurt(&whole), hurt(&op)), (5.0, 0.0, 10.0));
    // Even with no damage the acid's effects are given.
    assert_eq!(whole.effects.borrow().len(), 2);

    // Operators are left alone where the config says so.
    let game = setup("[acid]\ndamage-op = false\n");
    let op = game.platform.join_admin("op");
    game.put(&op, WORLD, [5.5, 63.0, 5.5]);
    let alice = game.swimmer("alice");
    game.seconds(3);
    assert_eq!((op.hurt.get(), alice.hurt.get()), (0.0, 10.0));
}

#[test]
fn rain_burns_those_with_nothing_over_their_heads() {
    let game = setup("[acid.damage]\nrain-effects = [\"POISON\", \"SPEED\"]\n");
    let alice = game.platform.join("alice");
    game.put(&alice, WORLD, [30.5, 70.0, 30.5]);
    game.world.blocks.borrow_mut().insert(BlockPos::new(30, 69, 30), "minecraft:stone".into());
    game.seconds(5);
    assert_eq!(alice.hurt.get(), 0.0, "it is not raining");

    game.world.raining.set(true);
    game.seconds(2);
    assert_eq!(alice.hurt.get(), 0.0, "two seconds of grace");
    game.seconds(2);
    assert_eq!(alice.hurt.get(), 2.0, "one health point a second");
    // Only the effects Java allows are given.
    assert_eq!(*alice.effects.borrow(), ["minecraft:poison"]);

    // A block one above the head is a roof; so is one far above.
    game.world.blocks.borrow_mut().insert(BlockPos::new(30, 72, 30), "minecraft:glass".into());
    game.seconds(3);
    assert_eq!(alice.hurt.get(), 2.0);
    game.world.blocks.borrow_mut().remove(&BlockPos::new(30, 72, 30));
    game.world.blocks.borrow_mut().insert(BlockPos::new(30, 200, 30), "minecraft:glass".into());
    game.seconds(3);
    assert_eq!(alice.hurt.get(), 2.0);

    // It does not rain in the nether, whatever the weather.
    game.nether.raining.set(true);
    let bob = game.platform.join("bob");
    game.put(&bob, NETHER, [30.5, 70.0, 30.5]);
    game.seconds(4);
    assert_eq!(bob.hurt.get(), 0.0);
}

#[test]
fn a_helmet_keeps_the_rain_off_only_if_the_config_says_so() {
    for (config, expected) in [("", 1.0), ("[acid.damage.protection]\nhelmet = true\n", 0.0)] {
        let game = setup(config);
        game.world.raining.set(true);
        let alice = game.platform.join("alice");
        game.put(&alice, WORLD, [30.5, 70.0, 30.5]);
        alice.worn.borrow_mut()[0] = Some("minecraft:iron_helmet".into());
        game.seconds(3);
        assert_eq!(alice.hurt.get(), expected, "with {config:?}");
    }
    // Harmless rain, with `rain = 0`.
    let game = setup("[acid.damage]\nrain = 0.0\n");
    game.world.raining.set(true);
    let alice = game.platform.join("alice");
    game.put(&alice, WORLD, [30.5, 70.0, 30.5]);
    game.seconds(4);
    assert_eq!(alice.hurt.get(), 0.0);
}

#[test]
fn mobs_in_the_acid_are_burned_and_items_dissolve() {
    let game = setup("[acid.damage.acid]\nitem = 3\n");
    let pool = [5.5, 63.0, 5.5];
    game.world.blocks.borrow_mut().insert(BlockPos::new(5, 63, 5), "minecraft:water".into());
    let spawn = |kind: &str, at: [f64; 3]| {
        let spec = MobSpec { kind: format!("minecraft:{kind}"), health: 20.0, ..Default::default() };
        block_on(bentobox_core::WorldAccess::spawn_mob(&game.world, at, &spec, false)).unwrap() as usize
    };
    let (zombie, cow, chicken, squid, drowned) =
        (spawn("zombie", pool), spawn("cow", pool), spawn("chicken", pool), spawn("squid", pool), spawn("drowned", pool));
    let dry = spawn("zombie", [20.5, 70.0, 20.5]);
    let item = spawn("item", pool);
    let health = |id: usize| game.world.mobs.borrow()[id].health;

    game.seconds(1);
    assert_eq!((health(zombie), health(cow)), (15.0, 15.0), "five health points a second");
    assert_eq!((health(chicken), health(squid), health(drowned), health(dry)), (20.0, 20.0, 20.0, 20.0));
    game.seconds(3);
    assert!(!game.world.mobs.borrow()[zombie].alive, "four seconds kill a zombie");
    assert!(game.world.mobs.borrow()[item].alive, "the item has had three seconds");
    game.seconds(1);
    assert!(!game.world.mobs.borrow()[item].alive, "and is gone after them");

    // Chickens are burned where the config says so; items are left alone by default.
    let game = setup("[acid]\ndamage-chickens = true\n");
    game.world.blocks.borrow_mut().insert(BlockPos::new(5, 63, 5), "minecraft:water".into());
    let spec = |kind: &str| MobSpec { kind: kind.into(), health: 20.0, ..Default::default() };
    block_on(bentobox_core::WorldAccess::spawn_mob(&game.world, pool, &spec("minecraft:chicken"), false));
    block_on(bentobox_core::WorldAccess::spawn_mob(&game.world, pool, &spec("minecraft:item"), false));
    game.seconds(30);
    let mobs = game.world.mobs.borrow();
    assert_eq!((mobs[0].alive, mobs[1].alive), (false, true));
}

#[test]
fn reload_reads_the_acid_settings_again() {
    let game = setup("");
    let admin = game.platform.join_admin("admin");
    let config = game.data_dir.join("acidisland/config.toml");
    let text = std::fs::read_to_string(&config).expect("the defaults were written");
    assert!(text.contains("player = 10.0"), "{text}");
    std::fs::write(&config, text.replace("player = 10.0", "player = 3.0").replace("delay = 2", "delay = 0")).unwrap();
    block_on(game.bentobox.command(&game.platform, &admin, Root::Admin, &["reload"]));
    let heard = bentobox_core::text::to_plain(&admin.heard());
    assert!(heard.contains("Settings reloaded"), "{heard}");

    let alice = game.swimmer("alice");
    game.seconds(1);
    assert_eq!(alice.hurt.get(), 3.0);
    // The game mode's own words are Java's.
    assert_eq!(game.bentobox.tr("en-US", "acidisland.sign.line2", &[]), "Water is acid!");
}

#[test]
fn level_counts_what_is_under_the_sea_apart() {
    use bentobox_level::Level;
    let data_dir = std::env::temp_dir().join(format!("bentobox-acidisland-test-{}-level", std::process::id()));
    let _ = std::fs::remove_dir_all(&data_dir);
    let env = Env { data_dir: data_dir.clone(), storage: Arc::new(MemoryStorage::default()), minecraft_version: "26.4".into(), blocks: Default::default() };
    let bentobox = Arc::new(BentoBox::<AcidIslandWith<(Level,)>>::load(&env).unwrap());
    let world = FakeWorld::default();
    let platform = FakePlatform::with_world(world.clone());
    let alice = platform.join("alice");
    let run = |args: &[&str]| {
        block_on(bentobox.command(&platform, &alice, Root::Player, args));
        platform.run_ticks();
        bentobox_core::text::to_plain(&alice.heard())
    };
    run(&["create", "default"]);
    let island = bentobox.own_island(&PlayerHandle::id(&alice)).unwrap();
    // Two diamond blocks in the sea beside the island and one in the air over it.
    let center = island.center;
    for y in [20, 64, 120] {
        world.blocks.borrow_mut().insert(BlockPos::new(center.x + 30, y, center.z), "minecraft:diamond_block".into());
    }
    let heard = run(&["level"]);
    assert!(heard.contains("Island level is"), "{heard}");
    let record = bentobox.addon::<Level>().unwrap().record(&island.unique_id).unwrap();
    assert_eq!((record.uw_count.get("diamond_block"), record.md_count.get("diamond_block")), (Some(&2), Some(&1)));
    let _ = std::fs::remove_dir_all(&data_dir);
}

#[test]
fn lava_running_into_the_acid_sea_makes_no_stone() {
    use bentobox_core::GameMode;
    let game = AcidIsland::new(Config::default());
    let world = game.settings().world_name.clone();
    // Lava from above onto the sea is refused, with the hiss.
    assert_eq!(game.refuses_block_forming(&world, "minecraft:water", "minecraft:lava"), Some("minecraft:entity.creeper.primed"));
    // Cobblestone and obsidian (the lava is what is replaced), and ice, still form.
    assert_eq!(game.refuses_block_forming(&world, "minecraft:lava", "minecraft:air"), None);
    assert_eq!(game.refuses_block_forming(&world, "minecraft:water", "minecraft:air"), None);
    // Only in the overworld.
    assert_eq!(game.refuses_block_forming(&format!("{world}_nether"), "minecraft:water", "minecraft:lava"), None);
}

#[test]
fn players_may_use_what_they_find_at_sea() {
    let settings = crate::Config::default().world;
    let known: Vec<&str> = bentobox_core::Flag::ALL.iter().map(|flag| flag.id()).collect();
    for flag in crate::ALLOWED_AT_SEA.iter().chain(&["ITEM_DROP", "ITEM_PICKUP", "HURT_MONSTERS", "ENDER_PEARL"]) {
        assert!(known.contains(flag), "{flag} is not a flag");
        assert_eq!(settings.flags.get(*flag), Some(&true), "{flag}");
    }
    assert!(!settings.flags.contains_key("BREAK_BLOCKS") && !settings.flags.contains_key("PLACE_BLOCKS"));
    assert!(settings.hidden_flags.iter().any(|flag| flag == "TNT_DAMAGE"));
}
