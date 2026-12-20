//! Command cool downs and the stand-still delay before a teleport, as in Java BentoBox.
//!
//! A cool down belongs to a command and is kept for an id, with or without a target, the
//! three ways Java's `CompositeCommand.setCooldown` is used: for a player (`reset`), and
//! for an island and a player (`invite`, `coop`, `trust`, `ban`). One command often sets
//! the cool down of another: leaving a team sets the island's `invite` cool down for the
//! leaver. Cool downs are kept in memory only and are gone after a restart.
//!
//! The delay is Java's `DelayedTeleportCommand`: the player is told to stand still, and
//! the teleport is called off if they have moved to another block before the time is up.

use std::collections::HashMap;
use std::sync::Arc;

use crate::BentoBox;
use crate::commands::Fail;
use crate::gamemode::GameMode;
use crate::platform::{Platform, PlayerHandle, Task};
use crate::types::PlayerId;

/// Ticks between looks at a waiting player to see whether they have moved.
const WATCH_TICKS: u64 = 5;
const TICKS_PER_SECOND: u64 = 20;

/// When each cool down ends, in milliseconds, by command, id and target.
#[derive(Default)]
pub struct Cooldowns {
    until: HashMap<(String, String, Option<String>), u64>,
}

/// A player standing still for a teleport.
pub(crate) struct Waiting {
    /// Tells this wait from one that replaced it.
    number: u64,
    world: String,
    block: [i32; 3],
}

fn block_of(position: [f64; 3]) -> [i32; 3] {
    position.map(|v| v.floor() as i32)
}

impl<G: GameMode> BentoBox<G> {
    /// Starts a cool down of `seconds` on `command` for `id`, and for `target` if the
    /// cool down is about one player. `id` is a player's or an island's id.
    pub fn set_cooldown(&self, now_ms: u64, command: &str, id: &str, target: Option<&str>, seconds: u64) {
        if seconds == 0 {
            return;
        }
        let key = (command.to_string(), id.to_string(), target.map(str::to_string));
        self.cooldowns.lock().unwrap().until.insert(key, now_ms + seconds * 1000);
    }

    /// The seconds left of a cool down, rounded up, if it is still running.
    pub fn cooldown_left(&self, now_ms: u64, command: &str, id: &str, target: Option<&str>) -> Option<u64> {
        let key = (command.to_string(), id.to_string(), target.map(str::to_string));
        let mut cooldowns = self.cooldowns.lock().unwrap();
        match cooldowns.until.get(&key).map(|until| until.saturating_sub(now_ms)) {
            Some(0) => {
                cooldowns.until.remove(&key);
                None
            }
            Some(left) => Some(left.div_ceil(1000)),
            None => None,
        }
    }

    /// Ends a cool down early.
    pub fn clear_cooldown(&self, command: &str, id: &str, target: Option<&str>) {
        self.cooldowns.lock().unwrap().until.remove(&(command.to_string(), id.to_string(), target.map(str::to_string)));
    }

    /// Refuses with Java BentoBox's "You must wait" if the cool down is still running.
    /// `skips` is true for those who do not wait: see [`BentoBox::skips_cooldowns`] and
    /// `CommandCall::skips_cooldowns`.
    pub fn check_cooldown(&self, skips: bool, now_ms: u64, command: &str, id: &str, target: Option<&str>) -> Result<(), Fail> {
        match self.cooldown_left(now_ms, command, id, target).filter(|_| !skips) {
            Some(left) => Err(Fail::key("general.errors.you-must-wait", &[("number", &left.to_string())])),
            None => Ok(()),
        }
    }

    /// Runs a teleport after the stand-still delay, or on the next tick when there is no
    /// delay to wait out: `delay-time` is 0, or the player is an operator or holds
    /// `mod.bypasscooldowns` or `mod.bypassdelays`. A second request while one is waiting
    /// replaces it. The teleport is called off if the player moves to another block,
    /// changes world or leaves.
    pub fn delay_teleport<P: Platform, U: PlayerHandle>(self: &Arc<Self>, platform: &P, player: &U, teleport: Task<P>) {
        let (this, id) = (self.clone(), player.id());
        platform.run_later(
            1,
            Box::new(move |platform: P| {
                Box::pin(async move {
                    let Some(player) = platform.player(&id) else { return };
                    let seconds = this.game_mode.settings().delay_time;
                    if seconds == 0 || this.skips_cooldowns(&player).await || player.has_permission(&this.permission_node("mod.bypassdelays")).await {
                        teleport(platform).await;
                        return;
                    }
                    let number = {
                        let mut waiting = this.waiting.lock().unwrap();
                        waiting.1 += 1;
                        let number = waiting.1;
                        let wait = Waiting { number, world: player.world(), block: block_of(player.position()) };
                        if waiting.0.insert(id.clone(), wait).is_some() {
                            this.tell(&player, "commands.delay.previous-command-cancelled", &[]);
                        }
                        number
                    };
                    this.tell(&player, "commands.delay.stand-still", &[("seconds", &seconds.to_string())]);
                    this.watch_waiting(&platform, id, number, seconds * TICKS_PER_SECOND, teleport);
                })
            }),
        );
    }

    /// Looks at a waiting player every few ticks until `ticks_left` have passed.
    fn watch_waiting<P: Platform>(self: &Arc<Self>, platform: &P, id: PlayerId, number: u64, ticks_left: u64, teleport: Task<P>) {
        let this = self.clone();
        let step = WATCH_TICKS.min(ticks_left);
        platform.run_later(
            step,
            Box::new(move |platform: P| {
                Box::pin(async move {
                    let still = |waiting: &Waiting| waiting.number == number;
                    let player = platform.player(&id);
                    // Whether this wait is still the player's, and whether they stood still.
                    let stood = {
                        let mut waiting = this.waiting.lock().unwrap();
                        if !waiting.0.get(&id).is_some_and(still) {
                            return;
                        }
                        let stood = player.as_ref().map(|player| {
                            let wait = &waiting.0[&id];
                            wait.world == player.world() && wait.block == block_of(player.position())
                        });
                        if stood != Some(true) || ticks_left <= step {
                            waiting.0.remove(&id);
                        }
                        stood
                    };
                    match (stood, player) {
                        (Some(true), _) if ticks_left <= step => teleport(platform).await,
                        (Some(true), _) => this.watch_waiting(&platform, id, number, ticks_left - step, teleport),
                        (Some(false), Some(player)) => this.tell(&player, "commands.delay.moved-so-command-cancelled", &[]),
                        // The player left.
                        _ => {}
                    }
                })
            }),
        );
    }

    /// Calls off a player's delayed teleport without a word, as when they leave.
    pub(crate) fn stop_waiting(&self, player: &PlayerId) {
        self.waiting.lock().unwrap().0.remove(player);
    }

    /// True if the game mode makes players stand still before a teleport. Those who
    /// bypass the delay are found out when the teleport is asked for.
    pub fn delays_teleports(&self) -> bool {
        self.game_mode.settings().delay_time > 0
    }
}
