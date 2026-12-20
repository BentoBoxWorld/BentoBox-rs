//! InvSwitcher: players have a separate inventory, ender chest, health, food, experience,
//! game mode, advancements and statistics in each game. A port of the Java addon, with its
//! `config.yml`. Money, and state of its own for each island, are not here.
//!
//! # How nothing is lost or copied
//!
//! What a player carries belongs to one *key*: the name of a game's overworld, or
//! `default` for every world that is not listed in the config. Two things say which:
//!
//! - a **note** on the player, which the server saves in the same file as the inventory;
//! - the player's **record** in the addon's own storage, with the saved state of each key.
//!
//! Both have a number that goes up with every switch. A switch is done in this order:
//!
//! 1. read what the player carries. If any item cannot be saved exactly, stop: nothing
//!    has changed, and the player keeps everything;
//! 2. write the record: the state just read, the new key and the next number, in one
//!    write. If that fails, stop, as above;
//! 3. give the player the state of the new key;
//! 4. put the new key and number in the note.
//!
//! If the server dies on the way, the player comes back as the server last saved them,
//! note included. With the same number in note and record, what they carry is right, and
//! may be newer than the record. With a lower number in the note, what they carry is from
//! before a switch and is in the record already, so the record's state replaces it.
//!
//! Every game mode has an addon of its own, and each is told of every event. They share
//! one [`Shared`] for the data folder, and a switch that is done or under way is not done
//! again: what counts is where the player is and what the note says, not the event.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use bentobox_core::storage::{self, Storage};
use bentobox_core::{Addon, BentoBox, Env, GameMode, JsonFileStorage, Nbt, Platform, PlayerHandle, PlayerId, PlayerReset, PlayerState, Reloadable, StateParts};
use serde::{Deserialize, Serialize};
use serde_yaml_ng::Value;

/// The table of the records, one for each player.
const TABLE: &str = "InventoryStorage";
/// The key of every world that is not listed, as in Java.
const DEFAULT_KEY: &str = "default";
/// The name of the note on the player.
const NOTE: &str = "invswitcher";
/// How often what a player carries is read again because it changed while being saved.
const MAX_READS: usize = 5;

static CONFIG: &str = include_str!("../resources/config.yml");

/// The settings in `config.yml`.
#[derive(Clone, Debug, PartialEq)]
struct Config {
    worlds: Vec<String>,
    parts: StateParts,
}

impl Config {
    fn parse(yaml: &str) -> Result<Self, String> {
        let root: Value = serde_yaml_ng::from_str(yaml).map_err(|e| format!("config.yml: {e}"))?;
        let worlds = match root.get("worlds") {
            Some(Value::Sequence(names)) => names.iter().filter_map(|n| n.as_str().map(str::to_string)).collect(),
            _ => Vec::new(),
        };
        let option = |name: &str| root.get("options").and_then(|options| options.get(name)).and_then(Value::as_bool).unwrap_or(true);
        let parts = StateParts {
            inventory: option("inventory"),
            ender_chest: option("ender-chest"),
            health: option("health"),
            food: option("food"),
            experience: option("experience"),
            game_mode: option("gamemode"),
            advancements: option("advancements"),
            statistics: option("statistics"),
        };
        Ok(Self { worlds, parts })
    }

    fn load(env: &Env) -> Result<Self, String> {
        let path = env.data_dir.join("invswitcher").join("config.yml");
        if !path.exists() {
            std::fs::create_dir_all(path.parent().expect("a file in a folder")).map_err(|e| format!("invswitcher: {e}"))?;
            std::fs::write(&path, CONFIG).map_err(|e| format!("{}: {e}", path.display()))?;
        }
        Self::parse(&std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?)
    }

    /// The key of a world: its overworld's name if that is listed.
    fn key(&self, world: &str) -> String {
        let group = group(world);
        if self.worlds.iter().any(|listed| listed == group) { group.into() } else { DEFAULT_KEY.into() }
    }
}

/// A world's overworld: the nether and the end of a game share its state.
fn group(world: &str) -> &str {
    world.strip_suffix("_nether").or_else(|| world.strip_suffix("_the_end")).unwrap_or(world)
}

/// What is kept about one player.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Record {
    unique_id: String,
    /// Whose state the player carries since the last switch.
    live_key: Option<String>,
    /// Goes up with every switch.
    generation: u64,
    states: BTreeMap<String, PlayerState>,
    /// A reset of the state the player carries, to be done when they are next here.
    pending_reset: Option<PendingReset>,
    /// Items the server could not make any more when they were to be given back. They are
    /// kept here so that they are not gone for good.
    unreadable_items: Vec<Nbt>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct PendingReset {
    key: String,
    inventory: bool,
    ender_chest: bool,
    experience: bool,
    health: bool,
    hunger: bool,
}

/// The note on a player: whose state they carry, since which switch, and the overworld of
/// where they were, which tells a change of the config from a change of world.
#[derive(Clone, Debug, PartialEq)]
struct Note {
    generation: u64,
    key: String,
    group: String,
}

impl Note {
    fn parse(text: &str) -> Option<Self> {
        let mut parts = text.splitn(3, '|');
        Some(Self { generation: parts.next()?.parse().ok()?, key: parts.next()?.into(), group: parts.next()?.into() })
    }

    async fn read<U: PlayerHandle>(player: &U) -> Option<Self> {
        Self::parse(&player.note(NOTE).await?)
    }

    async fn put_on<U: PlayerHandle>(&self, player: &U) {
        player.set_note(NOTE, &format!("{}|{}|{}", self.generation, self.key, self.group)).await;
    }
}

/// What the addons of all game modes have in common.
struct Shared {
    storage: Arc<dyn Storage>,
    /// Players being switched just now.
    busy: Mutex<HashSet<PlayerId>>,
    /// The key each online player is known to carry the state of.
    settled: Mutex<HashMap<PlayerId, String>>,
}

impl Shared {
    fn new(storage: Arc<dyn Storage>) -> Self {
        Self { storage, busy: Mutex::default(), settled: Mutex::default() }
    }

    /// The one for this data folder.
    fn of(env: &Env) -> Arc<Self> {
        static ALL: Mutex<BTreeMap<PathBuf, Arc<Shared>>> = Mutex::new(BTreeMap::new());
        let folder = env.data_dir.join("database").join("InvSwitcher");
        let mut all = ALL.lock().unwrap();
        all.entry(folder.clone()).or_insert_with(|| Arc::new(Self::new(Arc::new(JsonFileStorage::new(folder))))).clone()
    }

    fn record(&self, id: &PlayerId) -> Result<Record, String> {
        let record = storage::load(self.storage.as_ref(), TABLE, &id.0).map_err(|e| format!("cannot read what is saved for {}: {e}", id.0))?;
        Ok(record.unwrap_or_else(|| Record { unique_id: id.0.clone(), ..Default::default() }))
    }

    fn save(&self, record: &Record) -> Result<(), String> {
        storage::save(self.storage.as_ref(), TABLE, &record.unique_id, record).map_err(|e| format!("cannot save for {}: {e}", record.unique_id))
    }

    fn begin(&self, id: &PlayerId) -> Option<Busy<'_>> {
        self.busy.lock().unwrap().insert(id.clone()).then(|| Busy { shared: self, id: id.clone() })
    }

    fn is_settled(&self, id: &PlayerId, key: &str) -> bool {
        self.settled.lock().unwrap().get(id).is_some_and(|settled| settled == key)
    }
}

/// Held while a player is being switched.
struct Busy<'a> {
    shared: &'a Shared,
    id: PlayerId,
}

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.shared.busy.lock().unwrap().remove(&self.id);
    }
}

pub struct InvSwitcher {
    config: Reloadable<Config>,
    shared: Arc<Shared>,
}

impl InvSwitcher {
    /// Sees to it that the player carries the state of the world they are in. `from` is
    /// the world they have just come from, if they have.
    async fn settle<P: Platform>(&self, platform: &P, player: &P::Player, from: Option<&str>) {
        let id = player.id();
        // The dead are seen to when they have respawned.
        if !player.is_player() || player.is_dead() {
            return;
        }
        let Some(_busy) = self.shared.begin(&id) else { return };
        // Again if they moved on meanwhile: that event found the player busy.
        for _ in 0..3 {
            let world = player.world();
            if let Err(why) = self.settle_in(platform, player, &world, from).await {
                platform.log(true, &format!("InvSwitcher: {} keeps what they carry in {world}: {why}", player.name()));
            }
            // After a failure too: it is tried again at the next change of world.
            self.shared.settled.lock().unwrap().insert(id.clone(), self.config.key(&world));
            if player.world() == world {
                return;
            }
        }
    }

    async fn settle_in<P: Platform>(&self, platform: &P, player: &P::Player, world: &str, from: Option<&str>) -> Result<(), String> {
        let config: &Config = &self.config;
        let target = config.key(world);
        let mut record = self.shared.record(&player.id())?;
        let note = Note::read(player).await;
        let note = match (note, &record.live_key) {
            (Some(note), _) if note.generation >= record.generation => note,
            // What they carry is from before the last switch, or the server has lost it.
            (_, Some(key)) => {
                platform.log(false, &format!("InvSwitcher: {} came back as they were before their last switch; giving them what was saved", player.name()));
                let note = Note { generation: record.generation, key: key.clone(), group: group(world).into() };
                let state = record.states.get(key).cloned().unwrap_or_default();
                let lost = player.unreadable_items(&state).await;
                self.keep_unreadable(platform, player, &mut record, lost)?;
                player.restore_state(&state, &config.parts).await;
                note.put_on(player).await;
                note
            }
            // Never switched yet: it belongs to where they came from.
            (_, None) => match from {
                Some(from) => {
                    // Noted at once: if the switch fails, their next move must not make it
                    // out to be from somewhere else.
                    let note = Note { generation: record.generation, key: config.key(from), group: group(from).into() };
                    note.put_on(player).await;
                    note
                }
                None => return Ok(()),
            },
        };
        let reset = record.pending_reset.clone().filter(|reset| reset.key == note.key);
        // The same world under another key: the config has changed. What they carry goes
        // with them, unless there is something saved there.
        let renamed = note.key != target && note.group == group(world) && !record.states.contains_key(&target);
        if reset.is_none() && (note.key == target || renamed) {
            if renamed {
                record.live_key = Some(target.clone());
                self.shared.save(&record)?;
            }
            let now = Note { key: target, group: group(world).into(), ..note.clone() };
            if now != note || from.is_some() {
                now.put_on(player).await;
            }
            return Ok(());
        }

        player.close_container().await;
        let generation = record.generation.max(note.generation) + 1;
        let before = record;
        let mut carried = player.save_state(&config.parts).await?;
        for _ in 0..MAX_READS {
            let mut record = before.clone();
            let saved = record.states.entry(note.key.clone()).or_default();
            saved.absorb(carried.clone());
            if let Some(reset) = &reset {
                saved.reset(&PlayerReset {
                    inventory: reset.inventory,
                    ender_chest: reset.ender_chest,
                    experience: reset.experience,
                    health: reset.health,
                    hunger: reset.hunger,
                });
                record.pending_reset = None;
            }
            record.live_key = Some(target.clone());
            record.generation = generation;
            let state = record.states.get(&target).cloned().unwrap_or_default();
            let lost = player.unreadable_items(&state).await;
            if !lost.is_empty() {
                self.warn_unreadable(platform, player, &lost);
                record.unreadable_items.extend(lost);
            }
            self.shared.save(&record)?;
            // Something may have been dropped or picked up since it was read.
            match player.save_state(&config.parts).await {
                Ok(now) if !now.same_items(&carried) => carried = now,
                Err(why) => {
                    self.shared.save(&before)?;
                    return Err(why);
                }
                Ok(_) => {
                    player.restore_state(&state, &config.parts).await;
                    Note { generation, key: target, group: group(world).into() }.put_on(player).await;
                    return Ok(());
                }
            }
        }
        // Their items never stood still. Nothing was taken, so the record goes back.
        self.shared.save(&before)?;
        Err("their items kept changing".into())
    }

    fn warn_unreadable<P: Platform>(&self, platform: &P, player: &P::Player, items: &[Nbt]) {
        let names: Vec<&str> = items.iter().map(|item| item.text("id").unwrap_or("an item")).collect();
        platform.log(
            true,
            &format!("InvSwitcher: the server cannot make these items of {} any more; they stay in their saved record: {}", player.name(), names.join(", ")),
        );
    }

    fn keep_unreadable<P: Platform>(&self, platform: &P, player: &P::Player, record: &mut Record, items: Vec<Nbt>) -> Result<(), String> {
        if items.is_empty() {
            return Ok(());
        }
        self.warn_unreadable(platform, player, &items);
        record.unreadable_items.extend(items);
        self.shared.save(record)
    }

    /// Saves what a leaving player carries. The server saves it as well, with the note, and
    /// its copy is the one that counts; this one is for when that is lost.
    async fn save_leaving<P: Platform>(&self, player: &P::Player) -> Result<(), String> {
        let id = player.id();
        let Some(_busy) = self.shared.begin(&id) else { return Ok(()) };
        let Some(note) = Note::read(player).await else { return Ok(()) };
        let mut record = self.shared.record(&id)?;
        if note.generation < record.generation {
            return Ok(());
        }
        let state = player.save_state(&self.config.parts).await?;
        record.states.entry(note.key.clone()).or_default().absorb(state);
        record.live_key = Some(note.key);
        record.generation = note.generation;
        self.shared.save(&record)
    }
}

impl Addon for InvSwitcher {
    const NAME: &'static str = "InvSwitcher";

    fn load<G: GameMode>(env: &Env, _game_mode: &G) -> Result<Self, String> {
        Ok(Self { config: Reloadable::new(Config::load(env)?), shared: Shared::of(env) })
    }

    fn reload(&self, env: &Env) -> Result<(), String> {
        self.config.set(Config::load(env)?);
        // Keys may have changed, so everybody is looked at again.
        self.shared.settled.lock().unwrap().clear();
        Ok(())
    }

    async fn on_world_changed<G: GameMode, P: Platform>(&self, _bentobox: &Arc<BentoBox<G>>, platform: &P, player: &P::Player, from: &str) {
        self.settle(platform, player, Some(from)).await;
    }

    /// Nothing is switched yet: a player who left from a game is in the main world for a
    /// moment before they are put back.
    async fn on_player_joined<G: GameMode, P: Platform>(&self, _bentobox: &Arc<BentoBox<G>>, platform: &P, player: &P::Player, returning_to: Option<&str>) {
        self.shared.settled.lock().unwrap().remove(&player.id());
        let Some(world) = returning_to else { return };
        // From before the addon was here: what they carry is the game's they left from.
        match self.shared.record(&player.id()) {
            Ok(record) if record.live_key.is_none() && Note::read(player).await.is_none() => {
                Note { generation: 0, key: self.config.key(world), group: group(world).into() }.put_on(player).await;
            }
            Ok(_) => {}
            Err(why) => platform.log(true, &format!("InvSwitcher: {why}")),
        }
    }

    async fn on_player_left<G: GameMode, P: Platform>(&self, _bentobox: &Arc<BentoBox<G>>, platform: &P, player: &P::Player) {
        // The first game mode's addon does it for all of them.
        let Some(_) = self.shared.settled.lock().unwrap().remove(&player.id()) else { return };
        if let Err(why) = self.save_leaving::<P>(player).await {
            platform.log(true, &format!("InvSwitcher: {why}"));
        }
    }

    /// Finds who is in another world without an event having said so, e.g. after a
    /// respawn, and who has joined and stayed where they were.
    async fn every_second<G: GameMode, P: Platform>(&self, _bentobox: &Arc<BentoBox<G>>, platform: &P) {
        for player in platform.online_players() {
            let key = self.config.key(&player.world());
            if !self.shared.is_settled(&player.id(), &key) {
                self.settle(platform, &player, None).await;
            }
        }
    }

    /// A reset in a game the player is not in clears what is saved there, and leaves alone
    /// what they carry, as in Java. If they are offline and left from that game, it is done
    /// when they are back.
    fn on_player_reset<G: GameMode>(&self, bentobox: &BentoBox<G>, player: &PlayerId, in_world: bool, what: &PlayerReset) -> bool {
        if in_world {
            return false;
        }
        let key = self.config.key(&bentobox.game_mode.settings().world_name);
        let Ok(mut record) = self.shared.record(player) else { return true };
        if record.live_key.as_ref() == Some(&key) {
            let old = record.pending_reset.take().filter(|old| old.key == key);
            let or = |new: bool, old_one: fn(&PendingReset) -> bool| new || old.as_ref().is_some_and(old_one);
            record.pending_reset = Some(PendingReset {
                inventory: or(what.inventory, |old| old.inventory),
                ender_chest: or(what.ender_chest, |old| old.ender_chest),
                experience: or(what.experience, |old| old.experience),
                health: or(what.health, |old| old.health),
                hunger: or(what.hunger, |old| old.hunger),
                key,
            });
            self.shared.settled.lock().unwrap().remove(player);
        } else if let Some(state) = record.states.get_mut(&key) {
            state.reset(what);
        } else {
            return true;
        }
        let _ = self.shared.save(&record);
        true
    }
}

#[cfg(test)]
mod tests;
