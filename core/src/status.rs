//! Island status: a bar across the top of the screen, and a line above the hotbar, that a
//! game mode keeps up to date for the players on an island.
//!
//! The game mode says what to show in [`GameMode::island_status`]. The framework shows the
//! bar to everyone on the island every couple of seconds and whenever
//! [`BentoBox::show_status`] is called, and takes it away from players who leave. A player
//! can turn either off for themselves: see [`HIDE_BAR`] and [`HIDE_ACTION_BAR`].

use crate::bentobox::BentoBox;
use crate::gamemode::GameMode;
use crate::island::Island;
use crate::platform::{Platform, PlayerHandle};
use crate::types::{BlockPos, PlayerId};

/// What to show the players on an island.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct IslandStatus {
    pub bar: Option<StatusBar>,
    /// A line above the hotbar, as MiniMessage, for the player who just did something.
    pub action_bar: Option<String>,
}

/// A bar across the top of the screen.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StatusBar {
    /// The title, as MiniMessage.
    pub title: String,
    /// How full it is, 0 to 1.
    pub progress: f32,
    /// RED, WHITE, PINK, BLUE, GREEN, YELLOW or PURPLE.
    pub color: String,
    /// SOLID, SEGMENTED_6, SEGMENTED_10, SEGMENTED_12 or SEGMENTED_20.
    pub style: String,
}

/// Player settings (see [`BentoBox::player_meta`]) that are `true` for players who do not
/// want to see the status bar or the action bar line.
pub const HIDE_BAR: &str = "hide-status-bar";
pub const HIDE_ACTION_BAR: &str = "hide-status-action-bar";

fn bar_key(island_id: &str) -> String {
    format!("status:{island_id}")
}

impl<G: GameMode> BentoBox<G> {
    /// The players standing on an island.
    pub fn players_on<P: Platform>(&self, platform: &P, island: &Island) -> Vec<P::Player> {
        let on_island = |p: &P::Player| {
            let at = p.position();
            p.world() == island.world && island.on_island(at[0].floor() as i32, at[2].floor() as i32)
        };
        platform.online_players().into_iter().filter(on_island).collect()
    }

    /// Shows an island's status to the players on it now. `actor` is the player who just
    /// did something there, if anyone: they get the action bar line too.
    pub async fn show_status<P: Platform>(&self, platform: &P, island: &Island, actor: Option<&PlayerId>) {
        let players = self.players_on(platform, island);
        let key = bar_key(&island.unique_id);
        let actor = actor.and_then(|id| players.iter().find(|p| p.id() == *id));
        let Some(language) = actor.or(players.first()).map(PlayerHandle::locale) else {
            if self.status_bars.lock().unwrap().remove(&island.unique_id) {
                platform.remove_bar(&key).await;
            }
            return;
        };
        let status = self.game_mode.island_status(self, island, &language);
        let hidden = |player: &P::Player, setting: &str| self.player_meta(&player.id(), setting).as_deref() == Some("true");
        match status.bar {
            Some(bar) => {
                let viewers: Vec<PlayerId> = players.iter().filter(|p| !hidden(p, HIDE_BAR)).map(PlayerHandle::id).collect();
                self.status_bars.lock().unwrap().insert(island.unique_id.clone());
                platform.show_bar(&key, &bar.title, bar.progress.clamp(0.0, 1.0), &bar.color, &bar.style, &viewers).await;
            }
            None => {
                if self.status_bars.lock().unwrap().remove(&island.unique_id) {
                    platform.remove_bar(&key).await;
                }
            }
        }
        if let (Some(line), Some(actor)) = (status.action_bar, actor)
            && !hidden(actor, HIDE_ACTION_BAR)
        {
            actor.send_action_bar(&line);
        }
    }

    /// [`show_status`](Self::show_status) for the island at a place, if there is one.
    pub async fn show_status_at<P: Platform>(&self, platform: &P, world: &str, pos: BlockPos, actor: Option<&PlayerId>) {
        if let Some(island) = self.island_at(world, pos) {
            self.show_status(platform, &island, actor).await;
        }
    }

    /// Takes the bars away from islands nobody is on any more. `occupied` are the ids of
    /// the islands that have players.
    pub(crate) async fn clear_status_bars<P: Platform>(&self, platform: &P, occupied: &std::collections::HashSet<String>) {
        let empty: Vec<String> = self.status_bars.lock().unwrap().iter().filter(|id| !occupied.contains(*id)).cloned().collect();
        for id in empty {
            self.status_bars.lock().unwrap().remove(&id);
            platform.remove_bar(&bar_key(&id)).await;
        }
    }
}
