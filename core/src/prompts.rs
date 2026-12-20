//! Prompts: a question a player answers by typing in chat, as Java BentoBox asks for a
//! name or a number. The answer is taken out of chat. Typing the cancel word, or not
//! answering for a while, cancels.

use std::sync::Arc;

use crate::bentobox::BentoBox;
use crate::commands::Root;
use crate::gamemode::GameMode;
use crate::panels::{Click, Panel};
use crate::platform::{Platform, PlayerHandle};
use crate::types::PlayerId;

/// How long a player has to answer.
pub const PROMPT_SECONDS: u64 = 60;

/// What is done with the answer.
#[derive(Clone, Debug, PartialEq)]
pub enum PromptAction {
    /// Runs a command as the player with the answer's words after `words`.
    Command { root: Root, words: Vec<String> },
    /// Gives a home of the player's island the answer as its new name.
    RenameHome { old: String },
    /// Gives the answer to a panel's maker, as a click on that panel with the id
    /// `answer:<answer>`.
    Panel { name: String, context: String },
}

pub(crate) struct Prompt {
    action: PromptAction,
    expires_ms: u64,
}

impl<G: GameMode> BentoBox<G> {
    /// Asks a player a question, shown from the locale key `question`, and waits for the
    /// answer in chat.
    pub fn ask<P: Platform, U: PlayerHandle>(&self, platform: &P, user: &U, question: &str, action: PromptAction) {
        let expires_ms = platform.now_ms() + PROMPT_SECONDS * 1000;
        self.prompts.lock().unwrap().insert(user.id(), Prompt { action, expires_ms });
        self.tell(user, question, &[]);
        let cancel = self.tr(&user.locale(), "prompts.chat.cancel-word", &[]);
        self.tell(user, "prompts.chat.instructions", &[("cancel", &cancel)]);
    }

    /// Call when a player says something in chat. True if it was the answer to a prompt,
    /// in which case nobody else should see it. What the answer does happens a tick
    /// later.
    pub fn chat<P: Platform>(self: &Arc<Self>, platform: &P, player: &PlayerId, message: &str) -> bool {
        let Some(prompt) = self.prompts.lock().unwrap().remove(player) else { return false };
        if platform.now_ms() > prompt.expires_ms {
            return false;
        }
        let (this, player, answer) = (self.clone(), player.clone(), message.trim().to_string());
        platform.run_later(
            1,
            Box::new(move |platform: P| {
                Box::pin(async move {
                    let Some(player) = platform.player(&player) else { return };
                    if answer.eq_ignore_ascii_case(&this.tr(&player.locale(), "prompts.chat.cancel-word", &[])) {
                        return this.tell(&player, "commands.confirmation.request-cancelled", &[]);
                    }
                    if answer.is_empty() {
                        return this.tell(&player, "prompts.errors.empty", &[]);
                    }
                    match prompt.action {
                        PromptAction::Command { root, words } => {
                            let words: Vec<&str> = words.iter().map(String::as_str).chain(answer.split_whitespace()).collect();
                            this.command(&platform, &player, root, &words).await;
                        }
                        PromptAction::RenameHome { old } => this.rename_home(&player, &old, &answer),
                        PromptAction::Panel { name, context } => {
                            let panel = Panel { name, context, ..Panel::default() };
                            this.clicked(&platform, &player, &panel, &format!("answer:{answer}"), Click::Other).await;
                        }
                    }
                })
            }),
        );
        true
    }
}
