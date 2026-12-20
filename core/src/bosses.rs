//! Boss fights: a named mob, with a health bar, that the players on an island must defeat.
//!
//! A game mode starts one with [`BentoBox::start_boss`] and hears how it ended through
//! [`GameMode::on_boss_defeated`] or [`GameMode::on_boss_retreated`]. Everything between
//! is done here: the bar, bringing the boss back when it leaves the island, letting only
//! players hurt it, and sending it away when nobody is left to fight.
//!
//! The adapter calls [`BentoBox::tick_bosses`] every [`BOSS_TICKS`] ticks and passes on
//! what happens to mobs and players ([`BentoBox::boss_hurt`], [`BentoBox::mob_died`],
//! [`BentoBox::player_died`]).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::bentobox::BentoBox;
use crate::effects::Effect;
use crate::gamemode::GameMode;
use crate::island::Island;
use crate::platform::{Platform, PlayerHandle, WorldAccess};
use crate::types::PlayerId;

/// How often the adapter calls [`BentoBox::tick_bosses`], in ticks.
pub const BOSS_TICKS: u64 = 10;
/// A boss leaves after this many checks in a row find nobody to fight (10 seconds).
const EMPTY_CHECKS: u32 = 20;
/// Below this height a boss has fallen out of the world.
const VOID_Y: f64 = -64.0;

/// The server's number for a mob made with [`WorldAccess::spawn_mob`].
pub type MobId = i32;

/// A mob to make. Numbers left at 0 keep what the mob has by itself.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MobSpec {
    /// The entity type, e.g. `minecraft:zombie`.
    pub kind: String,
    /// The name shown over its head, as MiniMessage. Empty for none.
    pub name: String,
    /// Most health.
    pub health: f64,
    /// The health is multiplied by this afterwards. 0 means 1.
    pub health_factor: f64,
    /// Size, where 1 is normal.
    pub scale: f64,
    /// Attack damage.
    pub damage: f64,
    /// Movement speed.
    pub speed: f64,
}

/// Where a mob is and how it is doing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MobState {
    pub pos: [f64; 3],
    pub health: f32,
    pub max_health: f32,
}

/// A boss fight to start.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BossSpec {
    /// The game mode's own name for this fight, handed back when it ends.
    pub tag: String,
    pub boss: MobSpec,
    /// Mobs that come with the boss: entity type and how many.
    pub minions: Vec<(String, u32)>,
    /// Where the boss appears, and returns to when it leaves the island.
    pub home: [f64; 3],
    /// True if a boss that falls out of the world comes back. False lets the void kill it,
    /// which counts as a win.
    pub void_respawn: bool,
    /// Locale keys for what the players on the island are told when the fight starts, is
    /// won, and when the boss leaves. `[name]` is the boss's name. Empty says nothing.
    pub start_message: String,
    pub defeated_message: String,
    pub retreat_message: String,
}

/// What hurt a mob.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hurt {
    /// It fell out of the world.
    Void,
    /// The `/kill` command.
    Kill,
    /// A player, their arrow or the like.
    Player(PlayerId),
    /// Anything else: other mobs, falls, fire, drowning.
    Other,
}

struct Fight {
    island: Island,
    spec: BossSpec,
    boss: MobId,
    minions: Vec<MobId>,
    /// The boss's name without colours.
    name: String,
    player_died: bool,
    empty_checks: u32,
    last_attacker: Option<PlayerId>,
    /// The boss when it was last seen.
    seen: Option<MobState>,
}

/// Bosses that the server takes away by itself: piglins and hoglins turn into zombies
/// outside the nether, and a warden digs itself in when it is calm. They are brought back.
const TAKEN_AWAY: [&str; 4] = ["piglin", "piglin_brute", "hoglin", "warden"];
/// What the first three turn into.
const ZOMBIFIED: [&str; 2] = ["minecraft:zombified_piglin", "minecraft:zoglin"];
/// Things thrown by mobs that blow up where they land.
const FIREBALLS: [&str; 4] = ["fireball", "small_fireball", "dragon_fireball", "wither_skull"];

/// The fights going on, by island id.
#[derive(Default)]
pub(crate) struct Bosses {
    fights: HashMap<String, Fight>,
    /// Islands whose boss is being made right now.
    starting: HashSet<String>,
}

fn bar_key(island_id: &str) -> String {
    format!("boss:{island_id}")
}

impl<G: GameMode> BentoBox<G> {
    /// The players who can fight on an island: on it, alive and not spectating.
    pub fn fighters<P: Platform>(&self, platform: &P, island: &Island) -> Vec<P::Player> {
        let on_island = |p: &P::Player| {
            let at = p.position();
            p.world() == island.world && island.on_island(at[0].floor() as i32, at[2].floor() as i32)
        };
        let players = platform.online_players().into_iter();
        players.filter(|p| on_island(p) && !p.is_dead() && p.game_mode() != "SPECTATOR").collect()
    }

    /// The name of the boss being fought on an island, if there is one.
    pub fn boss_on(&self, island_id: &str) -> Option<String> {
        self.bosses.lock().unwrap().fights.get(island_id).map(|f| f.name.clone())
    }

    /// Starts a boss fight on an island. `summoner` is who the boss goes for first. False
    /// if the boss could not be made; true if the fight is on, also when it already was.
    pub async fn start_boss<P: Platform>(self: &Arc<Self>, platform: &P, island: &Island, spec: BossSpec, summoner: Option<&PlayerId>) -> bool {
        {
            let mut bosses = self.bosses.lock().unwrap();
            if bosses.fights.contains_key(&island.unique_id) || !bosses.starting.insert(island.unique_id.clone()) {
                return true;
            }
        }
        let fight = self.make_fight(platform, island, spec, summoner).await;
        let mut bosses = self.bosses.lock().unwrap();
        bosses.starting.remove(&island.unique_id);
        match fight {
            Some(fight) => bosses.fights.insert(island.unique_id.clone(), fight).is_none(),
            None => false,
        }
    }

    async fn make_fight<P: Platform>(self: &Arc<Self>, platform: &P, island: &Island, spec: BossSpec, summoner: Option<&PlayerId>) -> Option<Fight> {
        let world = platform.world(&island.world)?;
        // A boss left behind when the server stopped is not part of any fight.
        world.clear_spawned_mobs(island.center, island.protection_range);
        let Some(boss) = world.spawn_mob(spec.home, &spec.boss, true).await else {
            platform.log(false, &format!("Could not spawn the boss {} on island {}", spec.boss.kind, island.unique_id));
            return None;
        };
        let mut minions = Vec::new();
        for (kind, count) in &spec.minions {
            for _ in 0..*count {
                let minion = MobSpec { kind: kind.clone(), ..Default::default() };
                minions.extend(world.spawn_mob(spec.home, &minion, false).await);
            }
        }
        if let Some(summoner) = summoner {
            world.aim_mob(boss, summoner);
        }
        let plain = crate::text::to_plain(&spec.boss.name);
        let name = if plain.trim().is_empty() { spec.boss.kind.clone() } else { plain };
        let effects =
            vec![Effect::Lightning { at: spec.home }, Effect::Sound { at: spec.home, sound: "minecraft:event.raid.horn".into(), volume: 64.0, pitch: 1.0 }];
        self.apply(platform, &island.world, effects).await;
        let fighters = self.fighters(platform, island);
        self.tell_all(&fighters, &spec.start_message, &name);
        let viewers: Vec<PlayerId> = fighters.iter().map(PlayerHandle::id).collect();
        platform.show_bar(&bar_key(&island.unique_id), &spec.boss.name, 1.0, "RED", "SOLID", &viewers).await;
        Some(Fight { island: island.clone(), spec, boss, minions, name, player_died: false, empty_checks: 0, last_attacker: None, seen: None })
    }

    fn tell_all<U: PlayerHandle>(&self, players: &[U], key: &str, name: &str) {
        if !key.is_empty() {
            for player in players {
                self.tell(player, key, &[("name", name)]);
            }
        }
    }

    /// Looks after the fights going on. Call every [`BOSS_TICKS`] ticks.
    pub async fn tick_bosses<P: Platform>(self: &Arc<Self>, platform: &P) {
        let ids: Vec<String> = self.bosses.lock().unwrap().fights.keys().cloned().collect();
        for id in ids {
            let Some((island, boss, title, void_respawn, home)) =
                self.bosses.lock().unwrap().fights.get(&id).map(|f| (f.island.clone(), f.boss, f.spec.boss.name.clone(), f.spec.void_respawn, f.spec.home))
            else {
                continue;
            };
            // A boss that is gone without dying (its chunk unloaded, say) has left.
            let state = platform.world(&island.world).and_then(|world| world.mob(boss).map(|state| (world, state)));
            let Some((world, state)) = state else {
                if !self.bring_back(platform, &id).await {
                    self.retreat(platform, &id).await;
                }
                continue;
            };
            let fighters = self.fighters(platform, &island);
            let give_up = {
                let mut bosses = self.bosses.lock().unwrap();
                let Some(fight) = bosses.fights.get_mut(&id) else { continue };
                fight.seen = Some(state);
                fight.empty_checks = if fighters.is_empty() { fight.empty_checks + 1 } else { 0 };
                fight.empty_checks >= EMPTY_CHECKS
            };
            if give_up {
                self.retreat(platform, &id).await;
            }
            if fighters.is_empty() {
                continue;
            }
            let off_island = !island.on_island(state.pos[0].floor() as i32, state.pos[2].floor() as i32);
            if off_island || (void_respawn && state.pos[1] < VOID_Y) {
                self.recall(platform, &island.world, boss, home).await;
            }
            let progress = if state.max_health > 0.0 { (state.health / state.max_health).clamp(0.0, 1.0) } else { 1.0 };
            let viewers: Vec<PlayerId> = fighters.iter().map(PlayerHandle::id).collect();
            platform.show_bar(&bar_key(&id), &title, progress, "RED", "SOLID", &viewers).await;
            // Keep it fighting: go for whoever is nearest.
            let distance = |p: &P::Player| {
                let at = p.position();
                (0..3).map(|i| (at[i] - state.pos[i]).powi(2)).sum::<f64>()
            };
            let nearest = fighters.iter().filter(|p| p.game_mode() != "CREATIVE").min_by(|a, b| distance(a).total_cmp(&distance(b)));
            if let Some(nearest) = nearest {
                world.aim_mob(boss, &nearest.id());
            }
        }
    }

    /// Puts a boss the server has taken away back where it was, as hurt as it was. False
    /// if the boss is not of that kind, or nobody is there to fight it.
    async fn bring_back<P: Platform>(self: &Arc<Self>, platform: &P, id: &str) -> bool {
        let fight = self.bosses.lock().unwrap().fights.get(id).map(|f| (f.island.clone(), f.spec.boss.clone(), f.boss, f.seen));
        let Some((island, spec, gone, Some(seen))) = fight else { return false };
        let chunk = ((seen.pos[0].floor() as i32) >> 4, (seen.pos[2].floor() as i32) >> 4);
        let Some(world) = platform.world(&island.world).filter(|world| world.chunks_loaded(chunk, chunk)) else { return false };
        if !TAKEN_AWAY.contains(&spec.kind.trim_start_matches("minecraft:")) || self.fighters(platform, &island).is_empty() {
            return false;
        }
        let Some(boss) = world.spawn_mob(seen.pos, &spec, true).await else { return false };
        world.set_mob_health(boss, seen.health);
        let (min, max) = (seen.pos.map(|n| n - 4.0), seen.pos.map(|n| n + 4.0));
        if let Some(zombie) = world.find_entities_in(min, max, &ZOMBIFIED).into_iter().next() {
            world.remove_mob(zombie.id);
        }
        let mut bosses = self.bosses.lock().unwrap();
        match bosses.fights.get_mut(id).filter(|fight| fight.boss == gone) {
            Some(fight) => fight.boss = boss,
            // The fight ended in the meantime.
            None => world.remove_mob(boss),
        }
        true
    }

    async fn recall<P: Platform>(self: &Arc<Self>, platform: &P, world_name: &str, boss: MobId, home: [f64; 3]) {
        let Some(world) = platform.world(world_name) else { return };
        world.move_mob(boss, home).await;
        let effects = vec![
            Effect::Sound { at: home, sound: "minecraft:entity.enderman.teleport".into(), volume: 2.0, pitch: 0.5 },
            Effect::Particles { at: home, particle: "minecraft:portal".into(), count: 60, spread: [0.5, 1.0, 0.5], speed: 0.0 },
        ];
        self.apply(platform, world_name, effects).await;
    }

    /// Takes a fight's mobs and bar away and returns the fight.
    async fn clear_fight<P: Platform>(self: &Arc<Self>, platform: &P, island_id: &str) -> Option<Fight> {
        let fight = self.bosses.lock().unwrap().fights.remove(island_id)?;
        self.clear_mobs(platform, &fight).await;
        Some(fight)
    }

    async fn clear_mobs<P: Platform>(self: &Arc<Self>, platform: &P, fight: &Fight) {
        if let Some(world) = platform.world(&fight.island.world) {
            world.remove_mob(fight.boss);
            for minion in &fight.minions {
                if let Some(state) = world.mob(*minion) {
                    world.spawn_particles(state.pos, "minecraft:poof", 10, [0.3, 0.5, 0.3], 0.02);
                }
                world.remove_mob(*minion);
            }
        }
        platform.remove_bar(&bar_key(&fight.island.unique_id)).await;
    }

    /// The boss leaves without having been beaten.
    async fn retreat<P: Platform>(self: &Arc<Self>, platform: &P, island_id: &str) {
        let Some(fight) = self.clear_fight(platform, island_id).await else { return };
        self.tell_all(&self.fighters(platform, &fight.island), &fight.spec.retreat_message, &fight.name);
        self.game_mode.on_boss_retreated(&fight.island, &fight.spec.tag, fight.player_died);
    }

    /// Ends the fight on an island, if there is one, without telling anyone. For when the
    /// island is reset or deleted, or the game mode calls the fight off.
    pub async fn stop_boss<P: Platform>(self: &Arc<Self>, platform: &P, island_id: &str) {
        self.clear_fight(platform, island_id).await;
    }

    /// True if the mob is the boss of a fight.
    pub fn is_boss(&self, mob: MobId) -> bool {
        self.bosses.lock().unwrap().fights.values().any(|f| f.boss == mob)
    }

    /// True if the mob is part of a fight: the boss or one that came with it. Such mobs
    /// must not change blocks, blow them up or burn in daylight.
    pub fn is_fight_mob(&self, mob: MobId) -> bool {
        self.bosses.lock().unwrap().fights.values().any(|f| f.boss == mob || f.minions.contains(&mob))
    }

    /// True if an explosion belongs to a fight, so that it may hurt players but not the
    /// island. The server does not say who threw a fireball: while a fight is on, every
    /// fireball on its island counts.
    pub fn is_fight_blast(&self, world: &str, mob: MobId, kind: &str, at: [f64; 3]) -> bool {
        let thrown = FIREBALLS.contains(&kind.trim_start_matches("minecraft:"));
        let on = |f: &Fight| f.island.world == world && f.island.on_island(at[0].floor() as i32, at[2].floor() as i32);
        self.is_fight_mob(mob) || (thrown && self.bosses.lock().unwrap().fights.values().any(on))
    }

    /// Call when something is about to hurt a mob. True if it must not: only players can
    /// hurt a boss.
    pub fn boss_hurt<P: Platform>(self: &Arc<Self>, platform: &P, mob: MobId, hurt: Hurt) -> bool {
        let mut bosses = self.bosses.lock().unwrap();
        let Some(fight) = bosses.fights.values_mut().find(|f| f.boss == mob) else { return false };
        match hurt {
            Hurt::Kill => false,
            Hurt::Player(player) => {
                fight.last_attacker = Some(player);
                false
            }
            Hurt::Void if !fight.spec.void_respawn => false,
            Hurt::Void => {
                // Not from inside the server's damage handling: bring it back a tick later.
                let (this, world, home) = (self.clone(), fight.island.world.clone(), fight.spec.home);
                platform.run_later(1, Box::new(move |platform: P| Box::pin(async move { this.recall(&platform, &world, mob, home).await })));
                true
            }
            Hurt::Other => true,
        }
    }

    /// Call when a mob dies. If it was a boss, its island's players have won.
    pub fn mob_died<P: Platform>(self: &Arc<Self>, platform: &P, mob: MobId) {
        let fight = {
            let mut bosses = self.bosses.lock().unwrap();
            for fight in bosses.fights.values_mut() {
                fight.minions.retain(|m| *m != mob);
            }
            let id = bosses.fights.iter().find(|(_, f)| f.boss == mob).map(|(id, _)| id.clone());
            id.and_then(|id| bosses.fights.remove(&id))
        };
        // The server is in the middle of the killing blow: do the rest a tick later.
        if let Some(fight) = fight {
            let this = self.clone();
            platform.run_later(1, Box::new(move |platform: P| Box::pin(async move { this.win(&platform, fight).await })));
        }
    }

    async fn win<P: Platform>(self: &Arc<Self>, platform: &P, fight: Fight) {
        self.clear_mobs(platform, &fight).await;
        let killer = fight.last_attacker.as_ref();
        let effects = self.game_mode.on_boss_defeated(self, &fight.island, &fight.spec.tag, killer);
        self.apply_for(platform, &fight.island.world, killer, effects).await;
        self.tell_all(&self.fighters(platform, &fight.island), &fight.spec.defeated_message, &fight.name);
    }

    /// Call when a player dies. A boss that leaves after killing someone has won a round,
    /// which [`GameMode::on_boss_retreated`] is told.
    pub fn player_died(&self, world: &str, at: [f64; 3]) {
        let mut bosses = self.bosses.lock().unwrap();
        for fight in bosses.fights.values_mut() {
            if fight.island.world == world && fight.island.on_island(at[0].floor() as i32, at[2].floor() as i32) {
                fight.player_died = true;
            }
        }
    }
}
