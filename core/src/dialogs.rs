//! Dialogs: a window with a message and buttons that a player must answer, as Java
//! BentoBox shows for confirmations, team invitations and choosing where to go. Each is
//! turned on in the world's config, and a player whose client cannot show one gets the
//! chat messages and commands instead.
//!
//! A button does what a command would: the confirm button repeats the command being
//! confirmed, so a dialog and typing the command again are one mechanism.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::bentobox::BentoBox;
use crate::commands::Root;
use crate::gamemode::GameMode;
use crate::platform::{Platform, PlayerHandle};
use crate::types::PlayerId;

/// Which dialogs are shown. The names are those of Java BentoBox's `island.dialogs`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, crate::config::ConfigComments)]
#[serde(rename_all = "kebab-case", default)]
pub struct DialogSettings {
    /// Show sensitive-command confirmations as a modal [Confirm]/[Cancel] dialog
    /// instead of asking the player to type the command again.
    pub confirmations: bool,
    /// Auto-open an [Accept]/[Decline] dialog when a player receives a team invite,
    /// instead of relying on them to type the accept/reject command.
    pub team_invites: bool,
    /// Show a button-per-destination picker when a player runs the island go/home
    /// command with no name and has more than one island or home to choose from.
    pub go_picker: bool,
}

impl Default for DialogSettings {
    fn default() -> Self {
        Self { confirmations: true, team_invites: true, go_picker: true }
    }
}

/// What a platform shows. Text is MiniMessage.
#[derive(Clone, Debug, PartialEq)]
pub struct Dialog {
    pub title: String,
    pub body: Vec<String>,
    /// The buttons, each with the id the platform reports when it is clicked.
    pub buttons: Vec<(String, String)>,
    /// Whether Escape closes it.
    pub closable: bool,
}

/// What a button does.
#[derive(Clone, Debug, PartialEq)]
pub enum DialogAction {
    /// Runs a command as the player. `twice` also confirms it, for a button that has
    /// already said what will happen.
    Run { root: Root, words: Vec<String>, twice: bool },
    /// Forgets the command waiting to be confirmed.
    Cancel,
    /// Sends the player to a home of their island.
    Home(String),
}

/// The start of every button id. An id must be a resource location.
const ID: &str = "bentobox:dialog/";

impl<G: GameMode> BentoBox<G> {
    /// Shows a dialog to a player a tick from now, when the server is done with whatever
    /// called this. The buttons are (text, what it does), left to right.
    pub fn show_dialog<P: Platform>(
        &self,
        platform: &P,
        player: &PlayerId,
        title: String,
        body: Vec<String>,
        buttons: Vec<(String, DialogAction)>,
        closable: bool,
    ) {
        let number = {
            let mut dialogs = self.dialogs.lock().unwrap();
            dialogs.1 += 1;
            let number = dialogs.1;
            dialogs.0.insert(player.clone(), (number, buttons.iter().map(|(_, action)| action.clone()).collect()));
            number
        };
        let name = self.game_mode.name().to_lowercase();
        let buttons = buttons.into_iter().enumerate().map(|(i, (text, _))| (text, format!("{ID}{name}/{number}/{i}"))).collect();
        let dialog = Dialog { title, body, buttons, closable };
        let player = player.clone();
        platform.run_later(
            1,
            Box::new(move |platform: P| {
                Box::pin(async move {
                    if let Some(player) = platform.player(&player) {
                        platform.show_dialog(&player, &dialog).await;
                    }
                })
            }),
        );
    }

    /// Call when a player clicks a dialog button. True if the button was one of this
    /// game mode's. What it does happens a tick later.
    pub fn dialog_click<P: Platform>(self: &Arc<Self>, platform: &P, player: &PlayerId, id: &str) -> bool {
        let Some(rest) = id.strip_prefix(ID).and_then(|rest| rest.strip_prefix(&format!("{}/", self.game_mode.name().to_lowercase()))) else {
            return false;
        };
        let mut parts = rest.split('/').map(str::parse::<u64>);
        let (Some(Ok(number)), Some(Ok(button))) = (parts.next(), parts.next()) else { return true };
        // Only the dialog last shown counts, and only once.
        let action = {
            let mut dialogs = self.dialogs.lock().unwrap();
            match dialogs.0.get(player) {
                Some((shown, _)) if *shown == number => dialogs.0.remove(player).and_then(|(_, actions)| actions.into_iter().nth(button as usize)),
                _ => None,
            }
        };
        let Some(action) = action else { return true };
        let (this, player) = (self.clone(), player.clone());
        platform.run_later(
            1,
            Box::new(move |platform: P| {
                Box::pin(async move {
                    let Some(player) = platform.player(&player) else { return };
                    match action {
                        DialogAction::Run { root, words, twice } => {
                            let words: Vec<&str> = words.iter().map(String::as_str).collect();
                            // Confirmed already: as if this were the command typed again.
                            let line = format!("{} {}", this.root_label(root), words.join(" "));
                            if twice {
                                let waiting = crate::commands::Pending { command: line.clone(), expires_ms: platform.now_ms() + 1000 };
                                this.pending.lock().unwrap().insert(player.id(), waiting);
                            }
                            this.command(&platform, &player, root, &words).await;
                            if twice {
                                // A command that did not ask leaves it behind.
                                let mut pending = this.pending.lock().unwrap();
                                if pending.get(&player.id()).is_some_and(|p| p.command == line) {
                                    pending.remove(&player.id());
                                }
                            }
                        }
                        DialogAction::Cancel => {
                            this.pending.lock().unwrap().remove(&player.id());
                            this.tell(&player, "commands.confirmation.request-cancelled", &[]);
                        }
                        DialogAction::Home(home) => this.go_home(&platform, &player, &home),
                    }
                })
            }),
        );
        true
    }

    /// True if this kind of dialog is turned on and the player can be shown one.
    pub(crate) fn uses_dialog<U: PlayerHandle>(&self, user: &U, on: impl Fn(&DialogSettings) -> bool) -> bool {
        user.is_player() && on(&self.game_mode.settings().dialogs) && user.supports_dialogs()
    }
}
