//! What is counted for each player: how often they have reset their island and how
//! often they have died in the game world, with the admin commands that change them.

use crate::BentoBox;
use crate::addons::AddonSet;
use crate::commands::{CommandCall, Counter, Fail, PLAYERS, PlayerRecord, RangeChange};
use crate::gamemode::GameMode;
use crate::platform::{Platform, PlayerHandle};
use crate::storage;
use crate::types::{BlockPos, PlayerId};

impl<G: GameMode> BentoBox<G> {
    /// Changes what is kept about a player seen before, and saves it if it changed.
    pub(crate) fn change_player(&self, player: &PlayerId, change: impl FnOnce(&mut PlayerRecord)) {
        let mut players = self.players.lock().unwrap();
        let Some(record) = players.get_mut(player) else { return };
        let before = (record.resets, record.deaths, record.last_seen, record.logout_location, record.pending_reset);
        change(record);
        if before != (record.resets, record.deaths, record.last_seen, record.logout_location, record.pending_reset) {
            let _ = storage::save(&*self.storage, PLAYERS, &player.0, record);
        }
    }

    /// How many times a player has reset their island.
    pub fn resets(&self, player: &PlayerId) -> u32 {
        self.players.lock().unwrap().get(player).map_or(0, |record| record.resets)
    }

    /// How many times a player has died in the game world, up to the most that is counted.
    pub fn deaths(&self, player: &PlayerId) -> u32 {
        self.players.lock().unwrap().get(player).map_or(0, |record| record.deaths)
    }

    /// How many resets a player has left, or `None` where there is no limit.
    pub fn resets_left(&self, player: &PlayerId) -> Option<u32> {
        let limit = u32::try_from(self.game_mode.settings().reset_limit).ok()?;
        Some(limit.saturating_sub(self.resets(player)))
    }

    /// Tells a player how many resets they have left, where there is a limit.
    pub(crate) fn tell_resets_left<U: PlayerHandle>(&self, user: &U) {
        match self.resets_left(&user.id()) {
            None => {}
            Some(0) => self.tell(user, "commands.island.reset.none-left", &[]),
            Some(left) => self.tell(user, "commands.island.reset.resets-left", &[("number", &left.to_string())]),
        }
    }

    /// Fails if the player has no resets left, and otherwise tells them how many they have.
    pub(crate) fn check_resets_left<U: PlayerHandle>(&self, user: &U) -> Result<(), Fail> {
        if self.resets_left(&user.id()) == Some(0) {
            return Err(Fail::key("commands.island.reset.none-left", &[]));
        }
        // Once: the command is typed again to confirm.
        if !self.pending.lock().unwrap().contains_key(&user.id()) {
            self.tell_resets_left(user);
        }
        Ok(())
    }

    /// A player who was last here before an admin reset everyone's resets starts again.
    pub(crate) fn forget_resets_before_epoch(&self, player: &PlayerId) {
        let epoch = self.world_flags.read().unwrap().reset_epoch;
        self.change_player(player, |record| {
            if record.last_seen < epoch {
                record.resets = 0;
            }
        });
    }

    /// Call when a player dies. Deaths in the game world are counted, up to the most the
    /// settings allow.
    pub fn count_death(&self, world: &str, player: &PlayerId) {
        let settings = self.game_mode.settings();
        if settings.has_world(world) && settings.deaths_counted {
            self.change_player(player, |record| record.deaths = (record.deaths + 1).min(settings.deaths_max.max(record.deaths)));
        }
    }

    /// Call when a player dies, with where they died: counts the death as
    /// [`count_death`](Self::count_death) does and tells the addons of it.
    pub fn count_death_at(&self, world: &str, at: [f64; 3], player: &PlayerId) {
        self.count_death(world, player);
        let settings = self.game_mode.settings();
        if settings.has_world(world) && settings.deaths_counted {
            let pos = BlockPos::new(at[0].floor() as i32, at[1].floor() as i32, at[2].floor() as i32);
            self.addons.on_player_death(self, world, pos, player);
        }
    }

    /// `resets` and `deaths`, each with `set <player> <number>`, `reset <player>`,
    /// `add <player> <number>` and `remove <player> <number>`. `resets reset @a` puts
    /// everyone's resets back to none.
    pub(crate) fn admin_count<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>, counter: Counter, change: RangeChange) -> Result<(), Fail> {
        let group = if counter == Counter::Resets { "resets" } else { "deaths" };
        let (name, amount) = match (change, call.args) {
            (RangeChange::Reset, [name]) => (*name, 0),
            (RangeChange::Set | RangeChange::Add | RangeChange::Remove, [name, amount]) => (*name, u32::try_from(Self::number(amount)?).unwrap_or(u32::MAX)),
            _ => return Err(Fail::Usage),
        };
        if (counter, change, name) == (Counter::Resets, RangeChange::Reset, "@a") {
            return self.reset_everyones_resets(&call);
        }
        let target = self.id_of(name)?;
        self.change_player(&target, |record| {
            let count = if counter == Counter::Resets { &mut record.resets } else { &mut record.deaths };
            *count = match change {
                RangeChange::Set | RangeChange::Reset => amount,
                RangeChange::Add => count.saturating_add(amount),
                RangeChange::Remove => count.saturating_sub(amount),
            };
        });
        if counter == Counter::Deaths {
            self.addons.on_deaths_changed(self, &target, change, amount);
        }
        let total = if counter == Counter::Resets { self.resets(&target) } else { self.deaths(&target) };
        let action = match change {
            RangeChange::Set => "set",
            RangeChange::Reset => "reset",
            RangeChange::Add => "add",
            RangeChange::Remove => "remove",
        };
        let vars = [("name", name), ("number", &amount.to_string()), ("total", &total.to_string())];
        self.tell(call.user, &format!("commands.admin.{group}.{action}.success"), &vars);
        Ok(())
    }

    /// Everyone starts again from no resets: those online now, and the rest when they
    /// next join.
    fn reset_everyones_resets<P: Platform, U: PlayerHandle>(&self, call: &CommandCall<'_, P, U>) -> Result<(), Fail> {
        self.ask_confirmation(call, None)?;
        let now = call.platform.now_ms();
        let saved = self.change_world_flags(|flags| flags.reset_epoch = now);
        saved.map_err(|error| Fail::key("general.errors.general", &[("error", &error.to_string())]))?;
        for player in call.platform.online_players() {
            self.change_player(&player.id(), |record| record.resets = 0);
        }
        self.tell(call.user, "commands.admin.resets.reset.success-everyone", &[]);
        Ok(())
    }
}
