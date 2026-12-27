use std::sync::Arc;

use crate::testing::*;
use crate::*;

/// An addon that brings flags.
struct FlagAddon;

static PLACE_THING: OwnFlag = OwnFlag {
    ranks: (RanksManager::MEMBER_RANK, RanksManager::OWNER_RANK),
    ..OwnFlag::protection("PLACE_THING", "minecraft:oak_sign", RanksManager::MEMBER_RANK)
};
static THING_SOUNDS: OwnFlag = OwnFlag::setting("THING_SOUNDS", "minecraft:bell", true);
static THINGS_ANYWHERE: OwnFlag = OwnFlag::world_setting("THINGS_ANYWHERE", "minecraft:grass_block", false);
static NOT_HERE: OwnFlag = OwnFlag { game_modes: &["SomethingElse"], ..OwnFlag::setting("NOT_HERE", "minecraft:stone", true) };

impl Addon for FlagAddon {
    const NAME: &'static str = "Things";

    fn load<G: GameMode>(_env: &Env, _game_mode: &G) -> Result<Self, String> {
        Ok(Self)
    }
    fn flags(&self) -> Vec<&'static OwnFlag> {
        vec![&PLACE_THING, &THING_SOUNDS, &THINGS_ANYWHERE, &NOT_HERE]
    }
    fn locales(&self) -> Vec<(&'static str, &'static str)> {
        vec![(
            "en-US",
            "protection:\n  flags:\n    PLACE_THING:\n      name: Place things\n      description: Who may place things\n      hint: No placing things\n",
        )]
    }
}

/// [`TestMode`] with [`FlagAddon`].
struct ModeWithAddon(WorldSettings);

impl GameMode for ModeWithAddon {
    type Addons = (FlagAddon,);

    const NAME: &'static str = "Test";

    fn settings(&self) -> &WorldSettings {
        &self.0
    }
    fn load(_env: &Env) -> Result<Self, String> {
        let default_island_flags = [("PLACE_THING".to_string(), RanksManager::OWNER_RANK)].into();
        Ok(Self(WorldSettings { world_name: "test_world".into(), default_island_flags, ..Default::default() }))
    }
    async fn create_island<W: WorldAccess>(&self, world: &W, island: &Island) -> Result<(), PlatformError> {
        world.set_block(island.center, "minecraft:bedrock").await
    }
}

#[test]
fn addons_bring_flags_that_work_like_the_others() {
    let bb: Arc<BentoBox<ModeWithAddon>> = Arc::new(BentoBox::load(&env(Arc::new(MemoryStorage::default()))).unwrap());
    let platform = FakePlatform::with_world(FakeWorld::default());
    let alice = platform.join("alice");
    run(&bb, &platform, &alice, &[]);
    platform.run_ticks();
    let island = || bb.islands.lock().unwrap().island_of("Test", &alice.id()).unwrap().clone();

    // Those for this game mode are found, in any case; those for others are not.
    let place = bb.flag("place_thing").unwrap();
    assert_eq!((place, place.kind(), place.rank_range()), (Flag::Own(&PLACE_THING), FlagKind::Protection, (500, 1000)));
    assert!(bb.flag("NOT_HERE").is_none() && bb.flag("BREAK_BLOCKS").is_some());
    // The config's value for new islands wins over the addon's.
    assert_eq!(bb.flag_value(&island(), place), RanksManager::OWNER_RANK);
    assert!(bb.setting_on(&island(), Flag::Own(&THING_SOUNDS)) && !bb.world_flag(Flag::Own(&THINGS_ANYWHERE)));
    // It guards things, and refuses with the addon's own hint.
    let c = island().center;
    let refused = block_on(bb.check("test_world", c, &PlayerId("bob".into()), "en-US", &async |_| false, place)).unwrap_err();
    assert!(text::to_plain(&refused).contains("No placing things"), "{refused}");
    assert!(block_on(bb.check("test_world", c, &alice.id(), "en-US", &async |_| false, place)).is_ok());

    // In the settings panel a click changes it, within the ranks it allows.
    run(&bb, &platform, &alice, &["settings"]);
    let shown = || platform.panels.borrow()[&alice.id()].clone();
    let button = || shown().items.into_iter().find(|i| i.id == "PLACE_THING").unwrap();
    assert_eq!((text::to_plain(&button().name), button().icon), ("Place things".to_string(), "minecraft:oak_sign".to_string()));
    assert!(bb.panel_click(&platform, &alice.id(), button().slot, Click::Left));
    platform.run_ticks();
    assert_eq!(bb.flag_value(&island(), place), RanksManager::MEMBER_RANK, "round from the highest to the lowest it allows");
}

/// A game mode that puts one bedrock block at the island centre.
struct TestMode(WorldSettings);

impl GameMode for TestMode {
    type Addons = ();

    const NAME: &'static str = "Test";

    fn settings(&self) -> &WorldSettings {
        &self.0
    }
    fn load(_env: &Env) -> Result<Self, String> {
        Ok(Self(WorldSettings { world_name: "test_world".into(), max_homes: 3, ..Default::default() }))
    }
    async fn create_island<W: WorldAccess>(&self, world: &W, island: &Island) -> Result<(), PlatformError> {
        world.set_block(island.center, "minecraft:bedrock").await
    }
    fn on_block_break(&self, island: &Island, pos: BlockPos) -> BreakOutcome {
        if pos == island.center { BreakOutcome::Cancel } else { BreakOutcome::Allow }
    }
    fn is_fixed_block(&self, island: &Island, pos: BlockPos) -> bool {
        pos == island.center
    }
    async fn remove_island<W: WorldAccess>(&self, world: &W, island: &Island) {
        let _ = world.set_block(island.center, "minecraft:air").await;
    }
    fn on_island_ambient(&self, island: &Island) -> Vec<Effect> {
        let c = island.center;
        let at = [f64::from(c.x), f64::from(c.y), f64::from(c.z)];
        vec![Effect::Particles { at, particle: "minecraft:enchant".into(), count: 1, spread: [0.0; 3], speed: 0.0 }]
    }
}

fn env(storage: Arc<MemoryStorage>) -> Env {
    Env { data_dir: "unused".into(), storage, minecraft_version: "26.4".into(), blocks: Default::default() }
}

#[test]
fn grid_spirals_outwards_without_repeats() {
    let mut seen = std::collections::HashSet::new();
    let mut at = (0, 0);
    seen.insert(at);
    for _ in 0..200 {
        at = grid::next_grid_location(at, 800);
        assert!(seen.insert(at), "{at:?} handed out twice");
        assert_eq!((at.0 % 800, at.1 % 800), (0, 0));
    }
    // 201 positions fit inside the 15x15 ring (225 squares) around the start.
    assert!(seen.iter().all(|(x, z)| x.abs() <= 7 * 800 && z.abs() <= 7 * 800));
}

#[test]
fn center_for_snaps_to_the_grid_square() {
    assert_eq!(grid::center_for(0, 0, 800, (0, 0)), (0, 0));
    assert_eq!(grid::center_for(399, -400, 800, (0, 0)), (0, 0));
    assert_eq!(grid::center_for(400, -401, 800, (0, 0)), (800, -800));
    assert_eq!(grid::center_for(110, 90, 800, (100, 100)), (100, 100));
}

fn bentobox(storage: Arc<MemoryStorage>) -> Arc<BentoBox<TestMode>> {
    Arc::new(BentoBox::load(&env(storage)).unwrap())
}

#[test]
fn first_use_creates_an_island_and_second_use_goes_home() {
    let storage = Arc::new(MemoryStorage::default());
    let bb = bentobox(storage.clone());
    let world = FakeWorld::default();
    let platform = FakePlatform::with_world(world.clone());
    let alice = platform.join("alice");

    bb.island_command(&platform, &alice);
    // The command itself must not build or teleport: the chunk is not there yet.
    assert!(alice.at.borrow().is_none());
    assert_eq!(world.get_block(BlockPos::new(0, 120, 0)), "minecraft:air");
    platform.run_ticks();
    assert_eq!(world.get_block(BlockPos::new(0, 120, 0)), "minecraft:bedrock");
    assert_eq!(*alice.at.borrow(), Some(("test_world".to_string(), [0.5, 121.0, 0.5])));
    assert!(world.loaded.borrow().is_empty(), "chunks are released afterwards");
    assert_eq!(bb.islands.lock().unwrap().len(), 1);

    bb.island_command(&platform, &alice);
    platform.run_ticks();
    assert_eq!(bb.islands.lock().unwrap().len(), 1, "no second island");
    assert!(alice.last_message().contains("Teleporting"));

    // A second player gets the next grid square.
    let bob = platform.join("bob");
    bb.island_command(&platform, &bob);
    platform.run_ticks();
    assert_eq!(bob.at.borrow().as_ref().unwrap().1, [0.5, 121.0, 800.5]);

    // Everything survives a restart.
    let reloaded = bentobox(storage);
    let islands = reloaded.islands.lock().unwrap();
    assert_eq!(islands.len(), 2);
    let settings = reloaded.game_mode.settings();
    let found = islands.island_at("test_world", 30, 790, settings).unwrap();
    assert_eq!(found.owner, Some(PlayerId("bob".into())));
    assert!(islands.island_at("test_world", 800, 0, settings).is_none());
}

#[test]
fn a_second_command_while_the_first_is_working_is_refused() {
    let bb = bentobox(Arc::new(MemoryStorage::default()));
    let platform = FakePlatform::with_world(FakeWorld::default());
    let alice = platform.join("alice");
    bb.island_command(&platform, &alice);
    bb.island_command(&platform, &alice);
    assert!(alice.last_message().contains("Teleporting in progress"));
    platform.run_ticks();
    assert_eq!(bb.islands.lock().unwrap().len(), 1);
    // Once it has finished the command works again.
    bb.island_command(&platform, &alice);
    platform.run_ticks();
    assert!(alice.last_message().contains("Teleporting"));
}

#[test]
fn a_chunk_that_never_loads_leaves_no_island_behind() {
    let bb = bentobox(Arc::new(MemoryStorage::default()));
    let stuck = FakeWorld { never_loads: true, ..Default::default() };
    let platform = FakePlatform::with_world(stuck.clone());
    let alice = platform.join("alice");
    bb.island_command(&platform, &alice);
    let ticks = platform.run_ticks();
    assert_eq!(ticks, 201, "gives up after 200 retries");
    assert!(bb.islands.lock().unwrap().is_empty());
    assert!(alice.at.borrow().is_none());
    assert!(alice.last_message().contains("did not load within 10 seconds"));
    assert!(stuck.requested.borrow().is_empty(), "the chunk request is dropped");

    // The grid position is free again: the next try gets the first square.
    let platform = FakePlatform { world: Some(FakeWorld::default()), online: platform.online.clone(), ..Default::default() };
    bb.island_command(&platform, &alice);
    platform.run_ticks();
    assert_eq!(alice.at.borrow().as_ref().unwrap().1, [0.5, 121.0, 0.5]);
}

#[test]
fn the_island_is_still_built_if_the_player_logs_out_while_waiting() {
    let bb = bentobox(Arc::new(MemoryStorage::default()));
    let world = FakeWorld::default();
    let platform = FakePlatform::with_world(world.clone());
    let alice = platform.join("alice");
    bb.island_command(&platform, &alice);
    platform.online.borrow_mut().clear();
    platform.run_ticks();
    assert_eq!(world.get_block(BlockPos::new(0, 120, 0)), "minecraft:bedrock");
    assert_eq!(bb.islands.lock().unwrap().len(), 1);
    assert!(alice.at.borrow().is_none());
}

#[test]
fn missing_world_is_reported() {
    let bb = bentobox(Arc::new(MemoryStorage::default()));
    let platform = FakePlatform::default();
    let alice = platform.join("alice");
    bb.island_command(&platform, &alice);
    assert!(alice.messages.borrow()[0].contains("world is not available"));
}

#[test]
fn block_break_goes_to_the_game_mode_only_on_its_islands() {
    let bb = bentobox(Arc::new(MemoryStorage::default()));
    let platform = FakePlatform::with_world(FakeWorld::default());
    let alice = platform.join("alice");
    bb.island_command(&platform, &alice);
    platform.run_ticks();
    assert_eq!(bb.block_break("test_world", BlockPos::new(0, 120, 0)), BreakOutcome::Cancel);
    assert_eq!(bb.block_break("test_world", BlockPos::new(1, 120, 0)), BreakOutcome::Allow);
    assert_eq!(bb.block_break("world", BlockPos::new(0, 120, 0)), BreakOutcome::Allow);
    assert_eq!(bb.block_break("test_world", BlockPos::new(800, 120, 0)), BreakOutcome::Allow);
}

#[test]
fn players_respawn_on_their_island_only_after_dying_in_the_game_world() {
    let bb = bentobox(Arc::new(MemoryStorage::default()));
    let platform = FakePlatform::with_world(FakeWorld::default());
    let alice = platform.join("alice");
    bb.island_command(&platform, &alice);
    platform.run_ticks();
    let id = PlayerId("alice".into());
    assert_eq!(bb.respawn_point("test_world", &id), Some(("test_world".to_string(), [0.5, 121.0, 0.5])));
    assert_eq!(bb.respawn_point("world", &id), None);
    assert_eq!(bb.respawn_point("test_world", &PlayerId("bob".into())), None);
}

#[test]
fn fixed_blocks_are_reported_only_on_islands_in_the_game_world() {
    let bb = bentobox(Arc::new(MemoryStorage::default()));
    let platform = FakePlatform::with_world(FakeWorld::default());
    let alice = platform.join("alice");
    bb.island_command(&platform, &alice);
    platform.run_ticks();
    assert!(bb.is_fixed_block("test_world", BlockPos::new(0, 120, 0)));
    assert!(!bb.is_fixed_block("test_world", BlockPos::new(0, 121, 0)));
    assert!(!bb.is_fixed_block("world", BlockPos::new(0, 120, 0)));
    assert!(!bb.is_fixed_block("test_world", BlockPos::new(800, 120, 0)));
}

#[test]
fn protection_follows_rank_flag_and_area() {
    use crate::{Flag, RanksManager};
    let bb = bentobox(Arc::new(MemoryStorage::default()));
    let platform = FakePlatform::with_world(FakeWorld::default());
    let alice = platform.join("alice");
    bb.island_command(&platform, &alice);
    platform.run_ticks();
    let (alice, bob) = (PlayerId("alice".into()), PlayerId("bob".into()));
    let on = BlockPos::new(5, 120, -5);
    let w = "test_world";

    assert_eq!(block_on(bb.check(w, on, &alice, "en_us", &async |_| false, Flag::BreakBlocks)), Ok(()));
    let refused = block_on(bb.check(w, on, &bob, "en_us", &async |_| false, Flag::BreakBlocks)).unwrap_err();
    assert_eq!(refused, "<red>Island protected: Block breaking disabled.</red>");
    // Visitors may use crafting tables by default; operators may do anything.
    assert_eq!(block_on(bb.check(w, on, &bob, "en_us", &async |_| false, Flag::CraftingTable)), Ok(()));
    assert_eq!(block_on(bb.check(w, on, &bob, "en_us", &async |_| true, Flag::BreakBlocks)), Ok(()));
    // Other worlds are not our business.
    assert_eq!(block_on(bb.check("world", on, &bob, "en_us", &async |_| false, Flag::BreakBlocks)), Ok(()));

    // Outside the protected area nobody builds, not even the owner; nor where no island is.
    let range = bb.game_mode.settings().protection_range;
    assert_eq!(block_on(bb.check(w, BlockPos::new(range, 120, 0), &alice, "en_us", &async |_| false, Flag::PlaceBlocks)), Ok(()));
    assert!(block_on(bb.check(w, BlockPos::new(range + 1, 120, 0), &alice, "en_us", &async |_| false, Flag::PlaceBlocks)).is_err());
    assert!(block_on(bb.check(w, BlockPos::new(5000, 120, 0), &alice, "en_us", &async |_| false, Flag::PlaceBlocks)).is_err());

    // A trusted player and an island-specific flag setting.
    {
        let mut islands = bb.islands.lock().unwrap();
        let mut island = islands.island_of("Test", &alice).unwrap().clone();
        island.members.insert(bob.clone(), RanksManager::TRUSTED_RANK);
        island.flags.insert(Flag::Door.id().into(), RanksManager::TRUSTED_RANK);
        islands.save(island).unwrap();
    }
    assert_eq!(block_on(bb.check(w, on, &bob, "en_us", &async |_| false, Flag::Door)), Ok(()));
    assert!(block_on(bb.check(w, on, &bob, "en_us", &async |_| false, Flag::BreakBlocks)).is_err());
}

#[test]
fn blocks_map_to_the_flag_that_guards_their_use() {
    use crate::Flag;
    let flag = Flag::for_use_of;
    assert_eq!(flag("minecraft:chest"), Some(Flag::Container));
    assert_eq!(flag("minecraft:red_shulker_box"), Some(Flag::Container));
    assert_eq!(flag("minecraft:oak_door"), Some(Flag::Door));
    assert_eq!(flag("minecraft:oak_trapdoor"), Some(Flag::Trapdoor));
    assert_eq!(flag("minecraft:spruce_fence_gate"), Some(Flag::Gate));
    assert_eq!(flag("minecraft:stone_button"), Some(Flag::Button));
    assert_eq!(flag("minecraft:white_bed"), Some(Flag::Bed));
    assert_eq!(flag("minecraft:grass_block"), None);
    assert_eq!(flag("minecraft:bedrock"), None);
    let ids: std::collections::HashSet<_> = Flag::ALL.iter().map(|f| f.id()).collect();
    assert_eq!(ids.len(), Flag::ALL.len());
    let bb = bentobox(Arc::new(MemoryStorage::default()));
    assert_eq!(flag("minecraft:enchanting_table"), Some(Flag::Enchanting));
    assert_eq!(flag("minecraft:red_candle"), Some(Flag::Candles));
    assert_eq!(flag("minecraft:candle_cake"), Some(Flag::Cake));
    assert_eq!(flag("minecraft:potted_poppy"), Some(Flag::FlowerPot));
    assert_eq!(flag("minecraft:oak_hanging_sign"), Some(Flag::SignEditing));
    assert_eq!(Flag::for_hurting("minecraft:cow"), Some(Flag::HurtAnimals));
    assert_eq!(Flag::for_hurting("zombie"), Some(Flag::HurtMonsters));
    assert_eq!(Flag::for_hurting("minecraft:villager"), Some(Flag::HurtVillagers));
    assert_eq!(Flag::for_hurting("minecraft:armor_stand"), None);
    for f in Flag::ALL {
        assert!(bb.locales.has(&format!("protection.flags.{}.name", f.id())), "{} has no name", f.id());
        if f.kind() != crate::FlagKind::Protection || f.mode() == crate::Mode::TopRow {
            continue;
        }
        assert!(bb.locales.has(&format!("protection.flags.{}.hint", f.id())), "{} has no hint", f.id());
    }
}

#[test]
fn fixed_blocks_are_taken_out_of_explosions_and_piston_moves() {
    let bb = bentobox(Arc::new(MemoryStorage::default()));
    let platform = FakePlatform::with_world(FakeWorld::default());
    let alice = platform.join("alice");
    bb.island_command(&platform, &alice);
    platform.run_ticks();
    let mut blocks = vec![BlockPos::new(0, 120, 0), BlockPos::new(1, 120, 0)];
    assert!(bb.remove_fixed_blocks("test_world", &mut blocks));
    assert_eq!(blocks, [BlockPos::new(1, 120, 0)]);
    assert!(!bb.remove_fixed_blocks("test_world", &mut blocks));
}

/// Two players, each on their own new island.
fn two_islands() -> (Arc<BentoBox<TestMode>>, FakePlatform, FakePlayer, FakePlayer, Arc<MemoryStorage>) {
    let storage = Arc::new(MemoryStorage::default());
    let bb = bentobox(storage.clone());
    let platform = FakePlatform::with_world(FakeWorld::default());
    let (alice, bob) = (platform.join("alice"), platform.join("bob"));
    for p in [&alice, &bob] {
        run(&bb, &platform, p, &[]);
    }
    (bb, platform, alice, bob, storage)
}

/// Runs a player command and returns the last thing the player was told.
fn run<G: GameMode>(bb: &Arc<BentoBox<G>>, platform: &FakePlatform, player: &FakePlayer, args: &[&str]) -> String {
    block_on(bb.command(platform, player, Root::Player, args));
    platform.run_ticks();
    player.last_message()
}

/// Runs a player command and returns everything it told the player.
fn said(bb: &Arc<BentoBox<TestMode>>, platform: &FakePlatform, player: &FakePlayer, args: &[&str]) -> String {
    player.messages.borrow_mut().clear();
    run(bb, platform, player, args);
    player.heard()
}

fn admin(bb: &Arc<BentoBox<TestMode>>, platform: &FakePlatform, player: &FakePlayer, args: &[&str]) -> String {
    block_on(bb.command(platform, player, Root::Admin, args));
    platform.run_ticks();
    player.last_message()
}

#[test]
fn sethome_moves_where_go_takes_you_and_only_works_on_your_island() {
    let (bb, platform, alice, bob, _) = two_islands();
    let floor = |x: i32, y: i32, z: i32| platform.world.as_ref().unwrap().blocks.borrow_mut().insert(BlockPos::new(x, y, z), "minecraft:stone".into());
    floor(10, 129, -4);
    *alice.at.borrow_mut() = Some(("test_world".into(), [10.5, 130.0, -3.5]));
    assert!(run(&bb, &platform, &alice, &["sethome"]).contains("home has been set"));
    *alice.at.borrow_mut() = None;
    run(&bb, &platform, &alice, &["go"]);
    assert_eq!(*alice.at.borrow(), Some(("test_world".to_string(), [10.5, 130.0, -3.5])));

    // Bob is standing on Alice's island, not his own.
    *bob.at.borrow_mut() = Some(("test_world".into(), [10.5, 130.0, -3.5]));
    assert!(run(&bb, &platform, &bob, &["sethome"]).contains("must be on your island"));
}

#[test]
fn homes_can_be_named_up_to_the_limit_gone_to_listed_and_deleted() {
    let (bb, platform, alice, _bob, _) = two_islands();
    let stand = |x: f64| {
        let floor = BlockPos::new(x as i32, 129, 0);
        platform.world.as_ref().unwrap().blocks.borrow_mut().insert(floor, "minecraft:stone".into());
        *alice.at.borrow_mut() = Some(("test_world".into(), [x, 130.0, 0.5]));
    };
    let at = || alice.at.borrow().clone().unwrap().1[0];
    stand(5.5);
    let heard = said(&bb, &platform, &alice, &["sethome", "farm"]);
    assert!(heard.contains("home has been set") && heard.ends_with("farm"), "{heard}");
    stand(9.5);
    run(&bb, &platform, &alice, &["sethome", "mine"]);
    // The default home counts as one of the three.
    stand(12.5);
    let heard = said(&bb, &platform, &alice, &["sethome", "tower"]);
    assert!(heard.contains("maximum of 3 homes"), "{heard}");
    // A home that exists can still be moved.
    assert!(!said(&bb, &platform, &alice, &["sethome", "mine"]).contains("maximum"));

    run(&bb, &platform, &alice, &["go", "farm"]);
    assert_eq!(at(), 5.5);
    assert_eq!(alice.last_message(), "Teleported you to home farm.");
    run(&bb, &platform, &alice, &["go", "mine"]);
    assert_eq!(at(), 12.5);
    assert!(said(&bb, &platform, &alice, &["go", "nowhere"]).contains("Unknown home name!"));
    assert_eq!(at(), 12.5, "an unknown home takes you nowhere");
    assert_eq!(bb.tab_complete(&platform, &alice, Root::Player, &["go"], 0, ""), vec!["farm", "mine"]);

    let heard = said(&bb, &platform, &alice, &["homes"]);
    assert!(heard.ends_with("farm\nmine"), "{heard}");
    // Deleting is confirmed by repeating the command.
    run(&bb, &platform, &alice, &["deletehome", "farm"]);
    assert_eq!(run(&bb, &platform, &alice, &["deletehome", "farm"]), "Success!");
    assert_eq!(bb.tab_complete(&platform, &alice, Root::Player, &["go"], 0, ""), vec!["mine"]);
    assert!(said(&bb, &platform, &alice, &["deletehome", "farm"]).contains("Unknown home name!"));
}

#[test]
fn wrong_arguments_show_the_commands_help_line() {
    let (bb, platform, alice, _bob, _) = two_islands();
    assert_eq!(run(&bb, &platform, &alice, &["team", "invite"]), "/island team invite <player>: invite a player to join your island");
    assert!(run(&bb, &platform, &alice, &["nonsense"]).starts_with("/island: the main island command"));
    // The words of a home's name are one name.
    run(&bb, &platform, &alice, &["sethome", "sky", "dock"]);
    assert!(said(&bb, &platform, &alice, &["homes"]).contains("default\nsky dock"), "{}", alice.heard());
    assert!(run(&bb, &platform, &alice, &["go", "sky", "dock"]).contains("sky dock"));
    assert_eq!(said(&bb, &platform, &alice, &["deletehome"]).lines().next(), Some("The default home cannot be deleted. Use sethome to move it."));
}

#[test]
fn help_lists_only_what_the_sender_may_use() {
    let (bb, platform, alice, _bob, _) = two_islands();
    run(&bb, &platform, &alice, &["help"]);
    let help = alice.heard();
    for line in ["/island go", "/island sethome", "/island reset", "/island team invite <player>", "/island team kick"] {
        assert!(help.contains(line), "{line} missing from:\n{help}");
    }
    // Every command in both trees has a description.
    for root in [CommandSpec::player_root(), CommandSpec::admin_root()] {
        for spec in root.all() {
            assert!(bb.locales.has(&format!("{}.description", spec.locale_key())), "{} has no description", spec.permission);
        }
    }
    // Admin commands need the permission; the console has it.
    assert!(admin(&bb, &platform, &alice, &["info", "alice"]).contains("don't have the permission"));
    assert!(admin(&bb, &platform, &alice, &["info", "alice"]).contains("test.mod.info"));
}

#[test]
fn confirmable_commands_run_when_repeated_in_time() {
    let (bb, platform, alice, _bob, _) = two_islands();
    platform.advance(RESET_WAIT_MS);
    assert!(run(&bb, &platform, &alice, &["reset"]).contains("Type command again within 10s"));
    assert_eq!(bb.islands.lock().unwrap().island_of("Test", &PlayerId("alice".into())).unwrap().center.x, 0);
    // Extra words make it a different command, which confirms nothing.
    assert!(run(&bb, &platform, &alice, &["reset", "now"]).contains("/island reset"));
    assert_eq!(bb.islands.lock().unwrap().island_of("Test", &PlayerId("alice".into())).unwrap().center.x, 0);
    run(&bb, &platform, &alice, &["reset"]);
    assert_ne!(bb.islands.lock().unwrap().island_of("Test", &PlayerId("alice".into())).unwrap().center.z, 0);
}

#[test]
fn reset_gives_a_new_island_elsewhere_and_takes_the_team_with_it() {
    let (bb, platform, alice, bob, _) = two_islands();
    let world = platform.world.clone().unwrap();
    run(&bb, &platform, &alice, &["team", "invite", "bob"]);
    run(&bb, &platform, &bob, &["team", "accept"]);
    run(&bb, &platform, &bob, &["team", "accept"]);
    assert_eq!(bb.islands.lock().unwrap().len(), 1);

    // The old island's chunk is loaded when the command runs, so its block can be cleared.
    world.loaded.borrow_mut().push((0, 0));
    platform.advance(RESET_WAIT_MS);
    run(&bb, &platform, &alice, &["reset"]);
    world.loaded.borrow_mut().push((0, 0));
    run(&bb, &platform, &alice, &["reset"]);
    assert_eq!(world.get_block(BlockPos::new(0, 120, 0)), "minecraft:air");
    assert!(bob.heard().contains("the owner is resetting it"));
    let islands = bb.islands.lock().unwrap();
    assert_eq!(islands.len(), 1);
    assert!(islands.island_of("Test", &PlayerId("bob".into())).is_none());
    let new = islands.island_of("Test", &PlayerId("alice".into())).unwrap();
    assert_ne!((new.center.x, new.center.z), (0, 0), "the old position is not reused");
    assert_eq!(world.get_block(new.center), "minecraft:bedrock");
}

#[test]
fn only_the_first_island_ever_sets_the_time() {
    let (bb, platform, alice, _bob, _) = two_islands();
    // two_islands made two islands; resetting makes a third. None but the first counts.
    let islands = bb.islands.lock().unwrap();
    let first = islands.island_of("Test", &PlayerId("alice".into())).unwrap().clone();
    let second = islands.island_of("Test", &PlayerId("bob".into())).unwrap().clone();
    assert!(islands.is_first_ever(&first));
    assert!(!islands.is_first_ever(&second));
    drop(islands);
    platform.advance(RESET_WAIT_MS);
    run(&bb, &platform, &alice, &["reset"]);
    run(&bb, &platform, &alice, &["reset"]);
    let islands = bb.islands.lock().unwrap();
    let third = islands.island_of("Test", &PlayerId("alice".into())).unwrap();
    assert!(!islands.is_first_ever(third), "a reset island is not the first ever");
}

#[test]
fn a_team_forms_by_invitation_and_members_can_leave_or_be_kicked() {
    let (bb, platform, alice, bob, storage) = two_islands();
    let bob_id = PlayerId("bob".into());

    assert!(run(&bb, &platform, &alice, &["team", "invite", "alice"]).contains("cannot invite yourself"));
    assert!(run(&bb, &platform, &alice, &["team", "invite", "carol"]).contains("offline or doesn't exist"));
    assert!(run(&bb, &platform, &bob, &["team", "accept"]).contains("No one invited you"));

    assert!(run(&bb, &platform, &alice, &["team", "invite", "Bob"]).contains("Invitation sent to bob"));
    assert!(bob.heard().contains("alice has invited you"));
    // Bob has an island of his own, so he must confirm losing it.
    assert!(run(&bb, &platform, &bob, &["team", "accept"]).contains("Type command again"));
    assert!(bob.heard().contains("You will lose all"));
    assert_eq!(bb.islands.lock().unwrap().len(), 2);
    run(&bb, &platform, &bob, &["team", "accept"]);
    assert_eq!(bb.islands.lock().unwrap().len(), 1);
    assert_eq!(bob.at.borrow().as_ref().unwrap().1, [0.5, 121.0, 0.5], "bob is taken to the team island");
    assert!(alice.last_message().contains("bob joined your island"));
    assert_eq!(block_on(bb.check("test_world", BlockPos::new(1, 120, 1), &bob_id, "en_us", &async |_| false, Flag::BreakBlocks)), Ok(()));

    // Team rules.
    run(&bb, &platform, &alice, &["team"]);
    let listing = alice.heard();
    assert!(listing.contains("Members: 2/4") && listing.contains("Owner:\n o alice") && listing.contains("Member (1):\n o bob"), "{listing}");
    assert!(run(&bb, &platform, &alice, &["team", "leave"]).contains("Owners cannot leave"));
    assert!(run(&bb, &platform, &bob, &["team", "kick", "alice"]).contains("not the owner"));

    // Names are saved, so a member can be kicked by name after a restart, while offline.
    let bb = bentobox(storage);
    platform.online.borrow_mut().retain(|p| p.id != "bob");
    run(&bb, &platform, &alice, &["team", "kick", "BOB"]);
    assert!(run(&bb, &platform, &alice, &["team", "kick", "BOB"]).contains("bob has been kicked"));
    assert!(block_on(bb.check("test_world", BlockPos::new(1, 120, 1), &bob_id, "en_us", &async |_| false, Flag::BreakBlocks)).is_err());
    assert!(bb.islands.lock().unwrap().island_of("Test", &bob_id).is_none());
}

#[test]
fn a_member_can_leave_and_the_team_size_is_limited() {
    let (bb, platform, alice, bob, _) = two_islands();
    run(&bb, &platform, &alice, &["team", "invite", "bob"]);
    run(&bb, &platform, &bob, &["team", "accept"]);
    run(&bb, &platform, &bob, &["team", "accept"]);
    run(&bb, &platform, &bob, &["team", "leave"]);
    assert!(run(&bb, &platform, &bob, &["team", "leave"]).contains("You left this island"));
    assert!(alice.last_message().contains("bob left your island"));

    // Fill the island up to its limit of four.
    for name in ["carol", "dave", "erin"] {
        let p = platform.join(name);
        run(&bb, &platform, &alice, &["team", "invite", name]);
        assert!(run(&bb, &platform, &p, &["team", "accept"]).contains("Teleporting"), "{}", p.heard());
    }
    assert!(run(&bb, &platform, &alice, &["team", "invite", "bob"]).contains("island is full"));
    assert!(run(&bb, &platform, &bob, &["team", "reject"]).contains("No one invited you"));
}

#[test]
fn admins_can_inspect_resize_and_delete_islands_from_the_console() {
    let (bb, platform, _alice, _bob, _) = two_islands();
    let console = FakePlayer { id: "console", admin: true, console: true, ..Default::default() };

    assert!(admin(&bb, &platform, &console, &["info", "nobody"]).contains("unknown player"));
    admin(&bb, &platform, &console, &["info", "Bob"]);
    let info = console.heard();
    assert!(info.contains("Owner: bob (bob)") && info.contains("Island center: 0,120,800"), "{info}");
    assert!(info.contains("Protection range: 50"), "{info}");

    assert!(admin(&bb, &platform, &console, &["setrange", "bob", "500"]).contains("equal or less than 400"));
    assert!(admin(&bb, &platform, &console, &["setrange", "bob", "ten"]).contains("not a valid positive number"));
    assert!(admin(&bb, &platform, &console, &["setrange", "bob", "10"]).contains("range updated to 10"));
    let bob_id = PlayerId("bob".into());
    assert!(block_on(bb.check("test_world", BlockPos::new(11, 120, 800), &bob_id, "en_us", &async |_| false, Flag::PlaceBlocks)).is_err());

    assert!(admin(&bb, &platform, &console, &["delete", "bob"]).contains("Type command again"));
    assert!(admin(&bb, &platform, &console, &["delete", "bob"]).contains("Island at 0,120,800 has been successfully deleted"));
    assert!(bb.islands.lock().unwrap().island_of("Test", &bob_id).is_none());
    // The console cannot run player-only commands; with no arguments the admin command shows help.
    assert!(run(&bb, &platform, &console, &["sethome"]).contains("only available in-game"));
    admin(&bb, &platform, &console, &[]);
    assert!(console.heard().contains("/bbox setrange <player> <range>"));
}

#[test]
fn players_who_log_out_in_the_game_world_are_put_back_when_they_join() {
    let (bb, platform, alice, bob, storage) = two_islands();
    // Alice leaves from her island; Bob leaves from another world.
    *alice.at.borrow_mut() = Some(("test_world".into(), [3.5, 125.0, -2.5]));
    *bob.at.borrow_mut() = Some(("world".into(), [100.0, 64.0, 100.0]));
    bb.player_left(&platform, &alice);
    bb.player_left(&platform, &bob);

    // After a restart both join in the default world, where the server puts them.
    let bb = bentobox(storage);
    for p in [&alice, &bob] {
        *p.at.borrow_mut() = Some(("world".into(), [0.0, 64.0, 0.0]));
        bb.player_joined(&platform, p);
    }
    platform.run_ticks();
    assert_eq!(*alice.at.borrow(), Some(("test_world".to_string(), [3.5, 125.0, -2.5])));
    assert_eq!(bob.at.borrow().as_ref().unwrap().0, "world", "bob is left where the server put him");

    // If the island is gone by then, the player is not sent into the void.
    bb.player_left(&platform, &alice);
    let island = bb.islands.lock().unwrap().island_of("Test", &PlayerId("alice".into())).unwrap().clone();
    bb.islands.lock().unwrap().delete_island(&island.unique_id).unwrap();
    *alice.at.borrow_mut() = Some(("world".into(), [0.0, 64.0, 0.0]));
    bb.player_joined(&platform, &alice);
    platform.run_ticks();
    assert_eq!(alice.at.borrow().as_ref().unwrap().0, "world");
}

#[test]
fn deleting_an_island_removes_what_was_built_on_it_even_across_a_restart() {
    let (bb, platform, _alice, _bob, storage) = two_islands();
    let world = platform.world.clone().unwrap();
    let island = |name: &str| bb.islands.lock().unwrap().island_of("Test", &PlayerId(name.into())).unwrap().clone();
    let (a, b) = (island("alice").center, island("bob").center);
    // Each player has built far from the centre.
    let (a_build, b_build) = (BlockPos::new(a.x + 37, 90, a.z - 21), BlockPos::new(b.x + 37, 90, b.z - 21));
    for pos in [a_build, b_build] {
        world.blocks.borrow_mut().insert(pos, "minecraft:cobblestone".into());
    }
    // Someone is still standing on Alice's island: its chunk is in use.
    let in_use = (a_build.x >> 4, a_build.z >> 4);
    world.loaded.borrow_mut().push(in_use);

    let console = FakePlayer { id: "console", admin: true, console: true, ..Default::default() };
    admin(&bb, &platform, &console, &["delete", "alice"]);
    admin(&bb, &platform, &console, &["delete", "alice"]);
    // The server stops before the work is done.
    assert_eq!(world.get_block(a_build), "minecraft:cobblestone");

    let bb = bentobox(storage.clone());
    world.loaded.borrow_mut().retain(|c| *c != in_use);
    platform.tasks.borrow_mut().clear();
    bb.resume_deletions(&platform);
    platform.run_ticks();
    assert_eq!(world.get_block(a_build), "minecraft:air");
    assert_eq!(world.get_block(b_build), "minecraft:cobblestone", "other islands are untouched");
    assert!(storage.list("IslandDeletion").unwrap().is_empty(), "the finished work is forgotten");
}

#[test]
fn holograms_replace_each_other_and_expire_on_their_own_timer() {
    let (bb, platform, ..) = two_islands();
    let world = platform.world.clone().unwrap();
    let (w, at) = ("test_world", [0.5, 121.1, 0.5]);
    let shown = || world.texts.borrow().iter().map(|(_, text)| text.clone()).collect::<Vec<_>>();

    block_on(bb.apply(&platform, w, vec![Effect::Hologram { at, text: "first".into(), ticks: Some(5) }]));
    block_on(bb.show_hologram(&platform, w, at, "second", None));
    assert_eq!(shown(), ["second"], "one hologram per spot");
    // The first one's timer runs out: it must not take the second one with it.
    platform.run_ticks();
    assert_eq!(shown(), ["second"]);

    block_on(bb.show_hologram(&platform, w, at, "third", Some(5)));
    platform.run_ticks();
    assert!(shown().is_empty(), "a timed hologram goes when its time is up");

    block_on(bb.show_hologram(&platform, w, at, "fourth", None));
    block_on(bb.apply(&platform, w, vec![Effect::RemoveHologram { at }]));
    assert!(shown().is_empty());

    let sound = Effect::Sound { at, sound: "minecraft:entity.zombie.ambient".into(), volume: 1.0, pitch: 1.0 };
    block_on(bb.apply(&platform, w, vec![sound]));
    assert_eq!(*world.sounds.borrow(), ["minecraft:entity.zombie.ambient"]);
}

#[test]
fn a_biome_effect_covers_the_cube_around_its_centre() {
    let (bb, platform, ..) = two_islands();
    let world = platform.world.clone().unwrap();
    let effect = Effect::Biome { center: BlockPos::new(0, 120, 0), radius: 4, biome: "minecraft:desert".into() };
    block_on(bb.apply(&platform, "test_world", vec![effect]));
    let biomes = world.biomes.borrow();
    // Biomes are set in cells of 4 blocks: 3 cells each way reach from -4 to +4.
    assert_eq!(biomes.len(), 27);
    for corner in [BlockPos::new(-4, 116, -4), BlockPos::new(4, 124, 4), BlockPos::new(0, 120, 0)] {
        assert_eq!(biomes.get(&corner).map(String::as_str), Some("minecraft:desert"), "{corner:?}");
    }
    assert!(!biomes.contains_key(&BlockPos::new(8, 120, 0)));
}

#[test]
fn arguments_are_named_from_the_help_text_and_completed() {
    let (bb, platform, alice, bob, _) = two_islands();
    let spec = |root, path: &[&str]| bb.spec_at(root, path).unwrap().clone();
    assert_eq!(bb.parameters(&spec(Root::Admin, &["setrange"])), ["player", "range"]);
    assert_eq!(bb.parameters(&spec(Root::Player, &["team", "invite"])), ["player"]);
    assert!(bb.parameters(&spec(Root::Player, &["team"])).is_empty());

    let complete = |user: &FakePlayer, root, path: &[&str], index, typed| bb.tab_complete(&platform, user, root, path, index, typed);
    assert_eq!(complete(&alice, Root::Admin, &["setrange"], 0, ""), ["alice", "bob"]);
    assert_eq!(complete(&alice, Root::Admin, &["setrange"], 0, "B"), ["bob"]);
    assert!(complete(&alice, Root::Admin, &["setrange"], 1, "").is_empty(), "a number has nothing to offer");
    // Kick offers the sender's team, not everyone online.
    assert!(complete(&alice, Root::Player, &["team", "kick"], 0, "").is_empty());
    run(&bb, &platform, &alice, &["team", "invite", "bob"]);
    run(&bb, &platform, &bob, &["team", "accept"]);
    run(&bb, &platform, &bob, &["team", "accept"]);
    assert_eq!(complete(&alice, Root::Player, &["team", "kick"], 0, ""), ["bob"]);
}

/// The server only passes on arguments it was told of, and those come from the help text.
#[test]
fn commands_that_complete_an_argument_name_it_in_their_help() {
    let (bb, ..) = two_islands();
    for root in [Root::Player, Root::Admin] {
        for spec in bb.command_tree(root).all() {
            let named = bb.parameters(spec).len();
            assert!(named >= spec.completes.len(), "{} completes {} arguments and names {named}", spec.locale_key(), spec.completes.len());
        }
    }
}

#[test]
fn info_without_a_name_is_about_the_island_the_sender_stands_on() {
    let (bb, platform, alice, _bob, _) = two_islands();
    let op = FakePlayer { id: "op", admin: true, ..Default::default() };
    platform.online.borrow_mut().push(op.clone());
    let bobs = bb.islands.lock().unwrap().island_of("Test", &PlayerId("bob".into())).unwrap().center;
    *op.at.borrow_mut() = Some(("test_world".into(), [f64::from(bobs.x) + 3.0, 130.0, f64::from(bobs.z) - 7.0]));
    admin(&bb, &platform, &op, &["info"]);
    assert!(op.heard().contains("Owner: bob") && op.heard().contains("UUID:"), "{}", op.heard());

    // Players have the same command, with less detail.
    run(&bb, &platform, &alice, &["info"]);
    assert!(alice.heard().contains("Owner: alice") && !alice.heard().contains("UUID:"), "{}", alice.heard());
    run(&bb, &platform, &alice, &["info", "bob"]);
    assert!(alice.heard().contains("Owner: bob"));

    // Nowhere near an island, and from the console.
    *op.at.borrow_mut() = Some(("test_world".into(), [5000.0, 130.0, 5000.0]));
    assert!(admin(&bb, &platform, &op, &["info"]).contains("You are not on an island"));
    let console = FakePlayer { id: "console", admin: true, console: true, ..Default::default() };
    assert!(admin(&bb, &platform, &console, &["info"]).contains("/bbox info"));
}

#[test]
fn starting_an_island_or_joining_a_team_sets_the_worlds_game_mode() {
    let (bb, platform, alice, bob, _) = two_islands();
    assert_eq!(*alice.game_mode.borrow(), "SURVIVAL");
    // Going home later leaves the player's game mode alone.
    *alice.game_mode.borrow_mut() = "CREATIVE".into();
    run(&bb, &platform, &alice, &[]);
    assert_eq!(*alice.game_mode.borrow(), "CREATIVE");
    *bob.game_mode.borrow_mut() = "CREATIVE".into();
    run(&bb, &platform, &alice, &["team", "invite", "bob"]);
    run(&bb, &platform, &bob, &["team", "accept"]);
    run(&bb, &platform, &bob, &["team", "accept"]);
    assert_eq!(*bob.game_mode.borrow(), "SURVIVAL");
}

#[test]
fn ambient_effects_show_once_on_each_island_that_has_a_player_and_is_loaded() {
    let (bb, platform, alice, bob, _) = two_islands();
    let world = platform.world.clone().unwrap();
    let center = |name: &str| bb.islands.lock().unwrap().island_of("Test", &PlayerId(name.into())).unwrap().center;
    let (a, b) = (center("alice"), center("bob"));
    // Both players stand on Alice's island; nobody is on Bob's.
    *bob.at.borrow_mut() = alice.at.borrow().clone();
    world.loaded.borrow_mut().push((a.x >> 4, a.z >> 4));
    block_on(bb.ambient(&platform));
    assert_eq!(*world.particles.borrow(), [([f64::from(a.x), f64::from(a.y), f64::from(a.z)], "minecraft:enchant".to_string())]);

    // An island whose centre is not loaded is skipped, as is a player in another world.
    world.particles.borrow_mut().clear();
    *bob.at.borrow_mut() = Some(("test_world".into(), [f64::from(b.x), 121.0, f64::from(b.z)]));
    *alice.at.borrow_mut() = Some(("world".into(), [f64::from(a.x), 121.0, f64::from(a.z)]));
    block_on(bb.ambient(&platform));
    assert!(world.particles.borrow().is_empty());
}

#[test]
fn commands_run_as_console_or_player_with_names_filled_in() {
    let (bb, platform, _alice, bob, _) = two_islands();
    let commands = vec!["give [player] stone".to_string(), "[SUDO]say hi [owner]".to_string(), "nonsense".to_string()];
    let effect = Effect::Commands { owner: Some(PlayerId("alice".into())), commands, what: "test".into() };
    // Bob caused it on Alice's island.
    block_on(bb.apply_for(&platform, "test_world", Some(&bob.id()), vec![effect.clone()]));
    let ran = std::mem::take(&mut *platform.commands.borrow_mut());
    assert_eq!(ran, ["console: give bob stone", "bob: say hi alice", "console: nonsense", "ERROR Could not execute test command: nonsense"]);

    // Nobody caused it: the owner stands in. If they are offline, their own commands cannot run.
    platform.online.borrow_mut().retain(|p| p.id != "alice");
    block_on(bb.apply(&platform, "test_world", vec![effect]));
    let ran = std::mem::take(&mut *platform.commands.borrow_mut());
    assert_eq!(
        ran,
        [
            "console: give alice stone",
            "console: nonsense",
            "ERROR Could not execute test command: [SUDO]say hi alice",
            "ERROR Could not execute test command: nonsense"
        ]
    );

    // This game mode's own commands are run directly, never through the server.
    platform.online.borrow_mut().push(FakePlayer { id: "alice", ..Default::default() });
    let own = vec!["bbox setrange bob 10".to_string(), "[SUDO]/island sethome".to_string()];
    let effect = Effect::Commands { owner: Some(PlayerId("alice".into())), commands: own, what: "test".into() };
    block_on(bb.apply_for(&platform, "test_world", Some(&bob.id()), vec![effect]));
    assert_eq!(*platform.commands.borrow(), ["LOG Island range updated to 10."]);
    assert_eq!(bb.islands.lock().unwrap().island_of("Test", &bob.id()).unwrap().protection_range, 10);
    assert!(bob.heard().contains("home"), "{}", bob.heard());
}

#[test]
fn ranks_are_given_and_taken_with_the_team_commands() {
    let (bb, platform, alice, bob, _) = two_islands();
    let carol = platform.join("carol");
    run(&bb, &platform, &carol, &["team"]); // so that her name is known
    let rank = |name: &str| bb.islands.lock().unwrap().island_of("Test", &alice.id()).unwrap().rank_of(&PlayerId(name.into()));
    let team = |user: &FakePlayer, command: &str, name: &str| run(&bb, &platform, user, &["team", command, name]);

    // Trust and coop give a rank without making someone part of the team.
    assert_eq!(team(&alice, "trust", "alice"), "Trust in yourself!");
    assert_eq!(team(&alice, "trust", "carol"), "You trusted carol.");
    assert_eq!(carol.last_message(), "You are trusted by alice!");
    assert_eq!(rank("carol"), RanksManager::TRUSTED_RANK);
    assert_eq!(team(&alice, "trust", "carol"), "Player is already trusted!");
    assert_eq!(team(&alice, "coop", "carol"), "Player already has a rank!");
    assert!(!run(&bb, &platform, &alice, &["team"]).is_empty());
    assert!(alice.heard().contains("Members: 1/4"), "a trusted player is not a team member: {}", alice.heard());
    assert_eq!(team(&alice, "uncoop", "carol"), "Player is not cooped!");
    assert_eq!(team(&alice, "untrust", "carol"), "carol is no longer trusted on your island.");
    assert_eq!(rank("carol"), RanksManager::VISITOR_RANK);
    assert_eq!(team(&alice, "coop", "carol"), "You cooped carol.");
    assert_eq!(rank("carol"), RanksManager::COOP_RANK);

    // Promotion needs a team, and stops short of owner.
    assert_eq!(team(&alice, "promote", "carol"), "You do not have a team!");
    run(&bb, &platform, &alice, &["team", "invite", "bob"]);
    run(&bb, &platform, &bob, &["team", "accept"]);
    run(&bb, &platform, &bob, &["team", "accept"]);
    assert_eq!(team(&alice, "promote", "carol"), "Player must be an island member!");
    assert_eq!(team(&alice, "demote", "bob"), "Player cannot be demoted any further!");
    assert_eq!(team(&alice, "promote", "bob"), "Promoted bob to Sub-Owner");
    assert_eq!(team(&alice, "promote", "bob"), "Player cannot be promoted any further!");
    assert_eq!(team(&bob, "demote", "alice"), "Your rank is not high enough to do that! (Sub-Owner)");
    assert_eq!(team(&alice, "demote", "bob"), "Demoted bob to Member");

    // Handing the island over leaves the old owner as sub-owner.
    assert_eq!(team(&bob, "setowner", "alice"), "You are not the owner of the island!");
    assert_eq!(team(&alice, "setowner", "carol"), "That player is not part of your island team!");
    assert_eq!(team(&alice, "setowner", "bob"), "bob is now the island owner!");
    assert_eq!(bob.last_message(), "You are now the island owner!");
    let island = bb.islands.lock().unwrap().island_of("Test", &alice.id()).unwrap().clone();
    assert_eq!((island.owner, rank("alice"), rank("bob")), (Some(bob.id()), RanksManager::SUB_OWNER_RANK, RanksManager::OWNER_RANK));

    // Coop lasts only while someone of the team is online.
    platform.online.borrow_mut().retain(|p| p.id != "alice");
    bb.player_left(&platform, &alice);
    assert_eq!(rank("carol"), RanksManager::COOP_RANK, "bob is still online");
    platform.online.borrow_mut().retain(|p| p.id != "bob");
    bb.player_left(&platform, &bob);
    assert_eq!(rank("carol"), RanksManager::VISITOR_RANK);
    assert!(carol.last_message().contains("logged off"), "{}", carol.last_message());
}

#[test]
fn the_settings_panel_shows_each_flag_and_a_click_changes_its_rank() {
    let (bb, platform, alice, bob, _) = two_islands();
    run(&bb, &platform, &alice, &["settings"]);
    let shown = || platform.panels.borrow()[&alice.id()].clone();
    let item = |name: &str| shown().items.into_iter().find(|i| text::to_plain(&i.name) == name).unwrap();
    let lore = |name: &str| item(name).lore.iter().map(|l| text::to_plain(l)).collect::<Vec<_>>().join("|");
    assert_eq!(text::to_plain(&shown().title), "Protection");
    // Laid out as Java BentoBox's template says: tabs and reset on the top row, the
    // flags from the second row in the order of their names, the rest background.
    let at = |slot: u32| shown().items.into_iter().find(|i| i.slot == slot).unwrap();
    assert_eq!((shown().rows, shown().items.len()), (6, 54));
    assert_eq!((at(1).icon.as_str(), text::to_plain(&at(1).name), at(1).glow), ("minecraft:shield", "Protection".to_string(), true));
    assert_eq!((at(8).icon.as_str(), at(8).id.as_str()), ("minecraft:tnt", "reset"));
    assert_eq!(text::to_plain(&at(9).name), "All containers");
    assert_eq!((at(0).icon.as_str(), at(0).name.as_str(), at(0).id.as_str()), ("minecraft:light_blue_stained_glass_pane", " ", ""));
    // The top row: the settings tab, who may change settings, the lock, and the mode.
    assert_eq!((text::to_plain(&at(2).name), at(2).id.as_str(), at(2).glow), ("Settings".to_string(), "tab:SETTING", false));
    assert_eq!((at(4).id.as_str(), at(5).id.as_str()), ("CHANGE_SETTINGS", "LOCK"));
    assert_eq!((at(7).icon.as_str(), text::to_plain(&at(7).name), at(7).id.as_str()), ("minecraft:iron_ingot", "Basic Settings".to_string(), "mode"));
    assert!(text::to_plain(at(7).lore.last().unwrap()).contains("Click to switch to the Advanced Settings"), "{:?}", at(7).lore);
    // Basic mode shows the basic flags, on one page.
    let listed = || shown().items.iter().filter(|i| i.slot >= 9 && bb.flag(&i.id).is_some()).count();
    let of_mode = |mode: Mode| Flag::ALL.iter().filter(|f| f.kind() == FlagKind::Protection && f.mode() <= mode).count();
    assert_eq!(listed(), of_mode(Mode::Basic));
    assert!([46, 52].iter().all(|slot| at(*slot).id.is_empty() && at(*slot).icon.ends_with("glass_pane")));
    assert_eq!(item("Break blocks").icon, "minecraft:stone_pickaxe");
    assert!(lore("Break blocks").ends_with("Allowed for:|- Visitor|- Coop|- Trusted|- Member|- Sub-Owner|- Owner"), "{}", lore("Break blocks"));
    let has = |line: &str| item("Break blocks").lore.contains(&line.to_string());
    assert!(has("<dark_aqua>- </dark_aqua><red>Visitor</red>"), "ranks below the flag's are shown blocked");
    assert!(has("<dark_aqua>- </dark_aqua><dark_green>Member</dark_green>") && has("<dark_aqua>- </dark_aqua><green>Owner</green>"));

    // A left click lets the next rank up only; a right click goes back down.
    let click = |player: &FakePlayer, name: &str, click: Click| {
        let slot = item(name).slot;
        assert!(bb.panel_click(&platform, &player.id(), slot, click));
        platform.run_ticks();
    };
    let rank = || bb.islands.lock().unwrap().island_of("Test", &alice.id()).unwrap().flags.get("BREAK_BLOCKS").copied();
    click(&alice, "Break blocks", Click::Left);
    assert_eq!(rank(), Some(RanksManager::SUB_OWNER_RANK));
    assert!(has("<dark_aqua>- </dark_aqua><red>Member</red>"), "the panel is redrawn");
    click(&alice, "Break blocks", Click::Right);
    click(&alice, "Break blocks", Click::Right);
    assert_eq!(rank(), Some(RanksManager::TRUSTED_RANK));
    // The flag now lets a trusted player break blocks.
    run(&bb, &platform, &alice, &["team", "trust", "bob"]);
    assert!(block_on(bb.check("test_world", BlockPos::new(1, 120, 0), &bob.id(), "en_us", &async |_| false, Flag::BreakBlocks)).is_ok());

    // Only the owner changes settings: Bob looking at Alice's panel cannot.
    let panel = shown();
    block_on(bb.open_panel(&platform, &bob, panel.clone()));
    assert!(bb.panel_click(&platform, &bob.id(), item("Break blocks").slot, Click::Left));
    platform.run_ticks();
    assert_eq!(rank(), Some(RanksManager::TRUSTED_RANK));
    assert_eq!(bob.last_message(), "Your rank is not high enough to do that! (Trusted)");
    // Unless the island lets his rank: the owner sets who may change settings, from
    // member up, and only the owner.
    let lore = |name: &str| item(name).lore.iter().map(|l| text::to_plain(l)).collect::<Vec<_>>().join("|");
    assert!(lore("Change Settings").ends_with("- Member|- Sub-Owner|- Owner"), "{}", lore("Change Settings"));
    run(&bb, &platform, &alice, &["team", "untrust", "bob"]);
    run(&bb, &platform, &alice, &["team", "invite", "bob"]);
    run(&bb, &platform, &bob, &["team", "accept"]);
    run(&bb, &platform, &bob, &["team", "accept"]);
    click(&alice, "Change Settings", Click::Right);
    click(&alice, "Change Settings", Click::Right);
    let island = || bb.islands.lock().unwrap().island_of("Test", &alice.id()).cloned().unwrap();
    assert_eq!(island().flags.get("CHANGE_SETTINGS"), Some(&RanksManager::MEMBER_RANK));
    block_on(bb.open_panel(&platform, &bob, panel.clone()));
    assert!(bb.panel_click(&platform, &bob.id(), item("Break blocks").slot, Click::Left));
    platform.run_ticks();
    assert_eq!(rank(), Some(RanksManager::MEMBER_RANK));
    assert!(bb.panel_click(&platform, &bob.id(), item("Change Settings").slot, Click::Left));
    platform.run_ticks();
    assert_eq!(bob.last_message(), "Your rank is not high enough to do that! (Member)");
    assert_eq!(island().flags.get("CHANGE_SETTINGS"), Some(&RanksManager::MEMBER_RANK));
    // With no panel open a click is nobody's business.
    bb.panel_closed(&bob.id());
    assert!(!bb.panel_click(&platform, &bob.id(), 0, Click::Left));
}

#[test]
fn banned_and_expelled_players_are_sent_off_the_island() {
    let (bb, platform, alice, bob, _) = two_islands();
    let carol = platform.join("carol");
    run(&bb, &platform, &carol, &["team"]); // so that her name is known
    let visit = |player: &FakePlayer| *player.at.borrow_mut() = Some(("test_world".into(), [3.5, 121.0, 0.5]));
    let whereabouts = |player: &FakePlayer| player.at.borrow().clone().unwrap();
    let at_home = |player: &FakePlayer| {
        let (world, at) = whereabouts(player);
        let island = bb.islands.lock().unwrap().island_of("Test", &player.id()).cloned().unwrap();
        world == island.world && island.on_island(at[0].floor() as i32, at[2].floor() as i32)
    };

    // Expelling sends a visitor to their own island, or to spawn if they have none.
    assert_eq!(run(&bb, &platform, &alice, &["expel", "bob"]), "That player is not on your island!");
    visit(&bob);
    visit(&carol);
    assert_eq!(run(&bb, &platform, &alice, &["expel", "bob"]), "You expelled bob from the island.");
    assert!(bob.heard().contains("alice expelled you from the island!"), "{}", bob.heard());
    assert!(at_home(&bob), "back on his own island");
    run(&bb, &platform, &alice, &["expel", "carol"]);
    assert_eq!(whereabouts(&carol).0, "world");
    assert_eq!(run(&bb, &platform, &alice, &["expel", "alice"]), "You cannot expel yourself!");

    // Banning does the same and keeps them off.
    visit(&bob);
    assert_eq!(run(&bb, &platform, &alice, &["ban", "bob"]), "bob is now banned from your island.");
    assert!(bob.heard().contains("alice banned you from their island!"));
    assert!(at_home(&bob));
    assert_eq!(run(&bb, &platform, &alice, &["ban", "bob"]), "Player is already banned.");
    assert_eq!(run(&bb, &platform, &alice, &["banlist"]), "bob");
    assert_eq!(bb.tab_complete(&platform, &alice, Root::Player, &["unban"], 0, ""), vec!["bob"]);
    visit(&bob);
    block_on(bb.ambient(&platform));
    platform.run_ticks();
    assert!(bob.heard().contains("You are banned from this island!"));
    assert!(at_home(&bob));
    assert!(
        block_on(bb.check("test_world", BlockPos::new(1, 120, 0), &bob.id(), "en_us", &async |_| false, Flag::CraftingTable)).is_err(),
        "not even what visitors may do"
    );
    // The team list does not show the banned.
    run(&bb, &platform, &alice, &["team"]);
    assert!(!alice.heard().contains("Banned"), "{}", alice.heard());

    assert_eq!(run(&bb, &platform, &alice, &["unban", "bob"]), "bob is now unbanned from your island.");
    assert_eq!(bob.last_message(), "alice unbanned you from their island!");
    assert_eq!(run(&bb, &platform, &alice, &["banlist"]), "No one is banned on this island.");
    // A team member is kicked first.
    run(&bb, &platform, &alice, &["team", "invite", "carol"]);
    run(&bb, &platform, &carol, &["team", "accept"]);
    assert_eq!(run(&bb, &platform, &alice, &["ban", "carol"]), "Kick the team member first, then ban.");
}

#[test]
fn admins_can_visit_islands_and_change_ranks_teams_and_settings() {
    let (bb, platform, alice, bob, _) = two_islands();
    let carol = platform.join("carol");
    run(&bb, &platform, &carol, &["team"]); // so that her name is known
    let admin = platform.join_admin("admin");
    let adm = |args: &[&str]| {
        block_on(bb.command(&platform, &admin, Root::Admin, args));
        platform.run_ticks();
        admin.last_message()
    };
    let island_of = |player: &FakePlayer| bb.islands.lock().unwrap().island_of("Test", &player.id()).cloned();

    // Going to a player's island.
    adm(&["tp", "bob"]);
    assert_eq!(admin.at.borrow().as_ref().unwrap().1, [0.5, 121.0, 800.5]);
    assert_eq!(adm(&["tp", "carol"]), "That player has no island!");

    // Ranks.
    assert_eq!(adm(&["getrank", "bob"]), "Rank is Owner on bob's island.");
    assert_eq!(adm(&["getrank", "carol", "alice"]), "Rank is Visitor on alice's island.");
    assert_eq!(adm(&["setrank", "carol", "trusted", "alice"]), "Rank set from Visitor to Trusted on alice's island.");
    assert_eq!(carol.last_message(), "An admin set your rank on alice's island to Trusted.");
    assert_eq!(adm(&["setrank", "carol", "Trusted", "alice"]), "carol is already Trusted on this island.");
    assert_eq!(adm(&["setrank", "carol", "visitor", "alice"]), "Rank must be higher than visitor.");
    assert!(adm(&["setrank", "carol", "king", "alice"]).starts_with("Unknown rank king. Choose one of: coop, trusted, member, sub-owner"));
    assert!(adm(&["setrank", "alice", "member"]).starts_with("You cannot set or change the owner's rank."));
    assert_eq!(adm(&["setrank", "bob", "member", "alice"]), "bob has an island. Unregister or delete them first!");
    assert_eq!(bb.tab_complete(&platform, &admin, Root::Admin, &["setrank"], 1, "s"), vec!["sub-owner"]);

    // Teams.
    assert_eq!(adm(&["team", "add", "alice", "bob"]), "bob has an island. Unregister or delete them first!");
    assert_eq!(adm(&["team", "add", "alice", "carol"]), "carol has been added to alice's island.");
    assert_eq!(island_of(&carol).unwrap().unique_id, island_of(&alice).unwrap().unique_id);
    assert!(adm(&["team", "kick", "alice"]).starts_with("You cannot kick the owner."));
    assert_eq!(adm(&["team", "setowner", "carol"]), "carol is now the owner of this island.");
    let island = island_of(&alice).unwrap();
    assert_eq!((island.owner.clone(), island.rank_of(&alice.id())), (Some(carol.id()), RanksManager::SUB_OWNER_RANK));
    assert_eq!(adm(&["team", "setowner", "carol"]), "carol is already the owner of this island!");
    assert_eq!(adm(&["team", "disband", "alice"]), "Not owner! Use disband carol.");
    assert_eq!(adm(&["team", "disband", "carol"]), "carol's team has been disbanded.");
    assert_eq!(alice.last_message(), "Admin disbanded your team!");
    assert!(island_of(&alice).is_none());
    assert_eq!(adm(&["team", "add", "carol", "alice"]), "alice has been added to carol's island.");
    assert_eq!(adm(&["team", "kick", "alice"]), "alice has been kicked from carol's island.");
    assert_eq!(adm(&["team", "kick", "alice"]), "This player is not in a team.");

    // Settings: an admin opens and changes any island's, and can put them all back.
    adm(&["settings", "bob"]);
    let slot = platform.panels.borrow()[&admin.id()].items.iter().find(|i| i.id == "BREAK_BLOCKS").map(|i| i.slot).unwrap();
    assert!(bb.panel_click(&platform, &admin.id(), slot, Click::Left));
    platform.run_ticks();
    assert_eq!(island_of(&bob).unwrap().flags.len(), 1);
    adm(&["resetflags"]);
    assert!(admin.heard().contains("This will reset the flag(s) to default for all Islands!"), "{}", admin.heard());
    assert_eq!(adm(&["resetflags"]), "Successfully reset all Islands' flags to the default settings.");
    assert!(island_of(&bob).unwrap().flags.is_empty());
    assert_eq!(adm(&["resetflags", "nonsense"]), "Unknown setting");

    block_on(bb.command(&platform, &admin, Root::Admin, &["version"]));
    assert!(admin.heard().contains("BentoBox-rs"));
}

#[test]
fn an_owner_can_name_the_island() {
    let (bb, platform, alice, _bob, _) = two_islands();
    assert_eq!(run(&bb, &platform, &alice, &["setname", "abc"]), "Too short. Minimum size is 4 characters.");
    assert_eq!(run(&bb, &platform, &alice, &["setname", "a", "very", "long", "name", "for", "an", "island"]), "Too long. Maximum size is 20 characters.");
    assert_eq!(run(&bb, &platform, &alice, &["setname", "Sky", "Garden"]), "Successfully set your island's name to Sky Garden.");
    assert!(said(&bb, &platform, &alice, &["info"]).contains("Name: Sky Garden"));
    let console = FakePlayer { id: "console", admin: true, console: true, ..Default::default() };
    block_on(bb.command(&platform, &console, Root::Admin, &["resetname", "alice"]));
    assert_eq!(console.last_message(), "Successfully reset alice's island name.");
    assert!(!said(&bb, &platform, &alice, &["info"]).contains("Name:"));
    run(&bb, &platform, &alice, &["setname", "Sky", "Garden"]);
    assert_eq!(run(&bb, &platform, &alice, &["resetname"]), "Successfully reset your island name.");
}

#[test]
fn the_reset_button_puts_an_islands_settings_back() {
    let (bb, platform, alice, _bob, _) = two_islands();
    run(&bb, &platform, &alice, &["settings"]);
    let slot = |id: &str| platform.panels.borrow()[&alice.id()].items.iter().find(|i| i.id == id).map(|i| i.slot).unwrap();
    let flags = || bb.islands.lock().unwrap().island_of("Test", &alice.id()).unwrap().flags.len();
    assert!(bb.panel_click(&platform, &alice.id(), slot("BREAK_BLOCKS"), Click::Left));
    platform.run_ticks();
    assert_eq!(flags(), 1);
    assert!(bb.panel_click(&platform, &alice.id(), slot("reset"), Click::Right));
    platform.run_ticks();
    assert_eq!(flags(), 0);
}

#[test]
fn a_panel_template_places_styles_and_pages_buttons() {
    use crate::templates::{Button, PanelTemplate, Templates};
    let yaml = r#"
my_panel:
  title: "Things [page]"
  type: INVENTORY
  background:
    icon: GRAY_STAINED_GLASS_PANE
    title: "&b&r"
  border:
    icon: BLACK_STAINED_GLASS_PANE
    title: "&b&r"
  force-shown: []
  content:
    2:
      2: thing
      3: thing
      4:
        icon: BARRIER
        title: general.success
        description: "Costs [price]"
        data:
          type: SPECIAL
        actions:
          buy:
            click-type: RIGHT
            tooltip: "Right click to buy"
      5:
        data:
          type: MISSING
        fallback:
          icon: paper[custom_data={a:1}]
          data:
            type: NOTE
  reusable:
    thing:
      data:
        type: THING
      actions:
        pick:
          click-type: LEFT
"#;
    let template = PanelTemplate::parse(yaml).unwrap();
    assert_eq!((template.count("THING"), template.border.is_some(), template.content.len()), (2, true, 4));
    assert!(PanelTemplate::parse("p:\n  content:\n    9:\n      1: x\n").unwrap_err().contains("rows are numbered"));
    assert!(PanelTemplate::parse("p:\n  content:\n    1:\n      1: nothing\n").unwrap_err().contains("no reusable button"));

    let mut bb = Arc::try_unwrap(bentobox(Arc::new(MemoryStorage::default()))).ok().unwrap();
    let mut templates = Templates::default();
    templates.add(None, &[("my_panel", yaml)]);
    bb.templates = crate::Reloadable::new(templates);
    let panel = bb.build_panel("my_panel", "mine", "ctx", "en_us", &[("page", "1")], |button, nth| match button.kind().as_str() {
        "THING" => (nth == 0).then(|| Button::new("minecraft:apple", "Apple").describe("Tasty").id("apple")),
        "SPECIAL" => Some(Button::new("minecraft:stone", "ignored").var("price", "5").id("buy")),
        "NOTE" => Some(Button::new("minecraft:stone", "Note")),
        _ => None,
    });
    let at = |slot: u32| panel.items.iter().find(|i| i.slot == slot).unwrap().clone();
    // A border adds a row above and below: three rows, every slot filled.
    assert_eq!((panel.title.as_str(), panel.rows, panel.items.len(), panel.context.as_str()), ("Things 1", 3, 27, "ctx"));
    assert_eq!((at(0).icon.as_str(), at(14).icon.as_str()), ("minecraft:black_stained_glass_pane", "minecraft:gray_stained_glass_pane"));
    // The first THING is made by code; the second was left out, so background shows.
    assert_eq!((at(10).icon.as_str(), at(10).lore.clone(), at(10).clicks.clone()), ("minecraft:apple", vec!["Tasty".to_string()], vec![Click::Left]));
    assert_eq!(at(11).icon, "minecraft:gray_stained_glass_pane");
    // The template's icon, title and description win, with the button's values filled in.
    let special = panel.items.iter().find(|i| i.id == "buy").unwrap();
    assert_eq!((special.slot, special.icon.as_str(), text::to_plain(&special.name)), (12, "minecraft:barrier", "Success!".to_string()));
    assert_eq!(special.lore, vec!["Costs 5".to_string(), " ".to_string(), "Right click to buy".to_string()]);
    // A button that is not available gives way to its fallback.
    assert_eq!((at(13).icon.as_str(), at(13).name.as_str()), ("minecraft:paper", "Note"));
}

#[test]
fn json_file_storage_round_trips_and_rejects_bad_keys() {
    let dir = std::env::temp_dir().join(format!("bentobox-core-test-{}", std::process::id()));
    let s = JsonFileStorage::new(&dir);
    s.write("Island", "a_1", "{\"x\":1}").unwrap();
    assert_eq!(s.read("Island", "a_1").unwrap().as_deref(), Some("{\"x\":1}"));
    assert_eq!(s.list("Island").unwrap(), vec!["a_1"]);
    assert_eq!(s.read("Island", "nope").unwrap(), None);
    assert!(s.write("Island", "../escape", "{}").is_err());
    s.delete("Island", "a_1").unwrap();
    assert!(s.list("Island").unwrap().is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn every_shipped_language_loads_and_players_hear_their_own() {
    let (bb, platform, alice, _bob, _) = two_islands();
    let languages = bb.locales.languages();
    assert!(languages.len() >= 20 && languages.iter().any(|l| l == "en-US") && languages.iter().any(|l| l == "fr"), "{languages:?}");
    assert_eq!(bb.tr("en_us", "no.such.key", &[]), "no.such.key");
    assert_eq!(text::to_plain(&bb.tr("en_us", "general.errors.no-island", &[])), "You do not have an island!");

    // Two players, two languages, the same command.
    let pierre = FakePlayer { id: "pierre", language: "fr_fr", ..Default::default() };
    platform.online.borrow_mut().push(pierre.clone());
    let english = run(&bb, &platform, &alice, &["team", "kick", "nobody"]);
    let french = run(&bb, &platform, &pierre, &["sethome"]);
    assert_eq!(english, "That player is not in your team!");
    assert_ne!(french, "You do not have an island!");
    assert_eq!(french, text::to_plain(&bb.tr("fr", "general.errors.no-island", &[])));
    // Every language's protection message comes out as clean text.
    let mut bad = Vec::new();
    for language in languages {
        let hint = bb.tr(&language, "protection.flags.BREAK_BLOCKS.hint", &[]);
        let message = text::to_plain(&bb.tr(&language, "protection.protected", &[("description", &hint)]));
        if message.contains('[') || message.contains('<') || message.is_empty() {
            bad.push(language);
        }
    }
    assert!(bad.is_empty(), "{bad:?}");
}

#[test]
fn the_settings_panel_has_modes_tabs_and_settings() {
    let (bb, platform, alice, bob, _) = two_islands();
    run(&bb, &platform, &alice, &["settings"]);
    let shown = || platform.panels.borrow()[&alice.id()].clone();
    let click = |id: &str, click: Click| {
        let slot = shown().items.iter().find(|i| i.id == id).unwrap_or_else(|| panic!("no {id}")).slot;
        assert!(bb.panel_click(&platform, &alice.id(), slot, click));
        platform.run_ticks();
    };
    let listed = || shown().items.iter().filter(|i| i.slot >= 9 && bb.flag(&i.id).is_some()).count();
    let has = |id: &str| shown().items.iter().any(|i| i.id == id);
    let protection = |mode: Mode| Flag::ALL.iter().filter(|f| f.kind() == FlagKind::Protection && f.mode() <= mode).count();

    // Each click on the mode shows more: basic, advanced, expert, and round again.
    assert!(has("BREAK_BLOCKS") && !has("LEVER") && !has("BED"));
    click("mode", Click::Left);
    assert!(has("LEVER") && !has("BED"));
    assert_eq!(listed(), protection(Mode::Advanced));
    click("mode", Click::Right);
    // Expert has more flags than a page holds: the rest are a page on.
    assert_eq!((listed(), shown().context.ends_with("|PROTECTION|0")), (36, true));
    click("page:1", Click::Left);
    assert_eq!(listed(), protection(Mode::Expert) - 36);
    assert!(shown().context.ends_with("|PROTECTION|1") && has("page:0") && !has("page:2"));
    click("mode", Click::Left);
    assert_eq!(listed(), protection(Mode::Basic));

    // The settings tab has what is on or off for the island.
    click("tab:SETTING", Click::Left);
    assert_eq!((text::to_plain(&shown().title), listed()), ("Settings".to_string(), 1));
    let pvp = || shown().items.into_iter().find(|i| i.id == "PVP_OVERWORLD").unwrap();
    let lore = || pvp().lore.iter().map(|l| text::to_plain(l)).collect::<Vec<_>>().join("|");
    assert_eq!((pvp().icon.as_str(), text::to_plain(&pvp().name)), ("minecraft:arrow", "Overworld PVP".to_string()));
    assert!(lore().ends_with("Click to toggle.||Current setting: Disabled"), "{}", lore());
    // Fighting is off until the island turns it on, and everyone there is told.
    let on = BlockPos::new(1, 121, 0);
    assert_eq!(
        block_on(bb.check_hurt("test_world", on, &bob.id(), "en_us", &async |_| true, "minecraft:player")).unwrap_err(),
        "<red>PVP disabled in the Overworld</red>"
    );
    *bob.at.borrow_mut() = Some(("test_world".into(), [3.5, 121.0, 0.5]));
    click("PVP_OVERWORLD", Click::Left);
    assert!(lore().ends_with("Current setting: Active"), "{}", lore());
    assert!(bob.heard().contains("The PVP in the Overworld has been enabled."), "{}", bob.heard());
    assert_eq!(block_on(bb.check_hurt("test_world", on, &bob.id(), "en_us", &async |_| false, "player")), Ok(()));
    assert_eq!(block_on(bb.check_hurt("world", on, &bob.id(), "en_us", &async |_| false, "player")), Ok(()), "other worlds are not our business");
    // It cannot be turned straight off again.
    click("PVP_OVERWORLD", Click::Left);
    assert_eq!(alice.last_message(), "Setting is on cooldown");
    assert!(block_on(bb.check_hurt("test_world", on, &bob.id(), "en_us", &async |_| false, "player")).is_ok());

    // Mobs: visitors may fight monsters, and animals and villagers are the team's.
    assert_eq!(block_on(bb.check_hurt("test_world", on, &bob.id(), "en_us", &async |_| false, "minecraft:zombie")), Ok(()));
    assert!(block_on(bb.check_hurt("test_world", on, &bob.id(), "en_us", &async |_| false, "minecraft:cow")).unwrap_err().contains("Island protected"));
    assert_eq!(block_on(bb.check_hurt("test_world", on, &alice.id(), "en_us", &async |_| false, "minecraft:cow")), Ok(()));
    assert_eq!(block_on(bb.check_hurt("test_world", on, &bob.id(), "en_us", &async |_| true, "minecraft:villager")), Ok(()), "operators may");
    assert_eq!(block_on(bb.check("test_world", on, &bob.id(), "en_us", &async |_| false, Flag::ItemDrop)), Ok(()));

    // The reset button puts everything back.
    click("reset", Click::Left);
    assert!(bb.islands.lock().unwrap().island_of("Test", &alice.id()).unwrap().flags.is_empty());
}

#[test]
fn things_on_an_island_are_for_its_team() {
    let (bb, _, alice, bob, _) = two_islands();
    let at = BlockPos::new(3, 120, 0);
    let all = |player: &FakePlayer, flags: &[Flag]| block_on(bb.check_all("test_world", at, &player.id(), "en_us", &async |_| false, flags.iter().copied()));
    for used in ["item_frame", "minecraft:armor_stand", "chest_minecart", "furnace_minecart"] {
        assert!(all(&bob, Flag::for_use_of_entity(used, false)).is_err(), "{used}");
        assert_eq!(all(&alice, Flag::for_use_of_entity(used, false)), Ok(()), "{used}");
    }
    assert_eq!(all(&bob, Flag::for_use_of_entity("villager", false)), Ok(()), "visitors may trade, as in Java's config");
    assert_eq!(all(&bob, Flag::for_use_of_entity("oak_chest_boat", false)), Ok(()), "a ride");
    assert!(all(&bob, Flag::for_use_of_entity("oak_chest_boat", true)).is_err(), "its chest");
    for broken in ["glow_item_frame", "painting", "end_crystal", "tnt_minecart", "cherry_boat"] {
        assert!(block_on(bb.check_hurt("test_world", at, &bob.id(), "en_us", &async |_| false, broken)).is_err(), "{broken}");
    }
    for (item, block) in
        [("flint_and_steel", "stone"), ("fire_charge", "tnt"), ("end_crystal", "obsidian"), ("minecart", "powered_rail"), ("bone_meal", "dirt")]
            .into_iter()
            .chain([("carrot", "farmland"), ("lava_bucket", "cauldron"), ("bucket", "water_cauldron"), ("glass_bottle", "water_cauldron")])
    {
        assert!(all(&bob, Flag::for_item_used_on(item, block)).is_err(), "{item} on {block}");
    }
    assert!(Flag::for_item_used_on("minecart", "stone").is_empty() && Flag::for_item_used_on("bread", "stone").is_empty());
    assert!(Flag::for_item_used_on("carrot", "grass_block").is_empty(), "to eat");
    assert_eq!((Flag::for_arrow_in("minecraft:oak_button"), Flag::for_arrow_in("stone_button")), (Some(Flag::Button), None));
    // Off the islands, items may be picked up and nothing may be lit.
    let sea = BlockPos::new(5000, 120, 0);
    assert_eq!(block_on(bb.check("test_world", sea, &bob.id(), "en_us", &async |_| false, Flag::ItemPickup)), Ok(()));
    assert!(block_on(bb.check("test_world", sea, &bob.id(), "en_us", &async |_| false, Flag::FlintAndSteel)).is_err());
}

#[test]
fn settings_decide_what_fire_and_explosions_do() {
    let (bb, _, alice, _, _) = two_islands();
    let (w, on) = ("test_world", BlockPos::new(3, 120, 0));
    let off = BlockPos::new(5000, 120, 0);
    let set = |flag: Flag, value: i32| {
        let mut island = bb.islands.lock().unwrap().island_of("Test", &alice.id()).unwrap().clone();
        island.flags.insert(flag.id().into(), value);
        bb.islands.lock().unwrap().save(island).unwrap();
    };
    let left = |kind: &str, at: BlockPos| {
        let mut blocks = vec![on, off];
        bb.spare_from_blast(w, kind, at, &mut blocks);
        blocks
    };
    for kind in ["tnt", "creeper", "fireball"] {
        assert_eq!(left(kind, off), [on, off], "{kind}: everything is on at first");
    }
    set(Flag::TntDamage, crate::flags::OFF);
    assert_eq!(left("tnt", off), [off], "TNT outside spares the island");
    assert!(left("tnt_minecart", on).is_empty(), "and on it does nothing at all");
    assert!(!bb.blast_may_hurt(w, "tnt", on) && bb.blast_may_hurt(w, "tnt", off) && bb.blast_may_hurt(w, "creeper", on));
    assert_eq!(left("creeper", on), [on, off], "creepers have a setting of their own");
    set(Flag::CreeperBlockDamage, crate::flags::OFF);
    assert_eq!(left("creeper", on), [off]);
    assert_eq!(left("fireball", on), [on, off], "and neither is about fireballs");
    bb.set_world_flag(Flag::CreeperDamage, false).unwrap();
    assert!(left("creeper", off).is_empty());

    assert!(bb.fire_may(w, on, Flag::FireSpread) && bb.fire_may(w, on, Flag::FireBurning));
    set(Flag::FireSpread, crate::flags::OFF);
    assert!(!bb.fire_may(w, on, Flag::FireSpread) && bb.fire_may(w, on, Flag::FireBurning));
    assert!(bb.fire_may(w, off, Flag::FireSpread) && bb.fire_may("world", on, Flag::FireSpread));
}

#[test]
fn players_are_told_whose_island_they_come_to_and_leave() {
    let (bb, platform, alice, bob, _) = two_islands();
    let (on, off) = ([3.5, 120.0, 0.5], [5000.5, 120.0, 0.5]);
    let goes = |player: &FakePlayer, to: [f64; 3]| {
        let before = player.heard().len();
        assert!(block_on(bb.player_is_at(&platform, player, to)));
        player.heard()[before..].to_string()
    };
    goes(&bob, off);
    goes(&alice, off);
    assert!(goes(&bob, on).contains("Now entering alice's island."));
    assert_eq!(goes(&bob, on), "", "told once");
    assert!(goes(&alice, on).contains("Now entering your island: alice's island"));
    assert!(goes(&bob, off).contains("Now leaving alice's island."));
    bb.set_world_flag(Flag::EnterExitMessages, false).unwrap();
    assert_eq!(goes(&bob, on), "");
}

#[test]
fn visitors_are_spared_the_damage_an_admin_chooses() {
    let (bb, platform, alice, bob, _) = two_islands();
    let (w, on, off) = ("test_world", [3.5, 120.0, 0.5], [5000.5, 120.0, 0.5]);
    let spared = |player: &FakePlayer, at: [f64; 3], cause: &str| bb.visitor_is_spared(w, at, &player.id(), cause);
    assert!(spared(&bob, on, "FALL") && spared(&bob, off, "FALL") && spared(&bob, on, "VOID"));
    assert!(!spared(&alice, on, "FALL"), "not on an island of one's own");
    assert!(!spared(&bob, on, "KILL"));
    assert!(!bb.visitor_is_spared("world", on, &bob.id(), "FALL"));
    // An admin changes it in the panel the flag opens.
    let admin = FakePlayer { admin: true, ..platform.join("root") };
    block_on(bb.open_invincible_visitors(&platform, &admin));
    let state = |cause: &str| bb.panel_of(&admin.id()).unwrap().items.into_iter().find(|i| i.id == cause).unwrap().icon;
    assert_eq!((state("FALL").as_str(), state("KILL").as_str()), ("minecraft:green_shulker_box", "minecraft:red_shulker_box"));
    for cause in ["FALL", "KILL"] {
        block_on(bb.invincible_visitors_click(&platform, &admin, cause));
    }
    assert_eq!((state("FALL").as_str(), state("KILL").as_str()), ("minecraft:red_shulker_box", "minecraft:green_shulker_box"));
    assert!(!spared(&bob, on, "FALL") && spared(&bob, on, "KILL"));
    block_on(bb.invincible_visitors_click(&platform, &bob, "FALL"));
    assert!(!spared(&bob, on, "FALL"), "players cannot change it");
    // Where players may fight, nobody is spared.
    let mut island = bb.islands.lock().unwrap().island_of("Test", &alice.id()).unwrap().clone();
    island.flags.insert(Flag::PvpOverworld.id().into(), crate::flags::ON);
    bb.islands.lock().unwrap().save(island).unwrap();
    assert!(!spared(&bob, on, "KILL") && spared(&bob, off, "KILL"));
}

#[test]
fn monsters_are_thrown_back_from_a_player_who_comes_home() {
    let (bb, platform, alice, bob, _) = two_islands();
    let world = platform.world("test_world").unwrap();
    let home = [0.5, 120.0, 0.5];
    let put = |kind: &str, at: [f64; 3]| {
        let spec = crate::MobSpec { kind: kind.into(), ..Default::default() };
        block_on(world.spawn_mob(at, &spec, false)).unwrap()
    };
    let near = put("minecraft:zombie", [2.5, 120.0, 0.5]);
    let far = put("minecraft:zombie", [9.5, 120.0, 0.5]);
    let cow = put("minecraft:cow", [2.5, 120.0, 0.5]);
    let spared = put("minecraft:enderman", [2.5, 120.0, 0.5]);
    let x = |id| world.mobs.borrow()[id as usize].pos[0];
    bb.clear_monsters(&world, "test_world", &bob.id(), home);
    assert_eq!(x(near), 2.5, "not for a visitor");
    bb.clear_monsters(&world, "test_world", &alice.id(), home);
    assert_eq!((x(near), x(far), x(cow), x(spared)), (8.5, 9.5, 2.5, 2.5));
    bb.set_world_flag(Flag::RemoveMobs, false).unwrap();
    bb.clear_monsters(&world, "test_world", &alice.id(), [8.5, 120.0, 0.5]);
    assert_eq!(x(near), 8.5);
}

#[test]
fn visitors_keep_what_they_carry_if_the_world_says_so() {
    let (bb, platform, alice, bob, storage) = two_islands();
    let named = |id: &str| crate::Nbt::Compound([("id".to_string(), crate::Nbt::Text(id.into()))].into());
    let at = |player: &FakePlayer, x: f64| *player.at.borrow_mut() = Some(("test_world".into(), [x, 120.0, 0.5]));
    let kept = |player: &FakePlayer| block_on(bb.keeps_inventory(&platform, player));
    at(&bob, 3.5);
    at(&alice, 3.5);
    bob.state.borrow_mut().inventory = Some([(0, named("sword")), (1, named("bread"))].into());
    bob.state.borrow_mut().experience = Some((7, 3));
    assert!(!kept(&bob), "off unless the world says so");
    bb.set_world_flag(Flag::VisitorKeepInventory, true).unwrap();
    assert!(!kept(&alice), "at home things are dropped");
    bob.unsaveable.set(true);
    assert!(!kept(&bob), "what cannot be kept is dropped");
    bob.unsaveable.set(false);
    assert!(kept(&bob));
    // Dead, then back with nothing but what they have picked up.
    *bob.dead.borrow_mut() = true;
    bob.state.borrow_mut().inventory = Some([(0, named("dirt"))].into());
    bob.state.borrow_mut().experience = Some((0, 0));
    block_on(bb.player_is_at(&platform, &bob, [3.5, 120.0, 0.5]));
    assert_eq!(bob.state.borrow().inventory.as_ref().unwrap().len(), 1, "not while dead");
    *bob.dead.borrow_mut() = false;
    // The server may have been restarted meanwhile.
    let bb = bentobox(storage.clone());
    bb.look_for_kept(&bob.id());
    for _ in 0..2 {
        block_on(bb.player_is_at(&platform, &bob, [3.5, 120.0, 0.5]));
        let state = bob.state.borrow();
        assert_eq!(state.inventory, Some([(0, named("dirt")), (1, named("bread")), (2, named("sword"))].into()), "once");
        assert_eq!(state.experience, Some((7, 3)));
    }
}

#[test]
fn whoever_has_no_island_does_not_stay_where_there_is_nothing() {
    let (bb, platform, alice, _, _) = two_islands();
    let carol = platform.join("carol");
    let (on, off) = ([3.5, 120.0, 0.5], [5000.5, 70.0, 0.5]);
    assert!(bb.respawned_nowhere("test_world", off, &carol.id()));
    assert!(!bb.respawned_nowhere("test_world", on, &carol.id()), "on an island");
    assert!(!bb.respawned_nowhere("test_world", off, &alice.id()) && !bb.respawned_nowhere("world", off, &carol.id()));
}

#[test]
fn a_locked_island_is_closed_at_its_edge() {
    let (bb, _, alice, bob, _) = two_islands();
    let island = bb.islands.lock().unwrap().island_of("Test", &alice.id()).unwrap().clone();
    let edge = (0..).find(|x| !island.on_island(*x, 0)).unwrap();
    let (outside, inside) = (BlockPos::new(edge, 120, 0), BlockPos::new(edge - 1, 120, 0));
    let walks = |from, to| block_on(bb.may_walk(&bob, "test_world", from, to));
    assert!(walks(outside, inside), "open to visitors");
    let mut locked = island.clone();
    locked.flags.insert(Flag::Lock.id().into(), RanksManager::MEMBER_RANK);
    bb.islands.lock().unwrap().save(locked).unwrap();
    assert!(!walks(outside, inside));
    assert!(!walks(outside, inside));
    assert_eq!(bob.heard().matches("This island is locked!").count(), 1, "told once: {}", bob.heard());
    assert!(walks(inside, outside), "anyone may leave");
    assert!(walks(inside, BlockPos::new(edge - 2, 120, 0)), "and move about until sent away");
    assert!(block_on(bb.may_walk(&alice, "test_world", outside, inside)));
    assert!(block_on(bb.may_walk(&bob, "world", outside, inside)), "another world");
}

#[test]
fn a_locked_island_sends_visitors_away() {
    let (bb, platform, alice, bob, _) = two_islands();
    let visit = |player: &FakePlayer| *player.at.borrow_mut() = Some(("test_world".into(), [3.5, 121.0, 0.5]));
    let on_alices = |player: &FakePlayer| {
        let (_, at) = player.at.borrow().clone().unwrap();
        bb.islands.lock().unwrap().island_of("Test", &alice.id()).unwrap().on_island(at[0].floor() as i32, at[2].floor() as i32)
    };
    visit(&bob);
    block_on(bb.ambient(&platform));
    platform.run_ticks();
    assert!(on_alices(&bob), "visitors are welcome until the island is locked");

    // The lock goes from visitors up to members, and back round.
    run(&bb, &platform, &alice, &["settings"]);
    let shown = || platform.panels.borrow()[&alice.id()].clone();
    let lock = || shown().items.into_iter().find(|i| i.id == "LOCK").unwrap();
    let lore = || lock().lore.iter().map(|l| text::to_plain(l)).collect::<Vec<_>>().join("|");
    assert_eq!((lock().icon.as_str(), text::to_plain(&lock().name)), ("minecraft:tripwire_hook", "Lock island".to_string()));
    assert!(lore().ends_with("- Visitor|- Coop|- Trusted|- Member"), "{}", lore());
    for _ in 0..3 {
        assert!(bb.panel_click(&platform, &alice.id(), lock().slot, Click::Left));
        platform.run_ticks();
    }
    let island = || bb.islands.lock().unwrap().island_of("Test", &alice.id()).cloned().unwrap();
    assert_eq!(island().flags.get("LOCK"), Some(&RanksManager::MEMBER_RANK));
    assert!(bb.locked_out(&island(), &bob.id()) && !bb.locked_out(&island(), &alice.id()));
    block_on(bb.ambient(&platform));
    platform.run_ticks();
    assert!(bob.heard().contains("This island is locked!"), "{}", bob.heard());
    assert!(!on_alices(&bob), "sent home");
    // The owner stays, and so does someone allowed to be on locked islands.
    visit(&alice);
    let admin = platform.join_admin("admin");
    visit(&admin);
    block_on(bb.ambient(&platform));
    block_on(bb.ambient(&platform));
    platform.run_ticks();
    assert!(on_alices(&alice) && on_alices(&admin));
    assert_eq!(admin.heard().matches("This island is locked, but you have permission to bypass.").count(), 1, "{}", admin.heard());
    // One more click and it is open again.
    assert!(bb.panel_click(&platform, &alice.id(), lock().slot, Click::Left));
    platform.run_ticks();
    assert_eq!(island().flags.get("LOCK"), Some(&RanksManager::VISITOR_RANK));
    assert!(!bb.locked_out(&island(), &bob.id()));
}

#[test]
fn admins_hide_flags_and_set_the_worlds_settings() {
    let (bb, platform, alice, bob, storage) = two_islands();
    let boss = platform.join_admin("boss");
    let shown = |player: &FakePlayer| platform.panels.borrow()[&player.id()].clone();
    let click = |player: &FakePlayer, id: &str, click: Click| {
        let slot = shown(player).items.iter().find(|i| i.id == id).unwrap_or_else(|| panic!("no {id}")).slot;
        assert!(bb.panel_click(&platform, &player.id(), slot, click));
        platform.run_ticks();
    };
    let has = |player: &FakePlayer, id: &str| shown(player).items.iter().any(|i| i.id == id);

    // A shift-click by an admin hides a flag from players. Players' shift-clicks do nothing.
    run(&bb, &platform, &alice, &["settings"]);
    click(&alice, "ANVIL", Click::ShiftLeft);
    assert!(!bb.is_hidden(Flag::Anvil));
    admin(&bb, &platform, &boss, &["settings", "alice"]);
    click(&boss, "ANVIL", Click::ShiftLeft);
    assert!(bb.is_hidden(Flag::Anvil));
    let anvil = shown(&boss).items.into_iter().find(|i| i.id == "ANVIL").unwrap();
    assert!(anvil.glow && anvil.lore.iter().any(|l| text::to_plain(l) == "Curse of Vanishing"), "admins still see it, marked");
    run(&bb, &platform, &alice, &["settings"]);
    assert!(!has(&alice, "ANVIL") && has(&alice, "BREAK_BLOCKS"));
    // The flag still works, and what was hidden stays hidden after a restart.
    assert!(block_on(bb.check("test_world", BlockPos::new(1, 120, 0), &bob.id(), "en_us", &async |_| false, Flag::Anvil)).is_err());
    assert!(bentobox(storage.clone()).is_hidden(Flag::Anvil));
    click(&boss, "ANVIL", Click::ShiftLeft);
    assert!(!bb.is_hidden(Flag::Anvil));

    // With no player named the admin gets the world's settings.
    admin(&bb, &platform, &boss, &["settings"]);
    assert_eq!(shown(&boss).context, "|WORLD_SETTING|0");
    assert_eq!(text::to_plain(&shown(&boss).title), "BentoBox Settings");
    assert!(has(&boss, "tab:WORLD_DEFAULTS") && has(&boss, "tab:ISLAND_DEFAULTS") && !has(&boss, "tab:PROTECTION") && !has(&boss, "reset"));
    // Expert mode shows where players respawn; turned off, the server decides.
    click(&boss, "mode", Click::Left);
    click(&boss, "mode", Click::Left);
    assert!(bb.respawn_point("test_world", &alice.id()).is_some());
    click(&boss, "ISLAND_RESPAWN", Click::Left);
    assert!(!bb.world_flag(Flag::IslandRespawn) && bb.respawn_point("test_world", &alice.id()).is_none());
    click(&boss, "ISLAND_RESPAWN", Click::Left);
    assert!(bb.respawn_point("test_world", &alice.id()).is_some());

    // Outside islands nothing is allowed until an admin says so.
    let outside = BlockPos::new(5000, 120, 0);
    assert!(block_on(bb.check("test_world", outside, &bob.id(), "en_us", &async |_| false, Flag::PlaceBlocks)).is_err());
    click(&boss, "tab:WORLD_DEFAULTS", Click::Left);
    click(&boss, "PLACE_BLOCKS", Click::Left);
    assert_eq!(block_on(bb.check("test_world", outside, &bob.id(), "en_us", &async |_| false, Flag::PlaceBlocks)), Ok(()));
    assert!(
        block_on(bb.check("test_world", BlockPos::new(1, 120, 0), &bob.id(), "en_us", &async |_| false, Flag::PlaceBlocks)).is_err(),
        "islands keep their own"
    );

    // The defaults are for islands that have not chosen: Alice has, Bob has not.
    run(&bb, &platform, &alice, &["settings"]);
    click(&alice, "DOOR", Click::Right);
    let door = |owner: &FakePlayer| {
        let island = bb.islands.lock().unwrap().island_of("Test", &owner.id()).cloned().unwrap();
        bb.flag_value(&island, Flag::Door)
    };
    assert_eq!((door(&alice), door(&bob)), (RanksManager::TRUSTED_RANK, RanksManager::MEMBER_RANK));
    click(&boss, "mode", Click::Left); // back to basic, where doors are on the first page
    click(&boss, "tab:ISLAND_DEFAULTS", Click::Left);
    assert!(has(&boss, "LOCK") && has(&boss, "CHANGE_SETTINGS") && has(&boss, "PVP_OVERWORLD"));
    click(&boss, "DOOR", Click::Left);
    click(&boss, "PVP_OVERWORLD", Click::Left);
    assert_eq!((door(&alice), door(&bob)), (RanksManager::TRUSTED_RANK, RanksManager::SUB_OWNER_RANK));
    assert!(block_on(bb.check_hurt("test_world", BlockPos::new(1, 121, 0), &bob.id(), "en_us", &async |_| false, "player")).is_ok());
    // Players cannot get at the world's settings.
    let panel = shown(&boss);
    block_on(bb.open_panel(&platform, &bob, panel));
    click(&bob, "DOOR", Click::Left);
    assert_eq!(door(&bob), RanksManager::SUB_OWNER_RANK);
    assert!(bob.last_message().starts_with("Your rank is not high enough"), "{}", bob.last_message());
    // The config gives the starting values.
    let mut world = WorldSettings { world_name: "test_world".into(), ..Default::default() };
    world.default_island_flags.insert("DOOR".into(), 0);
    world.hidden_flags.push("BED".into());
    world.flags.insert("ISLAND_RESPAWN".into(), false);
    let text = toml::to_string(&world).unwrap();
    assert_eq!(crate::gamemode::parse_config::<WorldSettings>(&text).unwrap(), world);
}

#[test]
fn dialogs_confirm_invite_and_pick_a_home_and_chat_is_the_fallback() {
    let (bb, platform, alice, bob, _) = two_islands();
    let last = |player: &FakePlayer| player.dialogs.borrow().last().cloned().expect("a dialog");
    let press = |player: &FakePlayer, button: usize| {
        let id = last(player).buttons[button].1.clone();
        assert!(bb.dialog_click(&platform, &player.id(), &id));
        platform.run_ticks();
    };
    let plain = |lines: &[String]| lines.iter().map(|l| text::to_plain(l)).collect::<Vec<_>>();

    // Without dialogs a reset is confirmed by typing it again.
    platform.advance(RESET_WAIT_MS);
    assert_eq!(run(&bb, &platform, &alice, &["reset"]), "Type command again within 10s to confirm.");
    assert!(alice.dialogs.borrow().is_empty());
    platform.advance(11_000); // too late to confirm

    // With them the question is a dialog, and nothing is said in chat.
    alice.can_see_dialogs.set(true);
    bob.can_see_dialogs.set(true);
    alice.messages.borrow_mut().clear();
    run(&bb, &platform, &alice, &["reset"]);
    let dialog = last(&alice);
    assert_eq!(text::to_plain(&dialog.title), "Are you sure?");
    assert_eq!(plain(&dialog.body).last().unwrap(), "Confirm to proceed, or cancel to abort.");
    assert_eq!(dialog.buttons.iter().map(|(label, _)| text::to_plain(label)).collect::<Vec<_>>(), ["Confirm", "Cancel"]);
    assert!(dialog.buttons[0].1.starts_with("bentobox:dialog/test/") && dialog.closable);
    assert!(!alice.heard().contains("Type command again"), "{}", alice.heard());
    // Cancel forgets it.
    let before = bb.islands.lock().unwrap().island_of("Test", &alice.id()).unwrap().unique_id.clone();
    let island_id = || bb.islands.lock().unwrap().island_of("Test", &alice.id()).unwrap().unique_id.clone();
    press(&alice, 1);
    assert_eq!(alice.last_message(), "Confirmation timeout - request cancelled.");
    assert_eq!(island_id(), before);
    // A button works once, and an old dialog's buttons not at all.
    let stale = dialog.buttons[0].1.clone();
    assert!(bb.dialog_click(&platform, &alice.id(), &stale));
    platform.run_ticks();
    assert_eq!(island_id(), before);
    // Confirm does what typing the command again does.
    run(&bb, &platform, &alice, &["reset"]);
    press(&alice, 0);
    assert_ne!(island_id(), before, "the island was reset");
    // Other plugins' buttons are not ours.
    assert!(!bb.dialog_click(&platform, &alice.id(), "other:thing/1/0"));
    assert!(!bb.dialog_click(&platform, &alice.id(), "bentobox:dialog/other/1/0"));

    // An invitation comes with buttons, as well as the messages. Declining tells both.
    run(&bb, &platform, &alice, &["team", "invite", "bob"]);
    let dialog = last(&bob);
    assert_eq!(text::to_plain(&dialog.title), "Team invite from alice");
    assert_eq!(plain(&dialog.body).len(), 2, "the invitation, and that his island will go: {:?}", dialog.body);
    assert_eq!(dialog.buttons.iter().map(|(label, _)| text::to_plain(label)).collect::<Vec<_>>(), ["Accept", "Decline"]);
    assert!(bob.heard().contains("alice has invited you") && bob.heard().contains("team accept to accept"), "{}", bob.heard());
    press(&bob, 1);
    assert!(!bb.islands.lock().unwrap().island_of("Test", &alice.id()).unwrap().is_team_member(&bob.id()));
    // Accepting from the dialog needs no second confirmation: it said what it costs.
    run(&bb, &platform, &alice, &["team", "invite", "bob"]);
    let shown = bob.dialogs.borrow().len();
    press(&bob, 0);
    assert!(bb.islands.lock().unwrap().island_of("Test", &alice.id()).unwrap().is_team_member(&bob.id()));
    assert_eq!(bob.dialogs.borrow().len(), shown, "no confirmation dialog on top");

    // With one home, go goes; with several it asks which.
    let shown = alice.dialogs.borrow().len();
    run(&bb, &platform, &alice, &["go"]);
    assert_eq!(alice.dialogs.borrow().len(), shown);
    run(&bb, &platform, &alice, &["sethome", "the", "farm"]);
    run(&bb, &platform, &alice, &["go"]);
    let dialog = last(&alice);
    assert_eq!(text::to_plain(&dialog.title), "Where would you like to go?");
    assert_eq!(dialog.buttons.iter().map(|(label, _)| label.as_str()).collect::<Vec<_>>(), ["default", "the farm"]);
    *alice.at.borrow_mut() = Some(("world".into(), [0.0, 64.0, 0.0]));
    press(&alice, 1);
    assert_eq!(alice.at.borrow().clone().unwrap().0, "test_world");

    // Each kind can be turned off in the config.
    let off = "[dialogs]\nconfirmations = false\ngo-picker = false\n";
    let world: WorldSettings = crate::gamemode::parse_config(off).unwrap();
    assert_eq!(world.dialogs, DialogSettings { confirmations: false, team_invites: true, go_picker: false });
}

#[test]
fn homes_are_renamed_by_answering_in_chat() {
    let (bb, platform, alice, bob, _) = two_islands();
    let homes = || bb.islands.lock().unwrap().island_of("Test", &alice.id()).unwrap().homes.keys().cloned().collect::<Vec<_>>();
    let say = |player: &FakePlayer, message: &str| {
        let taken = bb.chat(&platform, &player.id(), message);
        platform.run_ticks();
        taken
    };
    run(&bb, &platform, &alice, &["sethome", "farm"]);
    run(&bb, &platform, &alice, &["sethome", "mine"]);
    assert!(!say(&alice, "hello"), "chat is chat when nothing was asked");
    // An unknown home lists the ones there are.
    alice.messages.borrow_mut().clear();
    run(&bb, &platform, &alice, &["renamehome", "barn"]);
    assert!(alice.heard().starts_with("Unknown home name!"), "{}", alice.heard());
    // The new name is asked for, and the answer stays out of chat.
    alice.messages.borrow_mut().clear();
    run(&bb, &platform, &alice, &["renamehome", "farm"]);
    assert_eq!(alice.heard(), "Enter the new name\nType your answer in chat, or type cancel to cancel.");
    assert!(!say(&bob, "barn"), "only the one who was asked");
    assert!(say(&alice, "mine"));
    assert_eq!(alice.last_message(), "That name already exists, try another name.");
    assert!(!say(&alice, "barn"), "one answer for one question");
    run(&bb, &platform, &alice, &["renamehome", "farm"]);
    assert!(say(&alice, " the barn "));
    assert_eq!(alice.last_message(), "Success!");
    assert_eq!(homes(), ["mine", "the barn"]);
    // Cancelling, and answering too late.
    run(&bb, &platform, &alice, &["renamehome", "mine"]);
    assert!(say(&alice, "Cancel"));
    assert_eq!(alice.last_message(), "Confirmation timeout - request cancelled.");
    run(&bb, &platform, &alice, &["renamehome", "mine"]);
    platform.advance(61_000);
    assert!(!say(&alice, "pit"));
    assert_eq!(homes(), ["mine", "the barn"]);
    assert_eq!(bb.tab_complete(&platform, &alice, Root::Player, &["renamehome"], 0, "m"), vec!["mine"]);
}

#[test]
fn lock_near_and_uninvite() {
    let (bb, platform, alice, bob, _) = two_islands();
    let island = |player: &FakePlayer| bb.islands.lock().unwrap().island_of("Test", &player.id()).cloned().unwrap();

    // The lock command is the LOCK flag: members and up, or visitors again.
    *bob.at.borrow_mut() = Some(("test_world".into(), [3.5, 121.0, 0.5]));
    assert_eq!(run(&bb, &platform, &alice, &["lock"]), "Your island is now locked.");
    assert_eq!(island(&alice).flags.get("LOCK"), Some(&RanksManager::MEMBER_RANK));
    assert_eq!(bob.last_message(), "This island is now locked. You have been expelled.");
    block_on(bb.ambient(&platform));
    platform.run_ticks();
    assert!(!island(&alice).on_island(bob.position()[0].floor() as i32, bob.position()[2].floor() as i32));
    assert_eq!(run(&bb, &platform, &alice, &["lock"]), "Your island is now unlocked.");
    assert_eq!(island(&alice).flags.get("LOCK"), Some(&RanksManager::VISITOR_RANK));

    // Islands are made side by side, so each is the other's neighbour.
    let (a, b) = (island(&alice).center, island(&bob).center);
    let direction = match ((b.x - a.x).signum(), (b.z - a.z).signum()) {
        (1, 0) => "East",
        (-1, 0) => "West",
        (0, 1) => "South",
        _ => "North",
    };
    alice.messages.borrow_mut().clear();
    run(&bb, &platform, &alice, &["near"]);
    assert_eq!(alice.heard(), format!("The following islands are nearby:\n{direction}: bob"));
    let carol = platform.join("carol");
    assert_eq!(run(&bb, &platform, &carol, &["near"]), "You do not have an island!");

    // An invitation can be taken back.
    run(&bb, &platform, &carol, &["team"]); // so that her name is known
    assert_eq!(run(&bb, &platform, &alice, &["team", "uninvite", "carol"]), "carol has no pending invitation to your island.");
    run(&bb, &platform, &alice, &["team", "invite", "carol"]);
    assert_eq!(run(&bb, &platform, &bob, &["team", "uninvite", "carol"]), "carol has no pending invitation to your island.");
    assert_eq!(run(&bb, &platform, &alice, &["team", "uninvite", "carol"]), "Invitation to carol withdrawn.");
    assert!(run(&bb, &platform, &carol, &["team", "accept"]).contains("No one invited you"));
}

#[test]
fn admins_change_homes_ranges_and_team_sizes() {
    let (bb, platform, alice, bob, _) = two_islands();
    let admin_player = platform.join_admin("admin");
    let adm = |args: &[&str]| admin(&bb, &platform, &admin_player, args);
    let island = |player: &FakePlayer| bb.islands.lock().unwrap().island_of("Test", &player.id()).cloned().unwrap();

    // Homes: one by default, more when an admin says so.
    *alice.at.borrow_mut() = Some(("test_world".into(), [2.5, 121.0, 0.5]));
    assert!(adm(&["setmaxhomes", "alice", "0"]).contains("positive number"));
    assert_eq!(adm(&["setmaxhomes", "alice", "1"]), "alice - Set island max homes to 1");
    assert!(said(&bb, &platform, &alice, &["sethome", "farm"]).contains("maximum of 1 homes"));
    assert_eq!(adm(&["setmaxhomes", "alice", "2"]), "alice - Set island max homes to 2");
    assert!(said(&bb, &platform, &alice, &["sethome", "farm"]).contains("home has been set"));
    run(&bb, &platform, &alice, &["sethome"]);
    assert_eq!(island(&alice).homes.len(), 2);
    adm(&["resethome", "alice"]);
    assert_eq!(admin_player.heard().lines().rev().take(2).collect::<Vec<_>>(), ["Success!", "Home reset. alice"]);
    assert_eq!(island(&alice).homes.keys().collect::<Vec<_>>(), ["farm"]);
    assert!(adm(&["deletehomes", "alice"]).contains("again"), "asks first");
    assert_eq!(adm(&["deletehomes", "alice"]), "Success!");
    assert!(island(&alice).homes.is_empty());

    // Ranges.
    assert_eq!(adm(&["range", "set", "bob", "60"]), "Set island protection range to 60.");
    assert!(adm(&["range", "set", "bob", "60"]).contains("already set to 60"));
    assert!(adm(&["range", "add", "bob", "1000"]).contains("equal or less than 400"));
    assert!(adm(&["range", "add", "bob", "10"]).contains("protected range to 70 (+10)"));
    assert!(adm(&["range", "remove", "bob", "30"]).contains("protected range to 40 (-30)"));
    assert!(adm(&["range", "remove", "bob", "40"]).contains("greater than 1"));
    assert_eq!(adm(&["range", "reset", "bob"]), "Reset island protection range to 50.");
    assert_eq!(island(&bob).protection_range, 50);

    // Team sizes.
    assert_eq!(adm(&["team", "maxsize", "alice", "1"]), "Set alice's island max team size to 1.");
    let carol = platform.join("carol");
    assert!(run(&bb, &platform, &alice, &["team", "invite", "carol"]).contains("full"));
    assert_eq!(adm(&["team", "maxsize", "alice", "0"]), "Reset alice's island max team size to the world default (4).");
    assert!(run(&bb, &platform, &alice, &["team", "invite", "carol"]).contains("Invitation sent"));
    run(&bb, &platform, &carol, &["team", "accept"]);
    run(&bb, &platform, &carol, &["team", "accept"]);
    assert_eq!(island(&alice).team().count(), 2);

    // Everyone's team goes at once; owners stay.
    assert!(adm(&["team", "disbandall"]).contains("again"), "asks first");
    assert_eq!(adm(&["team", "disbandall"]), "Removed 1 members from 1 islands.");
    assert_eq!(island(&alice).team().count(), 1);

    // One player is sent to another's island.
    *bob.at.borrow_mut() = Some(("test_world".into(), [0.5, 121.0, 800.5]));
    assert!(adm(&["tpuser", "bob", "nobody"]).contains("unknown player"));
    assert_eq!(adm(&["tpuser", "bob", "alice"]), "Success!");
    assert!(island(&alice).on_island(bob.position()[0].floor() as i32, bob.position()[2].floor() as i32));
}

#[test]
fn admins_register_islands_switch_their_bypass_and_ask_why() {
    let (bb, platform, alice, bob, _) = two_islands();
    let admin_player = platform.join_admin("admin");
    let adm = |args: &[&str]| admin(&bb, &platform, &admin_player, args);
    let island_of = |player: &FakePlayer| bb.islands.lock().unwrap().island_of("Test", &player.id()).cloned();
    let center = island_of(&alice).unwrap().center;

    // Unregistering leaves the island without an owner; registering gives it one.
    assert!(adm(&["unregister", "alice"]).contains("again"), "asks first");
    assert_eq!(adm(&["unregister", "alice"]), format!("Unregistered alice from island at {},{},{}.", center.x, center.y, center.z));
    assert!(island_of(&alice).is_none());
    assert!(bb.island_at("test_world", center).is_some_and(|island| island.owner.is_none()));
    let carol = platform.join("carol");
    run(&bb, &platform, &carol, &["team"]); // so that her name is known
    *admin_player.at.borrow_mut() = Some(("test_world".into(), [0.5, 500.0, 0.5]));
    *admin_player.at.borrow_mut() = Some(("test_world".into(), [f64::from(center.x) + 0.5, 121.0, f64::from(center.z) + 0.5]));
    assert!(adm(&["register", "bob"]).contains("already"), "bob has an island");
    assert_eq!(adm(&["register", "carol"]), format!("Registered carol to island at {},{},{}.", center.x, center.y, center.z));
    assert_eq!(island_of(&carol).unwrap().center, center);
    assert!(adm(&["register", "alice"]).contains("already owned"));

    // An admin bypasses protection until they switch that off.
    let pos = island_of(&bob).unwrap().center;
    let check_at = |player: &FakePlayer, pos: BlockPos, flag: Flag| {
        block_on(bb.check("test_world", pos, &player.id(), "en_us", &async |node: &str| player.has_permission(node).await, flag))
    };
    let check = |player: &FakePlayer| check_at(player, pos, Flag::BreakBlocks);
    assert_eq!(check(&admin_player), Ok(()));
    adm(&["switch"]);
    assert!(admin_player.heard().contains("Removing protection bypass"));
    assert!(check(&admin_player).is_err());
    adm(&["switch"]);
    assert!(admin_player.heard().contains("Adding protection bypass"));
    assert_eq!(check(&admin_player), Ok(()));

    // Why: a player's checks are reported to the console.
    assert_eq!(adm(&["why", "carol"]), "Turning on console debug for carol.");
    let _ = check(&carol);
    let _ = check(&bob);
    block_on(bb.ambient(&platform));
    let logs = platform.commands.borrow().clone();
    assert_eq!(
        logs.iter().filter(|line| line.starts_with("LOG Why: ")).collect::<Vec<_>>(),
        [&format!("LOG Why: carol BREAK_BLOCKS - NOT_ALLOWED_ON_ISLAND in test_world at {},{},{}", pos.x, pos.y, pos.z)]
    );
    // Permissions let a moderator do all that is forbidden, or what one flag forbids,
    // everywhere or on islands only. Where they may do it anyway, that is the reason.
    let between = BlockPos::new(pos.x + 200, pos.y, pos.z);
    assert!(bb.island_at("test_world", between).is_none_or(|island| !island.on_island(between.x, between.z)));
    platform.commands.borrow_mut().clear();
    let why = |flag: Flag, at: BlockPos| {
        let result = check_at(&carol, at, flag);
        block_on(bb.ambient(&platform));
        let line = platform.commands.borrow_mut().drain(..).next_back().unwrap();
        let reason = line.split(" - ").nth(1).unwrap().split(' ').next().unwrap().to_string();
        assert_eq!(result.is_ok(), !reason.starts_with("NOT_"), "{line}");
        reason
    };
    assert_eq!(why(Flag::BreakBlocks, between), "NOT_ALLOWED_IN_WORLD");
    carol.grant("test.mod.bypass.BREAK_BLOCKS.island");
    assert_eq!(why(Flag::BreakBlocks, pos), "BYPASS_ISLAND");
    assert_eq!(why(Flag::BreakBlocks, between), "NOT_ALLOWED_IN_WORLD");
    assert_eq!(why(Flag::PlaceBlocks, pos), "NOT_ALLOWED_ON_ISLAND");
    carol.grant("test.mod.bypass.PLACE_BLOCKS.everywhere");
    assert_eq!([why(Flag::PlaceBlocks, pos), why(Flag::PlaceBlocks, between)], ["BYPASS_EVERYWHERE"; 2]);
    assert_eq!(why(Flag::Container, pos), "NOT_ALLOWED_ON_ISLAND");
    carol.grant("test.mod.bypassprotect");
    assert_eq!([why(Flag::Container, pos), why(Flag::BreakBlocks, between)], ["BYPASS_EVERYWHERE"; 2]);
    assert_eq!(why(Flag::BreakBlocks, island_of(&carol).unwrap().center), "RANK_ALLOWED");
    let registered: Vec<String> = bb.extra_permissions().into_iter().filter(|(.., everyone)| !everyone).map(|(node, ..)| node).collect();
    for node in ["mod.bypassprotect", "mod.bypass.BREAK_BLOCKS.island", "mod.bypass.BREAK_BLOCKS.everywhere"] {
        assert!(registered.iter().any(|other| other == node), "{node}");
    }
    assert_eq!(adm(&["why", "carol"]), "Turning off console debug for carol.");
}

#[test]
fn resets_are_limited_and_deaths_are_counted_and_admins_change_both() {
    let storage = Arc::new(MemoryStorage::default());
    let mut bb = bentobox(storage);
    Arc::get_mut(&mut bb).unwrap().game_mode.0.reset_limit = 2;
    let platform = FakePlatform::with_world(FakeWorld::default());
    let (alice, admin_player) = (platform.join("alice"), platform.join_admin("admin"));
    run(&bb, &platform, &alice, &[]);
    let adm = |args: &[&str]| admin(&bb, &platform, &admin_player, args);
    let id = alice.id();

    // A reset uses one of the two up; the player is told how many are left.
    platform.advance(RESET_WAIT_MS);
    assert!(said(&bb, &platform, &alice, &["reset"]).contains("You have 2 resets left"));
    run(&bb, &platform, &alice, &["reset"]);
    assert_eq!((bb.resets(&id), bb.resets_left(&id)), (1, Some(1)));

    // Admins set, add to, take from and clear the count.
    assert_eq!(adm(&["resets", "set", "alice", "2"]), "alice's island reset count is now 2 .");
    platform.advance(RESET_WAIT_MS);
    assert_eq!(run(&bb, &platform, &alice, &["reset"]), "You have no more resets left!");
    assert!(adm(&["resets", "remove", "alice", "5"]).contains("decreasing the total to 0"));
    assert!(adm(&["resets", "add", "alice", "1"]).contains("increasing the total to 1"));
    assert!(adm(&["resets", "set", "alice", "many"]).contains("positive number"));
    assert!(adm(&["resets", "set", "nobody", "1"]).contains("nobody"));
    assert_eq!(adm(&["resets", "reset", "alice"]), "Successfully reset alice's reset count to 0.");
    adm(&["resets", "set", "alice", "2"]);
    assert!(adm(&["resets", "reset", "@a"]).contains("again"), "asks first");
    assert_eq!(adm(&["resets", "reset", "@a"]), "Successfully reset everyone's reset count to 0.");
    assert_eq!(bb.resets(&id), 0);

    // Deaths in the game world are counted, up to the most the settings allow.
    bb.count_death("another_world", &id);
    assert_eq!(bb.deaths(&id), 0);
    for _ in 0..12 {
        bb.count_death("test_world", &id);
    }
    assert_eq!(bb.deaths(&id), 10);
    assert_eq!(adm(&["deaths", "set", "alice", "3"]), "Successfully set alice's deaths to 3.");
    assert!(adm(&["deaths", "add", "alice", "2"]).contains("increasing the total to 5"));
    assert!(adm(&["deaths", "remove", "alice", "1"]).contains("decreasing the total to 4"));
    admin_player.messages.borrow_mut().clear();
    adm(&["info", "alice"]);
    assert!(admin_player.heard().contains("Deaths: 4"));
    assert!(admin_player.heard().contains("Resets: 0 (Max: 2)"));
    assert_eq!(adm(&["deaths", "reset", "alice"]), "Successfully reset alice's deaths to 0.");

    // A new island starts the count of deaths again.
    bb.count_death("test_world", &id);
    platform.advance(RESET_WAIT_MS);
    run(&bb, &platform, &alice, &["reset"]);
    run(&bb, &platform, &alice, &["reset"]);
    assert_eq!((bb.deaths(&id), bb.resets(&id)), (0, 1));
}

#[test]
fn an_admin_makes_a_spawn_island_and_gives_islands_spawn_points() {
    let (bb, platform, alice, bob, _) = two_islands();
    let admin_player = platform.join_admin("admin");
    let adm = |args: &[&str]| admin(&bb, &platform, &admin_player, args);
    let island_of = |player: &FakePlayer| bb.islands.lock().unwrap().island_of("Test", &player.id()).cloned();
    let center = island_of(&alice).unwrap().center;
    assert_eq!(run(&bb, &platform, &bob, &["spawn"]), "There is no spawn in this gamemode.");

    // The island the admin stands on becomes the spawn; its owner loses it.
    *admin_player.at.borrow_mut() = Some(("test_world".into(), [0.5, 500.0, 99_999.5]));
    assert_eq!(adm(&["setspawn"]), "There is no island here.");
    let spot = [f64::from(center.x) + 3.5, 121.0, f64::from(center.z) + 0.5];
    platform.world.as_ref().unwrap().blocks.borrow_mut().insert(BlockPos::new(center.x + 3, 120, center.z), "minecraft:stone".into());
    *admin_player.at.borrow_mut() = Some(("test_world".into(), spot));
    assert!(adm(&["setspawn"]).contains("again"), "asks first");
    assert_eq!(adm(&["setspawn"]), "Successfully set this island as the spawn for this world.");
    assert!(island_of(&alice).is_none());
    let spawn = bb.spawn_island().unwrap();
    assert_eq!((spawn.center, spawn.owner.clone(), spawn.protection_range), (center, None, spawn.range));
    assert_eq!(said(&bb, &platform, &bob, &["spawn"]), "Teleporting you to the spawn.");
    assert_eq!(*bob.at.borrow(), Some(("test_world".to_string(), spot)));

    // A player with no island is sent there rather than to the server's spawn.
    block_on(bb.send_away(&platform, &alice));
    platform.run_ticks();
    assert_eq!(*alice.at.borrow(), Some(("test_world".to_string(), spot)));

    // Any island can be given a spawn point; the players on it are told.
    let bobs = island_of(&bob).unwrap().center;
    let point = [f64::from(bobs.x) + 0.5, 125.0, f64::from(bobs.z) + 2.5];
    *admin_player.at.borrow_mut() = Some(("test_world".into(), point));
    *bob.at.borrow_mut() = Some(("test_world".into(), [f64::from(bobs.x) + 0.5, 121.0, f64::from(bobs.z) + 0.5]));
    adm(&["setspawnpoint"]);
    adm(&["setspawnpoint"]);
    assert!(admin_player.heard().contains("Successfully set this location as the spawn point for this island."));
    assert_eq!(bob.last_message(), "admin changed the island spawn point.");
    assert_eq!(island_of(&bob).unwrap().spawn_points.get("NORMAL"), Some(&point));
}

#[test]
fn a_numbered_permission_gives_its_highest_number() {
    let (bb, _platform, alice, _, _) = two_islands();
    let value = |cap| block_on(bb.permission_value(&alice, "team.maxsize", 4, cap));
    assert_eq!(value(100), 4, "no permission: the default");
    alice.grant("test.team.maxsize.2");
    assert_eq!(value(100), 2, "a permission may be lower than the default");
    alice.grant("test.team.maxsize.7");
    alice.grant("test.coop.maxsize.9");
    assert_eq!(value(100), 7);
    assert_eq!(value(5), 2, "numbers above the cap are not looked for");
    // As in Java BentoBox, a star is no number.
    alice.grant("test.team.maxsize.*");
    assert_eq!(value(100), 4);
    let console = FakePlayer { console: true, ..FakePlayer::named("console") };
    console.grant("test.team.maxsize.7");
    assert_eq!(block_on(bb.permission_value(&console, "team.maxsize", 4, 100)), 4);
}

#[test]
fn the_owners_permission_sets_the_team_size_and_the_island_keeps_it() {
    let (bb, platform, alice, _bob, _) = two_islands();
    let island = || bb.own_island(&PlayerHandle::id(&alice)).unwrap();
    alice.grant("test.team.maxsize.1");
    assert!(run(&bb, &platform, &alice, &["team", "invite", "bob"]).contains("is full"));
    assert_eq!(island().max_team_size, Some(1));
    // The permission has gone, the number stays.
    alice.revoke("test.team.maxsize.1");
    assert!(run(&bb, &platform, &alice, &["team", "invite", "bob"]).contains("is full"));
    alice.grant("test.team.maxsize.6");
    assert!(said(&bb, &platform, &alice, &["team", "invite", "bob"]).contains("Invitation sent"));
    assert_eq!((island().max_team_size, bb.max_team_size(&island())), (Some(6), 6));
    assert!(said(&bb, &platform, &alice, &["team"]).contains('6'));
    // The world's own number is not kept on the island.
    alice.grant("test.team.maxsize.*");
    alice.revoke("test.team.maxsize.6");
    assert_eq!(island().max_team_size, Some(6));
    alice.revoke("test.team.maxsize.*");
    alice.grant("test.team.maxsize.4");
    run(&bb, &platform, &alice, &["team"]);
    assert_eq!(island().max_team_size, None);
}

#[test]
fn coop_and_trusted_players_are_limited_by_setting_and_permission() {
    let (bb, platform, alice, _bob, _) = two_islands();
    let island = || bb.own_island(&PlayerHandle::id(&alice)).unwrap();
    let (carol, dave) = (platform.join("carol"), platform.join("dave"));
    bb.player_joined(&platform, &carol);
    bb.player_joined(&platform, &dave);
    assert_eq!((bb.max_members(&island(), RanksManager::COOP_RANK), bb.max_members(&island(), RanksManager::TRUSTED_RANK)), (4, 4));
    alice.grant("test.coop.maxsize.1");
    alice.grant("test.trust.maxsize.1");
    assert!(run(&bb, &platform, &alice, &["team", "coop", "bob"]).contains("coop"));
    assert_eq!(island().rank_of(&PlayerHandle::id(&_bob)), RanksManager::COOP_RANK);
    assert_eq!(run(&bb, &platform, &alice, &["team", "coop", "carol"]), "You cannot coop anyone else.");
    assert_eq!(island().max_coop_size, Some(1));
    run(&bb, &platform, &alice, &["team", "trust", "carol"]);
    assert_eq!(island().rank_of(&PlayerHandle::id(&carol)), RanksManager::TRUSTED_RANK);
    assert_eq!(run(&bb, &platform, &alice, &["team", "trust", "dave"]), "You cannot trust anyone else. Watch your back!");
    assert_eq!(island().max_trusted_size, Some(1));
    // More room by permission.
    alice.grant("test.trust.maxsize.2");
    run(&bb, &platform, &alice, &["team", "trust", "dave"]);
    assert_eq!(island().rank_of(&PlayerHandle::id(&dave)), RanksManager::TRUSTED_RANK);
    // Taking a rank away is never refused.
    run(&bb, &platform, &alice, &["team", "uncoop", "bob"]);
    assert_eq!(island().rank_of(&PlayerHandle::id(&_bob)), RanksManager::VISITOR_RANK);
}

#[test]
fn the_owners_permission_sets_the_number_of_homes() {
    let (bb, platform, alice, _, _) = two_islands();
    let island = || bb.own_island(&PlayerHandle::id(&alice)).unwrap();
    *alice.at.borrow_mut() = Some(("test_world".into(), [1.5, 130.0, 1.5]));
    // The test world allows three homes; the permission takes that down to one.
    alice.grant("test.island.maxhomes.1");
    assert!(said(&bb, &platform, &alice, &["sethome", "farm"]).contains("maximum"));
    assert_eq!((island().max_homes, island().homes.contains_key("farm")), (Some(1), false));
    alice.grant("test.island.maxhomes.5");
    for home in ["farm", "mine", "tower", "dock"] {
        assert!(said(&bb, &platform, &alice, &["sethome", home]).contains("home has been set"), "{home}");
    }
    assert!(said(&bb, &platform, &alice, &["sethome", "sky"]).contains("maximum"));
    assert_eq!(island().max_homes, Some(5));
}

#[test]
fn joining_reads_the_owners_limits_and_protection_range() {
    let (bb, platform, alice, bob, _) = two_islands();
    let island = |p: &FakePlayer| bb.own_island(&PlayerHandle::id(p)).unwrap();
    let (before, distance) = (island(&alice).protection_range, island(&alice).range);
    assert!(before > 30 && distance > before, "{before} {distance}");
    bb.player_joined(&platform, &alice);
    platform.run_ticks();
    assert_eq!(island(&alice).protection_range, before);

    for node in ["test.island.range.30", "test.team.maxsize.8", "test.coop.maxsize.2", "test.trust.maxsize.3", "test.island.maxhomes.9"] {
        alice.grant(node);
    }
    alice.messages.borrow_mut().clear();
    bb.player_joined(&platform, &alice);
    bb.player_joined(&platform, &bob);
    platform.run_ticks();
    let now = island(&alice);
    assert_eq!((now.protection_range, now.max_team_size, now.max_coop_size, now.max_trusted_size, now.max_homes), (30, Some(8), Some(2), Some(3), Some(9)));
    assert!(alice.heard().contains("range updated to 30"), "{}", alice.heard());
    let log = format!("LOG Island protection range changed from {before} to 30 for alice due to permission.");
    assert!(platform.commands.borrow().contains(&log), "{:?}", platform.commands.borrow());
    // Bob has no such permissions and his island is as it was.
    let bobs = island(&bob);
    assert_eq!((bobs.protection_range, bobs.max_team_size, bobs.max_homes), (before, None, None));

    // The range goes up as well as down, but a permission for more than the island's
    // distance is not looked for.
    alice.grant(&format!("test.island.range.{distance}"));
    alice.grant(&format!("test.island.range.{}", distance + 50));
    bb.player_joined(&platform, &alice);
    platform.run_ticks();
    assert_eq!(island(&alice).protection_range, distance);
}

#[test]
fn cooldowns_follow_leaving_a_team_losing_a_rank_and_being_unbanned() {
    let (bb, platform, alice, bob, _storage) = two_islands();
    let wait = |seconds: u32| format!("You must wait {seconds}s before you can do that command again.");

    // A new island starts the reset cool down, which is in seconds.
    assert_eq!(run(&bb, &platform, &alice, &["reset"]), wait(300));
    platform.advance(299_000);
    assert_eq!(run(&bb, &platform, &alice, &["reset"]), wait(1));

    // Taking the coop rank away starts five minutes before it can be given back.
    assert_eq!(run(&bb, &platform, &alice, &["team", "coop", "bob"]), "You cooped bob.");
    run(&bb, &platform, &alice, &["team", "uncoop", "bob"]);
    assert_eq!(run(&bb, &platform, &alice, &["team", "coop", "bob"]), wait(300));
    // The cool down is the island's and the player's: bob's own island may coop alice.
    assert_eq!(run(&bb, &platform, &bob, &["team", "coop", "alice"]), "You cooped alice.");
    platform.advance(300_000);
    assert_eq!(run(&bb, &platform, &alice, &["team", "coop", "bob"]), "You cooped bob.");
    run(&bb, &platform, &alice, &["team", "uncoop", "bob"]);

    // The same for trust.
    run(&bb, &platform, &alice, &["team", "trust", "bob"]);
    run(&bb, &platform, &alice, &["team", "untrust", "bob"]);
    assert_eq!(run(&bb, &platform, &alice, &["team", "trust", "bob"]), wait(300));

    // Unbanning starts ten minutes before the player can be banned again.
    run(&bb, &platform, &alice, &["ban", "bob"]);
    run(&bb, &platform, &alice, &["unban", "bob"]);
    assert_eq!(run(&bb, &platform, &alice, &["ban", "bob"]), wait(600));
    // Operators and those with the bypass permission do not wait.
    let op = FakePlayer { admin: true, ..alice.clone() };
    assert_eq!(run(&bb, &platform, &op, &["ban", "bob"]), "bob is now banned from your island.");
    run(&bb, &platform, &alice, &["unban", "bob"]);

    // A player who leaves a team cannot be invited back for an hour.
    let join = || {
        run(&bb, &platform, &alice, &["team", "invite", "bob"]);
        run(&bb, &platform, &bob, &["team", "accept"]);
        run(&bb, &platform, &bob, &["team", "accept"]);
        assert!(bb.own_island(&bob.id()).ok().unwrap().is_team_member(&alice.id()));
    };
    join();
    run(&bb, &platform, &bob, &["team", "leave"]);
    run(&bb, &platform, &bob, &["team", "leave"]);
    assert_eq!(run(&bb, &platform, &alice, &["team", "invite", "bob"]), wait(3600));
    platform.advance(3_600_000);
    // Nor one who was kicked.
    join();
    run(&bb, &platform, &alice, &["team", "kick", "bob"]);
    run(&bb, &platform, &alice, &["team", "kick", "bob"]);
    assert_eq!(run(&bb, &platform, &alice, &["team", "invite", "bob"]), wait(3600));

    // A cool down of nothing is no cool down.
    bb.set_cooldown(platform.now_ms(), "test", "id", None, 0);
    assert_eq!(bb.cooldown_left(platform.now_ms(), "test", "id", None), None);
}

#[test]
fn a_reset_starts_the_reset_cooldown_even_when_making_an_island_does_not() {
    let mut bb = bentobox(Arc::new(MemoryStorage::default()));
    Arc::get_mut(&mut bb).unwrap().game_mode.0.reset_cooldown_on_create = false;
    let platform = FakePlatform::with_world(FakeWorld::default());
    let alice = platform.join("alice");
    run(&bb, &platform, &alice, &[]);
    run(&bb, &platform, &alice, &["reset"]);
    run(&bb, &platform, &alice, &["reset"]);
    assert_eq!(run(&bb, &platform, &alice, &["reset"]), "You must wait 300s before you can do that command again.");
}

#[test]
fn teleports_wait_for_the_player_to_stand_still() {
    let mut bb = bentobox(Arc::new(MemoryStorage::default()));
    Arc::get_mut(&mut bb).unwrap().game_mode.0.delay_time = 3;
    let platform = FakePlatform::with_world(FakeWorld::default());
    let alice = platform.join("alice");
    // Making an island is not a teleport to wait for.
    run(&bb, &platform, &alice, &[]);
    let home = alice.at.borrow().clone().expect("arrived on the new island");
    let away = ("test_world".to_string(), [50.5, 120.0, 50.5]);
    let ask = |words: &[&str]| {
        alice.messages.borrow_mut().clear();
        block_on(bb.command(&platform, &alice, Root::Player, words));
        platform.tick();
        alice.heard()
    };

    // The player is told to stand still, and goes when the time is up.
    *alice.at.borrow_mut() = Some(away.clone());
    assert_eq!(ask(&["go"]), "Do not move! Teleporting in 3 seconds");
    platform.tick();
    assert_eq!(alice.at.borrow().clone(), Some(away.clone()), "not yet");
    platform.run_ticks();
    assert_eq!(alice.at.borrow().clone(), Some(home.clone()));

    // Moving to another block calls it off; looking around within the block does not.
    *alice.at.borrow_mut() = Some(away.clone());
    ask(&["go"]);
    *alice.at.borrow_mut() = Some((away.0.clone(), [50.9, 120.0, 50.1]));
    platform.tick();
    *alice.at.borrow_mut() = Some((away.0.clone(), [51.5, 120.0, 50.5]));
    platform.run_ticks();
    assert_eq!(alice.last_message(), "You moved. Teleport cancelled!");
    assert_eq!(alice.at.borrow().as_ref().map(|at| at.1), Some([51.5, 120.0, 50.5]));

    // Asking again replaces the first request.
    ask(&["go"]);
    assert_eq!(ask(&["go"]), "Previous command cancelled\nDo not move! Teleporting in 3 seconds");
    platform.run_ticks();
    assert_eq!(alice.at.borrow().clone(), Some(home.clone()));

    // A player who leaves is forgotten.
    *alice.at.borrow_mut() = Some(away.clone());
    ask(&["go"]);
    bb.player_left(&platform, &alice);
    platform.run_ticks();
    assert_eq!(alice.at.borrow().clone(), Some(away.clone()));

    // Those with either bypass permission, which operators have, do not wait.
    alice.grant("test.mod.bypasscooldowns");
    assert!(!ask(&["go"]).contains("Do not move"));
    platform.run_ticks();
    assert_eq!(alice.at.borrow().clone(), Some(home));
    alice.revoke("test.mod.bypasscooldowns");
    *alice.at.borrow_mut() = Some(away);
    alice.grant("test.mod.bypassdelays");
    assert!(!ask(&["go"]).contains("Do not move"));
}

#[test]
fn a_lone_obsidian_block_is_scooped_back_into_lava_with_an_empty_bucket() {
    let (bb, platform, alice, bob, _) = two_islands();
    let world = platform.world.clone().unwrap();
    let home = alice.at.borrow().clone().unwrap().1.map(|v| v.floor() as i32);
    let (pos, above) = (BlockPos::new(home[0] + 2, home[1], home[2]), BlockPos::new(home[0] + 2, home[1] + 1, home[2]));
    world.loaded.borrow_mut().push((pos.x >> 4, pos.z >> 4));
    let obsidian = || world.blocks.borrow_mut().insert(pos, "minecraft:obsidian".into());
    let scoop = |player: &FakePlayer| block_on(bb.scoop_obsidian(&platform, player, pos, above));
    let lava = |player: &FakePlayer| player.items.borrow().get("minecraft:lava_bucket").copied().unwrap_or(0);
    obsidian();
    // Not without a bucket in the hand.
    assert!(!scoop(&alice));
    for player in [&alice, &bob] {
        *player.held.borrow_mut() = Some("minecraft:bucket".into());
        player.items.borrow_mut().insert("minecraft:bucket".into(), 2);
    }
    // Not on somebody else's island, and not in creative mode.
    *bob.at.borrow_mut() = alice.at.borrow().clone();
    assert!(!scoop(&bob));
    *alice.game_mode.borrow_mut() = "CREATIVE".into();
    assert!(!scoop(&alice));
    *alice.game_mode.borrow_mut() = "SURVIVAL".into();
    // Not with more obsidian close by: it may be a portal.
    let near = BlockPos::new(pos.x + 2, pos.y - 1, pos.z);
    world.blocks.borrow_mut().insert(near, "minecraft:obsidian".into());
    assert!(!scoop(&alice) && alice.messages.borrow().last().unwrap().contains("2-block radius"));
    world.blocks.borrow_mut().remove(&near);
    // Alone, it becomes a bucket of lava.
    assert!(scoop(&alice));
    assert_eq!((lava(&alice), alice.items.borrow()["minecraft:bucket"]), (1, 1));
    assert_eq!(world.blocks.borrow().get(&pos).map(String::as_str), Some("minecraft:air"));
    assert!(alice.messages.borrow().last().unwrap().contains("Be careful next time"));
    // Then the player waits a minute.
    obsidian();
    platform.advance(3_000);
    assert!(!scoop(&alice) && alice.messages.borrow().last().unwrap().contains("must wait"));
    // A second click right after is refused without saying so again.
    let told = alice.messages.borrow().len();
    assert!(!scoop(&alice) && alice.messages.borrow().len() == told);
    platform.advance(61_000);
    // The last bucket fills in the hand.
    assert!(scoop(&alice) && lava(&alice) == 2);
    assert_eq!(alice.held.borrow().as_deref(), Some("minecraft:lava_bucket"));
    *alice.held.borrow_mut() = Some("minecraft:bucket".into());
    alice.items.borrow_mut().insert("minecraft:bucket".into(), 1);
    // Those who skip cool downs do not wait.
    obsidian();
    alice.grant("test.mod.bypasscooldowns");
    assert!(scoop(&alice) && lava(&alice) == 3);
    alice.items.borrow_mut().insert("minecraft:bucket".into(), 1);
    *alice.held.borrow_mut() = Some("minecraft:bucket".into());
    // The world setting turns it off.
    platform.advance(61_000);
    obsidian();
    bb.set_world_flag(Flag::ObsidianScooping, false).unwrap();
    assert!(!scoop(&alice));
}

#[test]
fn joining_and_leaving_an_island_resets_players_and_runs_commands() {
    let storage = Arc::new(MemoryStorage::default());
    let load = |kicked_keep_inventory: bool| {
        let mut bb: BentoBox<TestMode> = BentoBox::load(&env(storage.clone())).unwrap();
        bb.game_mode.0 = WorldSettings {
            kicked_keep_inventory,
            on_join_reset: PlayerReset { experience: true, ..Default::default() },
            on_leave_reset: PlayerReset { inventory: true, hunger: true, ..Default::default() },
            on_join_commands: vec!["greet [player] of [owner]".into()],
            on_leave_commands: vec!["[SUDO]wave".into(), "nonsense [player]".into()],
            on_respawn_commands: vec!["heal [player]".into()],
            ..bb.game_mode.0.clone()
        };
        Arc::new(bb)
    };
    let bb = load(false);
    let platform = FakePlatform::with_world(FakeWorld::default());
    let (alice, bob) = (platform.join("alice"), platform.join("bob"));
    let commands = || std::mem::take(&mut *platform.commands.borrow_mut());
    let full = || PlayerState {
        inventory: Some([(0, Nbt::Compound(Default::default()))].into()),
        food: Some(3),
        experience: Some((7, 0)),
        health: Some(4.0),
        ..Default::default()
    };
    for player in [&alice, &bob] {
        *player.state.borrow_mut() = full();
    }
    let has = |player: &FakePlayer| {
        let state = player.state.borrow();
        (state.inventory.as_ref().is_some_and(|items| !items.is_empty()), state.food, state.experience.is_some(), state.health)
    };

    // A new island: what is reset on joining goes, and nothing else does.
    run(&bb, &platform, &alice, &[]);
    platform.run_ticks();
    assert_eq!((has(&alice), commands()), ((true, Some(3), false, Some(4.0)), vec!["console: greet alice of alice".to_string()]));
    // So it is for one who joins a team.
    run(&bb, &platform, &alice, &["team", "invite", "bob"]);
    run(&bb, &platform, &bob, &["team", "accept"]);
    platform.run_ticks();
    assert_eq!((has(&bob), commands()), ((true, Some(3), false, Some(4.0)), vec!["console: greet bob of alice".to_string()]));

    // Leaving takes the inventory. A command that fails is logged.
    run(&bb, &platform, &bob, &["team", "leave"]);
    run(&bb, &platform, &bob, &["team", "leave"]);
    assert_eq!(has(&bob), (false, None, false, Some(4.0)));
    let ran = commands();
    assert_eq!(ran[..2], ["bob: wave", "console: nonsense bob"]);
    assert!(ran[2].starts_with("ERROR Could not execute leave command for bob"), "{ran:?}");

    // One who is kicked while away loses it when they are next in the game, once.
    let back_on_team = |bb: &Arc<BentoBox<TestMode>>| {
        let mut island = bb.islands.lock().unwrap().island_of("Test", &alice.id()).unwrap().clone();
        island.members.insert(bob.id(), RanksManager::MEMBER_RANK);
        bb.islands.lock().unwrap().save(island).unwrap();
        *bob.state.borrow_mut() = full();
    };
    let kick = |bb: &Arc<BentoBox<TestMode>>| {
        back_on_team(bb);
        platform.online.borrow_mut().retain(|p| p.id != "bob");
        run(bb, &platform, &alice, &["team", "kick", "bob"]);
        run(bb, &platform, &alice, &["team", "kick", "bob"]);
        platform.online.borrow_mut().push(bob.clone());
    };
    kick(&bb);
    let bb = load(false);
    *bob.at.borrow_mut() = Some(("world".into(), [0.0, 64.0, 0.0]));
    block_on(bb.player_is_at(&platform, &bob, [0.0, 64.0, 0.0]));
    assert!(has(&bob).0, "not in another world");
    *bob.at.borrow_mut() = Some(("test_world".into(), [0.0, 121.0, 0.0]));
    block_on(bb.player_is_at(&platform, &bob, [0.0, 121.0, 0.0]));
    assert_eq!(has(&bob), (false, Some(3), true, Some(4.0)), "only the inventory is owed");
    *bob.state.borrow_mut() = full();
    block_on(bb.player_is_at(&platform, &bob, [0.0, 121.0, 0.0]));
    assert!(has(&bob).0, "and only once");

    // Unless the kicked keep theirs.
    let bb = load(true);
    kick(&bb);
    block_on(bb.player_is_at(&platform, &bob, [0.0, 121.0, 0.0]));
    assert!(has(&bob).0);

    // Commands at a respawn, in this game's worlds only.
    commands();
    block_on(bb.respawned(&platform, &alice.id(), "world"));
    assert!(commands().is_empty());
    block_on(bb.respawned(&platform, &alice.id(), "test_world"));
    assert_eq!(commands(), ["console: heal alice"]);
    // A second respawn for the same death does not count; one for a later death does.
    block_on(bb.respawned(&platform, &alice.id(), "test_world"));
    assert!(commands().is_empty());
    platform.advance(5000);
    block_on(bb.respawned(&platform, &alice.id(), "test_world"));
    assert_eq!(commands(), ["console: heal alice"]);
}

#[test]
fn some_commands_are_not_for_visitors_or_the_falling() {
    let (bb, _, alice, bob, _) = two_islands();
    for player in [&alice, &bob] {
        *player.at.borrow_mut() = Some(("test_world".into(), [0.5, 121.0, 0.5]));
    }
    let refused = |player: &FakePlayer, command: &str| block_on(bb.command_refused(player, command)).map(|why| text::to_plain(&why));
    // Alice's island: she may, and Bob may not.
    assert_eq!(refused(&alice, "/spawner pig"), None);
    assert_eq!(refused(&bob, "/Spawner pig").as_deref(), Some("Island protected: Command is banned for visitors."));
    assert_eq!((refused(&bob, "/spawners"), refused(&bob, "/")), (None, None));
    bob.grant("test.mod.bypassprotect");
    assert_eq!(refused(&bob, "/spawner"), None, "those who bypass protection may");
    bob.revoke("test.mod.bypassprotect");
    // Falling counts once the world setting is on.
    bob.falling.set(true);
    assert_eq!(refused(&bob, "/warp alice"), None);
    bb.set_world_flag(Flag::PreventTeleportWhenFalling, true).unwrap();
    assert!(refused(&bob, "warp alice").is_some_and(|why| why.contains("fall")));
    assert_eq!(refused(&alice, "/warp bob"), None, "she is not falling");
    // Elsewhere none of it matters.
    *bob.at.borrow_mut() = Some(("world".into(), [0.5, 121.0, 0.5]));
    assert_eq!((refused(&bob, "/spawner"), refused(&bob, "/warp alice")), (None, None));
}

#[test]
fn the_frameworks_own_command_says_what_is_running() {
    let bb: Arc<BentoBox<ModeWithAddon>> = Arc::new(BentoBox::load(&env(Arc::new(MemoryStorage::default()))).unwrap());
    let admin = FakePlayer::named("admin");
    let other = GameInfo {
        name: "Sky".into(),
        world: "a_world".into(),
        worlds: vec![(Environment::Normal, true), (Environment::Nether, false)],
        addons: vec!["Things"],
    };
    let games = [bb.game_info(), other];
    bb.about_command(&admin, &["VER"], ("Pumpkin", "26.4"), &games);
    let heard: Vec<String> = admin.messages.borrow().iter().map(|line| text::to_plain(line)).collect();
    let version = env!("CARGO_PKG_VERSION");
    assert_eq!(
        heard,
        [
            "Running Pumpkin 26.4.".to_string(),
            format!("BentoBox version: {version}"),
            "Database: JSON".into(),
            "Loaded Game Worlds:".into(),
            "a_world (Sky): Overworld, Nether*".into(),
            "test_world (Test): Overworld".into(),
            "Loaded Addons:".into(),
            format!("Sky {version} (ENABLED)"),
            format!("Test {version} (ENABLED)"),
            format!("Things {version} (ENABLED)"),
        ]
    );
    for words in [&[][..], &[crate::about::HELP]] {
        admin.messages.borrow_mut().clear();
        bb.about_command(&admin, words, ("Pumpkin", "26.4"), &games);
        assert!(admin.heard().contains("/bentobox version"), "{}", admin.heard());
    }
}

#[test]
fn invitations_are_saved_run_out_and_are_made_once() {
    let storage = Arc::new(MemoryStorage::default());
    let load = |invite_confirmation: bool| {
        let mut bb: BentoBox<TestMode> = BentoBox::load(&env(storage.clone())).unwrap();
        bb.game_mode.0.invite_confirmation = invite_confirmation;
        Arc::new(bb)
    };
    let bb = load(false);
    let platform = FakePlatform::with_world(FakeWorld::default());
    let (alice, bob, carol) = (platform.join("alice"), platform.join("bob"), platform.join("carol"));
    for owner in [&alice, &carol] {
        run(&bb, &platform, owner, &[]);
        platform.run_ticks();
    }
    let rank = |bb: &Arc<BentoBox<TestMode>>| bb.islands.lock().unwrap().island_of("Test", &alice.id()).unwrap().rank_of(&bob.id());
    assert!(run(&bb, &platform, &alice, &["team", "invite", "bob"]).contains("Invitation sent"));
    assert!(run(&bb, &platform, &alice, &["team", "invite", "bob"]).contains("already invited"));
    // After a restart it is still there. Another's takes its place.
    let bb = load(false);
    assert!(run(&bb, &platform, &carol, &["team", "invite", "bob"]).contains("Invitation sent"));
    assert!(carol.heard().contains("Removing invite"));
    let bb = load(false);
    assert!(run(&bb, &platform, &alice, &["team", "uninvite", "bob"]).contains("bob"));
    run(&bb, &platform, &alice, &["team", "invite", "bob"]);
    // A day later it has run out, for good.
    platform.advance(24 * 60 * 60 * 1000 + 1);
    assert!(run(&bb, &platform, &bob, &["team", "accept"]).contains("No one invited you"));
    assert!(run(&load(false), &platform, &bob, &["team", "accept"]).contains("No one invited you"));

    // With the setting on, the trusted and the cooped are asked as well.
    let bb = load(true);
    run(&bb, &platform, &alice, &["team", "coop", "bob"]);
    assert_eq!(rank(&bb), RanksManager::VISITOR_RANK);
    assert!(bob.heard().contains("as a coop member"));
    assert!(run(&bb, &platform, &alice, &["team", "coop", "bob"]).contains("already invited"));
    assert!(run(&bb, &platform, &bob, &["team", "accept"]).contains("You were cooped by alice"));
    assert_eq!((rank(&bb), alice.last_message().contains("You cooped bob")), (RanksManager::COOP_RANK, true));
    run(&bb, &platform, &alice, &["team", "trust", "bob"]);
    assert!(run(&bb, &platform, &bob, &["team", "accept"]).contains("You are trusted by alice"));
    assert_eq!(rank(&bb), RanksManager::TRUSTED_RANK);
}

#[test]
fn teams_can_be_turned_off_and_confirmations_too() {
    let storage = Arc::new(MemoryStorage::default());
    let load = |change: &dyn Fn(&mut WorldSettings)| {
        let mut bb: BentoBox<TestMode> = BentoBox::load(&env(storage.clone())).unwrap();
        change(&mut bb.game_mode.0);
        Arc::new(bb)
    };
    let platform = FakePlatform::with_world(FakeWorld::default());
    let (alice, bob) = (platform.join("alice"), platform.join("bob"));
    let bb = load(&|settings| settings.leave_confirmation = false);
    run(&bb, &platform, &alice, &[]);
    platform.run_ticks();
    alice.messages.borrow_mut().clear();
    run(&bb, &platform, &alice, &["team"]);
    assert!(alice.heard().contains("You can invite 3 more players"), "{}", alice.heard());
    run(&bb, &platform, &alice, &["team", "invite", "bob"]);

    // Off: no new members, and an invitation does not help.
    let off = load(&|settings| settings.teams_disabled = true);
    assert!(run(&off, &platform, &alice, &["team", "invite", "bob"]).contains("Teams are disabled"));
    assert!(run(&off, &platform, &bob, &["team", "accept"]).contains("Teams are disabled"));
    assert!(run(&off, &platform, &bob, &["team", "accept"]).contains("No one invited you"));

    let bb = load(&|settings| settings.leave_confirmation = false);
    run(&bb, &platform, &alice, &["team", "invite", "bob"]);
    run(&bb, &platform, &bob, &["team", "accept"]);
    platform.run_ticks();
    // Away for three hours, as the others can see.
    platform.online.borrow_mut().retain(|p| p.id != "bob");
    bb.change_player(&bob.id(), |record| record.last_seen = platform.now_ms());
    platform.advance(3 * 60 * 60 * 1000);
    run(&bb, &platform, &alice, &["team"]);
    assert!(alice.heard().contains("bob (3 hours ago)"), "{}", alice.heard());
    // Leaving takes one command.
    assert!(run(&bb, &platform, &bob, &["team", "leave"]).contains("You left this island"));
}

#[test]
fn going_home_forgives_how_a_name_is_typed() {
    let names = [("Home", "1"), ("Iron Farm", "2"), ("iron_mine", "3"), ("<red>Tower</red>", "4"), ("home", "5")];
    let go = |typed: &str| text::best_match(typed, names.into_iter());
    assert_eq!((go("Home"), go("home")), (Some("1"), Some("5")), "as it is written, first");
    assert_eq!(go("HOME"), None, "either of two");
    assert_eq!((go("iron  farm"), go("IRON_FARM"), go("tower")), (Some("2"), Some("2"), Some("4")));
    assert_eq!((go("iron f"), go("iron"), go("tow"), go("cave"), go(" ")), (Some("2"), None, Some("4"), None, None));
}

#[test]
fn players_are_put_somewhere_safe_if_their_home_is_not() {
    use crate::safety::nearest_safe_spot;
    let world = FakeWorld::default();
    let put = |x: i32, y: i32, z: i32, block: &str| world.blocks.borrow_mut().insert(BlockPos::new(x, y, z), format!("minecraft:{block}"));
    let find = |water_unsafe: bool| nearest_safe_spot(&world, BlockPos::new(0, 100, 0), (16, 400), water_unsafe, |x, _| x < 10);
    assert_eq!(find(false), None, "nothing in the void");
    put(12, 99, 0, "stone");
    assert_eq!(find(false), None, "not past the island's edge");
    put(9, 80, 0, "stone");
    assert_eq!(find(false), Some([9.5, 81.0, 0.5]), "far below, if there is nothing nearer");
    put(5, 99, 0, "lava");
    put(4, 99, 0, "cactus");
    put(3, 99, 0, "oak_fence[north=true]");
    put(0, 110, 3, "stone");
    put(0, 112, 3, "stone");
    assert_eq!(find(false), Some([0.5, 113.0, 3.5]), "where there is room to stand");
    put(2, 99, 0, "sand");
    put(2, 100, 0, "water");
    assert_eq!((find(false), find(true)), (Some([2.5, 100.0, 0.5]), Some([0.5, 113.0, 3.5])), "water, unless it is acid");

    // A player whose home has been dug away.
    let (bb, platform, alice, _, _) = two_islands();
    let world = platform.world.clone().unwrap();
    let go = |home: [f64; 3]| {
        let mut island = bb.islands.lock().unwrap().island_of("Test", &alice.id()).unwrap().clone();
        island.set_home("", home, Environment::Normal);
        bb.islands.lock().unwrap().save(island).unwrap();
        run(&bb, &platform, &alice, &["go"]);
        for _ in 0..4 {
            let asked: Vec<_> = world.requested.borrow().clone();
            world.loaded.borrow_mut().extend(asked);
            platform.tick();
        }
        alice.at.borrow().clone().unwrap().1
    };
    assert_eq!(go([0.2, 121.0, 0.7]), [0.2, 121.0, 0.7], "a safe home is where it was set");
    assert_eq!(go([4.5, 121.0, 0.5]), [0.5, 121.0, 0.5], "the block of the island is the nearest");
    // With nothing at all near, there is a place made to stand.
    assert_eq!(go([40.2, 121.0, 40.2]), [40.5, 121.0, 40.5]);
    assert_eq!(world.get_block(BlockPos::new(40, 120, 40)), "minecraft:cobblestone");
}

#[test]
fn a_new_config_names_every_flag_with_its_default() {
    let settings = WorldSettings::default();
    for flag in Flag::ALL {
        let (id, default) = (flag.id(), flag.default_rank());
        match flag.kind() {
            crate::flags::FlagKind::Protection => {
                assert_eq!(settings.default_island_flags.get(id), Some(&default), "{id}");
                assert_eq!(settings.flags.contains_key(id), flag.allowed_outside_islands(), "{id}");
            }
            crate::flags::FlagKind::Setting => assert_eq!(settings.default_island_settings.get(id), Some(&(default >= flags::ON)), "{id}"),
            // These open a panel, and have a list of their own in the config.
            _ if flag == Flag::InvincibleVisitors => assert!(!settings.flags.contains_key(id) && settings.invincible_visitors.contains(&"FALL".into())),
            _ if flag == Flag::GeoLimitMobs => assert!(!settings.flags.contains_key(id) && settings.geo_limit_settings == ["ghast", "bat", "blaze"]),
            crate::flags::FlagKind::WorldSetting => assert_eq!(settings.flags.get(id), Some(&(default >= flags::ON)), "{id}"),
        }
    }
}

#[test]
fn settings_are_of_the_island_the_player_is_on_or_of_the_world_outside() {
    let (bb, platform, alice, bob, _) = two_islands();
    let carol = platform.join("carol");
    let panel = |player: &FakePlayer| bb.panel_of(&player.id()).unwrap();
    // With no island to look at: what the world allows, and nothing to change.
    run(&bb, &platform, &carol, &["settings"]);
    let shown = panel(&carol);
    assert!(shown.context.contains("WORLD_PROTECTION"), "{}", shown.context);
    assert!(shown.items.iter().any(|item| text::to_plain(&item.name).contains("Break")), "{:?}", shown.items);
    assert!(shown.items.iter().all(|item| !item.id.chars().any(|c| c.is_ascii_uppercase()) || item.id.starts_with("tab:")), "no flag can be clicked");
    // On Alice's island Bob sees hers, and may not change them.
    *bob.at.borrow_mut() = Some(("test_world".into(), [0.5, 121.0, 0.5]));
    run(&bb, &platform, &bob, &["settings"]);
    let hers = bb.islands.lock().unwrap().island_of("Test", &alice.id()).unwrap().unique_id.clone();
    assert!(panel(&bob).context.starts_with(&hers));
    let slot = panel(&bob).items.iter().find(|item| item.id == "BREAK_BLOCKS").unwrap().slot;
    assert!(bb.panel_click(&platform, &bob.id(), slot, Click::Left));
    platform.run_ticks();
    assert!(bob.heard().contains("rank is not high enough"), "{}", bob.heard());
}

#[test]
fn an_owner_without_a_settings_permission_cannot_change_it() {
    let (bb, platform, alice, _, _) = two_islands();
    run(&bb, &platform, &alice, &["settings"]);
    let slot = |id: &str| bb.panel_of(&alice.id()).unwrap().items.iter().find(|item| item.id == id).unwrap().slot;
    let changed = |id: &str| bb.islands.lock().unwrap().island_of("Test", &alice.id()).unwrap().flags.contains_key(id);
    let node = bb.permission_node("settings.BREAK_BLOCKS");
    assert!(bb.extra_permissions().contains(&("settings.BREAK_BLOCKS".into(), "may change the island setting BREAK_BLOCKS".into(), true)));
    alice.revoked.borrow_mut().insert(node.clone());
    for (flag, allowed) in [("BREAK_BLOCKS", false), ("PLACE_BLOCKS", true)] {
        assert!(bb.panel_click(&platform, &alice.id(), slot(flag), Click::Left));
        platform.run_ticks();
        assert_eq!(changed(flag), allowed, "{flag}");
    }
    assert!(alice.heard().contains(&node), "{}", alice.heard());
}

#[test]
fn limited_mobs_are_removed_when_they_leave_their_island() {
    let (bb, platform, alice, _, _) = two_islands();
    let world = platform.world("test_world").unwrap();
    let put = |kind: &str, at: [f64; 3]| {
        let spec = crate::MobSpec { kind: format!("minecraft:{kind}"), ..Default::default() };
        let id = block_on(world.spawn_mob(at, &spec, false)).unwrap();
        bb.mob_spawned("test_world", id, &spec.kind, at);
        id
    };
    let island = bb.islands.lock().unwrap().island_of("Test", &alice.id()).unwrap().clone();
    let range = f64::from(island.protection_range);
    let (home, outside) = ([0.5, 120.0, 0.5], [range + 5.5, 120.0, 0.5]);
    let alive = |id: crate::MobId| world.mobs.borrow()[id as usize].alive;
    let (stays, leaves, cow) = (put("ghast", home), put("bat", home), put("cow", home));
    block_on(world.move_mob(leaves, outside));
    block_on(world.move_mob(cow, outside));
    bb.keep_mobs_home(&platform);
    assert_eq!((alive(stays), alive(leaves), alive(cow)), (true, false, true), "only a limited kind that left is removed");
    // One that stayed is still watched.
    block_on(world.move_mob(stays, outside));
    bb.keep_mobs_home(&platform);
    assert!(!alive(stays));

    // An admin chooses the kinds in the panel the flag opens.
    let admin = FakePlayer { admin: true, ..platform.join("root") };
    block_on(bb.open_limited_mobs(&platform, &admin, 0));
    let icon = |kind: &str| bb.panel_of(&admin.id()).unwrap().items.into_iter().find(|i| i.id.ends_with(&format!(":{kind}"))).unwrap().icon;
    assert_eq!((icon("bat").as_str(), icon("cow").as_str()), ("minecraft:green_shulker_box", "minecraft:red_shulker_box"));
    for kind in ["0:bat", "0:cow"] {
        block_on(bb.limited_mobs_click(&platform, &admin, kind));
    }
    assert_eq!((icon("bat").as_str(), icon("cow").as_str()), ("minecraft:red_shulker_box", "minecraft:green_shulker_box"));
    block_on(bb.limited_mobs_click(&platform, &alice, "0:bat"));
    let (bat, cow) = (put("bat", home), put("cow", home));
    for mob in [bat, cow] {
        block_on(world.move_mob(mob, outside));
    }
    bb.keep_mobs_home(&platform);
    assert_eq!((alive(bat), alive(cow)), (true, false), "players cannot change it, and the admin's choice counts");
    // The second page has the rest.
    block_on(bb.limited_mobs_click(&platform, &admin, "1:"));
    assert_eq!(icon("zombie"), "minecraft:red_shulker_box");
}
