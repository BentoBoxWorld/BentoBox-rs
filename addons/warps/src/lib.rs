//! Welcome Warp Signs: a player makes a warp to their island by placing a sign with
//! `[Welcome]` on its first line. Others go there with the warp command or from the warps
//! panel. A port of Java BentoBox's Warps addon, with its `config.yml`, locale files and
//! warps panel.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use bentobox_core::ranks::RanksManager;
use bentobox_core::safety::{safe_spot_near, safe_to_stand};
use bentobox_core::storage::{self, Storage};
use bentobox_core::templates::ButtonTemplate;
use bentobox_core::{
    Addon, BentoBox, BlockPos, Button, Click, CommandCall, CommandSpec, Completes, Env, Environment, Fail, Flag, GameMode, Island, Panel, Platform,
    PlayerHandle, PlayerId, Reloadable, Root, WorldAccess,
};
use serde::{Deserialize, Serialize};
use serde_yaml_ng::Value;

/// The table warps are saved in, one record for each player's warp.
const TABLE: &str = "Warps";
/// The colours that mark a sign as a warp, and as one that was refused.
const ACTIVE: &str = "<green>";
const REFUSED: &str = "<red>";

static CONFIG: &str = include_str!("../resources/config.yml");
static LOCALES: include_dir::Dir<'_> = include_dir::include_dir!("$CARGO_MANIFEST_DIR/locales");

/// The settings in `config.yml` that this port uses.
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    /// The island level a player needs to make a warp. Needs the Level addon.
    pub warp_level_restriction: i64,
    /// What the first line of a sign must say.
    pub welcome_line: String,
    /// Game modes the addon stays out of.
    pub disabled_game_modes: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self { warp_level_restriction: 10, welcome_line: "[Welcome]".into(), disabled_game_modes: Vec::new() }
    }
}

impl Config {
    fn parse(yaml: &str) -> Result<Self, String> {
        let root: Value = serde_yaml_ng::from_str(yaml).map_err(|e| format!("config.yml: {e}"))?;
        let mut config = Self::default();
        if let Some(level) = root.get("warplevelrestriction").and_then(Value::as_i64) {
            config.warp_level_restriction = level;
        }
        if let Some(line) = root.get("welcomeLine").and_then(Value::as_str).filter(|line| !line.trim().is_empty()) {
            config.welcome_line = line.trim().to_string();
        }
        if let Some(Value::Sequence(names)) = root.get("disabled-gamemodes") {
            config.disabled_game_modes = names.iter().filter_map(|n| n.as_str().map(str::to_string)).collect();
        }
        Ok(config)
    }
}

/// A player's warp sign.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Warp {
    pub owner: PlayerId,
    pub world: String,
    pub pos: BlockPos,
    /// False when the owner has hidden it with the togglewarp command.
    pub enabled: bool,
    /// The sign's other lines, shown in the warps panel.
    #[serde(default)]
    pub text: Vec<String>,
}

pub struct Warps {
    config: Reloadable<Config>,
    /// False in a game mode the config turns the addon off for.
    enabled: bool,
    storage: Arc<dyn Storage>,
    warps: Mutex<BTreeMap<PlayerId, Warp>>,
    /// Signs that are no longer warps, to be written in red.
    ended: Mutex<Vec<(String, BlockPos)>>,
    /// The owner of the warp last looked at by [`Addon::every_second`].
    last_checked: Mutex<Option<PlayerId>>,
    warnings: Vec<String>,
}

/// How far down a player who has just warped looks, in degrees, as in Java.
const ARRIVAL_PITCH: f32 = 30.0;

/// Where a player warping to the sign at `sign` arrives, and the yaw that turns them to
/// look back at it. As in Java: in front of a wall sign, or a block lower; in front of a
/// standing sign; two blocks under a hanging sign. Failing those, somewhere safe beside
/// the sign, looking whichever way they were.
fn arrival<W: WorldAccess>(world: &W, sign: BlockPos) -> Option<([f64; 3], Option<f32>)> {
    let name = bentobox_core::BlockSpec::parse(&world.get_block(sign)).name;
    let properties = world.block_properties(sign);
    let property = |key: &str| properties.iter().find(|(k, _)| k == key).map(|(_, value)| value.as_str());
    let middle = |feet: BlockPos| [f64::from(feet.x) + 0.5, f64::from(feet.y), f64::from(feet.z) + 0.5];
    // The sixteen ways a sign can face, counted clockwise from south.
    let facing: Option<f32> = if name.ends_with("hanging_sign") {
        let below = BlockPos::new(sign.x, sign.y - 2, sign.z);
        if safe_to_stand(world, below) {
            return Some((middle(below), Some(0.0)));
        }
        None
    } else if name.ends_with("wall_sign") {
        match property("facing") {
            Some("south") => Some(0.0),
            Some("west") => Some(4.0),
            Some("north") => Some(8.0),
            Some("east") => Some(12.0),
            _ => None,
        }
    } else {
        property("rotation").and_then(|rotation| rotation.parse::<f32>().ok())
    };
    if let Some(steps) = facing {
        let angle = (steps * 22.5).to_radians();
        let (dx, dz) = ((-angle.sin()).round() as i32, angle.cos().round() as i32);
        let in_front = BlockPos::new(sign.x + dx, sign.y, sign.z + dz);
        let lower = BlockPos::new(in_front.x, in_front.y - 1, in_front.z);
        let tries = if name.ends_with("wall_sign") { vec![in_front, lower] } else { vec![in_front] };
        if let Some(feet) = tries.into_iter().find(|feet| safe_to_stand(world, *feet)) {
            return Some((middle(feet), Some((steps * 22.5 + 180.0) % 360.0)));
        }
    }
    safe_spot_near(world, sign).map(|spot| (spot, None))
}

fn is_sign(block: &str) -> bool {
    bentobox_core::BlockSpec::parse(block).name.ends_with("_sign")
}

/// A sign line without colour codes, as the player typed it.
fn plain(line: &str) -> String {
    let mut out = String::new();
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '§' {
            chars.next();
        } else {
            out.push(c);
        }
    }
    out.trim().to_string()
}

impl Warps {
    pub fn new(config: Config, storage: Arc<dyn Storage>) -> Result<Self, String> {
        let saved = storage::load_all::<Warp>(&*storage, TABLE).map_err(|e| format!("loading {TABLE}: {e}"))?;
        Ok(Self {
            config: Reloadable::new(config),
            enabled: true,
            storage,
            warps: Mutex::new(saved.into_iter().map(|w| (w.owner.clone(), w)).collect()),
            ended: Mutex::new(Vec::new()),
            last_checked: Mutex::new(None),
            warnings: Vec::new(),
        })
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    /// A player's warp, if they have one.
    pub fn warp_of(&self, owner: &PlayerId) -> Option<Warp> {
        self.warps.lock().unwrap().get(owner).cloned()
    }

    /// The warp whose sign is at `pos`.
    pub fn warp_at(&self, world: &str, pos: BlockPos) -> Option<Warp> {
        self.warps.lock().unwrap().values().find(|w| w.pos == pos && w.world == world).cloned()
    }

    /// The warps players can use, with their owners' names, in name order.
    pub fn listed<G: GameMode>(&self, bentobox: &BentoBox<G>) -> Vec<(String, Warp)> {
        let mut all: Vec<(String, Warp)> = self.warps.lock().unwrap().values().filter(|w| w.enabled).map(|w| (bentobox.name_of(&w.owner), w.clone())).collect();
        all.sort_by_key(|a| a.0.to_lowercase());
        all
    }

    fn save(&self, warp: &Warp) {
        let _ = storage::save(&*self.storage, TABLE, &warp.owner.0, warp);
    }

    fn remove(&self, owner: &PlayerId) -> Option<Warp> {
        let removed = self.warps.lock().unwrap().remove(owner);
        if removed.is_some() {
            let _ = self.storage.delete(TABLE, &owner.0);
        }
        removed
    }

    /// Ends a warp whose sign stays where it is: its first line turns red.
    fn end(&self, owner: &PlayerId) {
        if let Some(warp) = self.remove(owner) {
            self.ended.lock().unwrap().push((warp.world, warp.pos));
        }
    }

    /// Writes the first line of a sign that is no longer a warp in red, once its chunk is
    /// loaded.
    fn turn_red<G: GameMode, P: Platform>(bentobox: &Arc<BentoBox<G>>, platform: &P, world_name: String, pos: BlockPos) {
        let this = bentobox.clone();
        bentobox.with_chunk(platform, &world_name.clone(), pos, move |platform: P, loaded| async move {
            let (Some(warps), Some(world)) = (this.addon::<Warps>(), platform.world(&world_name).filter(|_| loaded)) else { return };
            let Some(mut sign) = world.block_contents(pos).await.sign else { return };
            // Somebody may have made it a warp again, or written something else.
            let welcome = sign.front.first().is_some_and(|line| plain(line).eq_ignore_ascii_case(&warps.config.welcome_line));
            if welcome && warps.warp_at(&world_name, pos).is_none() {
                sign.front[0] = format!("{REFUSED}{}", warps.config.welcome_line);
                world.set_sign(pos, &sign.front, &sign.back, sign.glowing);
            }
        });
    }

    /// Whether the sign of a warp is seen to be gone. A sign in a chunk that is not
    /// loaded may well be there.
    fn sign_is_gone<P: Platform>(platform: &P, warp: &Warp) -> bool {
        let chunk = (warp.pos.x >> 4, warp.pos.z >> 4);
        platform.world(&warp.world).is_some_and(|world| world.chunks_loaded(chunk, chunk) && !is_sign(&world.get_block(warp.pos)))
    }

    /// Drops the warps whose signs are seen to be gone.
    fn drop_missing<P: Platform>(&self, platform: &P) {
        let warps: Vec<Warp> = self.warps.lock().unwrap().values().cloned().collect();
        for warp in warps.iter().filter(|warp| Self::sign_is_gone(platform, warp)) {
            self.remove(&warp.owner);
        }
    }

    /// Sends a player to a warp: loads the sign's chunk, checks the sign is still there
    /// and that there is somewhere safe to stand by it, then teleports.
    fn warp_to<G: GameMode, P: Platform, U: PlayerHandle>(&self, bentobox: &Arc<BentoBox<G>>, platform: &P, player: &U, warp: Warp) {
        let (this, id) = (bentobox.clone(), player.id());
        bentobox.with_chunk(platform, &warp.world.clone(), warp.pos, move |platform: P, loaded| async move {
            let (Some(warps), Some(player)) = (this.addon::<Warps>(), platform.player(&id)) else { return };
            let Some(world) = platform.world(&warp.world).filter(|_| loaded) else {
                return this.tell(&player, "warps.error.not-safe", &[]);
            };
            // The sign may have gone without anybody breaking it, and its owner may have
            // left the island it is on.
            let island = this.island_at(&warp.world, warp.pos);
            let still_theirs = island.as_ref().is_some_and(|island| island.is_team_member(&warp.owner));
            if !is_sign(&world.get_block(warp.pos)) || !still_theirs {
                warps.end(&warp.owner);
                return this.tell(&player, "warps.error.does-not-exist", &[]);
            }
            let Some((spot, yaw)) = arrival(&world, warp.pos) else {
                return this.tell(&player, "warps.error.not-safe", &[]);
            };
            let Some(island) = island else { return };
            if let Some(why) = this.refused_on(&island, &player).await {
                return this.tell(&player, why, &[]);
            }
            let arrived = match yaw {
                Some(yaw) => platform.teleport_facing(&player, &warp.world, spot, yaw, ARRIVAL_PITCH).await,
                None => platform.teleport(&player, &warp.world, spot).await,
            };
            if arrived.is_err() {
                return this.tell(&player, "warps.error.not-safe", &[]);
            }
            let owner = platform.player(&warp.owner).filter(|_| warp.owner != id);
            // As in Java, one the owner cannot see arrives in silence.
            if owner.as_ref().is_some_and(|owner| !platform.can_see(&owner.id(), &id)) {
                return;
            }
            let environment = this.game_mode.settings().environment_of(&warp.world).unwrap_or(Environment::Normal);
            if this.setting_on(&island, Flag::pvp_in(environment)) {
                this.tell(&player, &format!("protection.flags.{}.enabled", Flag::pvp_in(environment).id()), &[]);
                world.play_sound(spot, "minecraft:entity.arrow.hit", 1.0, 1.0);
            } else {
                world.play_sound(spot, "minecraft:entity.bat.takeoff", 1.0, 1.0);
            }
            this.tell(&player, "warps.warpToPlayersSign", &[("player", &this.name_of(&warp.owner))]);
            if let Some(owner) = owner {
                let gamemode = this.game_mode.settings().friendly_name.clone();
                this.tell(&owner, "warps.player-warped", &[("name", &this.name_of(&id)), ("gamemode", &gamemode)]);
            }
        });
    }

    /// The warps panel, laid out by the `warps_panel` template. Its button types are
    /// `WARP` (the next warp), `PREVIOUS`, `NEXT` and `RANDOM`.
    fn panel<G: GameMode>(&self, bentobox: &BentoBox<G>, language: &str, page: usize) -> Panel {
        let tr = |key: &str, vars: &[(&str, &str)]| bentobox.tr(language, &format!("warps.gui.{key}"), vars);
        let warps = self.listed(bentobox);
        let per_page = bentobox.template("warps_panel").map_or(0, |t| t.count("WARP")).max(1);
        let pages = warps.len().div_ceil(per_page).max(1);
        let page = page.min(pages - 1);
        let turn = |button: &ButtonTemplate, which: &str, to: usize| {
            let number = (to + 1).to_string();
            let mut arrow = Button::new("minecraft:arrow", &tr(&format!("buttons.{which}.name"), &[])).var("number", &number).id(&format!("page:{to}"));
            if button.data("indexing") == Some("true") {
                arrow.count = u8::try_from(to + 1).unwrap_or(64).min(64);
            }
            arrow
        };
        bentobox.build_panel("warps_panel", &Self::panel_name("warps"), &page.to_string(), language, &[], |button, nth| match button.kind().as_str() {
            "WARP" => {
                let (name, warp) = warps.get(page * per_page + nth)?;
                let text = warp.text.iter().filter(|line| !line.is_empty()).cloned().collect::<Vec<_>>().join("\n");
                Some(Button::new("minecraft:player_head", name).var("name", name).var("sign_text", &text).id(&format!("warp:{}", warp.owner)))
            }
            "PREVIOUS" if page > 0 => Some(turn(button, "previous", page - 1)),
            "NEXT" if page + 1 < pages => Some(turn(button, "next", page + 1)),
            "RANDOM" if warps.len() > 1 => Some(Button::new("minecraft:dropper", &tr("buttons.random.name", &[])).id("random")),
            _ => None,
        })
    }
}

impl Warps {
    /// The addon's files, from the data folder where there is one, with what was wrong
    /// in them.
    fn read(env: &Env) -> Result<(Config, Vec<String>), String> {
        let dir = env.data_dir.join("warps");
        let mut warnings = Vec::new();
        let text = if env.data_dir.is_dir() {
            let path = dir.join("config.yml");
            std::fs::read_to_string(&path).unwrap_or_else(|_| {
                let _ = std::fs::create_dir_all(&dir);
                let _ = std::fs::write(&path, CONFIG);
                CONFIG.to_string()
            })
        } else {
            CONFIG.to_string()
        };
        let config = Config::parse(&text).unwrap_or_else(|e| {
            warnings.push(format!("{e}; using the default settings"));
            Config::default()
        });
        Ok((config, warnings))
    }
}

impl Addon for Warps {
    const NAME: &str = "Warps";

    fn load<G: GameMode>(env: &Env, game_mode: &G) -> Result<Self, String> {
        let (config, warnings) = Self::read(env)?;
        let enabled = !config.disabled_game_modes.iter().any(|name| name.eq_ignore_ascii_case(game_mode.name()));
        Ok(Self { enabled, warnings, ..Self::new(config, env.storage.clone())? })
    }

    fn reload(&self, env: &Env) -> Result<(), String> {
        let (config, warnings) = Self::read(env)?;
        if let Some(problem) = warnings.first() {
            return Err(problem.clone());
        }
        self.config.set(config);
        Ok(())
    }

    fn commands(&self, root: Root) -> Vec<CommandSpec> {
        if !self.enabled || root == Root::Admin {
            return Vec::new();
        }
        vec![
            CommandSpec::addon("warp", "island.warp", true, "Warps:warp", "warp.help").completing(&[Completes::GameMode]),
            CommandSpec::addon("warps", "island.warps", true, "Warps:warps", "warps.help"),
            CommandSpec::addon("togglewarp", "island.togglewarp", true, "Warps:toggle", "togglewarp.help"),
        ]
    }

    fn permissions(&self) -> Vec<(&'static str, &'static str, bool)> {
        vec![("island.addwarp", "may make a welcome warp sign", true), ("mod.removesign", "may break other players' warp signs", false)]
    }

    fn complete<G: GameMode>(&self, bentobox: &BentoBox<G>, name: &str, _index: usize) -> Vec<String> {
        match name {
            "warp" => self.listed(bentobox).into_iter().map(|(name, _)| name).collect(),
            _ => Vec::new(),
        }
    }

    async fn command<G: GameMode, P: Platform, U: PlayerHandle>(
        &self,
        name: &str,
        bentobox: &Arc<BentoBox<G>>,
        call: &CommandCall<'_, P, U>,
    ) -> Result<(), Fail> {
        let tell = |key: &str, vars: &[(&str, &str)]| bentobox.tell(call.user, key, vars);
        match (name, call.args) {
            ("warp", [wanted]) => {
                bentobox.may_teleport(call.user)?;
                let warps = self.listed(bentobox);
                if warps.is_empty() {
                    return Err(Fail::key("warps.error.no-warps-yet", &[]));
                }
                // The name, or the start of one if only one warp starts so.
                let lower = wanted.to_lowercase();
                let exact = warps.iter().find(|(name, _)| name.to_lowercase() == lower);
                let mut starting = warps.iter().filter(|(name, _)| name.to_lowercase().starts_with(&lower));
                let found = exact.or_else(|| starting.next().filter(|_| starting.next().is_none()));
                let (_, warp) = found.ok_or_else(|| Fail::key("warps.error.does-not-exist", &[]))?;
                // As in Java Warps, the command waits out the game mode's teleport delay.
                if bentobox.delays_teleports() {
                    let (this, id, warp) = (bentobox.clone(), call.user.id(), warp.clone());
                    let go = move |platform: P| -> std::pin::Pin<Box<dyn std::future::Future<Output = ()>>> {
                        Box::pin(async move {
                            if let (Some(warps), Some(player)) = (this.addon::<Warps>(), platform.player(&id)) {
                                warps.warp_to(&this, &platform, &player, warp);
                            }
                        })
                    };
                    bentobox.delay_teleport(call.platform, call.user, Box::new(go));
                    return Ok(());
                }
                self.warp_to(bentobox, call.platform, call.user, warp.clone());
                Ok(())
            }
            ("warps", []) => {
                self.drop_missing(call.platform);
                if self.listed(bentobox).is_empty() {
                    tell("warps.error.no-warps-yet", &[]);
                    tell("warps.warpTip", &[("text", &self.config.welcome_line)]);
                } else if let Some(player) = call.platform.player(&call.user.id()) {
                    let panel = self.panel(bentobox, &player.locale(), 0);
                    bentobox.open_panel(call.platform, &player, panel).await;
                }
                Ok(())
            }
            ("toggle", []) => {
                let id = call.user.id();
                let toggled = {
                    let mut warps = self.warps.lock().unwrap();
                    warps.get_mut(&id).map(|warp| {
                        warp.enabled = !warp.enabled;
                        warp.clone()
                    })
                };
                let warp = toggled.ok_or_else(|| Fail::key("togglewarp.error.no-warp", &[]))?;
                self.save(&warp);
                tell(if warp.enabled { "togglewarp.enabled" } else { "togglewarp.disabled" }, &[]);
                Ok(())
            }
            _ => Err(Fail::Usage),
        }
    }

    fn locales(&self) -> Vec<(&'static str, &'static str)> {
        let files = LOCALES.files().filter(|f| f.path().extension().is_some_and(|e| e == "yml"));
        files.filter_map(|f| Some((f.path().file_stem()?.to_str()?, f.contents_utf8()?))).collect()
    }

    fn panels(&self) -> Vec<(&'static str, &'static str)> {
        vec![("warps_panel", include_str!("../panels/warps_panel.yml"))]
    }

    fn load_warnings(&self) -> Vec<String> {
        self.warnings.clone()
    }

    async fn on_panel_click<G: GameMode, P: Platform>(
        &self,
        bentobox: &Arc<BentoBox<G>>,
        platform: &P,
        player: &P::Player,
        panel: &Panel,
        id: &str,
        _click: Click,
    ) {
        if let Some(page) = id.strip_prefix("page:") {
            let panel = self.panel(bentobox, &player.locale(), page.parse().unwrap_or(0));
            return bentobox.open_panel(platform, player, panel).await;
        }
        let listed = self.listed(bentobox);
        let name = match id.strip_prefix("warp:") {
            Some(owner) => listed.into_iter().find(|(_, warp)| warp.owner.0 == owner),
            // Any warp but the player's own.
            None if id == "random" => {
                let others: Vec<(String, Warp)> = listed.into_iter().filter(|(_, w)| w.owner != player.id()).collect();
                (!others.is_empty()).then(|| others[(platform.now_ms() % others.len() as u64) as usize].clone())
            }
            None => return,
        };
        let _ = panel;
        platform.close_panel(player).await;
        match name {
            // As in Java Warps, a click is the command: with its permission and its delay.
            Some((name, _)) => bentobox.command(platform, player, Root::Player, &["warp", &name]).await,
            None => bentobox.tell(player, "warps.error.does-not-exist", &[]),
        }
    }

    async fn on_sign_change<G: GameMode, P: Platform>(
        &self,
        bentobox: &Arc<BentoBox<G>>,
        _platform: &P,
        player: &P::Player,
        world: &str,
        pos: BlockPos,
        lines: &[String],
    ) -> Option<Vec<String>> {
        if !self.enabled {
            return None;
        }
        let first = lines.first().map(|line| plain(line)).unwrap_or_default();
        if !first.eq_ignore_ascii_case(&self.config.welcome_line) {
            // A warp sign that no longer says so is no longer a warp.
            if let Some(warp) = self.warp_at(world, pos) {
                self.remove(&warp.owner);
                bentobox.tell(player, "warps.sign-removed", &[]);
            }
            return None;
        }
        let id = player.id();
        if !player.has_permission(&bentobox.permission_node("island.addwarp")).await {
            bentobox.tell(player, "warps.error.no-permission", &[]);
            bentobox.tell(player, "general.errors.no-permission", &[("permission", &bentobox.permission_node("island.addwarp"))]);
            return None;
        }
        let with_first = |colour: &str| {
            let mut new = lines.to_vec();
            new[0] = format!("{colour}{}", self.config.welcome_line);
            Some(new)
        };
        // The sign must be on an island the player is on the team of.
        // (Java asks the PLACE_WARP flag, which is member rank unless changed.)
        let Some(island) = bentobox.island_at(world, pos).filter(|island| island.on_island(pos.x, pos.z)) else {
            bentobox.tell(player, "warps.error.not-on-island", &[]);
            return with_first(REFUSED);
        };
        if island.rank_of(&id) < RanksManager::MEMBER_RANK {
            bentobox.tell(player, "warps.error.not-correct-rank", &[]);
            return with_first(REFUSED);
        }
        // With the Level addon, the island must be of a level.
        let needed = self.config.warp_level_restriction;
        if let Some(level) = bentobox.request("level", &island).and_then(|level| level.parse::<i64>().ok()).filter(|level| *level < needed) {
            bentobox.tell(player, "warps.error.not-enough-level", &[]);
            bentobox.tell(player, "warps.error.your-level-is", &[("level", &level.to_string()), ("required", &needed.to_string())]);
            return with_first(REFUSED);
        }
        // One warp each: a new sign takes over from the old one.
        if self.warp_of(&id).is_some_and(|old| (old.pos, &*old.world) != (pos, world)) {
            self.end(&id);
            bentobox.tell(player, "warps.deactivate", &[]);
        }
        // And one player to a sign.
        if let Some(other) = self.warp_at(world, pos).filter(|other| other.owner != id) {
            self.remove(&other.owner);
        }
        let warp = Warp { owner: id.clone(), world: world.to_string(), pos, enabled: true, text: lines.iter().skip(1).map(|line| plain(line)).collect() };
        self.save(&warp);
        self.warps.lock().unwrap().insert(id, warp);
        bentobox.tell(player, "warps.success", &[]);
        with_first(ACTIVE)
    }

    async fn may_break<G: GameMode, P: Platform, U: PlayerHandle>(
        &self,
        bentobox: &Arc<BentoBox<G>>,
        platform: &P,
        world: &str,
        pos: BlockPos,
        player: Option<&U>,
    ) -> Result<(), String> {
        let (Some(warp), Some(player)) = (self.warp_at(world, pos), player) else { return Ok(()) };
        if warp.owner != player.id() && !player.has_permission(&bentobox.permission_node("mod.removesign")).await {
            return Err(bentobox.tr(&player.locale(), "warps.error.no-remove", &[]));
        }
        bentobox.tell(player, "warps.sign-removed", &[]);
        if let Some(owner) = platform.player(&warp.owner).filter(|_| warp.owner != player.id()) {
            bentobox.tell(&owner, "warps.sign-removed", &[]);
        }
        Ok(())
    }

    fn on_block_broken<G: GameMode>(&self, _bentobox: &BentoBox<G>, world: &str, pos: BlockPos) {
        if let Some(warp) = self.warp_at(world, pos) {
            self.remove(&warp.owner);
        }
    }

    /// A player who leaves a team leaves no warp on its island.
    fn on_team_left<G: GameMode>(&self, _bentobox: &BentoBox<G>, island: &Island, player: &PlayerId) {
        if self.warp_of(player).is_some_and(|warp| island.in_island_space(warp.pos.x, warp.pos.z)) {
            self.end(player);
        }
    }

    /// Turns the signs of ended warps red, and looks at one warp's sign after another: an
    /// explosion, a piston or water can take one away without anybody breaking it.
    async fn every_second<G: GameMode, P: Platform>(&self, bentobox: &Arc<BentoBox<G>>, platform: &P) {
        for (world, pos) in std::mem::take(&mut *self.ended.lock().unwrap()) {
            Self::turn_red(bentobox, platform, world, pos);
        }
        let next = {
            let (warps, mut last) = (self.warps.lock().unwrap(), self.last_checked.lock().unwrap());
            let after = last.as_ref().and_then(|last| warps.range((std::ops::Bound::Excluded(last), std::ops::Bound::Unbounded)).next());
            let next = after.or_else(|| warps.iter().next()).map(|(_, warp)| warp.clone());
            *last = next.as_ref().map(|warp| warp.owner.clone());
            next
        };
        if let Some(warp) = next.filter(|warp| Self::sign_is_gone(platform, warp)) {
            self.remove(&warp.owner);
        }
    }

    fn on_island_removed<G: GameMode>(&self, bentobox: &BentoBox<G>, island: &Island) {
        let gone: Vec<PlayerId> = {
            let warps = self.warps.lock().unwrap();
            warps
                .values()
                .filter(|w| bentobox.game_mode.settings().has_world(&w.world) && island.in_island_space(w.pos.x, w.pos.z))
                .map(|w| w.owner.clone())
                .collect()
        };
        for owner in gone {
            self.remove(&owner);
        }
    }

    fn request<G: GameMode>(&self, _bentobox: &BentoBox<G>, key: &str, island: &Island) -> Option<String> {
        // Whether the island's owner has a warp others can use.
        match key {
            "has-warp" if self.enabled => Some(island.owner.as_ref().is_some_and(|o| self.warp_of(o).is_some_and(|w| w.enabled)).to_string()),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bentobox_core::storage::MemoryStorage;
    use bentobox_core::testing::{FakePlatform, FakePlayer, FakeWorld, block_on};
    use bentobox_core::text::to_plain;
    use bentobox_level::Level;
    use bentobox_oneblock::OneBlockWith;

    type Mode = OneBlockWith<(Warps,)>;

    #[test]
    fn a_warping_player_arrives_in_front_of_the_sign_looking_at_it() {
        let world = FakeWorld::default();
        let put = |x, y, z, block: &str| world.blocks.borrow_mut().insert(BlockPos::new(x, y, z), block.to_string());
        for x in -3..=3 {
            for z in -3..=3 {
                put(x, 63, z, "minecraft:stone");
            }
        }
        let sign = BlockPos::new(0, 64, 0);
        // A standing sign that faces west: the player stands to the west and looks east.
        put(0, 64, 0, "minecraft:oak_sign[rotation=4,waterlogged=false]");
        assert_eq!(arrival(&world, sign), Some(([-0.5, 64.0, 0.5], Some(270.0))));
        // A wall sign that faces north, on a wall: in front of it, looking south.
        put(0, 65, 0, "minecraft:oak_wall_sign[facing=north,waterlogged=false]");
        assert_eq!(arrival(&world, BlockPos::new(0, 65, 0)), Some(([0.5, 64.0, -0.5], Some(0.0))), "a block lower, where the ground is");
        // With something in the way in front: at the sign itself, which there is room in,
        // looking as before.
        put(-1, 64, 0, "minecraft:stone");
        put(-1, 65, 0, "minecraft:stone");
        let (spot, yaw) = arrival(&world, sign).unwrap();
        assert_eq!((spot, yaw), ([0.5, 64.0, 0.5], None));
        // A hanging sign: under it.
        put(2, 66, 2, "minecraft:oak_hanging_sign[rotation=0]");
        assert_eq!(arrival(&world, BlockPos::new(2, 66, 2)), Some(([2.5, 64.0, 2.5], Some(0.0))));
    }

    fn env(test: &str) -> (Env, std::path::PathBuf) {
        let data_dir = std::env::temp_dir().join(format!("bentobox-warps-test-{}-{test}", std::process::id()));
        (
            Env { data_dir: data_dir.clone(), storage: Arc::new(MemoryStorage::default()), minecraft_version: "26.4".into(), blocks: Default::default() },
            data_dir,
        )
    }

    /// OneBlock with Warps on a fake server, and a player with an island.
    fn loaded(test: &str) -> (Arc<BentoBox<Mode>>, FakePlatform, FakePlayer, Island) {
        let (env, data_dir) = env(test);
        let bentobox = Arc::new(BentoBox::<Mode>::load(&env).unwrap());
        let _ = std::fs::remove_dir_all(&data_dir);
        let platform = FakePlatform::with_world(FakeWorld::default());
        let alice = platform.join("alice");
        bentobox.island_command(&platform, &alice);
        platform.run_ticks();
        let island = bentobox.own_island(&alice.id()).ok().unwrap();
        (bentobox, platform, alice, island)
    }

    fn run<G: GameMode>(bentobox: &Arc<BentoBox<G>>, platform: &FakePlatform, player: &FakePlayer, words: &[&str]) -> String {
        block_on(bentobox.command(platform, player, Root::Player, words));
        platform.run_ticks();
        to_plain(&player.heard())
    }

    /// Puts a sign on a block beside the island's centre and has the player write on it.
    fn write_sign<G: GameMode>(
        bentobox: &Arc<BentoBox<G>>,
        platform: &FakePlatform,
        player: &FakePlayer,
        island: &Island,
        dx: i32,
        lines: [&str; 4],
    ) -> (BlockPos, Option<Vec<String>>) {
        let world = platform.world.as_ref().unwrap();
        let pos = BlockPos::new(island.center.x + dx, island.center.y + 1, island.center.z + 2);
        world.blocks.borrow_mut().insert(BlockPos::new(pos.x, pos.y - 1, pos.z), "minecraft:stone".into());
        world.blocks.borrow_mut().insert(pos, "minecraft:oak_sign".into());
        let lines: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
        let changed = block_on(bentobox.sign_changed(platform, player, &island.world, pos, &lines));
        (pos, changed)
    }

    #[test]
    fn config_parses() {
        assert_eq!(Config::parse(CONFIG).unwrap(), Config::default());
        let config = Config::parse("warplevelrestriction: 0\nwelcomeLine: '[Hi]'\ndisabled-gamemodes: [BSkyBlock]").unwrap();
        assert_eq!(config, Config { warp_level_restriction: 0, welcome_line: "[Hi]".into(), disabled_game_modes: vec!["BSkyBlock".into()] });
        assert_eq!(plain("§a[Welcome] "), "[Welcome]");
    }

    #[test]
    fn a_welcome_sign_makes_a_warp_others_can_use() {
        let (bentobox, platform, alice, island) = loaded("warp");
        let warps = bentobox.addon::<Warps>().unwrap();
        let bob = platform.join("bob");
        // Nothing to warp to yet.
        let heard = run(&bentobox, &platform, &bob, &["warps"]);
        assert!(heard.contains("There are no warps available yet") && heard.contains("Place a warp sign with [Welcome] on the top"), "{heard}");

        // Any other sign is left alone.
        let (_, changed) = write_sign(&bentobox, &platform, &alice, &island, 1, ["Hello", "", "", ""]);
        assert_eq!(changed, None);
        assert!(warps.warp_of(&alice.id()).is_none());

        let (pos, changed) = write_sign(&bentobox, &platform, &alice, &island, 1, ["[WELCOME]", "Come in", "", "Free cake"]);
        assert_eq!(changed.unwrap()[0], "<green>[Welcome]");
        assert!(to_plain(&alice.heard()).contains("Success!"));
        let warp = warps.warp_of(&alice.id()).unwrap();
        assert_eq!((warp.pos, warp.enabled, warp.text.clone()), (pos, true, vec!["Come in".to_string(), String::new(), "Free cake".to_string()]));

        // Bob warps by the start of the name and lands on the sign's block.
        let heard = run(&bentobox, &platform, &bob, &["warp", "ali"]);
        assert!(heard.contains("Warping to alice's sign"), "{heard}");
        assert_eq!(bob.at.borrow().clone(), Some((island.world.clone(), [f64::from(pos.x) + 0.5, f64::from(pos.y), f64::from(pos.z) + 0.5])));
        assert!(to_plain(&alice.heard()).contains("bob warped to your OneBlock warp sign!"), "{}", to_plain(&alice.heard()));
        assert!(platform.world.as_ref().unwrap().requested.borrow().is_empty(), "chunk let go");

        // The panel lists the warp with the sign's text.
        block_on(bentobox.command(&platform, &bob, Root::Player, &["warps"]));
        let panel = platform.panels.borrow().get(&bob.id()).cloned().expect("warps panel opened");
        assert_eq!(panel.name, "Warps:warps");
        let head = panel.items.iter().find(|i| i.icon == "minecraft:player_head").expect("a warp button");
        assert_eq!(to_plain(&head.name), "alice");
        let lore: Vec<String> = head.lore.iter().map(|l| to_plain(l)).collect();
        assert!(lore.contains(&"Come in".to_string()) && lore.contains(&"Free cake".to_string()), "{lore:?}");
        *bob.at.borrow_mut() = None;
        assert!(bentobox.panel_click(&platform, &bob.id(), head.slot, Click::Left), "the head takes clicks");
        platform.run_ticks();
        assert!(bob.at.borrow().is_some(), "clicking the head warps");

        // Hidden warps cannot be used.
        let heard = run(&bentobox, &platform, &alice, &["togglewarp"]);
        assert!(heard.contains("Your warp is now hidden!"), "{heard}");
        let heard = run(&bentobox, &platform, &bob, &["warp", "alice"]);
        assert!(heard.contains("There are no warps available yet"), "{heard}");
        let heard = run(&bentobox, &platform, &alice, &["togglewarp"]);
        assert!(heard.contains("Your warp is now visible!"), "{heard}");
    }

    #[test]
    fn a_click_in_the_panel_waits_out_the_teleport_delay() {
        let (env, data_dir) = env("click-delay");
        std::fs::create_dir_all(data_dir.join("oneblock")).unwrap();
        std::fs::write(data_dir.join("oneblock/config.toml"), "[world]\ndelay-time = 2\n").unwrap();
        let bentobox = Arc::new(BentoBox::<Mode>::load(&env).unwrap());
        let _ = std::fs::remove_dir_all(&data_dir);
        let platform = FakePlatform::with_world(FakeWorld::default());
        let (alice, bob) = (platform.join("alice"), platform.join("bob"));
        bentobox.island_command(&platform, &alice);
        platform.run_ticks();
        let island = bentobox.own_island(&alice.id()).ok().unwrap();
        write_sign(&bentobox, &platform, &alice, &island, 1, ["[Welcome]", "", "", ""]);

        block_on(bentobox.command(&platform, &bob, Root::Player, &["warps"]));
        let panel = platform.panels.borrow().get(&bob.id()).cloned().expect("warps panel opened");
        let head = panel.items.iter().find(|i| i.icon == "minecraft:player_head").expect("a warp button");
        assert!(bentobox.panel_click(&platform, &bob.id(), head.slot, Click::Left));
        platform.run_ticks();
        assert!(to_plain(&bob.heard()).contains("Do not move! Teleporting in 2 seconds"), "{}", bob.heard());
    }

    #[test]
    fn signs_are_refused_off_the_players_island() {
        let (bentobox, platform, alice, island) = loaded("refused");
        let warps = bentobox.addon::<Warps>().unwrap();
        let bob = platform.join("bob");
        let (_, changed) = write_sign(&bentobox, &platform, &bob, &island, 1, ["[Welcome]", "", "", ""]);
        assert_eq!(changed.unwrap()[0], "<red>[Welcome]");
        assert!(to_plain(&bob.heard()).contains("You do not have the correct rank to set a warp!"), "{}", to_plain(&bob.heard()));
        assert!(warps.warp_of(&bob.id()).is_none());
        // No warp of your own to toggle.
        let heard = run(&bentobox, &platform, &bob, &["togglewarp"]);
        assert!(heard.contains("You do not have a warp to toggle!"), "{heard}");
        let _ = alice;
    }

    #[test]
    fn only_the_owner_or_a_moderator_breaks_a_warp_sign() {
        let (bentobox, platform, alice, island) = loaded("break");
        let warps = bentobox.addon::<Warps>().unwrap();
        let (pos, _) = write_sign(&bentobox, &platform, &alice, &island, 1, ["[Welcome]", "", "", ""]);
        let bob = platform.join("bob");
        let refused = block_on(bentobox.may_break(&platform, &island.world, pos, Some(&bob))).unwrap_err();
        assert_eq!(to_plain(&refused), "You cannot remove that sign!");
        assert!(warps.warp_of(&alice.id()).is_some());
        // The owner may, and the warp goes with the sign.
        assert_eq!(block_on(bentobox.may_break(&platform, &island.world, pos, Some(&alice))), Ok(()));
        bentobox.block_break(&island.world, pos);
        assert!(warps.warp_of(&alice.id()).is_none());
        assert!(to_plain(&alice.heard()).contains("Warp sign removed!"));

        // A second sign takes over from the first, and rewriting a sign ends its warp.
        let (first, _) = write_sign(&bentobox, &platform, &alice, &island, 1, ["[Welcome]", "", "", ""]);
        let (second, _) = write_sign(&bentobox, &platform, &alice, &island, -1, ["[Welcome]", "", "", ""]);
        assert!(to_plain(&alice.heard()).contains("Old warp sign deactivated!"));
        assert!(warps.warp_at(&island.world, first).is_none());
        assert_eq!(warps.warp_of(&alice.id()).unwrap().pos, second);
        let lines: Vec<String> = ["Shop", "", "", ""].iter().map(|l| l.to_string()).collect();
        block_on(bentobox.sign_changed(&platform, &alice, &island.world, second, &lines));
        assert!(warps.warp_of(&alice.id()).is_none());
    }

    #[test]
    fn a_missing_sign_or_unsafe_spot_stops_the_warp() {
        let (bentobox, platform, alice, island) = loaded("gone");
        let warps = bentobox.addon::<Warps>().unwrap();
        let (pos, _) = write_sign(&bentobox, &platform, &alice, &island, 3, ["[Welcome]", "", "", ""]);
        let bob = platform.join("bob");
        let world = platform.world.as_ref().unwrap();
        // Lava under and around the sign: nowhere to stand.
        for (dx, dz) in [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)] {
            for dy in 1..=5 {
                world.blocks.borrow_mut().insert(BlockPos::new(pos.x + dx, pos.y - dy, pos.z + dz), "minecraft:lava".into());
            }
        }
        let heard = run(&bentobox, &platform, &bob, &["warp", "alice"]);
        assert!(heard.contains("That warp is not safe!"), "{heard}");
        assert!(bob.at.borrow().is_none());
        // The sign goes without being broken by a player.
        world.blocks.borrow_mut().remove(&pos);
        let heard = run(&bentobox, &platform, &bob, &["warp", "alice"]);
        assert!(heard.contains("Oh snap! That warp no longer exists!"), "{heard}");
        assert!(warps.warp_of(&alice.id()).is_none());
    }

    #[test]
    fn with_level_an_island_must_be_of_a_level_and_warps_go_with_the_island() {
        let (env, data_dir) = env("level");
        let bentobox = Arc::new(BentoBox::<OneBlockWith<(Level, Warps)>>::load(&env).unwrap());
        let _ = std::fs::remove_dir_all(&data_dir);
        let platform = FakePlatform::with_world(FakeWorld::default());
        let alice = platform.join("alice");
        bentobox.island_command(&platform, &alice);
        platform.run_ticks();
        let island = bentobox.own_island(&alice.id()).ok().unwrap();
        let warps = bentobox.addon::<Warps>().unwrap();

        let (_, changed) = write_sign(&bentobox, &platform, &alice, &island, 1, ["[Welcome]", "", "", ""]);
        assert_eq!(changed.unwrap()[0], "<red>[Welcome]");
        let heard = to_plain(&alice.heard());
        assert!(heard.contains("Your island level is not high enough!"), "{heard}");
        assert!(heard.contains("Your island level is only 0 and must be higher than 10. Run the level command."), "{heard}");

        // Four diamond blocks make level 12.
        let world = platform.world.as_ref().unwrap();
        for i in 0..4 {
            world.blocks.borrow_mut().insert(BlockPos::new(island.center.x + i, island.center.y + 6, island.center.z - 3), "minecraft:diamond_block".into());
        }
        run(&bentobox, &platform, &alice, &["level"]);
        let (_, changed) = write_sign(&bentobox, &platform, &alice, &island, 1, ["[Welcome]", "", "", ""]);
        assert_eq!(changed.unwrap()[0], "<green>[Welcome]");
        assert!(warps.warp_of(&alice.id()).is_some());

        // Resetting the island takes the warp with it.
        platform.advance(bentobox_core::testing::RESET_WAIT_MS);
        run(&bentobox, &platform, &alice, &["reset"]);
        run(&bentobox, &platform, &alice, &["reset"]);
        assert!(warps.warp_of(&alice.id()).is_none());
    }

    /// A new island with a warp sign on it, and Bob, who is elsewhere.
    fn with_warp(test: &str) -> (Arc<BentoBox<Mode>>, FakePlatform, FakePlayer, FakePlayer, Island, BlockPos) {
        let (bentobox, platform, alice, island) = loaded(test);
        let (pos, _) = write_sign(&bentobox, &platform, &alice, &island, 1, ["[Welcome]", "", "", ""]);
        platform.world.as_ref().unwrap().loaded.borrow_mut().push((pos.x >> 4, pos.z >> 4));
        let bob = platform.join("bob");
        (bentobox, platform, alice, bob, island, pos)
    }

    fn keep(bentobox: &Arc<BentoBox<Mode>>, island: Island) {
        bentobox.islands.lock().unwrap().save(island).unwrap();
    }

    fn warps_as(bentobox: &Arc<BentoBox<Mode>>, platform: &FakePlatform, bob: &FakePlayer) -> (bool, String) {
        *bob.at.borrow_mut() = None;
        bob.messages.borrow_mut().clear();
        let heard = run(bentobox, platform, bob, &["warp", "alice"]);
        (bob.at.borrow().is_some(), heard)
    }

    #[test]
    fn banned_and_locked_out_players_do_not_warp() {
        let (bentobox, platform, alice, bob, island, _) = with_warp("kept-out");
        let change = |rank: Option<i32>, lock: i32| {
            let mut island = bentobox.own_island(&alice.id()).ok().unwrap();
            island.members.remove(&bob.id());
            island.members.extend(rank.map(|rank| (bob.id(), rank)));
            island.flags.insert(Flag::Lock.id().into(), lock);
            keep(&bentobox, island);
        };
        alice.messages.borrow_mut().clear();
        change(Some(RanksManager::BANNED_RANK), RanksManager::VISITOR_RANK);
        let (arrived, heard) = warps_as(&bentobox, &platform, &bob);
        assert!(!arrived && heard.contains("banned"), "{heard}");
        change(None, RanksManager::MEMBER_RANK);
        let (arrived, heard) = warps_as(&bentobox, &platform, &bob);
        assert!(!arrived && heard.to_lowercase().contains("locked"), "{heard}");
        assert!(!alice.heard().contains("warped"), "the owner is not told of one who did not come");
        // Those who may pass, do.
        bob.grant(&bentobox.permission_node("mod.bypasslock"));
        assert!(warps_as(&bentobox, &platform, &bob).0);
        change(Some(RanksManager::BANNED_RANK), RanksManager::VISITOR_RANK);
        bob.grant(&bentobox.permission_node("mod.bypassban"));
        assert!(warps_as(&bentobox, &platform, &bob).0);
        let _ = island;
    }

    #[test]
    fn falling_pvp_and_unseen_players() {
        let (bentobox, platform, alice, bob, island, _) = with_warp("arrivals");
        // Falling matters only in the game's world, with the setting on.
        let fall = || {
            *bob.at.borrow_mut() = Some((island.world.clone(), [9000.0, 90.0, 9000.0]));
            bob.messages.borrow_mut().clear();
            let heard = run(&bentobox, &platform, &bob, &["warp", "alice"]);
            (bob.at.borrow().as_ref().unwrap().1[0] < 8000.0, heard)
        };
        bob.falling.set(true);
        assert!(fall().0);
        bentobox.set_world_flag(Flag::PreventTeleportWhenFalling, true).unwrap();
        let (arrived, heard) = fall();
        assert!(!arrived && heard.to_lowercase().contains("falling"), "{heard}");
        bob.falling.set(false);
        assert!(fall().0);

        let mut changed = bentobox.own_island(&alice.id()).ok().unwrap();
        changed.flags.insert(Flag::PvpOverworld.id().into(), bentobox_core::flags::ON);
        keep(&bentobox, changed);
        let (_, heard) = warps_as(&bentobox, &platform, &bob);
        assert!(heard.contains("The PVP in the Overworld has been enabled."), "{heard}");

        alice.messages.borrow_mut().clear();
        platform.hidden.borrow_mut().push(bob.id());
        let (arrived, heard) = warps_as(&bentobox, &platform, &bob);
        assert!(arrived && !heard.contains("Warping to"), "{heard}");
        assert!(!alice.heard().contains("warped"));
    }

    #[test]
    fn a_warp_goes_with_its_sign_and_an_ended_one_turns_red() {
        let (bentobox, platform, alice, _bob, island, pos) = with_warp("ended");
        let warps = bentobox.addon::<Warps>().unwrap();
        let world = platform.world.as_ref().unwrap();
        let second = || {
            block_on(warps.every_second(&bentobox, &platform));
            platform.run_ticks();
        };
        // A sign that cannot be seen is not taken for gone.
        world.blocks.borrow_mut().remove(&pos);
        let loaded = std::mem::take(&mut *world.loaded.borrow_mut());
        second();
        assert!(warps.warp_of(&alice.id()).is_some());
        *world.loaded.borrow_mut() = loaded;
        second();
        assert!(warps.warp_of(&alice.id()).is_none(), "washed away");

        // The sign before the last turns red; the last does not.
        let write =
            |pos: BlockPos| world.set_sign(pos, &["[Welcome]".into(), "Hi".into(), String::new(), String::new()], &vec![String::new(); 4], (false, true));
        let first_line = |pos: BlockPos| block_on(world.block_contents(pos)).sign.unwrap().front[0].clone();
        let (old, _) = write_sign(&bentobox, &platform, &alice, &island, 1, ["[Welcome]", "Hi", "", ""]);
        write(old);
        let (new, _) = write_sign(&bentobox, &platform, &alice, &island, -1, ["[Welcome]", "Hi", "", ""]);
        write(new);
        second();
        assert_eq!((first_line(old).as_str(), first_line(new).as_str()), ("<red>[Welcome]", "[Welcome]"));
        let sign = block_on(world.block_contents(old)).sign.unwrap();
        assert_eq!((sign.front[1].as_str(), sign.glowing), ("Hi", (false, true)), "the rest of it stays");

        // Leaving the team ends the warp; another player's sign takes the place of one.
        Addon::on_team_left(warps, &bentobox, &island, &alice.id());
        second();
        assert_eq!(first_line(new), "<red>[Welcome]");
        write_sign(&bentobox, &platform, &alice, &island, 1, ["[Welcome]", "", "", ""]);
        let carol = platform.join("carol");
        let mut changed = bentobox.own_island(&alice.id()).ok().unwrap();
        changed.members.insert(carol.id(), RanksManager::MEMBER_RANK);
        keep(&bentobox, changed);
        write_sign(&bentobox, &platform, &carol, &island, 1, ["[Welcome]", "", "", ""]);
        assert!(warps.warp_of(&alice.id()).is_none());
        assert_eq!(warps.warp_of(&carol.id()).unwrap().pos, old);
        // An op who breaks it may, and Carol hears of it.
        carol.messages.borrow_mut().clear();
        let admin = platform.join_admin("admin");
        admin.grant(&bentobox.permission_node("mod.removesign"));
        assert_eq!(block_on(bentobox.may_break(&platform, &island.world, old, Some(&admin))), Ok(()));
        assert!(to_plain(&carol.heard()).contains("Warp sign removed!"));
    }

    #[test]
    fn signs_in_the_nether_are_warps_too() {
        const NETHER: &str = "bskyblock_world_nether";
        let (env, data_dir) = env("nether");
        let bentobox = Arc::new(BentoBox::<bentobox_bskyblock::BSkyBlockWith<(Warps,)>>::load(&env).unwrap());
        let _ = std::fs::remove_dir_all(&data_dir);
        let nether = FakeWorld::default();
        let platform = FakePlatform::with_world(FakeWorld::default());
        platform.worlds.borrow_mut().insert(NETHER.into(), nether.clone());
        let (alice, bob) = (platform.join("alice"), platform.join("bob"));
        run(&bentobox, &platform, &alice, &["create", "default"]);
        let island = bentobox.own_island(&alice.id()).ok().unwrap();

        let pos = BlockPos::new(island.center.x, 60, island.center.z);
        nether.blocks.borrow_mut().insert(BlockPos::new(pos.x, 59, pos.z), "minecraft:stone".into());
        nether.blocks.borrow_mut().insert(pos, "minecraft:oak_sign".into());
        let lines = ["[Welcome]", "", "", ""].map(String::from);
        let changed = block_on(bentobox.sign_changed(&platform, &alice, NETHER, pos, &lines)).unwrap();
        assert_eq!(changed[0], "<green>[Welcome]");
        let warps = bentobox.addon::<Warps>().unwrap();
        assert_eq!(warps.warp_of(&alice.id()).unwrap().world, NETHER);
        let heard = run(&bentobox, &platform, &bob, &["warp", "alice"]);
        assert_eq!(bob.at.borrow().as_ref().map(|at| at.0.clone()), Some(NETHER.to_string()), "{heard}");
        // The same place in the overworld is another place.
        bentobox.block_break(&island.world, pos);
        assert!(warps.warp_of(&alice.id()).is_some());
        bentobox.block_break(NETHER, pos);
        assert!(warps.warp_of(&alice.id()).is_none());
    }
}
