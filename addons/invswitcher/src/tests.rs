use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

use bentobox_core::storage::MemoryStorage;
use bentobox_core::testing::{FakePlatform, FakePlayer, FakeWorld, block_on};
use bentobox_oneblock::OneBlockWith;

type Mode = OneBlockWith<(InvSwitcher,)>;

const GAME: &str = "oneblock_world";

fn env(test: &str) -> Env {
    let data_dir = std::env::temp_dir().join(format!("bentobox-invswitcher-test-{}-{test}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data_dir);
    Env { data_dir, storage: Arc::new(MemoryStorage::default()), minecraft_version: "26.4".into(), blocks: Default::default() }
}

/// Storage that can be made to fail, or to change something just after a write.
#[derive(Default)]
struct Moody {
    inner: MemoryStorage,
    no_writes: std::sync::atomic::AtomicBool,
    writes: AtomicUsize,
}

impl Storage for Moody {
    fn read(&self, table: &str, id: &str) -> std::io::Result<Option<String>> {
        self.inner.read(table, id)
    }
    fn write(&self, table: &str, id: &str, json: &str) -> std::io::Result<()> {
        if self.no_writes.load(Ordering::Relaxed) {
            return Err(std::io::Error::other("disk full"));
        }
        self.writes.fetch_add(1, Ordering::Relaxed);
        self.inner.write(table, id, json)
    }
    fn delete(&self, table: &str, id: &str) -> std::io::Result<()> {
        self.inner.delete(table, id)
    }
    fn list(&self, table: &str) -> std::io::Result<Vec<String>> {
        self.inner.list(table)
    }
}

struct Setup {
    addon: InvSwitcher,
    storage: Arc<Moody>,
    platform: FakePlatform,
    alice: FakePlayer,
    bentobox: Arc<BentoBox<Mode>>,
}

fn setup(test: &str) -> Setup {
    let env = env(test);
    let bentobox = Arc::new(BentoBox::<Mode>::load(&env).unwrap());
    let _ = std::fs::remove_dir_all(&env.data_dir);
    let storage = Arc::new(Moody::default());
    let addon = InvSwitcher { config: Reloadable::new(Config::parse(CONFIG).unwrap()), shared: Arc::new(Shared::new(storage.clone())) };
    let platform = FakePlatform::with_world(FakeWorld::default());
    let alice = platform.join("alice");
    Setup { addon, storage, platform, alice, bentobox }
}

impl Setup {
    /// Moves the player without the event.
    fn slip(&self, world: &str) -> String {
        let from = self.alice.world();
        *self.alice.at.borrow_mut() = Some((world.into(), [0.0; 3]));
        from
    }
    fn go(&self, world: &str) {
        let from = self.slip(world);
        block_on(self.addon.on_world_changed(&self.bentobox, &self.platform, &self.alice, &from));
    }
    fn second(&self) {
        block_on(self.addon.every_second(&self.bentobox, &self.platform));
    }
    fn join(&self, returning_to: Option<&str>) {
        block_on(self.addon.on_player_joined(&self.bentobox, &self.platform, &self.alice, returning_to));
    }
    fn leave(&self) {
        block_on(self.addon.on_player_left(&self.bentobox, &self.platform, &self.alice));
    }
    fn carry(&self, items: &[&str]) {
        self.alice.state.borrow_mut().inventory = Some(items.iter().zip(0..).map(|(id, slot)| (slot, item(id))).collect());
    }
    fn carried(&self) -> Vec<String> {
        self.alice.state.borrow().inventory.iter().flat_map(BTreeMap::values).filter_map(|item| item.text("id").map(str::to_string)).collect()
    }
    fn record(&self) -> Record {
        self.addon.shared.record(&self.alice.id()).unwrap()
    }
    /// What the server saves of the player: the state and the notes together.
    fn server_copy(&self) -> (PlayerState, HashMap<String, String>) {
        (self.alice.state.borrow().clone(), self.alice.notes.borrow().clone())
    }
    /// The server dies and starts again with that copy of the player.
    fn crash(&self, copy: (PlayerState, HashMap<String, String>)) {
        *self.alice.state.borrow_mut() = copy.0;
        *self.alice.notes.borrow_mut() = copy.1;
        self.addon.shared.settled.lock().unwrap().clear();
    }
}

fn item(id: &str) -> Nbt {
    Nbt::Compound(BTreeMap::from([("id".to_string(), Nbt::Text(id.into())), ("count".to_string(), Nbt::Int(1))]))
}

#[test]
fn each_game_has_its_own_state_and_shares_it_with_its_nether_and_end() {
    let s = setup("own");
    s.carry(&["lobby"]);
    (s.alice.state.borrow_mut().health, s.alice.state.borrow_mut().food) = (Some(5.0), Some(6));
    s.alice.state.borrow_mut().experience = Some((3, 4));
    s.go(GAME);
    let fresh = s.alice.state.borrow().clone();
    assert!(s.carried().is_empty(), "a first visit starts with nothing");
    assert_eq!((fresh.health, fresh.food, fresh.experience), (Some(20.0), None, None), "as a new player");
    s.carry(&["game"]);
    s.go("oneblock_world_nether");
    assert_eq!(s.carried(), ["game"]);
    s.go("bskyblock_world");
    assert!(s.carried().is_empty());
    s.go("oneblock_world_the_end");
    assert_eq!(s.carried(), ["game"]);
    s.go("some_other_world");
    assert_eq!(s.carried(), ["lobby"], "worlds that are not listed share one state");
    let back = s.alice.state.borrow().clone();
    assert_eq!((back.health, back.food, back.experience), (Some(5.0), Some(6), Some((3, 4))));
}

#[test]
fn several_game_modes_told_of_one_move_switch_once() {
    let s = setup("once");
    s.carry(&["lobby"]);
    let from = s.slip(GAME);
    for _ in 0..3 {
        block_on(s.addon.on_world_changed(&s.bentobox, &s.platform, &s.alice, &from));
    }
    s.second();
    assert_eq!(s.storage.writes.load(Ordering::Relaxed), 1);
    s.go("world");
    assert_eq!(s.carried(), ["lobby"]);
}

#[test]
fn a_move_without_an_event_is_noticed() {
    let s = setup("unnoticed");
    s.carry(&["lobby"]);
    s.go(GAME);
    s.carry(&["game"]);
    s.slip("world");
    *s.alice.dead.borrow_mut() = true;
    s.second();
    assert_eq!(s.carried(), ["game"], "not while dead");
    *s.alice.dead.borrow_mut() = false;
    s.second();
    assert_eq!(s.carried(), ["lobby"]);
}

#[test]
fn nothing_is_taken_if_it_cannot_be_saved() {
    let s = setup("unsaveable");
    s.carry(&["lobby"]);
    s.alice.unsaveable.set(true);
    s.go(GAME);
    assert_eq!(s.carried(), ["lobby"]);
    s.alice.unsaveable.set(false);
    s.storage.no_writes.store(true, Ordering::Relaxed);
    s.go("world");
    s.go(GAME);
    assert_eq!(s.carried(), ["lobby"], "the disk is full");
    // And it works again later, with the state still known to be the lobby's.
    s.storage.no_writes.store(false, Ordering::Relaxed);
    s.go("oneblock_world_nether");
    assert!(s.carried().is_empty());
    s.go("world");
    assert_eq!(s.carried(), ["lobby"]);
}

#[test]
fn a_record_that_cannot_be_read_is_left_alone() {
    let s = setup("corrupt");
    s.storage.inner.write(TABLE, "alice", "{ not json").unwrap();
    s.carry(&["lobby"]);
    s.go(GAME);
    s.leave();
    assert_eq!(s.carried(), ["lobby"]);
    assert_eq!(s.storage.inner.read(TABLE, "alice").unwrap().as_deref(), Some("{ not json"));
}

#[test]
fn a_crash_after_a_switch_neither_loses_nor_copies_items() {
    let s = setup("crash");
    s.carry(&["lobby"]);
    s.go(GAME);
    s.carry(&["game"]);
    // The server saves everybody now and then.
    let copy = s.server_copy();
    s.go("world");
    assert_eq!(s.carried(), ["lobby"]);
    // It dies before it saves again: the player is back with the game's items and note.
    s.crash(copy);
    s.join(None);
    s.second();
    assert_eq!(s.carried(), ["lobby"], "they are in the main world");
    s.go(GAME);
    assert_eq!(s.carried(), ["game"]);
}

#[test]
fn a_crash_in_the_middle_of_a_switch_is_put_right() {
    let s = setup("middle");
    s.carry(&["lobby"]);
    s.go(GAME);
    s.carry(&["game"]);
    let (_, notes) = s.server_copy();
    s.go("world");
    // The server saved the player between the new items and the new note.
    s.crash((PlayerState::default(), notes));
    s.second();
    assert_eq!(s.carried(), ["lobby"]);
    s.go(GAME);
    assert_eq!(s.carried(), ["game"]);
}

#[test]
fn what_the_server_saved_after_the_switch_is_newer_than_the_record() {
    let s = setup("newer");
    s.go(GAME);
    s.carry(&["mined_later"]);
    s.crash(s.server_copy());
    s.slip("world");
    s.join(Some(GAME));
    s.go(GAME);
    assert_eq!(s.carried(), ["mined_later"]);
}

#[test]
fn a_player_who_rejoins_keeps_what_they_left_with() {
    let s = setup("rejoin");
    s.carry(&["lobby"]);
    s.go(GAME);
    s.carry(&["game"]);
    s.leave();
    // Everybody joins in the main world and is put back a tick later.
    s.slip("world");
    s.join(Some(GAME));
    s.go(GAME);
    assert_eq!(s.carried(), ["game"]);
    // The server lost its copy: the record has what they left with.
    s.leave();
    s.crash((PlayerState::default(), HashMap::new()));
    s.second();
    assert_eq!(s.carried(), ["game"]);
    // Somebody whose island went while they were away stays in the main world.
    s.leave();
    s.slip("world");
    s.join(None);
    s.second();
    assert_eq!(s.carried(), ["lobby"]);
}

#[test]
fn a_player_from_before_the_addon_keeps_their_items_in_the_game_they_left() {
    let s = setup("upgrade");
    s.carry(&["game"]);
    s.join(None);
    s.join(Some(GAME));
    s.second();
    s.go(GAME);
    assert_eq!(s.carried(), ["game"]);
    s.go("world");
    assert!(s.carried().is_empty());
}

#[test]
fn items_the_server_does_not_know_any_more_stay_in_the_record() {
    let s = setup("unreadable");
    s.go(GAME);
    s.carry(&["gone:gem", "stone"]);
    s.go("world");
    s.go(GAME);
    assert_eq!(s.record().unreadable_items, [item("gone:gem")]);
}

#[test]
fn a_reset_elsewhere_clears_what_is_saved_and_not_what_is_carried() {
    let s = setup("reset");
    s.carry(&["lobby"]);
    s.go(GAME);
    s.carry(&["game"]);
    s.go("world");
    let what = PlayerReset { inventory: true, ..Default::default() };
    s.addon.on_player_reset(&s.bentobox, &s.alice.id(), false, &what);
    assert_eq!(s.carried(), ["lobby"]);
    s.go(GAME);
    assert!(s.carried().is_empty());
    // Offline, having left from the game: it is done when they are back.
    s.carry(&["game"]);
    s.leave();
    s.addon.on_player_reset(&s.bentobox, &s.alice.id(), false, &what);
    s.join(Some(GAME));
    s.second();
    assert!(s.carried().is_empty());
    s.carry(&["new"]);
    s.go("world");
    s.go(GAME);
    assert_eq!(s.carried(), ["new"], "only once");
}

#[test]
fn a_world_added_to_the_config_keeps_what_players_there_carry() {
    let s = setup("config");
    let mut config = Config::parse(CONFIG).unwrap();
    config.worlds.retain(|world| world != GAME);
    s.addon.config.set(config);
    s.carry(&["mine"]);
    s.go(GAME);
    assert_eq!(s.carried(), ["mine"], "not a listed world yet");
    s.addon.config.set(Config::parse(CONFIG).unwrap());
    s.addon.shared.settled.lock().unwrap().clear();
    s.second();
    assert_eq!(s.carried(), ["mine"]);
    s.go("world");
    assert!(s.carried().is_empty());
}

#[test]
fn parts_that_are_turned_off_are_not_touched() {
    let s = setup("parts");
    s.addon.config.set(Config::parse(&CONFIG.replace("  experience: true", "  experience: false")).unwrap());
    s.alice.state.borrow_mut().experience = Some((7, 0));
    s.go(GAME);
    assert_eq!(s.alice.state.borrow().experience, Some((7, 0)));
}

#[test]
fn the_addon_runs_in_a_game_mode_and_writes_its_config() {
    let env = env("loaded");
    let bentobox = Arc::new(BentoBox::<Mode>::load(&env).unwrap());
    assert!(env.data_dir.join("invswitcher/config.yml").exists());
    let platform = FakePlatform::with_world(FakeWorld::default());
    let alice = platform.join("alice");
    alice.state.borrow_mut().inventory = Some(BTreeMap::from([(OFF_HAND, item("shield"))]));
    *alice.at.borrow_mut() = Some((GAME.into(), [0.0; 3]));
    block_on(bentobox.world_changed(&platform, &alice, "world"));
    assert_eq!(alice.state.borrow().inventory, None);
    block_on(bentobox.tell_addons_left(&platform, &alice));
    assert!(env.data_dir.join("database/InvSwitcher/InventoryStorage/alice.json").exists());
    let _ = std::fs::remove_dir_all(&env.data_dir);
}

const OFF_HAND: u8 = bentobox_core::player_state::OFF_HAND_SLOT;
