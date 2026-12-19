use std::cell::RefCell;
use std::collections::HashMap;
use std::future::Future;
use std::pin::pin;
use std::rc::Rc;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};

use crate::*;

/// Runs a future that never really waits (all fakes are ready at once).
pub fn block_on<F: Future>(f: F) -> F::Output {
    let mut f = pin!(f);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

#[derive(Clone, Default)]
struct FakeWorld {
    blocks: Rc<RefCell<HashMap<BlockPos, String>>>,
    requested: Rc<RefCell<Vec<(i32, i32)>>>,
    loaded: Rc<RefCell<Vec<(i32, i32)>>>,
    /// When set, requested chunks never arrive.
    never_loads: bool,
    /// Floating text on show.
    texts: Rc<RefCell<Vec<([f64; 3], String)>>>,
    biomes: Rc<RefCell<HashMap<BlockPos, String>>>,
    sounds: Rc<RefCell<Vec<String>>>,
    particles: Rc<RefCell<Vec<([f64; 3], String)>>>,
}

impl WorldAccess for FakeWorld {
    fn request_chunks(&self, min: (i32, i32), _max: (i32, i32)) {
        self.requested.borrow_mut().push(min);
    }
    fn chunks_loaded(&self, min: (i32, i32), _max: (i32, i32)) -> bool {
        self.loaded.borrow().contains(&min)
    }
    fn release_chunks(&self, min: (i32, i32), _max: (i32, i32)) {
        self.requested.borrow_mut().retain(|c| *c != min);
        self.loaded.borrow_mut().retain(|c| *c != min);
    }
    async fn set_block(&self, pos: BlockPos, block: &str) -> Result<(), PlatformError> {
        if !self.loaded.borrow().contains(&(pos.x >> 4, pos.z >> 4)) {
            return Err(PlatformError("write to unloaded chunk".into()));
        }
        self.blocks.borrow_mut().insert(pos, block.to_string());
        Ok(())
    }
    async fn show_text(&self, at: [f64; 3], text: &str) -> Result<(), PlatformError> {
        self.texts.borrow_mut().push((at, text.to_string()));
        Ok(())
    }
    fn remove_text(&self, at: [f64; 3]) {
        self.texts.borrow_mut().retain(|(pos, _)| *pos != at);
    }
    fn spawn_particles(&self, at: [f64; 3], particle: &str, _count: u32, _spread: [f64; 3], _speed: f32) {
        self.particles.borrow_mut().push((at, particle.to_string()));
    }
    fn play_sound(&self, _at: [f64; 3], sound: &str, _volume: f32, _pitch: f32) {
        self.sounds.borrow_mut().push(sound.to_string());
    }
    fn set_biome(&self, pos: BlockPos, biome: &str) -> bool {
        self.biomes.borrow_mut().insert(pos, biome.to_string());
        true
    }
    async fn delete_chunk(&self, x: i32, z: i32) -> bool {
        if self.loaded.borrow().contains(&(x, z)) {
            return false;
        }
        self.blocks.borrow_mut().retain(|pos, _| (pos.x >> 4, pos.z >> 4) != (x, z));
        true
    }
    fn get_block(&self, pos: BlockPos) -> String {
        self.blocks.borrow().get(&pos).cloned().unwrap_or_else(|| "minecraft:air".into())
    }
}

#[derive(Clone, Default)]
struct FakePlayer {
    id: &'static str,
    messages: Rc<RefCell<Vec<String>>>,
    at: Rc<RefCell<Option<(String, [f64; 3])>>>,
    /// Holds admin permissions.
    admin: bool,
    console: bool,
    /// Client language; empty means the default.
    language: &'static str,
    game_mode: Rc<RefCell<String>>,
}

impl FakePlayer {
    fn named(id: &'static str) -> Self {
        Self { id, ..Default::default() }
    }
    /// The last thing the player was told, without colours.
    fn last_message(&self) -> String {
        self.messages.borrow().last().map(|m| text::to_plain(m)).unwrap_or_default()
    }
    /// Everything the player has been told, without colours.
    fn heard(&self) -> String {
        self.messages.borrow().iter().map(|m| text::to_plain(m)).collect::<Vec<_>>().join("\n")
    }
}

impl PlayerHandle for FakePlayer {
    fn is_player(&self) -> bool {
        !self.console
    }
    async fn has_permission(&self, node: &str) -> bool {
        self.admin || !node.contains(".admin")
    }
    async fn set_game_mode(&self, mode: &str) {
        *self.game_mode.borrow_mut() = mode.to_string();
    }
    fn locale(&self) -> String {
        if self.language.is_empty() { "en_us".into() } else { self.language.into() }
    }
    fn id(&self) -> PlayerId {
        PlayerId(self.id.into())
    }
    fn name(&self) -> String {
        self.id.into()
    }
    fn send_message(&self, message: &str) {
        self.messages.borrow_mut().push(message.into());
    }
    fn position(&self) -> [f64; 3] {
        self.at.borrow().as_ref().map_or([0.0; 3], |at| at.1)
    }
    fn world(&self) -> String {
        self.at.borrow().as_ref().map_or_else(|| "world".into(), |at| at.0.clone())
    }
}

#[derive(Clone, Default)]
struct FakePlatform {
    world: Option<FakeWorld>,
    online: Rc<RefCell<Vec<FakePlayer>>>,
    tasks: Rc<RefCell<Vec<Task<FakePlatform>>>>,
    /// Server commands run, as `who: command`, and errors logged.
    commands: Rc<RefCell<Vec<String>>>,
}

impl FakePlatform {
    fn with_world(world: FakeWorld) -> Self {
        Self { world: Some(world), ..Default::default() }
    }

    fn join(&self, id: &'static str) -> FakePlayer {
        let player = FakePlayer::named(id);
        self.online.borrow_mut().push(player.clone());
        player
    }

    /// Plays server ticks until no scheduled work is left. Requested chunks arrive at the
    /// start of each tick, between callbacks, as on the real server.
    fn run_ticks(&self) -> u32 {
        let mut ticks = 0;
        loop {
            if let Some(world) = self.world.as_ref().filter(|w| !w.never_loads) {
                let requested = world.requested.borrow().clone();
                world.loaded.borrow_mut().extend(requested);
            }
            let due = std::mem::take(&mut *self.tasks.borrow_mut());
            if due.is_empty() {
                return ticks;
            }
            for task in due {
                block_on(task(self.clone()));
            }
            ticks += 1;
            assert!(ticks < 1000, "scheduled work never finished");
        }
    }
}

impl Platform for FakePlatform {
    type World = FakeWorld;
    type Player = FakePlayer;
    fn world(&self, _name: &str) -> Option<FakeWorld> {
        self.world.clone()
    }
    fn player(&self, id: &PlayerId) -> Option<FakePlayer> {
        self.online.borrow().iter().find(|p| p.id == id.0).cloned()
    }
    fn player_by_name(&self, name: &str) -> Option<FakePlayer> {
        self.online.borrow().iter().find(|p| p.id.eq_ignore_ascii_case(name)).cloned()
    }
    async fn run_command(&self, by: Option<&FakePlayer>, command: &str) -> bool {
        self.commands.borrow_mut().push(format!("{}: {command}", by.map_or("console", |p| p.id)));
        !command.contains("nonsense")
    }
    fn log(&self, error: bool, message: &str) {
        self.commands.borrow_mut().push(format!("{} {message}", if error { "ERROR" } else { "LOG" }));
    }
    fn online_players(&self) -> Vec<FakePlayer> {
        self.online.borrow().clone()
    }
    async fn teleport(&self, player: &FakePlayer, world: &str, pos: [f64; 3]) -> Result<(), PlatformError> {
        *player.at.borrow_mut() = Some((world.into(), pos));
        Ok(())
    }
    fn now_ms(&self) -> u64 {
        1_800_000_000_000
    }
    fn run_later(&self, ticks: u64, task: Task<Self>) {
        // Long waits (retrying something seconds later) are outside what a test plays through.
        if ticks < 100 {
            self.tasks.borrow_mut().push(task);
        }
    }
}

/// A game mode that puts one bedrock block at the island centre.
struct TestMode(WorldSettings);

impl GameMode for TestMode {
    fn name(&self) -> &str {
        "Test"
    }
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
    Env { data_dir: "unused".into(), storage, minecraft_version: "26.4".into() }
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

    assert_eq!(bb.check(w, on, &alice, "en_us", false, Flag::BreakBlocks), Ok(()));
    let refused = bb.check(w, on, &bob, "en_us", false, Flag::BreakBlocks).unwrap_err();
    assert_eq!(refused, "<red>Island protected: Block breaking disabled.</red>");
    // Visitors may use crafting tables by default; operators may do anything.
    assert_eq!(bb.check(w, on, &bob, "en_us", false, Flag::CraftingTable), Ok(()));
    assert_eq!(bb.check(w, on, &bob, "en_us", true, Flag::BreakBlocks), Ok(()));
    // Other worlds are not our business.
    assert_eq!(bb.check("world", on, &bob, "en_us", false, Flag::BreakBlocks), Ok(()));

    // Outside the protected area nobody builds, not even the owner; nor where no island is.
    let range = bb.game_mode.settings().protection_range;
    assert_eq!(bb.check(w, BlockPos::new(range, 120, 0), &alice, "en_us", false, Flag::PlaceBlocks), Ok(()));
    assert!(bb.check(w, BlockPos::new(range + 1, 120, 0), &alice, "en_us", false, Flag::PlaceBlocks).is_err());
    assert!(bb.check(w, BlockPos::new(5000, 120, 0), &alice, "en_us", false, Flag::PlaceBlocks).is_err());

    // A trusted player and an island-specific flag setting.
    {
        let mut islands = bb.islands.lock().unwrap();
        let mut island = islands.island_of("Test", &alice).unwrap().clone();
        island.members.insert(bob.clone(), RanksManager::TRUSTED_RANK);
        island.flags.insert(Flag::Door.id().into(), RanksManager::TRUSTED_RANK);
        islands.save(island).unwrap();
    }
    assert_eq!(bb.check(w, on, &bob, "en_us", false, Flag::Door), Ok(()));
    assert!(bb.check(w, on, &bob, "en_us", false, Flag::BreakBlocks).is_err());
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
    for f in Flag::ALL {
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
fn run(bb: &Arc<BentoBox<TestMode>>, platform: &FakePlatform, player: &FakePlayer, args: &[&str]) -> String {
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
    let stand = |x: f64| *alice.at.borrow_mut() = Some(("test_world".into(), [x, 130.0, 0.5]));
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
    assert_eq!(
        run(&bb, &platform, &alice, &["team", "invite"]),
        "/island team invite <player>: invite a player to join your island"
    );
    assert!(run(&bb, &platform, &alice, &["nonsense"]).starts_with("/island: the main island command"));
    assert!(run(&bb, &platform, &alice, &["sethome", "one", "two"]).contains("/island sethome"));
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
    assert!(admin(&bb, &platform, &alice, &["info", "alice"]).contains("test.admin.info"));
}

#[test]
fn confirmable_commands_run_when_repeated_in_time() {
    let (bb, platform, alice, _bob, _) = two_islands();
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
    assert_eq!(bb.check("test_world", BlockPos::new(1, 120, 1), &bob_id, "en_us", false, Flag::BreakBlocks), Ok(()));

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
    assert!(bb.check("test_world", BlockPos::new(1, 120, 1), &bob_id, "en_us", false, Flag::BreakBlocks).is_err());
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
    assert!(bb.check("test_world", BlockPos::new(11, 120, 800), &bob_id, "en_us", false, Flag::PlaceBlocks).is_err());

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
    assert!(run(&bb, &platform, &alice, &["team"]).len() > 0);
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
    assert!(languages.len() >= 20 && languages.contains(&"en-US") && languages.contains(&"fr"), "{languages:?}");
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
    // Every language's protection message comes out as clean text. Languages listed here
    // have a mistake in Java BentoBox's file (a translated placeholder), kept as it is.
    let known_bad = ["pt"];
    let mut bad = Vec::new();
    for language in languages {
        let hint = bb.tr(language, "protection.flags.BREAK_BLOCKS.hint", &[]);
        let message = text::to_plain(&bb.tr(language, "protection.protected", &[("description", &hint)]));
        if message.contains('[') || message.contains('<') || message.is_empty() {
            bad.push(language);
        }
    }
    assert_eq!(bad, known_bad);
}
