//! Addons: features that are not game modes and work with any of them, such as island
//! levels or warps.
//!
//! An addon implements [`Addon`]. A game mode names the addons that run with it in
//! [`GameMode::Addons`], as a tuple: `()` for none, `(Level,)`, `(Level, Warps)` and so
//! on. The plugin binary picks the tuple, so a game mode's crate needs to know nothing
//! about addons.
//!
//! An addon gets what a game mode gets: its own commands under the game mode's two command
//! trees, locale files, panel templates, a config and saved data in the plugin's data
//! folder, and hooks for what happens to islands. Its command names and panel names start
//! with its own name and a colon (`Level:top`): that is how the framework knows whose
//! they are, and [`CommandSpec::addon`] and [`Addon::panel_name`] write them so.

use std::sync::Arc;

use crate::bentobox::BentoBox;
use crate::commands::{CommandCall, CommandSpec, Fail, RangeChange, Root};
use crate::gamemode::{Env, GameMode};
use crate::island::Island;
use crate::panels::{Click, Panel};
use crate::platform::{Platform, PlayerHandle, WorldAccess};
use crate::types::{BlockPos, PlayerId};

/// One addon. Every method but `load` has a default that does nothing.
#[allow(async_fn_in_trait)]
pub trait Addon: Send + Sync + Sized + 'static {
    /// The addon's name, e.g. `Level`. Its folder in the data folder is this in lower
    /// case, and its permissions start with the game mode's name as a game mode's do.
    const NAME: &str;

    /// Loads config and saved state for use with one game mode.
    fn load<G: GameMode>(env: &Env, game_mode: &G) -> Result<Self, String>;

    /// The name to give a panel so that clicks on it come back to this addon.
    fn panel_name(panel: &str) -> String {
        format!("{}:{panel}", Self::NAME)
    }

    /// Commands to add under the game mode's player or admin command. Make them with
    /// [`CommandSpec::addon`].
    fn commands(&self, _root: Root) -> Vec<CommandSpec> {
        Vec::new()
    }

    /// Runs one of the commands from [`commands`](Self::commands). `name` is the name it
    /// was made with, without the addon's name in front.
    async fn command<G: GameMode, P: Platform, U: PlayerHandle>(
        &self,
        _name: &str,
        _bentobox: &Arc<BentoBox<G>>,
        _call: &CommandCall<'_, P, U>,
    ) -> Result<(), Fail> {
        Err(Fail::Usage)
    }

    /// What to offer when a player tab-completes argument `index` (from 0) of the command
    /// `name`, for arguments marked [`Completes::GameMode`](crate::Completes).
    fn complete<G: GameMode>(&self, _bentobox: &BentoBox<G>, _name: &str, _index: usize) -> Vec<String> {
        Vec::new()
    }

    /// The addon's locale files as `(language, YAML)`.
    fn locales(&self) -> Vec<(&'static str, &'static str)> {
        Vec::new()
    }

    /// The addon's panel templates as `(name, YAML)`: see [`crate::templates`].
    fn panels(&self) -> Vec<(&'static str, &'static str)> {
        Vec::new()
    }

    /// Problems found while loading that an admin should see in the log.
    fn load_warnings(&self) -> Vec<String> {
        Vec::new()
    }

    /// Reads the addon's own files again: the `reload` admin command. An error leaves
    /// what was loaded before in use.
    fn reload(&self, _env: &Env) -> Result<(), String> {
        Ok(())
    }

    /// A click on an item with an id in one of the addon's panels.
    async fn on_panel_click<G: GameMode, P: Platform>(
        &self,
        _bentobox: &Arc<BentoBox<G>>,
        _platform: &P,
        _player: &P::Player,
        _panel: &Panel,
        _id: &str,
        _click: Click,
    ) {
    }

    /// The flags the addon brings, which are then in the settings panel, the config and the admin
    /// commands like BentoBox's own. Look at one with `Flag::Own(&THE_FLAG)`.
    fn flags(&self) -> Vec<&'static crate::flags::OwnFlag> {
        Vec::new()
    }

    /// Permissions that are not a command's, as `(node, description, allowed by default)`.
    /// The node is written like a command's: `island.addwarp`. One that is not allowed
    /// by default is for operators.
    fn permissions(&self) -> Vec<(&'static str, &'static str, bool)> {
        Vec::new()
    }

    /// A player wrote on a sign in one of the game mode's worlds. Returns the lines to put on
    /// the sign in place of theirs, or `None` to leave them.
    async fn on_sign_change<G: GameMode, P: Platform>(
        &self,
        _bentobox: &Arc<BentoBox<G>>,
        _platform: &P,
        _player: &P::Player,
        _world: &str,
        _pos: BlockPos,
        _lines: &[String],
    ) -> Option<Vec<String>> {
        None
    }

    /// Whether a block in one of the game mode's worlds may be broken. `Err` holds what to tell
    /// the player. `player` is `None` when something else breaks it.
    async fn may_break<G: GameMode, P: Platform, U: PlayerHandle>(
        &self,
        _bentobox: &Arc<BentoBox<G>>,
        _platform: &P,
        _world: &str,
        _pos: BlockPos,
        _player: Option<&U>,
    ) -> Result<(), String> {
        Ok(())
    }

    /// A block in one of the game mode's worlds was broken.
    fn on_block_broken<G: GameMode>(&self, _bentobox: &BentoBox<G>, _world: &str, _pos: BlockPos) {}

    /// A new island has just been built.
    fn on_island_created<G: GameMode, P: Platform>(&self, _bentobox: &Arc<BentoBox<G>>, _platform: &P, _island: &Island) {}

    /// An island's part in the nether or the end has just been built, which happens the
    /// first time a player goes there.
    fn on_island_part_built<G: GameMode, P: Platform>(&self, _bentobox: &Arc<BentoBox<G>>, _platform: &P, _island: &Island, _environment: crate::Environment) {}

    /// An island was deleted or reset: forget what was kept about it.
    fn on_island_removed<G: GameMode>(&self, _bentobox: &BentoBox<G>, _island: &Island) {}

    /// A player died in one of the game mode's worlds, at `pos`. Only called where the
    /// game mode counts deaths.
    fn on_player_death<G: GameMode>(&self, _bentobox: &BentoBox<G>, _world: &str, _pos: BlockPos, _player: &PlayerId) {}

    /// A player left an island's team or was kicked from it. `island` is the island
    /// without them.
    fn on_team_left<G: GameMode>(&self, _bentobox: &BentoBox<G>, _island: &Island, _player: &PlayerId) {}

    /// An admin changed a player's deaths with the `deaths` admin commands: `amount` is
    /// the number given, and none for a reset.
    fn on_deaths_changed<G: GameMode>(&self, _bentobox: &BentoBox<G>, _player: &PlayerId, _change: RangeChange, _amount: u32) {}

    /// Answers a question about an island for game modes and other addons, which ask with
    /// [`BentoBox::request`]. `key` names the question, e.g. `level`. `None` if the addon
    /// has no answer.
    fn request<G: GameMode>(&self, _bentobox: &BentoBox<G>, _key: &str, _island: &Island) -> Option<String> {
        None
    }

    /// The placeholders the addon answers, as `(name, description)`, for the list admins
    /// see. The name is without the game mode in front: `island_level`. See
    /// [`crate::placeholders`].
    fn placeholders(&self) -> Vec<(String, String)> {
        Vec::new()
    }

    /// The value of the placeholder `name` (without the game mode in front) for a
    /// viewer, or `None` if it is not one of the addon's.
    fn placeholder<G: GameMode>(&self, _bentobox: &BentoBox<G>, _name: &str, _viewer: &crate::placeholders::Viewer) -> Option<String> {
        None
    }

    /// A player has just gone from the world `from` to another, where they now are. Every
    /// game mode's addons are told of every change, whichever worlds they are.
    async fn on_world_changed<G: GameMode, P: Platform>(&self, _bentobox: &Arc<BentoBox<G>>, _platform: &P, _player: &P::Player, _from: &str) {}

    /// A player has joined the server. `returning_to` is the game mode's world they are
    /// about to be put back in, if they left from one.
    async fn on_player_joined<G: GameMode, P: Platform>(&self, _bentobox: &Arc<BentoBox<G>>, _platform: &P, _player: &P::Player, _returning_to: Option<&str>) {}

    /// A player is leaving the server.
    async fn on_player_left<G: GameMode, P: Platform>(&self, _bentobox: &Arc<BentoBox<G>>, _platform: &P, _player: &P::Player) {}

    /// Runs about once a second.
    async fn every_second<G: GameMode, P: Platform>(&self, _bentobox: &Arc<BentoBox<G>>, _platform: &P) {}

    /// A player's inventory, ender chest, experience, health or hunger is being reset.
    /// `in_world` is true if they are online in one of the game mode's worlds. True if the
    /// addon has seen to it, in what it keeps for them, so that what they carry is left
    /// alone.
    fn on_player_reset<G: GameMode>(&self, _bentobox: &BentoBox<G>, _player: &PlayerId, _in_world: bool, _what: &crate::resets::PlayerReset) -> bool {
        false
    }
}

/// An addon that does nothing. It stands in a tuple of addons for one that a build
/// leaves out, so that the tuple keeps its shape.
pub struct NoAddon;

impl Addon for NoAddon {
    const NAME: &str = "";

    fn load<G: GameMode>(_env: &Env, _game_mode: &G) -> Result<Self, String> {
        Ok(NoAddon)
    }
}

/// The addons that run with a game mode: a tuple of [`Addon`]s.
#[allow(async_fn_in_trait)]
pub trait AddonSet: Send + Sync + Sized + 'static {
    fn load<G: GameMode>(env: &Env, game_mode: &G) -> Result<Self, String>;
    /// The names of the addons.
    fn names(&self) -> Vec<&'static str>;
    /// The addon of type `T`, if it is one of these.
    fn get<T: Addon>(&self) -> Option<&T>;
    fn commands(&self, root: Root) -> Vec<CommandSpec>;
    async fn command<G: GameMode, P: Platform, U: PlayerHandle>(
        &self,
        name: &str,
        bentobox: &Arc<BentoBox<G>>,
        call: &CommandCall<'_, P, U>,
    ) -> Result<(), Fail>;
    fn complete<G: GameMode>(&self, bentobox: &BentoBox<G>, name: &str, index: usize) -> Vec<String>;
    /// Locale files as `(addon, language, YAML)`.
    fn locales(&self) -> Vec<(&'static str, &'static str, &'static str)>;
    /// Panel templates as `(addon, name, YAML)`.
    fn panels(&self) -> Vec<(&'static str, &'static str, &'static str)>;
    fn load_warnings(&self) -> Vec<String>;
    /// Reloads each addon in turn, giving its name and how it went.
    fn reload(&self, env: &Env) -> Vec<(&'static str, Result<(), String>)>;
    /// True if the panel was an addon's.
    async fn on_panel_click<G: GameMode, P: Platform>(
        &self,
        bentobox: &Arc<BentoBox<G>>,
        platform: &P,
        player: &P::Player,
        panel: &Panel,
        id: &str,
        click: Click,
    ) -> bool;
    fn flags(&self) -> Vec<&'static crate::flags::OwnFlag>;
    fn permissions(&self) -> Vec<(&'static str, &'static str, bool)>;
    async fn on_sign_change<G: GameMode, P: Platform>(
        &self,
        bentobox: &Arc<BentoBox<G>>,
        platform: &P,
        player: &P::Player,
        world: &str,
        pos: BlockPos,
        lines: &[String],
    ) -> Option<Vec<String>>;
    async fn may_break<G: GameMode, P: Platform, U: PlayerHandle>(
        &self,
        bentobox: &Arc<BentoBox<G>>,
        platform: &P,
        world: &str,
        pos: BlockPos,
        player: Option<&U>,
    ) -> Result<(), String>;
    fn on_block_broken<G: GameMode>(&self, bentobox: &BentoBox<G>, world: &str, pos: BlockPos);
    fn on_island_created<G: GameMode, P: Platform>(&self, bentobox: &Arc<BentoBox<G>>, platform: &P, island: &Island);
    fn on_island_part_built<G: GameMode, P: Platform>(&self, bentobox: &Arc<BentoBox<G>>, platform: &P, island: &Island, environment: crate::Environment);
    fn on_island_removed<G: GameMode>(&self, bentobox: &BentoBox<G>, island: &Island);
    fn on_player_death<G: GameMode>(&self, bentobox: &BentoBox<G>, world: &str, pos: BlockPos, player: &PlayerId);
    fn on_team_left<G: GameMode>(&self, bentobox: &BentoBox<G>, island: &Island, player: &PlayerId);
    fn on_deaths_changed<G: GameMode>(&self, bentobox: &BentoBox<G>, player: &PlayerId, change: RangeChange, amount: u32);
    fn request<G: GameMode>(&self, bentobox: &BentoBox<G>, key: &str, island: &Island) -> Option<String>;
    /// Every addon's placeholders: see [`Addon::placeholders`].
    fn placeholders(&self) -> Vec<(String, String)>;
    /// The first addon's answer: see [`Addon::placeholder`].
    fn placeholder<G: GameMode>(&self, bentobox: &BentoBox<G>, name: &str, viewer: &crate::placeholders::Viewer) -> Option<String>;
    /// A player went to another world: see [`Addon::on_world_changed`].
    async fn on_world_changed<G: GameMode, P: Platform>(&self, bentobox: &Arc<BentoBox<G>>, platform: &P, player: &P::Player, from: &str);
    /// A player joined: see [`Addon::on_player_joined`].
    async fn on_player_joined<G: GameMode, P: Platform>(&self, bentobox: &Arc<BentoBox<G>>, platform: &P, player: &P::Player, returning_to: Option<&str>);
    /// A player is leaving: see [`Addon::on_player_left`].
    async fn on_player_left<G: GameMode, P: Platform>(&self, bentobox: &Arc<BentoBox<G>>, platform: &P, player: &P::Player);
    /// See [`Addon::every_second`].
    async fn every_second<G: GameMode, P: Platform>(&self, bentobox: &Arc<BentoBox<G>>, platform: &P);
    /// A player is being reset: see [`Addon::on_player_reset`].
    fn on_player_reset<G: GameMode>(&self, bentobox: &BentoBox<G>, player: &PlayerId, in_world: bool, what: &crate::resets::PlayerReset) -> bool;
}

/// The part of `Addon:name` after the colon, if the name is that addon's.
fn own<A: Addon>(name: &str) -> Option<&str> {
    name.strip_prefix(A::NAME)?.strip_prefix(':')
}

macro_rules! addon_set {
    ($($addon:ident $index:tt),*) => {
        #[allow(unused_variables, unused_mut)]
        impl<$($addon: Addon),*> AddonSet for ($($addon,)*) {
            fn load<G: GameMode>(env: &Env, game_mode: &G) -> Result<Self, String> {
                Ok(($($addon::load(env, game_mode).map_err(|e| format!("{}: {e}", $addon::NAME))?,)*))
            }

            fn names(&self) -> Vec<&'static str> {
                let names: [&'static str; 0 $(+ { let _ = $index; 1 })*] = [$($addon::NAME),*];
                names.into_iter().filter(|name| !name.is_empty()).collect()
            }

            fn get<T: Addon>(&self) -> Option<&T> {
                $(if let Some(addon) = (&self.$index as &dyn std::any::Any).downcast_ref::<T>() {
                    return Some(addon);
                })*
                None
            }

            fn commands(&self, root: Root) -> Vec<CommandSpec> {
                let mut all: Vec<CommandSpec> = Vec::new();
                $(all.extend(self.$index.commands(root));)*
                all
            }

            async fn command<G: GameMode, P: Platform, U: PlayerHandle>(
                &self,
                name: &str,
                bentobox: &Arc<BentoBox<G>>,
                call: &CommandCall<'_, P, U>,
            ) -> Result<(), Fail> {
                $(if let Some(name) = own::<$addon>(name) {
                    return self.$index.command(name, bentobox, call).await;
                })*
                let _ = (name, bentobox, call);
                Err(Fail::Usage)
            }

            fn complete<G: GameMode>(&self, bentobox: &BentoBox<G>, name: &str, index: usize) -> Vec<String> {
                $(if let Some(name) = own::<$addon>(name) {
                    return self.$index.complete(bentobox, name, index);
                })*
                Vec::new()
            }

            fn locales(&self) -> Vec<(&'static str, &'static str, &'static str)> {
                let mut all: Vec<(&'static str, &'static str, &'static str)> = Vec::new();
                $(all.extend(self.$index.locales().into_iter().map(|(language, yaml)| ($addon::NAME, language, yaml)));)*
                all
            }

            fn panels(&self) -> Vec<(&'static str, &'static str, &'static str)> {
                let mut all: Vec<(&'static str, &'static str, &'static str)> = Vec::new();
                $(all.extend(self.$index.panels().into_iter().map(|(name, yaml)| ($addon::NAME, name, yaml)));)*
                all
            }

            fn reload(&self, env: &Env) -> Vec<(&'static str, Result<(), String>)> {
                vec![$(($addon::NAME, self.$index.reload(env))),*]
            }

            fn load_warnings(&self) -> Vec<String> {
                let mut all: Vec<String> = Vec::new();
                $(all.extend(self.$index.load_warnings().into_iter().map(|w| format!("{}: {w}", $addon::NAME)));)*
                all
            }

            async fn on_panel_click<G: GameMode, P: Platform>(
                &self,
                bentobox: &Arc<BentoBox<G>>,
                platform: &P,
                player: &P::Player,
                panel: &Panel,
                id: &str,
                click: Click,
            ) -> bool {
                $(if own::<$addon>(&panel.name).is_some() {
                    self.$index.on_panel_click(bentobox, platform, player, panel, id, click).await;
                    return true;
                })*
                false
            }

            fn flags(&self) -> Vec<&'static crate::flags::OwnFlag> {
                let mut all: Vec<&'static crate::flags::OwnFlag> = Vec::new();
                $(all.extend(self.$index.flags());)*
                all
            }

            fn permissions(&self) -> Vec<(&'static str, &'static str, bool)> {
                let mut all: Vec<(&'static str, &'static str, bool)> = Vec::new();
                $(all.extend(self.$index.permissions());)*
                all
            }

            async fn on_sign_change<G: GameMode, P: Platform>(
                &self,
                bentobox: &Arc<BentoBox<G>>,
                platform: &P,
                player: &P::Player,
                world: &str,
                pos: BlockPos,
                lines: &[String],
            ) -> Option<Vec<String>> {
                // Each addon sees what the one before it made of the sign.
                let mut changed: Option<Vec<String>> = None;
                $(if let Some(new) = self.$index.on_sign_change(bentobox, platform, player, world, pos, changed.as_deref().unwrap_or(lines)).await {
                    changed = Some(new);
                })*
                changed
            }

            async fn may_break<G: GameMode, P: Platform, U: PlayerHandle>(&self, bentobox: &Arc<BentoBox<G>>, platform: &P, world: &str, pos: BlockPos, player: Option<&U>) -> Result<(), String> {
                $(self.$index.may_break(bentobox, platform, world, pos, player).await?;)*
                Ok(())
            }

            fn on_block_broken<G: GameMode>(&self, bentobox: &BentoBox<G>, world: &str, pos: BlockPos) {
                $(self.$index.on_block_broken(bentobox, world, pos);)*
            }

            fn on_island_created<G: GameMode, P: Platform>(&self, bentobox: &Arc<BentoBox<G>>, platform: &P, island: &Island) {
                $(self.$index.on_island_created(bentobox, platform, island);)*
            }

            fn on_island_part_built<G: GameMode, P: Platform>(&self, bentobox: &Arc<BentoBox<G>>, platform: &P, island: &Island, environment: $crate::Environment) {
                $(self.$index.on_island_part_built(bentobox, platform, island, environment);)*
            }

            fn on_island_removed<G: GameMode>(&self, bentobox: &BentoBox<G>, island: &Island) {
                $(self.$index.on_island_removed(bentobox, island);)*
            }

            fn on_player_death<G: GameMode>(&self, bentobox: &BentoBox<G>, world: &str, pos: BlockPos, player: &PlayerId) {
                $(self.$index.on_player_death(bentobox, world, pos, player);)*
            }

            fn on_team_left<G: GameMode>(&self, bentobox: &BentoBox<G>, island: &Island, player: &PlayerId) {
                $(self.$index.on_team_left(bentobox, island, player);)*
            }

            fn on_deaths_changed<G: GameMode>(&self, bentobox: &BentoBox<G>, player: &PlayerId, change: RangeChange, amount: u32) {
                $(self.$index.on_deaths_changed(bentobox, player, change, amount);)*
            }

            fn request<G: GameMode>(&self, bentobox: &BentoBox<G>, key: &str, island: &Island) -> Option<String> {
                $(if let Some(answer) = self.$index.request(bentobox, key, island) {
                    return Some(answer);
                })*
                None
            }

            fn placeholders(&self) -> Vec<(String, String)> {
                let mut all: Vec<(String, String)> = Vec::new();
                $(all.extend(self.$index.placeholders());)*
                all
            }

            fn placeholder<G: GameMode>(&self, bentobox: &BentoBox<G>, name: &str, viewer: &crate::placeholders::Viewer) -> Option<String> {
                $(if let Some(value) = self.$index.placeholder(bentobox, name, viewer) {
                    return Some(value);
                })*
                None
            }

            async fn on_world_changed<G: GameMode, P: Platform>(&self, bentobox: &Arc<BentoBox<G>>, platform: &P, player: &P::Player, from: &str) {
                $(self.$index.on_world_changed(bentobox, platform, player, from).await;)*
            }

            async fn on_player_joined<G: GameMode, P: Platform>(&self, bentobox: &Arc<BentoBox<G>>, platform: &P, player: &P::Player, returning_to: Option<&str>) {
                $(self.$index.on_player_joined(bentobox, platform, player, returning_to).await;)*
            }

            async fn on_player_left<G: GameMode, P: Platform>(&self, bentobox: &Arc<BentoBox<G>>, platform: &P, player: &P::Player) {
                $(self.$index.on_player_left(bentobox, platform, player).await;)*
            }

            async fn every_second<G: GameMode, P: Platform>(&self, bentobox: &Arc<BentoBox<G>>, platform: &P) {
                $(self.$index.every_second(bentobox, platform).await;)*
            }

            fn on_player_reset<G: GameMode>(
                &self,
                bentobox: &BentoBox<G>,
                player: &PlayerId,
                in_world: bool,
                what: &crate::resets::PlayerReset,
            ) -> bool {
                let mut seen_to = false;
                $(seen_to |= self.$index.on_player_reset(bentobox, player, in_world, what);)*
                seen_to
            }
        }
    };
}

addon_set!();
addon_set!(A 0);
addon_set!(A 0, B 1);
addon_set!(A 0, B 1, C 2);
addon_set!(A 0, B 1, C 2, D 3);
addon_set!(A 0, B 1, C 2, D 3, E 4);
addon_set!(A 0, B 1, C 2, D 3, E 4, F 5);
addon_set!(A 0, B 1, C 2, D 3, E 4, F 5, H 6);
addon_set!(A 0, B 1, C 2, D 3, E 4, F 5, H 6, I 7);

impl<G: GameMode> BentoBox<G> {
    /// The addon of type `T`, if it runs with this game mode.
    pub fn addon<T: Addon>(&self) -> Option<&T> {
        self.addons.get::<T>()
    }

    /// Permissions that are not a command's, the framework's and the addons', as
    /// `(node, description, allowed by default)`.
    pub fn extra_permissions(&self) -> Vec<(String, String, bool)> {
        let framework = crate::commands::EXTRA_PERMISSIONS.iter().map(|(node, description)| (*node, *description, false));
        let all = framework.chain(self.game_mode.permissions()).chain(self.addons.permissions());
        let mut all: Vec<_> = all.map(|(node, description, everyone)| (node.to_string(), description.to_string(), everyone)).collect();
        let of_islands = self.flags().into_iter().filter(|flag| flag.kind() != crate::flags::FlagKind::WorldSetting);
        all.extend(of_islands.map(|flag| (format!("settings.{}", flag.id()), format!("may change the island setting {}", flag.id()), true)));
        // One flag at a time, where `mod.bypassprotect` is all of them.
        for flag in self.flags().into_iter().filter(|flag| flag.kind() == crate::flags::FlagKind::Protection) {
            for (place, where_to) in [("island", "on islands"), ("everywhere", "on islands and between them")] {
                all.push((format!("mod.bypass.{}.{place}", flag.id()), format!("may do what {} forbids {where_to}", flag.id()), false));
            }
        }
        all
    }

    /// A player wrote on a sign: see [`Addon::on_sign_change`]. Returns the lines to put
    /// on the sign in place of theirs, if an addon changes them.
    pub async fn sign_changed<P: Platform>(
        self: &Arc<Self>,
        platform: &P,
        player: &P::Player,
        world: &str,
        pos: BlockPos,
        lines: &[String],
    ) -> Option<Vec<String>> {
        if !self.game_mode.settings().has_world(world) {
            return None;
        }
        self.addons.on_sign_change(self, platform, player, world, pos, lines).await
    }

    /// Runs `then` once the chunk at `pos` is loaded, with `true`, or with `false` if it
    /// does not load in time or the world is gone. The chunk is no longer held when
    /// `then` runs, so it must read what it needs before it waits on anything.
    pub fn with_chunk<P, F, Fut>(self: &Arc<Self>, platform: &P, world: &str, pos: BlockPos, then: F)
    where
        P: Platform,
        F: FnOnce(P, bool) -> Fut + Send + 'static,
        Fut: Future<Output = ()> + 'static,
    {
        if let Some(world) = platform.world(world) {
            let chunk = (pos.x >> 4, pos.z >> 4);
            world.request_chunks(chunk, chunk);
        }
        Self::with_chunk_later(platform, world.to_string(), pos, 0, then);
    }

    fn with_chunk_later<P, F, Fut>(platform: &P, world_name: String, pos: BlockPos, tries: u32, then: F)
    where
        P: Platform,
        F: FnOnce(P, bool) -> Fut + Send + 'static,
        Fut: Future<Output = ()> + 'static,
    {
        platform.run_later(
            1,
            Box::new(move |platform: P| {
                Box::pin(async move {
                    let chunk = (pos.x >> 4, pos.z >> 4);
                    let Some(world) = platform.world(&world_name) else { return then(platform, false).await };
                    let loaded = world.chunks_loaded(chunk, chunk);
                    if !loaded && tries < crate::creation::MAX_CHUNK_WAIT_TICKS {
                        return Self::with_chunk_later(&platform, world_name, pos, tries + 1, then);
                    }
                    // Let go first: `then` owns the platform from here, and what it reads
                    // it reads before the server has a chance to unload anything.
                    world.release_chunks(chunk, chunk);
                    then(platform, loaded).await;
                })
            }),
        );
    }

    /// Call when a player has gone from the world `from` to another, wherever that is.
    pub async fn world_changed<P: Platform>(self: &Arc<Self>, platform: &P, player: &P::Player, from: &str) {
        self.addons.on_world_changed(self, platform, player, from).await;
    }

    /// Call when a player has joined, with what [`player_joined`](Self::player_joined) gave.
    pub async fn tell_addons_joined<P: Platform>(self: &Arc<Self>, platform: &P, player: &P::Player, returning_to: Option<&str>) {
        if returning_to.is_some() {
            self.reset_owed(player).await;
        }
        self.addons.on_player_joined(self, platform, player, returning_to).await;
    }

    /// Call when a player is leaving, while what they carry can still be read.
    pub async fn tell_addons_left<P: Platform>(self: &Arc<Self>, platform: &P, player: &P::Player) {
        self.addons.on_player_left(self, platform, player).await;
    }

    /// Asks the addons a question about an island: see [`Addon::request`].
    pub fn request(&self, key: &str, island: &Island) -> Option<String> {
        self.addons.request(self, key, island)
    }
}
