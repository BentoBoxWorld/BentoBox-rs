//! Making islands and getting players to them: choosing a blueprint bundle, building the
//! island once its chunks are loaded, and travelling between an island's worlds.

use std::sync::Arc;

use crate::BentoBox;
use crate::addons::AddonSet;
use crate::blueprints::{Blueprint, PasteFor};
use crate::commands::{CommandCall, Fail};
use crate::gamemode::GameMode;
use crate::island::Island;
use crate::panels::{Click, Panel};
use crate::platform::{Platform, PlayerHandle, WorldAccess};
use crate::safety::{nearest_safe_spot, safe_in_water_or_out};
use crate::standard_worlds::PortalWay;
use crate::templates::Button;
use crate::types::{BlockPos, Environment, PlayerId};
use crate::visits::block_at;

/// How long to wait for an island's chunks before giving up (10 seconds).
pub(crate) const MAX_CHUNK_WAIT_TICKS: u32 = 200;

/// The panel players pick a bundle in.
pub(crate) const CREATION: &str = "bentobox:island_creation";
const CREATION_TEMPLATE: &str = "island_creation_panel";

/// A player on their way to an island, waiting for its chunks.
struct Arrival {
    island: Island,
    is_new: bool,
    /// True if no island had ever been made in this game mode before this one.
    first_ever: bool,
    player: PlayerId,
    /// The name of the home to arrive at; empty for the default one.
    home: String,
    /// Which of the island's worlds they are going to.
    environment: Environment,
    /// True if they arrive at a home of the island where it has one in that world;
    /// false for a trip through a portal, which ends where the island starts there.
    to_a_home: bool,
    /// True once where they were to arrive turned out not to be safe, and the chunks
    /// around it are loaded to find somewhere that is.
    searching: bool,
    tries: u32,
}

type Chunks = ((i32, i32), (i32, i32));

impl<G: GameMode> BentoBox<G> {
    /// The player command with no arguments: go to your island, making it first if needed.
    ///
    /// This returns at once. The island's chunks are requested here and the rest happens
    /// in later callbacks, once they have loaded.
    pub fn island_command<P: Platform, U: PlayerHandle>(self: &Arc<Self>, platform: &P, player: &U) {
        self.go_home(platform, player, "");
    }

    /// The island command, arriving at the named home. An unknown name gives the default.
    /// Where the game mode has a teleport delay, a player who has an island stands still
    /// for it first.
    pub fn go_home<P: Platform, U: PlayerHandle>(self: &Arc<Self>, platform: &P, player: &U, home: &str) {
        if self.delays_teleports() && self.island_of(&player.id()).is_some() {
            let (this, id, home) = (self.clone(), player.id(), home.to_string());
            let go = move |platform: P| -> std::pin::Pin<Box<dyn std::future::Future<Output = ()>>> {
                Box::pin(async move {
                    if let Some(player) = platform.player(&id) {
                        this.go_home_now(&platform, &player, &home);
                    }
                })
            };
            self.delay_teleport(platform, player, Box::new(go));
            return;
        }
        self.go_home_now(platform, player, home);
    }

    fn go_home_now<P: Platform, U: PlayerHandle>(self: &Arc<Self>, platform: &P, player: &U, home: &str) {
        if let Err(error) = self.start_go_or_create(platform, player, home, None) {
            self.tell(player, "bentobox-rs.errors.general", &[("error", &error)]);
        }
    }

    /// `create [bundle]`: makes an island from a bundle of blueprints. With no bundle
    /// named, the player picks from a panel when there is more than one.
    pub(crate) async fn create<P: Platform, U: PlayerHandle>(self: &Arc<Self>, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        if self.island_of(&call.user.id()).is_some() {
            return Err(Fail::key("general.errors.already-have-island", &[]));
        }
        let bundle = match call.args {
            [] => None,
            [name] if !self.blueprints.is_empty() => Some(self.bundle_for(call.user, name).await?),
            _ => return Err(Fail::Usage),
        };
        self.start_go_or_create(call.platform, call.user, "", bundle.as_deref()).map_err(|error| Fail::key("bentobox-rs.errors.general", &[("error", &error)]))
    }

    /// The id of the bundle a player named, if there is one and they may use it.
    pub(crate) async fn bundle_for<U: PlayerHandle>(&self, user: &U, name: &str) -> Result<String, Fail> {
        let bundle = self.blueprints.bundle(name).ok_or_else(|| Fail::key("commands.island.create.unknown-blueprint", &[]))?;
        if bundle.require_permission {
            let permission = format!("island.create.{}", bundle.unique_id.to_lowercase());
            if !user.has_permission(&self.permission_node(&permission)).await {
                return Err(Fail::key("general.errors.no-permission", &[("permission", &self.permission_node(&permission))]));
            }
        }
        Ok(bundle.unique_id.clone())
    }

    pub(crate) fn start_go_or_create<P: Platform, U: PlayerHandle>(
        self: &Arc<Self>,
        platform: &P,
        player: &U,
        home: &str,
        bundle: Option<&str>,
    ) -> Result<(), String> {
        let gm = self.game_mode.name();
        let settings = self.game_mode.settings();
        let id = player.id();
        let existing = self.islands.lock().unwrap().island_of(gm, &id).cloned();
        // A home may be in the island's part of the nether or the end.
        let environment =
            existing.as_ref().filter(|island| island.homes.contains_key(home)).map_or(Environment::Normal, |island| island.home_environment(home));
        let Some(world) = settings.world_for(environment).and_then(|name| platform.world(&name)) else {
            self.tell(player, "bentobox-rs.errors.no-world", &[("gamemode", &settings.friendly_name)]);
            return Ok(());
        };
        // A new island is one of several kinds: the player picks first.
        if existing.is_none() && bundle.is_none() && self.blueprints.bundles().len() > 1 {
            let this = self.clone();
            let open = move |platform: P| -> std::pin::Pin<Box<dyn std::future::Future<Output = ()>>> {
                Box::pin(async move {
                    if let Some(player) = platform.player(&id) {
                        let panel = this.creation_panel(&player, 0).await;
                        this.open_panel(&platform, &player, panel).await;
                    }
                })
            };
            platform.run_later(1, Box::new(open));
            return Ok(());
        }
        if !self.busy.lock().unwrap().insert(id.clone()) {
            self.tell(player, "commands.island.go.in-progress", &[]);
            return Ok(());
        }
        let (island, is_new, first_ever) = match existing {
            Some(island) => (island, false, false),
            None => {
                self.tell(player, "commands.island.create.creating-island", &[]);
                let bundle = bundle.map(str::to_string).or_else(|| self.blueprints.default_bundle().map(|bundle| bundle.unique_id.clone()));
                let mut islands = self.islands.lock().unwrap();
                let made = islands.create_island(gm, settings, id.clone(), platform.now_ms()).and_then(|mut island| {
                    if bundle.is_some() {
                        island.bundle = bundle;
                        islands.save(island.clone())?;
                    }
                    Ok(island)
                });
                match made {
                    Ok(island) => {
                        if settings.deaths_reset_on_new_island {
                            self.change_player(&id, |record| record.deaths = 0);
                        }
                        if settings.reset_cooldown_on_create {
                            self.set_cooldown(platform.now_ms(), "reset", &id.0, None, settings.reset_cooldown);
                        }
                        let first_ever = islands.is_first_ever(&island);
                        (island, true, first_ever)
                    }
                    Err(e) => {
                        self.busy.lock().unwrap().remove(&id);
                        return Err(e.to_string());
                    }
                }
            }
        };
        let arrival = Arrival { island, is_new, first_ever, player: id, home: home.to_string(), environment, to_a_home: true, searching: false, tries: 0 };
        let (min, max) = self.chunks_for(&arrival);
        world.request_chunks(min, max);
        self.finish_later(platform, arrival);
        Ok(())
    }

    /// Sends a player to someone's island: to the named home if it has one, else to its
    /// main home. The island's chunk is loaded first, so the player arrives a moment
    /// later and is told when they do.
    pub fn send_to_island<P: Platform, U: PlayerHandle>(self: &Arc<Self>, platform: &P, player: &U, island: Island, home: &str) {
        self.travel(platform, player, island, Environment::Normal, home);
    }

    /// Sends a player to an island in one of its worlds. Its part in the nether or the end
    /// is built the first time anyone goes there.
    pub fn travel<P: Platform, U: PlayerHandle>(self: &Arc<Self>, platform: &P, player: &U, island: Island, environment: Environment, home: &str) {
        self.travel_to(platform, player, island, environment, home, environment == Environment::Normal);
    }

    /// Takes a player to where an island starts in one of its worlds, and says nothing.
    pub(crate) fn take_to_start<P: Platform, U: PlayerHandle>(self: &Arc<Self>, platform: &P, player: &U, island: Island, environment: Environment) {
        self.travel_to(platform, player, island, environment, "", false);
    }

    fn travel_to<P: Platform, U: PlayerHandle>(
        self: &Arc<Self>,
        platform: &P,
        player: &U,
        island: Island,
        environment: Environment,
        home: &str,
        to_a_home: bool,
    ) {
        let id = player.id();
        let settings = self.game_mode.settings();
        let Some(world) = settings.world_for(environment).and_then(|name| platform.world(&name)) else {
            self.tell(player, "bentobox-rs.errors.no-world", &[("gamemode", &settings.friendly_name)]);
            return;
        };
        let arrival = Arrival {
            island,
            is_new: false,
            first_ever: false,
            player: id.clone(),
            home: home.to_string(),
            environment,
            to_a_home,
            searching: false,
            tries: 0,
        };
        // There must be something to stand on there.
        if environment != Environment::Normal
            && !arrival.island.built_in.iter().any(|built| built == environment.id())
            && self.blueprint_for(&arrival).is_none()
        {
            self.tell(player, "general.errors.no-safe-location-found", &[]);
            return;
        }
        if !self.busy.lock().unwrap().insert(id) {
            self.tell(player, "commands.island.go.in-progress", &[]);
            return;
        }
        let (min, max) = self.chunks_for(&arrival);
        world.request_chunks(min, max);
        self.finish_later(platform, arrival);
    }

    /// The blueprint to build when the player arrives, if this part of the island has
    /// not been built yet. An island whose bundle has nothing for a world gets the
    /// default bundle's.
    fn blueprint_for(&self, arrival: &Arrival) -> Option<Arc<Blueprint>> {
        let (island, environment) = (&arrival.island, arrival.environment);
        let needed = if environment == Environment::Normal { arrival.is_new } else { !island.built_in.iter().any(|built| built == environment.id()) };
        if !needed {
            return None;
        }
        let own = island.bundle.as_deref().and_then(|bundle| self.blueprints.blueprint(bundle, environment));
        own.or_else(|| self.blueprints.default_bundle().and_then(|bundle| self.blueprints.blueprint(&bundle.unique_id, environment)))
    }

    /// The chunks an arrival needs loaded: where the player will stand, and all a
    /// blueprint covers.
    fn chunks_for(&self, arrival: &Arrival) -> Chunks {
        let center = arrival.island.center;
        let at = if arrival.is_new { center } else { block_at(self.destination(arrival)) };
        let range = if arrival.searching { self.game_mode.settings().safe_spot_search_range.max(0) } else { 0 };
        let (min, max) = (((at.x - range) >> 4, (at.z - range) >> 4), ((at.x + range) >> 4, (at.z + range) >> 4));
        match self.blueprint_for(arrival) {
            None => (min, max),
            Some(blueprint) => {
                let (from, to) = blueprint.chunks(center);
                ((min.0.min(from.0), min.1.min(from.1)), (max.0.max(to.0), max.1.max(to.1)))
            }
        }
    }

    /// Where the player is to arrive: the home asked for, or else the main one, if it is in
    /// this world; or else where the island starts.
    fn destination(&self, arrival: &Arrival) -> [f64; 3] {
        let (island, environment) = (&arrival.island, arrival.environment);
        let home_here = |home: &str| island.homes.get(home).copied().filter(|_| island.home_environment(home) == environment);
        let home = if arrival.to_a_home { home_here(&arrival.home).or_else(|| home_here("")) } else { None };
        home.unwrap_or_else(|| self.arrival_point(island, environment))
    }

    /// Where to put a player who goes to `to`: there if it is safe, or else the nearest
    /// place on the island that is. Nothing if the chunks around must be loaded first.
    async fn safe_arrival<W: crate::WorldAccess>(&self, world: &W, arrival: &Arrival, to: [f64; 3]) -> Option<[f64; 3]> {
        let (feet, water_unsafe, settings) = (block_at(to), self.game_mode.water_unsafe(), self.game_mode.settings());
        // On a slab or a carpet the feet are inside the block stood on.
        let on_top = BlockPos::new(feet.x, feet.y + 1, feet.z);
        if [feet, on_top].into_iter().any(|feet| safe_in_water_or_out(world, feet, water_unsafe)) {
            return Some(to);
        }
        if !arrival.searching {
            return None;
        }
        let island = &arrival.island;
        let ranges = (settings.safe_spot_search_range.max(0), settings.safe_spot_search_vertical_range.max(0));
        let on_island = |x: i32, z: i32| island.on_island(x, z);
        if let Some(found) = nearest_safe_spot(world, feet, ranges, water_unsafe, on_island) {
            return Some(found);
        }
        // As in Java BentoBox, a place to stand is made where there is none.
        let block = match arrival.environment {
            Environment::Normal => "minecraft:cobblestone",
            Environment::Nether => "minecraft:netherrack",
            Environment::TheEnd => "minecraft:end_stone",
        };
        for (dy, block) in [(-1, block), (0, "minecraft:air"), (1, "minecraft:air"), (2, block)] {
            let _ = world.set_block(BlockPos::new(feet.x, feet.y + dy, feet.z), block).await;
        }
        Some([f64::from(feet.x) + 0.5, f64::from(feet.y), f64::from(feet.z) + 0.5])
    }

    fn finish_later<P: Platform>(self: &Arc<Self>, platform: &P, arrival: Arrival) {
        let this = self.clone();
        platform.run_later(1, Box::new(move |platform: P| Box::pin(async move { this.finish(platform, arrival).await })));
    }

    /// Second half of going to an island, run on later ticks until its chunks are loaded.
    async fn finish<P: Platform>(self: &Arc<Self>, platform: P, mut arrival: Arrival) {
        let (min, max) = self.chunks_for(&arrival);
        let player = platform.player(&arrival.player);
        let world_name = self.game_mode.settings().world_for(arrival.environment).unwrap_or_default();
        let result = match platform.world(&world_name) {
            None => Err("the world was unloaded".to_string()),
            Some(world) if !world.chunks_loaded(min, max) => {
                if arrival.tries < MAX_CHUNK_WAIT_TICKS {
                    arrival.tries += 1;
                    return self.finish_later(&platform, arrival);
                }
                world.release_chunks(min, max);
                Err(format!("the island's chunks did not load within {} seconds", MAX_CHUNK_WAIT_TICKS / 20))
            }
            Some(world) => {
                let arrived = self.build_and_arrive(&platform, &world, &world_name, &mut arrival, player.as_ref()).await;
                world.release_chunks(min, max);
                if let Ok(false) = arrived {
                    (arrival.searching, arrival.tries) = (true, 0);
                    let (min, max) = self.chunks_for(&arrival);
                    world.request_chunks(min, max);
                    return self.finish_later(&platform, arrival);
                }
                arrived.map(drop).map_err(|e| e.0)
            }
        };
        let island = &arrival.island;
        self.busy.lock().unwrap().remove(&arrival.player);
        if result.is_ok() && arrival.is_new {
            self.addons.on_island_created(self, &platform, island);
        }
        if result.is_err() && arrival.is_new {
            // Do not leave a record for an island that was never built.
            let _ = self.islands.lock().unwrap().abandon_island(island);
        }
        if let Some(player) = &player {
            match result {
                Ok(()) if arrival.is_new => self.tell(player, "commands.island.create.pasting.done", &[]),
                // Through a portal to the nether or the end, nothing is said.
                Ok(()) if !arrival.to_a_home => {}
                Ok(())
                    if island.homes.contains_key(&arrival.home)
                        && !arrival.home.is_empty()
                        && island.home_environment(&arrival.home) == arrival.environment =>
                {
                    self.tell(player, "commands.island.go.teleported", &[("number", &arrival.home)]);
                }
                // The spawn is nobody's island, and the spawn command has said where to.
                Ok(()) if island.spawn => {}
                Ok(()) => self.tell(player, "commands.island.go.teleport", &[]),
                Err(error) if arrival.is_new => self.tell(player, "bentobox-rs.errors.general", &[("error", &error)]),
                Err(error) => {
                    self.tell(player, "commands.island.go.failure", &[]);
                    platform.log(true, &format!("{} could not teleport to their island: {error}", player.name()));
                }
            }
        }
    }

    /// Builds what is not built yet of the island in this world, then brings the player.
    /// False if they have not been brought, because it is not safe there and the chunks
    /// around must be loaded to find somewhere that is.
    async fn build_and_arrive<P: Platform>(
        self: &Arc<Self>,
        platform: &P,
        world: &P::World,
        world_name: &str,
        arrival: &mut Arrival,
        player: Option<&P::Player>,
    ) -> Result<bool, crate::PlatformError> {
        let environment = arrival.environment;
        let language = player.map_or_else(|| crate::locale::DEFAULT_LANGUAGE.to_string(), PlayerHandle::locale);
        if let Some(blueprint) = self.blueprint_for(arrival) {
            let who = self.paste_for(&arrival.island, &language);
            let pasted = blueprint.paste(world, arrival.island.center, &who).await;
            for problem in &pasted.problems {
                platform.log(true, &format!("{}: blueprint {}: {problem}", self.game_mode.name(), blueprint.name));
            }
            // The island as it is now: it may have changed while the chunks loaded.
            let saved = self.islands.lock().unwrap().get(&arrival.island.unique_id).cloned();
            let mut island = saved.unwrap_or_else(|| arrival.island.clone());
            island.built_in.push(environment.id().to_string());
            if let Some(point) = pasted.spawn_point {
                island.spawn_points.insert(environment.id().to_string(), point);
            }
            self.islands.lock().unwrap().save(island.clone()).map_err(|e| crate::PlatformError(e.to_string()))?;
            if environment != Environment::Normal {
                self.addons.on_island_part_built(self, platform, &island, environment);
            }
            arrival.island = island;
        } else if arrival.is_new {
            self.game_mode.create_island(world, &arrival.island).await?;
        }
        let island = &arrival.island;
        if arrival.is_new {
            let effects = self.game_mode.on_island_created(self, island, &language);
            self.apply(platform, &island.world, effects).await;
            // Whoever makes the very first island in a new world arrives in daylight.
            // After that the clock is left alone.
            if arrival.first_ever {
                world.set_time_of_day(1000);
            }
        }
        if let Some(player) = player {
            let to = self.destination(arrival);
            // A new island is as its maker meant it to be.
            let to = if arrival.is_new { Some(to) } else { self.safe_arrival(world, arrival, to).await };
            let Some(to) = to else { return Ok(false) };
            platform.teleport(player, world_name, to).await?;
            if arrival.is_new {
                self.joined_island(platform, &arrival.player, island.owner.as_ref()).await;
                player.set_game_mode(&self.game_mode.settings().default_game_mode).await;
            }
        }
        Ok(true)
    }

    /// Who an island's blueprints are pasted for: the owner's name, and the welcome sign's
    /// lines, which a game mode's locale files give as `<game mode>.sign.line0` to `line3`.
    pub(crate) fn paste_for(&self, island: &Island, language: &str) -> PasteFor {
        let owner = island.owner.as_ref().map(|owner| self.name_of(owner)).unwrap_or_default();
        let line = |n: usize| {
            let key = format!("{}.sign.line{n}", self.game_mode.name().to_lowercase());
            let text = if self.locales.has(&key) { self.tr(language, &key, &[("name", &owner)]) } else { String::new() };
            match &island.owner {
                Some(id) if text.contains('%') => {
                    self.replace_placeholders_for(&crate::placeholders::Viewer::at(id, language, &island.world, island.center), &text)
                }
                _ => text,
            }
        };
        PasteFor { welcome: [line(0), line(1), line(2), line(3)], owner }
    }

    /// A player has walked into a portal made of `block` (`minecraft:nether_portal` or
    /// `minecraft:end_portal`). In one of the game mode's worlds this takes them to the
    /// same island in the world the portal leads to, or to the ordinary nether or end if
    /// the game mode has no islands there, and back again. Returns true if the
    /// portal was dealt with, so that the server must not use it as well.
    pub fn use_portal<P: Platform, U: PlayerHandle>(self: &Arc<Self>, platform: &P, player: &U, block: &str) -> bool {
        let Some(way) = self.portal_way(&player.world(), block) else { return false };
        // Someone on their way is still standing in the portal.
        if self.busy.lock().unwrap().contains(&player.id()) {
            return true;
        }
        let to = match way {
            PortalWay::Closed => return true,
            PortalWay::Standard(to) => {
                self.enter_standard_world(platform, player, to);
                return true;
            }
            PortalWay::Island(to) => to,
        };
        let at = player.position();
        let here = crate::types::BlockPos::new(at[0].floor() as i32, at[1].floor() as i32, at[2].floor() as i32);
        // The island they are on, which may be someone else's; else their own.
        let island = self.island_at(&player.world(), here).filter(|island| island.on_island(here.x, here.z)).or_else(|| self.island_of(&player.id()));
        match island {
            Some(island) => self.travel(platform, player, island, to, ""),
            None => self.tell(player, "general.errors.no-island", &[]),
        }
        true
    }

    // ----- the island creation panel ---------------------------------------------------

    /// The bundles a player may pick from, laid out by the `island_creation_panel`
    /// template. Its button types are `BUNDLE`, `PREVIOUS` and `NEXT`.
    async fn creation_panel<U: PlayerHandle>(&self, player: &U, page: usize) -> Panel {
        let language = player.locale();
        let mut bundles = Vec::new();
        for bundle in self.blueprints.bundles() {
            let permission = self.permission_node(&format!("island.create.{}", bundle.unique_id.to_lowercase()));
            if !bundle.require_permission || player.has_permission(&permission).await {
                bundles.push(bundle);
            }
        }
        let per_page = self.template(CREATION_TEMPLATE).map_or(0, |template| template.count("BUNDLE")).max(1);
        let pages = bundles.len().div_ceil(per_page).max(1);
        let page = page.min(pages - 1);
        let turn = |which: &str, to: usize| {
            let number = (to + 1).to_string();
            Button::new("minecraft:arrow", &self.tr(&language, &format!("panels.buttons.{which}.name"), &[])).var("number", &number).id(&format!("page:{to}"))
        };
        self.build_panel(CREATION_TEMPLATE, CREATION, &page.to_string(), &language, &[], |button, nth| match button.kind().as_str() {
            "BUNDLE" => bundles.get(page * per_page + nth).map(|bundle| {
                Button::new(&bundle.icon_id(), &bundle.display_name)
                    .var("name", &bundle.display_name)
                    .var("description", &bundle.description.join("\n"))
                    .id(&format!("bundle:{}", bundle.unique_id))
            }),
            "PREVIOUS" if page > 0 => Some(turn("previous", page - 1)),
            "NEXT" if page + 1 < pages => Some(turn("next", page + 1)),
            _ => None,
        })
    }

    pub(crate) async fn creation_click<P: Platform>(self: &Arc<Self>, platform: &P, player: &P::Player, id: &str, _click: Click) {
        if let Some(page) = id.strip_prefix("page:") {
            let panel = self.creation_panel(player, page.parse().unwrap_or(0)).await;
            return self.open_panel(platform, player, panel).await;
        }
        let Some(bundle) = id.strip_prefix("bundle:") else { return };
        platform.close_panel(player).await;
        if self.island_of(&player.id()).is_some() {
            return;
        }
        if let Err(error) = self.start_go_or_create(platform, player, "", Some(bundle)) {
            self.tell(player, "bentobox-rs.errors.general", &[("error", &error)]);
        }
    }
}
