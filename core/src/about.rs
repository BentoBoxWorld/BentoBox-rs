//! The framework's own command, `/bentobox`: what is running, whichever game modes there
//! are.

use crate::addons::AddonSet;
use crate::bentobox::BentoBox;
use crate::gamemode::GameMode;
use crate::platform::PlayerHandle;
use crate::types::Environment;

/// The command and its other names.
pub const COMMAND: [&str; 2] = ["bentobox", "bbox"];
/// The names of its `version` subcommand.
pub const VERSION: [&str; 5] = ["version", "v", "ver", "versions", "addons"];

/// The name of its `help` subcommand, which says the same as the command alone.
pub const HELP: &str = "help";

/// A game mode that is running.
#[derive(Clone, Debug, PartialEq)]
pub struct GameInfo {
    pub name: String,
    pub world: String,
    /// The kinds of world it has, and whether there are islands in each.
    pub worlds: Vec<(Environment, bool)>,
    pub addons: Vec<&'static str>,
}

impl<G: GameMode> BentoBox<G> {
    pub fn game_info(&self) -> GameInfo {
        let settings = self.game_mode.settings();
        let kinds = Environment::ALL.into_iter();
        GameInfo {
            name: self.game_mode.name().into(),
            world: settings.world_name.clone(),
            worlds: kinds
                .filter_map(|kind| settings.world_for(kind).map(|_| (kind, true)).or_else(|| settings.standard_world(kind).map(|_| (kind, false))))
                .collect(),
            addons: self.addons.names(),
        }
    }

    /// Runs `/bentobox`, with the words after it. `server` is the server's name and
    /// version, and `games` every game mode there is.
    pub fn about_command<U: PlayerHandle>(&self, user: &U, words: &[&str], server: (&str, &str), games: &[GameInfo]) {
        if !matches!(words, [word] if VERSION.iter().any(|name| name.eq_ignore_ascii_case(word))) {
            let description = self.tr(&user.locale(), "commands.bentobox.version.description", &[]);
            self.tell(user, "commands.help.header", &[("label", "BentoBox")]);
            self.tell(user, "commands.help.syntax-no-parameters", &[("usage", "/bentobox version"), ("description", &description)]);
            return self.tell(user, "commands.help.end", &[]);
        }
        let tell = |key: &str, vars: &[(&str, &str)]| self.tell(user, &format!("commands.bentobox.version.{key}"), vars);
        let version = env!("CARGO_PKG_VERSION");
        tell("server", &[("name", server.0), ("version", server.1)]);
        tell("plugin-version", &[("version", version)]);
        tell("database", &[("database", "JSON")]);
        tell("loaded-game-worlds", &[]);
        let mut games = games.to_vec();
        games.sort_by(|a, b| a.world.cmp(&b.world));
        for game in &games {
            // As in Java BentoBox, a star marks a world without islands.
            let worlds: Vec<String> = game
                .worlds
                .iter()
                .map(|(kind, islands)| {
                    let key = match kind {
                        Environment::Normal => "overworld",
                        Environment::Nether => "nether",
                        Environment::TheEnd => "the-end",
                    };
                    self.tr(&user.locale(), &format!("general.worlds.{key}"), &[]) + if *islands { "" } else { "*" }
                })
                .collect();
            tell("game-world", &[("name", &game.world), ("addon", &game.name), ("worlds", &worlds.join(", "))]);
        }
        tell("loaded-addons", &[]);
        let mut addons: Vec<&str> = games.iter().flat_map(|game| game.addons.iter().copied().chain([game.name.as_str()])).collect();
        addons.sort_by_key(|name| name.to_lowercase());
        addons.dedup();
        for name in addons {
            tell("addon-syntax", &[("name", name), ("version", version), ("state", "ENABLED")]);
        }
    }
}
