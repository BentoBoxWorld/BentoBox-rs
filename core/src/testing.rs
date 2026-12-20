//! Fakes for testing the framework and game modes without a server: a world, players and
//! a platform that remember what was done to them. Turn on the `testing` feature to use
//! them from another crate's tests.

use std::cell::RefCell;
use std::collections::HashMap;
use std::future::Future;
use std::pin::pin;
use std::rc::Rc;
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
pub struct FakeWorld {
    pub blocks: Rc<RefCell<HashMap<BlockPos, String>>>,
    pub requested: Rc<RefCell<Vec<(i32, i32)>>>,
    pub loaded: Rc<RefCell<Vec<(i32, i32)>>>,
    /// When set, requested chunks never arrive.
    pub never_loads: bool,
    /// Floating text on show.
    pub texts: Rc<RefCell<Vec<([f64; 3], String)>>>,
    pub biomes: Rc<RefCell<HashMap<BlockPos, String>>>,
    pub sounds: Rc<RefCell<Vec<String>>>,
    pub particles: Rc<RefCell<Vec<([f64; 3], String)>>>,
    /// Mobs made with `spawn_mob`, by id (their place in the list).
    pub mobs: Rc<RefCell<Vec<FakeMob>>>,
    /// Items dropped, as `count item`.
    pub drops: Rc<RefCell<Vec<String>>>,
    pub lightning: Rc<RefCell<u32>>,
    pub peaceful: bool,
    /// The front lines of signs written with `set_sign`.
    pub signs: Rc<RefCell<HashMap<BlockPos, Vec<String>>>>,
    /// The back lines of those signs, and whether each side glows.
    pub sign_backs: Rc<RefCell<HashMap<BlockPos, (Vec<String>, (bool, bool))>>>,
    /// What was put in containers with `fill_container`.
    pub containers: Rc<RefCell<HashMap<BlockPos, Vec<crate::gamemode::ChestItem>>>>,
    /// What spawners were set to make.
    pub spawners: Rc<RefCell<HashMap<BlockPos, String>>>,
    /// Entities made with `spawn_entity`: where, what and its name.
    pub entities: Rc<RefCell<Vec<([f64; 3], String, Option<String>)>>>,
    /// What else is known of some of them, by their place in `entities`.
    pub entity_details: Rc<RefCell<HashMap<usize, crate::platform::EntityDetail>>>,
    pub raining: Rc<std::cell::Cell<bool>>,
}

fn chunks(min: (i32, i32), max: (i32, i32)) -> impl Iterator<Item = (i32, i32)> {
    (min.0..=max.0).flat_map(move |x| (min.1..=max.1).map(move |z| (x, z)))
}

/// A mob in a [`FakeWorld`].
#[derive(Clone, Debug, PartialEq)]
pub struct FakeMob {
    pub spec: MobSpec,
    pub boss: bool,
    pub pos: [f64; 3],
    pub health: f32,
    /// False once removed or killed.
    pub alive: bool,
    pub target: Option<PlayerId>,
}

impl WorldAccess for FakeWorld {
    fn request_chunks(&self, min: (i32, i32), max: (i32, i32)) {
        self.requested.borrow_mut().extend(chunks(min, max));
    }
    fn chunks_loaded(&self, min: (i32, i32), max: (i32, i32)) -> bool {
        let loaded = self.loaded.borrow();
        chunks(min, max).all(|chunk| loaded.contains(&chunk))
    }
    fn release_chunks(&self, min: (i32, i32), max: (i32, i32)) {
        let inside = |c: &(i32, i32)| (min.0..=max.0).contains(&c.0) && (min.1..=max.1).contains(&c.1);
        self.requested.borrow_mut().retain(|c| !inside(c));
        self.loaded.borrow_mut().retain(|c| !inside(c));
    }
    fn set_sign(&self, pos: BlockPos, front: &[String], back: &[String], glowing: (bool, bool)) {
        self.signs.borrow_mut().insert(pos, front.to_vec());
        self.sign_backs.borrow_mut().insert(pos, (back.to_vec(), glowing));
    }
    async fn block_contents(&self, pos: BlockPos) -> BlockContents {
        let block = self.get_block(pos);
        let sign = self.signs.borrow().get(&pos).filter(|_| block.contains("sign")).map(|front| {
            let (back, glowing) = self.sign_backs.borrow().get(&pos).cloned().unwrap_or_default();
            SignText { front: front.clone(), back, glowing }
        });
        let holds = ["chest", "barrel", "shulker_box", "furnace", "hopper", "dispenser", "dropper"].iter().any(|kind| block.contains(kind));
        let items = holds.then(|| self.containers.borrow().get(&pos).cloned().unwrap_or_default());
        let spawner = self.spawners.borrow().get(&pos).filter(|_| block.contains("spawner")).cloned();
        BlockContents { sign, items, spawner }
    }
    fn mobs_in(&self, min: [f64; 3], max: [f64; 3]) -> Vec<EntityAt> {
        let inside = |at: &[f64; 3]| (0..3).all(|i| at[i] >= min[i] && at[i] <= max[i]);
        let entities = self.entities.borrow();
        let details = self.entity_details.borrow();
        let known = entities.iter().enumerate().filter(|(_, (at, ..))| inside(at));
        known
            .map(|(n, (at, kind, name))| EntityAt { at: *at, kind: kind.clone(), name: name.clone(), detail: details.get(&n).cloned().unwrap_or_default() })
            .collect()
    }
    async fn fill_container(&self, pos: BlockPos, items: &[crate::gamemode::ChestItem]) {
        self.containers.borrow_mut().insert(pos, items.to_vec());
    }
    fn set_spawner(&self, pos: BlockPos, entity: &str) {
        self.spawners.borrow_mut().insert(pos, entity.to_string());
    }
    async fn spawn_entity(&self, at: [f64; 3], entity: &str, name: Option<&str>) -> bool {
        self.entities.borrow_mut().push((at, entity.to_string(), name.map(str::to_string)));
        true
    }
    async fn spawn_creature(&self, at: [f64; 3], entity: &str) -> Option<crate::platform::Bounds> {
        if entity.contains("nonsense") {
            return None;
        }
        self.spawn_entity(at, entity, None).await;
        // Half the width, and the height.
        let (half, height) = match entity.trim_start_matches("minecraft:") {
            "ravager" => (0.975, 2.2),
            "cod" => (0.25, 0.3),
            _ => (0.3, 1.95),
        };
        Some(crate::platform::Bounds { min: [at[0] - half, at[1], at[2] - half], max: [at[0] + half, at[1] + height, at[2] + half] })
    }
    fn set_mob_health(&self, id: MobId, health: f32) {
        if let Some(mob) = self.mobs.borrow_mut().get_mut(id as usize) {
            mob.health = health;
        }
    }
    async fn spawn_entity_with(&self, at: [f64; 3], entity: &str, name: Option<&str>, detail: &crate::platform::EntityDetail) -> bool {
        self.entity_details.borrow_mut().insert(self.entities.borrow().len(), detail.clone());
        self.spawn_entity(at, entity, name).await
    }
    async fn set_block(&self, pos: BlockPos, block: &str) -> Result<(), PlatformError> {
        if !self.loaded.borrow().contains(&(pos.x >> 4, pos.z >> 4)) {
            return Err(PlatformError("write to unloaded chunk".into()));
        }
        let mut blocks = self.blocks.borrow_mut();
        blocks.insert(pos, block.to_string());
        // As on a server, a portal block does not outlast another kind of block being
        // put beside it (there, while its frame is unfinished).
        let portal = |name: &String| name.starts_with("minecraft:nether_portal");
        if !portal(&block.to_string()) && block != "minecraft:air" {
            for (x, y, z) in [(1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1)] {
                let beside = BlockPos::new(pos.x + x, pos.y + y, pos.z + z);
                if blocks.get(&beside).is_some_and(portal) {
                    blocks.insert(beside, "minecraft:air".to_string());
                }
            }
        }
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
    fn top_block(&self, x: i32, z: i32) -> i32 {
        let blocks = self.blocks.borrow();
        blocks.iter().filter(|(pos, block)| pos.x == x && pos.z == z && *block != "minecraft:air").map(|(pos, _)| pos.y).max().unwrap_or(-65)
    }
    fn get_block(&self, pos: BlockPos) -> String {
        self.blocks.borrow().get(&pos).cloned().unwrap_or_else(|| "minecraft:air".into())
    }
    fn count_blocks(&self, min: (i32, i32), max: (i32, i32)) -> HashMap<String, u64> {
        let mut counts = HashMap::new();
        for (pos, block) in self.blocks.borrow().iter() {
            if (min.0..=max.0).contains(&pos.x) && (min.1..=max.1).contains(&pos.z) && block != "minecraft:air" {
                *counts.entry(block.clone()).or_default() += 1;
            }
        }
        counts
    }
    fn count_blocks_in(&self, min: BlockPos, max: BlockPos) -> HashMap<String, u64> {
        let mut counts = HashMap::new();
        for (pos, block) in self.blocks.borrow().iter() {
            let inside = (min.x..=max.x).contains(&pos.x) && (min.y..=max.y).contains(&pos.y) && (min.z..=max.z).contains(&pos.z);
            if inside && block != "minecraft:air" {
                *counts.entry(block.clone()).or_default() += 1;
            }
        }
        counts
    }
    fn find_blocks_in(&self, min: BlockPos, max: BlockPos, names: &[&str]) -> Vec<(BlockPos, String)> {
        let blocks = self.blocks.borrow();
        let inside = |pos: &BlockPos| (min.x..=max.x).contains(&pos.x) && (min.y..=max.y).contains(&pos.y) && (min.z..=max.z).contains(&pos.z);
        blocks.iter().filter(|(pos, block)| inside(pos) && names.contains(&block.as_str())).map(|(pos, block)| (*pos, block.clone())).collect()
    }
    fn find_entities_in(&self, min: [f64; 3], max: [f64; 3], kinds: &[&str]) -> Vec<crate::platform::FoundEntity> {
        let mobs = self.mobs.borrow();
        let found = mobs.iter().enumerate().filter(|(_, mob)| mob.alive && kinds.contains(&mob.spec.kind.as_str()));
        found
            .filter(|(_, mob)| (0..3).all(|i| mob.pos[i] >= min[i] && mob.pos[i] <= max[i]))
            .map(|(id, mob)| crate::platform::FoundEntity { id: id as MobId, kind: mob.spec.kind.clone(), at: mob.pos })
            .collect()
    }
    fn count_entities(&self, min: [f64; 3], max: [f64; 3]) -> HashMap<String, u32> {
        let mut counts = HashMap::new();
        for mob in self.mobs.borrow().iter().filter(|mob| mob.alive) {
            if (0..3).all(|i| mob.pos[i] >= min[i] && mob.pos[i] <= max[i]) {
                *counts.entry(mob.spec.kind.clone()).or_default() += 1;
            }
        }
        counts
    }
    fn is_peaceful(&self) -> bool {
        self.peaceful
    }
    async fn spawn_mob(&self, at: [f64; 3], spec: &MobSpec, boss: bool) -> Option<MobId> {
        if spec.kind.contains("nonsense") {
            return None;
        }
        let health = (if spec.health > 0.0 { spec.health } else { 20.0 }) * if spec.health_factor > 0.0 { spec.health_factor } else { 1.0 };
        let mut mobs = self.mobs.borrow_mut();
        mobs.push(FakeMob { spec: spec.clone(), boss, pos: at, health: health as f32, alive: true, target: None });
        Some(mobs.len() as MobId - 1)
    }
    fn mob(&self, id: MobId) -> Option<MobState> {
        let mobs = self.mobs.borrow();
        let mob = mobs.get(id as usize).filter(|m| m.alive)?;
        let max = (if mob.spec.health > 0.0 { mob.spec.health } else { 20.0 }) * if mob.spec.health_factor > 0.0 { mob.spec.health_factor } else { 1.0 };
        Some(MobState { pos: mob.pos, health: mob.health, max_health: max as f32 })
    }
    async fn move_mob(&self, id: MobId, to: [f64; 3]) {
        if let Some(mob) = self.mobs.borrow_mut().get_mut(id as usize) {
            mob.pos = to;
        }
    }
    fn remove_mob(&self, id: MobId) {
        if let Some(mob) = self.mobs.borrow_mut().get_mut(id as usize) {
            mob.alive = false;
        }
    }
    /// A flung mob is simply moved that far.
    fn fling_mob(&self, id: MobId, velocity: [f64; 3]) {
        if let Some(mob) = self.mobs.borrow_mut().get_mut(id as usize) {
            (0..3).for_each(|n| mob.pos[n] += velocity[n]);
        }
    }
    fn is_raining(&self) -> bool {
        self.raining.get()
    }
    fn top_block_y(&self, x: i32, z: i32) -> Option<i32> {
        let blocks = self.blocks.borrow();
        blocks.iter().filter(|(pos, block)| pos.x == x && pos.z == z && *block != "minecraft:air").map(|(pos, _)| pos.y).max()
    }
    fn creatures(&self) -> Vec<crate::platform::Creature> {
        let mobs = self.mobs.borrow();
        let alive = mobs.iter().enumerate().filter(|(_, mob)| mob.alive);
        alive.map(|(id, mob)| crate::platform::Creature { id: id as MobId, kind: mob.spec.kind.clone(), at: mob.pos }).collect()
    }
    async fn hurt_mob(&self, id: MobId, amount: f32) {
        if let Some(mob) = self.mobs.borrow_mut().get_mut(id as usize) {
            mob.health -= amount;
            mob.alive &= mob.health > 0.0;
        }
    }
    fn aim_mob(&self, id: MobId, at: &PlayerId) {
        if let Some(mob) = self.mobs.borrow_mut().get_mut(id as usize) {
            mob.target.get_or_insert_with(|| at.clone());
        }
    }
    fn clear_spawned_mobs(&self, _center: BlockPos, _radius: i32) {
        self.mobs.borrow_mut().iter_mut().for_each(|m| m.alive = false);
    }
    async fn drop_item(&self, _at: [f64; 3], item: &str, count: u32) {
        self.drops.borrow_mut().push(format!("{count} {item}"));
    }
    async fn strike_lightning(&self, _at: [f64; 3]) {
        *self.lightning.borrow_mut() += 1;
    }
}

#[derive(Clone, Default)]
pub struct FakePlayer {
    pub id: &'static str,
    pub messages: Rc<RefCell<Vec<String>>>,
    pub at: Rc<RefCell<Option<(String, [f64; 3])>>>,
    /// Holds admin permissions.
    pub admin: bool,
    pub console: bool,
    /// Client language; empty means the default.
    pub language: &'static str,
    pub game_mode: Rc<RefCell<String>>,
    pub dead: Rc<RefCell<bool>>,
    /// Lines shown above the hotbar.
    pub action_bars: Rc<RefCell<Vec<String>>>,
    /// What the player holds.
    pub held: Rc<RefCell<Option<String>>>,
    /// What the player carries: how many of each item.
    pub items: Rc<RefCell<HashMap<String, u32>>>,
    /// Items given with enchantments, a potion or a name.
    pub special_items: Rc<RefCell<Vec<crate::gamemode::ChestItem>>>,
    /// Experience points.
    pub xp: Rc<RefCell<i32>>,
    /// Statistics by Bukkit name.
    pub stats: Rc<RefCell<HashMap<String, i64>>>,
    /// Titles shown, as `title|subtitle`.
    pub titles: Rc<RefCell<Vec<String>>>,
    /// The dialogs shown to the player, if their client can show them.
    pub dialogs: Rc<RefCell<Vec<crate::dialogs::Dialog>>>,
    pub can_see_dialogs: Rc<std::cell::Cell<bool>>,
    /// Permissions held on top of the usual ones, by full node: see [`FakePlayer::grant`].
    pub permissions: Rc<RefCell<std::collections::HashSet<String>>>,
    /// Permissions taken from the player, by full node.
    pub revoked: Rc<RefCell<std::collections::HashSet<String>>>,
    /// The block the player is looking at, if any.
    pub looking_at: Rc<std::cell::Cell<Option<BlockPos>>>,
    /// What the player rides, e.g. `minecraft:oak_boat`.
    pub riding: Rc<RefCell<Option<String>>>,
    /// The armour worn, in the order of `ARMOR_SLOTS`, and its armour points.
    pub worn: Rc<RefCell<[Option<String>; 4]>>,
    pub armor_points: Rc<std::cell::Cell<f64>>,
    /// How much the armour has been worn with `wear_armor`.
    pub armor_wear: Rc<std::cell::Cell<u32>>,
    /// The health points taken with `hurt`.
    pub hurt: Rc<std::cell::Cell<f32>>,
    /// The status effects the player has, by id.
    pub effects: Rc<RefCell<Vec<String>>>,
    /// What [`PlayerHandle::save_state`] saves and `restore_state` sets.
    pub state: Rc<RefCell<crate::PlayerState>>,
    /// The notes kept on the player.
    pub notes: Rc<RefCell<HashMap<String, String>>>,
    /// What `items` were when the inventory was last saved: restoring it brings them back.
    pub items_when_saved: Rc<RefCell<HashMap<String, u32>>>,
    /// An item the player has that cannot be taken from them.
    pub stuck_item: Rc<RefCell<Option<String>>>,
    pub falling: Rc<std::cell::Cell<bool>>,
    /// Makes saving the player's state fail.
    pub unsaveable: Rc<std::cell::Cell<bool>>,
}

impl FakePlayer {
    pub fn named(id: &'static str) -> Self {
        Self { id, ..Default::default() }
    }
    /// Gives the player a permission by its full node, e.g. `test.team.maxsize.6`.
    /// Numbered nodes and `.*` ones are held only when given this way.
    pub fn grant(&self, node: &str) {
        self.permissions.borrow_mut().insert(node.to_string());
    }
    /// Takes a permission given with [`grant`](Self::grant) away again.
    pub fn revoke(&self, node: &str) {
        self.permissions.borrow_mut().remove(node);
    }
    /// The last thing the player was told, without colours.
    pub fn last_message(&self) -> String {
        self.messages.borrow().last().map(|m| text::to_plain(m)).unwrap_or_default()
    }
    /// Everything the player has been told, without colours.
    pub fn heard(&self) -> String {
        self.messages.borrow().iter().map(|m| text::to_plain(m)).collect::<Vec<_>>().join("\n")
    }
}

impl PlayerHandle for FakePlayer {
    fn is_player(&self) -> bool {
        !self.console
    }
    async fn has_permission(&self, node: &str) -> bool {
        if self.permissions.borrow().contains(node) {
            return true;
        }
        if self.revoked.borrow().contains(node) {
            return false;
        }
        // A permission that ends in a number or a star is held only if it was given.
        let last = node.rsplit('.').next().unwrap_or_default();
        if last == "*" || last.parse::<i64>().is_ok() {
            return false;
        }
        // Everyone has the player permissions; admin and moderator ones are for admins.
        self.admin || !(node.contains(".admin") || node.contains(".mod."))
    }
    async fn set_game_mode(&self, mode: &str) {
        *self.game_mode.borrow_mut() = mode.to_string();
    }
    fn game_mode(&self) -> String {
        let mode = self.game_mode.borrow();
        if mode.is_empty() { "SURVIVAL".into() } else { mode.clone() }
    }
    fn is_dead(&self) -> bool {
        *self.dead.borrow()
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
    fn send_action_bar(&self, message: &str) {
        self.action_bars.borrow_mut().push(message.into());
    }
    async fn held_item(&self) -> Option<String> {
        self.held.borrow().clone()
    }
    fn is_falling(&self) -> bool {
        self.falling.get()
    }
    async fn count_item(&self, wanted: &crate::items::ItemMatch) -> u32 {
        let id = &wanted.item.item;
        let (mut plain, mut found) = (self.items.borrow().get(id).copied().unwrap_or(0), 0);
        for special in self.special_items.borrow().iter().filter(|special| special.item == *id) {
            plain = plain.saturating_sub(u32::from(special.count));
            if wanted.matches(special, false) {
                found += u32::from(special.count);
            }
        }
        let is_plain = crate::gamemode::ChestItem { item: id.clone(), ..Default::default() };
        found + if wanted.matches(&is_plain, false) { plain } else { 0 }
    }
    async fn swap_held_item(&self, from: &str, to: &str) -> bool {
        let mut items = self.items.borrow_mut();
        if self.held.borrow().as_deref() != Some(from) || items.get(from).copied() != Some(1) {
            return false;
        }
        items.remove(from);
        *items.entry(to.to_string()).or_default() += 1;
        *self.held.borrow_mut() = Some(to.to_string());
        true
    }
    async fn take_item(&self, wanted: &crate::items::ItemMatch, count: u32) -> u32 {
        let id = &wanted.item.item;
        if self.stuck_item.borrow().as_ref() == Some(id) {
            return 0;
        }
        let taken = count.min(self.count_item(wanted).await);
        *self.items.borrow_mut().entry(id.clone()).or_default() -= taken;
        let mut left = taken;
        self.special_items.borrow_mut().retain_mut(|special| {
            if wanted.matches(special, false) {
                let take = left.min(u32::from(special.count));
                special.count -= take as u8;
                left -= take;
            }
            special.count > 0
        });
        taken
    }
    async fn give_item(&self, item: &crate::gamemode::ChestItem) {
        *self.items.borrow_mut().entry(item.item.clone()).or_default() += u32::from(item.count);
        if !item.enchantments.is_empty() || !item.stored_enchantments.is_empty() || item.potion.is_some() || item.name.is_some() {
            self.special_items.borrow_mut().push(item.clone());
        }
    }
    fn experience(&self) -> i32 {
        *self.xp.borrow()
    }
    async fn add_experience(&self, points: i32) {
        *self.xp.borrow_mut() += points;
    }
    fn statistic(&self, name: &str) -> Option<i64> {
        self.stats.borrow().get(name).copied()
    }
    fn supports_dialogs(&self) -> bool {
        self.can_see_dialogs.get()
    }
    fn show_title(&self, title: &str, subtitle: &str, _stay: u32) {
        self.titles.borrow_mut().push(format!("{title}|{subtitle}"));
    }
    fn looked_at_block(&self, _reach: f64) -> Option<BlockPos> {
        self.looking_at.get()
    }
    fn is_op(&self) -> bool {
        self.admin
    }
    fn vehicle(&self) -> Option<String> {
        self.riding.borrow().clone()
    }
    async fn armor(&self) -> [Option<String>; 4] {
        self.worn.borrow().clone()
    }
    fn armor_points(&self) -> f64 {
        self.armor_points.get()
    }
    async fn wear_armor(&self, amount: u32) {
        self.armor_wear.set(self.armor_wear.get() + amount);
    }
    async fn hurt(&self, amount: f32) {
        self.hurt.set(self.hurt.get() + amount);
    }
    fn health(&self) -> f32 {
        20.0 - self.hurt.get()
    }
    async fn add_effect(&self, effect: &str, _seconds: u32, _amplifier: u8) {
        if !self.has_effect(effect) {
            self.effects.borrow_mut().push(effect.to_string());
        }
    }
    fn has_effect(&self, effect: &str) -> bool {
        self.effects.borrow().iter().any(|held| held == effect)
    }
    async fn save_state(&self, parts: &crate::StateParts) -> Result<crate::PlayerState, String> {
        if self.unsaveable.get() {
            return Err("an item that cannot be saved".into());
        }
        let state = self.state.borrow().clone();
        if parts.inventory {
            *self.items_when_saved.borrow_mut() = self.items.borrow().clone();
        }
        Ok(crate::PlayerState {
            inventory: parts.inventory.then(|| state.inventory.unwrap_or_default()),
            ender_chest: parts.ender_chest.then(|| state.ender_chest.unwrap_or_default()),
            health: parts.health.then(|| state.health.unwrap_or(20.0)),
            food: parts.food.then(|| state.food.unwrap_or(20)),
            experience: parts.experience.then(|| state.experience.unwrap_or_default()),
            game_mode: parts.game_mode.then(|| state.game_mode.unwrap_or_else(|| "SURVIVAL".into())),
            advancements: parts.advancements.then(|| state.advancements.unwrap_or_default()),
            statistics: parts.statistics.then(|| state.statistics.unwrap_or_default()),
        })
    }
    /// Items called `gone:...` are ones the server does not know any more.
    async fn unreadable_items(&self, state: &crate::PlayerState) -> Vec<crate::Nbt> {
        state.items().filter(|item| item.text("id").is_some_and(|id| id.starts_with("gone:"))).cloned().collect()
    }
    async fn restore_state(&self, state: &crate::PlayerState, parts: &crate::StateParts) {
        let mut now = self.state.borrow_mut();
        if parts.inventory {
            now.inventory = state.inventory.clone();
            *self.items.borrow_mut() = self.items_when_saved.borrow().clone();
        }
        if parts.ender_chest {
            now.ender_chest = state.ender_chest.clone();
        }
        if parts.health {
            now.health = Some(state.health_for(20.0));
        }
        if parts.food {
            now.food = state.food;
        }
        if parts.experience {
            now.experience = state.experience;
        }
        if parts.game_mode {
            now.game_mode = state.game_mode.clone();
        }
        if parts.advancements {
            now.advancements = state.advancements.clone();
        }
        if parts.statistics {
            now.statistics = state.statistics.clone();
        }
    }
    async fn note(&self, name: &str) -> Option<String> {
        self.notes.borrow().get(name).cloned()
    }
    async fn set_note(&self, name: &str, value: &str) {
        self.notes.borrow_mut().insert(name.to_string(), value.to_string());
    }
    fn position(&self) -> [f64; 3] {
        self.at.borrow().as_ref().map_or([0.0; 3], |at| at.1)
    }
    fn world(&self) -> String {
        self.at.borrow().as_ref().map_or_else(|| "world".into(), |at| at.0.clone())
    }
}

#[derive(Clone, Default)]
pub struct FakePlatform {
    /// The players nobody can see.
    pub hidden: Rc<RefCell<Vec<PlayerId>>>,
    pub world: Option<FakeWorld>,
    /// Worlds by name. A name that is not here gets `world`.
    pub worlds: Rc<RefCell<HashMap<String, FakeWorld>>>,
    pub online: Rc<RefCell<Vec<FakePlayer>>>,
    pub tasks: Rc<RefCell<Vec<Task<FakePlatform>>>>,
    /// Server commands run, as `who: command`, and errors logged.
    pub commands: Rc<RefCell<Vec<String>>>,
    /// Bars on show, by key: title, progress and who sees them.
    pub bars: Rc<RefCell<HashMap<String, (String, f32, Vec<PlayerId>)>>>,
    /// The panel each player has on screen.
    pub panels: Rc<RefCell<HashMap<PlayerId, Panel>>>,
    /// How far the clock has been moved on, in milliseconds.
    pub later_ms: Rc<std::cell::Cell<u64>>,
}

/// Long enough for the default reset cool down to run out, in milliseconds.
pub const RESET_WAIT_MS: u64 = 301_000;

impl FakePlatform {
    /// Moves the clock on.
    pub fn advance(&self, ms: u64) {
        self.later_ms.set(self.later_ms.get() + ms);
    }

    pub fn with_world(world: FakeWorld) -> Self {
        Self { world: Some(world), ..Default::default() }
    }

    pub fn join(&self, id: &'static str) -> FakePlayer {
        let player = FakePlayer::named(id);
        self.online.borrow_mut().push(player.clone());
        player
    }

    /// Adds an online player who has every permission.
    pub fn join_admin(&self, id: &'static str) -> FakePlayer {
        let player = FakePlayer { admin: true, ..FakePlayer::named(id) };
        self.online.borrow_mut().push(player.clone());
        player
    }

    /// Plays one round of the scheduled work: what was waiting when it was called, and
    /// not what that work schedules in turn.
    pub fn tick(&self) {
        let due = std::mem::take(&mut *self.tasks.borrow_mut());
        for task in due {
            block_on(task(self.clone()));
        }
    }

    /// Plays server ticks until no scheduled work is left. Requested chunks arrive at the
    /// start of each tick, between callbacks, as on the real server.
    pub fn run_ticks(&self) -> u32 {
        let mut ticks = 0;
        loop {
            let worlds: Vec<FakeWorld> = self.world.iter().cloned().chain(self.worlds.borrow().values().cloned()).collect();
            for world in worlds.iter().filter(|w| !w.never_loads) {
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
    fn world(&self, name: &str) -> Option<FakeWorld> {
        self.worlds.borrow().get(name).cloned().or_else(|| self.world.clone())
    }
    fn player(&self, id: &PlayerId) -> Option<FakePlayer> {
        self.online.borrow().iter().find(|p| p.id == id.0).cloned()
    }
    fn player_by_name(&self, name: &str) -> Option<FakePlayer> {
        self.online.borrow().iter().find(|p| p.id.eq_ignore_ascii_case(name)).cloned()
    }
    async fn show_bar(&self, key: &str, title: &str, progress: f32, _color: &str, _style: &str, viewers: &[PlayerId]) {
        self.bars.borrow_mut().insert(key.to_string(), (title.to_string(), progress, viewers.to_vec()));
    }
    async fn remove_bar(&self, key: &str) {
        self.bars.borrow_mut().remove(key);
    }
    async fn show_panel(&self, player: &FakePlayer, panel: &Panel) {
        self.panels.borrow_mut().insert(player.id(), panel.clone());
    }
    async fn close_panel(&self, player: &FakePlayer) {
        self.panels.borrow_mut().remove(&player.id());
    }
    async fn send_to_spawn(&self, player: &FakePlayer) -> Result<(), PlatformError> {
        *player.at.borrow_mut() = Some(("world".into(), [0.0, 64.0, 0.0]));
        Ok(())
    }
    async fn show_dialog(&self, player: &FakePlayer, dialog: &crate::dialogs::Dialog) {
        player.dialogs.borrow_mut().push(dialog.clone());
    }
    async fn run_command(&self, by: Option<&FakePlayer>, command: &str) -> bool {
        self.commands.borrow_mut().push(format!("{}: {command}", by.map_or("console", |p| p.id)));
        !command.contains("nonsense")
    }
    fn can_see(&self, _who: &PlayerId, other: &PlayerId) -> bool {
        !self.hidden.borrow().contains(other)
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
        1_800_000_000_000 + self.later_ms.get()
    }
    fn run_later(&self, ticks: u64, task: Task<Self>) {
        // Long waits (retrying something seconds later) are outside what a test plays through.
        if ticks < 100 {
            self.tasks.borrow_mut().push(task);
        }
    }
}
