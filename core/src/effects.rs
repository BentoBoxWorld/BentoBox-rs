//! Things a game mode can ask the framework to do in the world.
//!
//! A game mode never talks to the server. Its hooks return [`Effect`]s and the framework
//! carries them out, so every game mode gets holograms, biomes and whatever is added here
//! in the same way. The services behind them ([`BentoBox::show_hologram`] and friends)
//! can also be called directly.

use std::sync::Arc;

use crate::bentobox::BentoBox;
use crate::commands::Root;
use crate::gamemode::GameMode;
use crate::platform::{Platform, PlayerHandle, WorldAccess};
use crate::ranks::RanksManager;
use crate::types::{BlockPos, PlayerId};

/// One thing to do in a world.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// Shows floating text (MiniMessage or legacy colour codes, `\n` for a new line) at a
    /// spot, replacing any hologram already there. It is removed after `ticks` server
    /// ticks, or stays until replaced or removed if `ticks` is `None`.
    Hologram { at: [f64; 3], text: String, ticks: Option<u64> },
    /// Removes a hologram left behind at a spot, as after a restart: one that is there
    /// though nothing is meant to be showing.
    StaleHologram { at: [f64; 3] },
    /// Makes a mob, with room for it: see [`crate::placing::make_mob`].
    Mob { at: [f64; 3], kind: String, clear_blocks: bool, water: bool },
    /// Removes the hologram at a spot.
    RemoveHologram { at: [f64; 3] },
    /// Plays a sound, e.g. `minecraft:entity.zombie.ambient`, to everyone near a spot.
    Sound { at: [f64; 3], sound: String, volume: f32, pitch: f32 },
    /// Shows `count` particles, e.g. `minecraft:enchant`, scattered up to `spread` blocks
    /// from a spot in each direction. Particles that need extra data (dust, block) are
    /// not supported.
    Particles { at: [f64; 3], particle: String, count: u32, spread: [f64; 3], speed: f32 },
    /// Runs server commands, as Java BentoBox's `Util.runCommands` does: by the console,
    /// or by the player if the command starts with `[SUDO]`. `[player]` becomes the name
    /// of the player who caused the effect and `[owner]` the island owner's name; with no
    /// player, the owner stands in. `what` describes the commands in the log if one fails.
    Commands { owner: Option<PlayerId>, commands: Vec<String>, what: String },
    /// Sets the biome in the cube reaching `radius` blocks from `center` in every direction.
    Biome { center: BlockPos, radius: i32, biome: String },
    /// Items dropped on the ground.
    Drop { at: [f64; 3], item: String, count: u32 },
    /// A lightning flash that harms nothing.
    Lightning { at: [f64; 3] },
}

/// The server console as the sender of a command. What it is told goes to the log.
struct Console<'a, P: Platform> {
    platform: &'a P,
}

impl<P: Platform> PlayerHandle for Console<'_, P> {
    fn is_player(&self) -> bool {
        false
    }
    async fn has_permission(&self, _node: &str) -> bool {
        true
    }
    fn id(&self) -> PlayerId {
        PlayerId("console".into())
    }
    fn name(&self) -> String {
        "console".into()
    }
    fn send_message(&self, message: &str) {
        self.platform.log(false, &crate::text::to_plain(message));
    }
    fn position(&self) -> [f64; 3] {
        [0.0; 3]
    }
    fn world(&self) -> String {
        String::new()
    }
}

/// How often [`BentoBox::ambient`] is meant to be called: every two seconds.
pub const AMBIENT_TICKS: u64 = 40;

/// Biomes are stored in cells of this many blocks on each side.
const BIOME_CELL: i32 = 4;

/// The identity of a hologram: its world and its position to a hundredth of a block.
fn hologram_key(world: &str, at: [f64; 3]) -> String {
    format!("{world}:{:.2}:{:.2}:{:.2}", at[0], at[1], at[2])
}

impl<G: GameMode> BentoBox<G> {
    /// Carries out effects in a world. The chunks concerned must be loaded.
    pub async fn apply<P: Platform>(self: &Arc<Self>, platform: &P, world: &str, effects: Vec<Effect>) {
        self.apply_for(platform, world, None, effects).await;
    }

    /// Carries out effects that `player` caused, for the effects that involve a player.
    pub async fn apply_for<P: Platform>(self: &Arc<Self>, platform: &P, world: &str, player: Option<&PlayerId>, effects: Vec<Effect>) {
        for effect in effects {
            match effect {
                Effect::Commands { owner, commands, what } => {
                    for failed in self.run_commands(platform, player.or(owner.as_ref()), owner.as_ref(), &commands).await {
                        platform.log(true, &format!("Could not execute {what} command: {failed}"));
                    }
                }
                Effect::Hologram { at, text, ticks } => {
                    let text = self.fill_at(platform, player, world, at, text);
                    self.show_hologram(platform, world, at, &text, ticks).await
                }
                Effect::StaleHologram { at } => {
                    let showing = self.holograms.lock().unwrap().0.contains_key(&hologram_key(world, at));
                    if let (false, Some(world)) = (showing, platform.world(world)) {
                        world.remove_text(at);
                    }
                }
                Effect::Mob { at, kind, clear_blocks, water } => {
                    if let Some(access) = platform.world(world)
                        && !crate::placing::make_mob(&access, at, &kind, clear_blocks, water, |pos| self.is_fixed_block(world, pos)).await
                    {
                        platform.log(true, &format!("Could not make the mob {kind}"));
                    }
                }
                Effect::RemoveHologram { at } => self.remove_hologram(platform, world, at),
                Effect::Sound { at, sound, volume, pitch } => {
                    if let Some(world) = platform.world(world) {
                        world.play_sound(at, &sound, volume, pitch);
                    }
                }
                Effect::Particles { at, particle, count, spread, speed } => {
                    if let Some(world) = platform.world(world) {
                        world.spawn_particles(at, &particle, count, spread, speed);
                    }
                }
                Effect::Drop { at, item, count } => {
                    if let Some(world) = platform.world(world) {
                        world.drop_item(at, &item, count).await;
                    }
                }
                Effect::Lightning { at } => {
                    if let Some(world) = platform.world(world) {
                        world.strike_lightning(at).await;
                    }
                }
                Effect::Biome { center, radius, biome } => {
                    if let Some(world) = platform.world(world) {
                        set_biome_around(&world, center, radius, &biome);
                    }
                }
            }
        }
    }

    /// Asks the game mode what to show on the islands players are on right now, and shows
    /// it. Call every [`AMBIENT_TICKS`] ticks.
    pub async fn ambient<P: Platform>(self: &Arc<Self>, platform: &P) {
        // What `admin why` has to say goes to the console.
        for report in std::mem::take(&mut *self.why_reports.lock().unwrap()) {
            platform.log(false, &report);
        }
        let world_name = &self.game_mode.settings().world_name;
        let Some(world) = platform.world(world_name) else { return };
        let mut seen = std::collections::HashSet::new();
        for player in platform.online_players() {
            if player.world() != *world_name {
                continue;
            }
            let at = player.position();
            let Some(island) = self.island_at(world_name, BlockPos::new(at[0].floor() as i32, at[1].floor() as i32, at[2].floor() as i32)) else {
                continue;
            };
            // A banned player who has got onto the island is sent away.
            if island.rank_of(&player.id()) == RanksManager::BANNED_RANK
                && island.on_island(at[0].floor() as i32, at[2].floor() as i32)
                && !player.has_permission(&self.permission_node("mod.bypassban")).await
            {
                self.tell(&player, "commands.island.ban.you-are-banned", &[]);
                self.send_away(platform, &player).await;
                continue;
            }
            // So is one the island is locked to.
            if self.locked_out(&island, &player.id()) && island.on_island(at[0].floor() as i32, at[2].floor() as i32) {
                if player.has_permission(&self.permission_node("mod.bypasslock")).await {
                    // Told once, when they arrive.
                    if self.lock_bypassed.lock().unwrap().insert(player.id()) {
                        self.tell(&player, "protection.locked-island-bypass", &[]);
                    }
                } else {
                    self.tell(&player, "protection.locked", &[]);
                    self.send_away(platform, &player).await;
                    continue;
                }
            } else {
                self.lock_bypassed.lock().unwrap().remove(&player.id());
            }
            let chunk = (island.center.x >> 4, island.center.z >> 4);
            if seen.insert(island.unique_id.clone()) {
                if world.chunks_loaded(chunk, chunk) {
                    self.apply(platform, world_name, self.game_mode.on_island_ambient(&island)).await;
                }
                self.show_status(platform, &island, None).await;
            }
        }
        self.clear_status_bars(platform, &seen).await;
    }

    /// What a game mode wants shown when a player starts to break a block.
    pub fn block_damage(&self, world: &str, pos: BlockPos) -> Vec<Effect> {
        self.island_at(world, pos).filter(|island| island.world == world).map(|island| self.game_mode.on_block_damage(&island, pos)).unwrap_or_default()
    }

    /// Runs commands for a player. See [`Effect::Commands`]. Returns the ones that failed.
    pub async fn run_commands<P: Platform>(
        self: &Arc<Self>,
        platform: &P,
        player: Option<&PlayerId>,
        owner: Option<&PlayerId>,
        commands: &[String],
    ) -> Vec<String> {
        let name = |id: Option<&PlayerId>| id.map(|id| self.name_of(id)).unwrap_or_default();
        let (player_name, owner_name) = (name(player), name(owner.or(player)));
        let online = player.and_then(|id| platform.player(id));
        let mut failed = Vec::new();
        for command in commands {
            let mut command = command.replace("[player]", &player_name).replace("[owner]", &owner_name);
            if command.contains('%') {
                command = match (&online, player) {
                    (Some(online), _) => self.replace_placeholders(online, &command),
                    (None, Some(id)) => self.replace_placeholders_for(&crate::placeholders::Viewer::away(id, crate::locale::DEFAULT_LANGUAGE), &command),
                    (None, None) => command,
                };
            }
            if command.contains("[level]") {
                // The island's level, if an addon keeps one.
                let island = owner.or(player).and_then(|id| self.own_island(id).ok());
                let level = island.and_then(|island| self.request("level", &island)).unwrap_or_else(|| "0".into());
                command = command.replace("[level]", &level);
            }
            let ran = match command.strip_prefix("[SUDO]") {
                Some(as_player) => match &online {
                    Some(player) => self.dispatch(platform, Some(player), as_player).await,
                    None => false,
                },
                None => self.dispatch(platform, None, &command).await,
            };
            if !ran {
                failed.push(command);
            }
        }
        failed
    }

    /// Runs one command, as a player or as the console. This game mode's own commands are
    /// run here directly: the server cannot call back into the plugin while the plugin is
    /// waiting for it.
    async fn dispatch<P: Platform>(self: &Arc<Self>, platform: &P, by: Option<&P::Player>, command: &str) -> bool {
        let command = command.trim().trim_start_matches('/');
        let mut words = command.split_whitespace();
        let Some(first) = words.next() else { return false };
        let settings = self.game_mode.settings();
        let is = |aliases: &[String]| aliases.iter().any(|a| a.eq_ignore_ascii_case(first));
        let root = if is(&settings.player_command_aliases) {
            Root::Player
        } else if is(&settings.admin_command_aliases) {
            Root::Admin
        } else {
            return platform.run_command(by, command).await;
        };
        let words: Vec<&str> = words.collect();
        match by {
            Some(player) => Box::pin(self.command(platform, player, root, &words)).await,
            None => Box::pin(self.command(platform, &Console { platform }, root, &words)).await,
        }
        true
    }

    /// Shows a hologram. See [`Effect::Hologram`].
    pub async fn show_hologram<P: Platform>(self: &Arc<Self>, platform: &P, world_name: &str, at: [f64; 3], text: &str, ticks: Option<u64>) {
        let Some(world) = platform.world(world_name) else { return };
        world.remove_text(at);
        if text.trim().is_empty() || world.show_text(at, text).await.is_err() {
            self.holograms.lock().unwrap().0.remove(&hologram_key(world_name, at));
            return;
        }
        let key = hologram_key(world_name, at);
        let token = {
            let mut holograms = self.holograms.lock().unwrap();
            holograms.1 += 1;
            let token = holograms.1;
            holograms.0.insert(key.clone(), token);
            token
        };
        let Some(ticks) = ticks else { return };
        let (bentobox, world_name) = (self.clone(), world_name.to_string());
        platform.run_later(
            ticks,
            Box::new(move |platform: P| {
                Box::pin(async move {
                    // Only remove the hologram this timer was set for, not a newer one.
                    if bentobox.holograms.lock().unwrap().0.get(&key) == Some(&token) {
                        bentobox.remove_hologram(&platform, &world_name, at);
                    }
                })
            }),
        );
    }

    /// Removes the hologram at a spot, if its chunk is loaded.
    pub fn remove_hologram<P: Platform>(&self, platform: &P, world: &str, at: [f64; 3]) {
        self.holograms.lock().unwrap().0.remove(&hologram_key(world, at));
        if let Some(world) = platform.world(world) {
            world.remove_text(at);
        }
    }
}

/// Sets the biome of every cell touching the cube around `center`. Returns how many cells
/// were set; none if the platform cannot set biomes or does not know this one.
pub fn set_biome_around<W: WorldAccess>(world: &W, center: BlockPos, radius: i32, biome: &str) -> usize {
    let cells = |c: i32| ((c - radius).div_euclid(BIOME_CELL)..=(c + radius).div_euclid(BIOME_CELL)).map(|cell| cell * BIOME_CELL);
    let mut set = 0;
    for x in cells(center.x) {
        for y in cells(center.y) {
            for z in cells(center.z) {
                if !world.set_biome(BlockPos::new(x, y, z), biome) {
                    return set;
                }
                set += 1;
            }
        }
    }
    set
}
