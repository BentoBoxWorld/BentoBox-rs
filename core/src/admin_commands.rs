//! The admin commands that came after the first set: homes, ranges, team sizes,
//! registering islands, and the protection switch and reporting.

use std::sync::Arc;

use crate::BentoBox;
use crate::addons::AddonSet;
use crate::commands::{CommandCall, Fail, RangeChange};
use crate::gamemode::GameMode;
use crate::island::Island;
use crate::platform::{Platform, PlayerHandle};
use crate::ranks::RanksManager;
use crate::types::{BlockPos, PlayerId};

impl<G: GameMode> BentoBox<G> {
    /// The most homes an island may have: the default home and the named ones.
    pub fn max_homes(&self, island: &Island) -> usize {
        island.max_homes.unwrap_or(self.game_mode.settings().max_homes).max(1)
    }

    /// The largest team an island may have, the owner included.
    pub fn max_team_size(&self, island: &Island) -> usize {
        island.max_team_size.unwrap_or(self.game_mode.settings().max_team_size)
    }

    pub(crate) fn number(text: &str) -> Result<usize, Fail> {
        text.parse().map_err(|_| Fail::key("general.errors.must-be-positive-number", &[("number", text)]))
    }

    fn xyz(pos: BlockPos) -> String {
        format!("{},{},{}", pos.x, pos.y, pos.z)
    }

    /// `tpuser <teleporting player> <island's player> [home]`
    pub(crate) fn admin_teleport_user<P: Platform, U: PlayerHandle>(self: &Arc<Self>, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        let [who, owner, home @ ..] = call.args else { return Err(Fail::Usage) };
        self.id_of(who)?;
        let Some(player) = call.platform.player_by_name(who) else {
            return Err(Fail::key("general.errors.offline-player", &[]));
        };
        let island = self.island_of_named(owner)?;
        let home = home.join(" ");
        if !home.is_empty() && !island.homes.contains_key(&home) {
            return Err(Fail::key("commands.island.go.unknown-home", &[]));
        }
        self.send_to_island(call.platform, &player, island, &home);
        self.tell(call.user, "general.success", &[]);
        Ok(())
    }

    /// `setmaxhomes <player> <number>`, or `setmaxhomes <number>` for the island the
    /// sender is on.
    pub(crate) fn admin_max_homes<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        let (mut island, number) = match call.args {
            [number] => (
                self.island_named_or_here(&CommandCall {
                    platform: call.platform,
                    user: call.user,
                    line: call.line.clone(),
                    args: &[],
                    skips_cooldowns: call.skips_cooldowns,
                })?,
                number,
            ),
            [name, number] => (self.island_of_named(name)?, number),
            _ => return Err(Fail::Usage),
        };
        let max = Self::number(number)?;
        if max < 1 {
            return Err(Fail::key("general.errors.must-be-positive-number", &[("number", number)]));
        }
        island.max_homes = Some(max);
        let name = self.owner_name(&island);
        self.save_island(island)?;
        self.tell(call.user, "commands.admin.maxhomes.max-homes-set", &[("name", &name), ("number", &max.to_string())]);
        Ok(())
    }

    /// `resethome <player>`: the default home goes back to where the island starts.
    pub(crate) fn admin_reset_home<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        let [name] = call.args else { return Err(Fail::Usage) };
        let mut island = self.island_of_named(name)?;
        island.remove_home("");
        self.save_island(island)?;
        self.tell(call.user, "commands.admin.resethome.cleared", &[("name", name)]);
        self.tell(call.user, "general.success", &[]);
        Ok(())
    }

    /// `deletehomes <player>`: every named home goes. Asks first.
    pub(crate) fn admin_delete_homes<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        let [name] = call.args else { return Err(Fail::Usage) };
        let mut island = self.island_of_named(name)?;
        self.ask_confirmation(&call, Some("commands.admin.deletehomes.warning"))?;
        island.homes.retain(|home, _| home.is_empty());
        island.home_worlds.retain(|home, _| home.is_empty());
        self.save_island(island)?;
        self.tell(call.user, "general.success", &[]);
        Ok(())
    }

    /// `range set|add|remove <player> <blocks>` and `range reset <player>`.
    pub(crate) fn admin_range<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>, change: RangeChange) -> Result<(), Fail> {
        let (name, amount) = match (change, call.args) {
            (RangeChange::Reset, [name]) => (name, 0),
            (RangeChange::Reset, _) => return Err(Fail::Usage),
            (_, [name, amount]) => (name, i32::try_from(Self::number(amount)?).unwrap_or(i32::MAX)),
            _ => return Err(Fail::Usage),
        };
        let mut island = self.island_of_named(name)?;
        let range = match change {
            RangeChange::Set => amount,
            RangeChange::Reset => self.game_mode.settings().protection_range,
            RangeChange::Add => island.protection_range.saturating_add(amount),
            RangeChange::Remove => island.protection_range.saturating_sub(amount),
        };
        let invalid = |key: &str, number: i32| Err(Fail::key(&format!("commands.admin.range.invalid-value.{key}"), &[("number", &number.to_string())]));
        if range < 1 {
            return invalid("too-low", range);
        }
        if range > island.range {
            return invalid("too-high", island.range);
        }
        if range == island.protection_range && change != RangeChange::Reset {
            return invalid("same-as-before", range);
        }
        island.protection_range = range;
        self.save_island(island)?;
        let (key, total, number) = match change {
            RangeChange::Set => ("set", String::new(), range),
            RangeChange::Reset => ("reset", String::new(), range),
            RangeChange::Add => ("add", range.to_string(), amount),
            RangeChange::Remove => ("remove", range.to_string(), amount),
        };
        self.tell(call.user, &format!("commands.admin.range.{key}.success"), &[("name", name), ("number", &number.to_string()), ("total", &total)]);
        Ok(())
    }

    /// `team maxsize <player> <size>`: 0 goes back to the world's setting.
    pub(crate) fn admin_team_max_size<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        let [name, size] = call.args else { return Err(Fail::Usage) };
        let mut island = self.island_of_named(name)?;
        let size = Self::number(size)?;
        island.max_team_size = (size > 0).then_some(size);
        let now = self.max_team_size(&island);
        self.save_island(island)?;
        let key = if size > 0 { "success" } else { "reset" };
        self.tell(call.user, &format!("commands.admin.team.maxsize.{key}"), &[("name", name), ("number", &now.to_string())]);
        Ok(())
    }

    /// `team disbandall`: every island loses its members and sub-owners. Owners, trusted
    /// and coop players stay. Asks first.
    pub(crate) fn admin_team_disband_all<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        if !call.args.is_empty() {
            return Err(Fail::Usage);
        }
        self.ask_confirmation(&call, Some("commands.admin.team.disbandall.confirmation"))?;
        let mode = self.game_mode.name();
        let islands: Vec<Island> = self.islands.lock().unwrap().all().filter(|island| island.game_mode == mode).cloned().collect();
        let (mut removed, mut changed) = (0, 0);
        for mut island in islands {
            let leaving: Vec<PlayerId> = island.team().filter(|member| island.owner.as_ref() != Some(*member)).cloned().collect();
            if leaving.is_empty() {
                continue;
            }
            for member in &leaving {
                island.members.remove(member);
            }
            self.save_island(island.clone())?;
            for member in &leaving {
                self.addons.on_team_left(self, &island, member);
            }
            removed += leaving.len();
            changed += 1;
        }
        self.tell(call.user, "commands.admin.team.disbandall.success", &[("number", &removed.to_string()), ("islands", &changed.to_string())]);
        Ok(())
    }

    /// `switch`: turns the sender's bypass of protection off, and on again.
    pub(crate) fn admin_switch<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        if !call.args.is_empty() {
            return Err(Fail::Usage);
        }
        let id = call.user.id();
        let mut no_bypass = self.no_bypass.lock().unwrap();
        let key = if no_bypass.remove(&id) {
            "adding"
        } else {
            no_bypass.insert(id);
            "removing"
        };
        drop(no_bypass);
        self.tell(call.user, &format!("commands.admin.switch.{key}"), &[]);
        self.tell(call.user, "general.success", &[]);
        Ok(())
    }

    /// `why <player>`: turns reports of that player's protection checks on and off.
    pub(crate) fn admin_why<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        let [name] = call.args else { return Err(Fail::Usage) };
        let id = self.id_of(name)?;
        if call.platform.player(&id).is_none() {
            return Err(Fail::key("general.errors.offline-player", &[]));
        }
        let mut why = self.why.lock().unwrap();
        let key = if why.remove(&id) {
            "turning-off"
        } else {
            why.insert(id);
            "turning-on"
        };
        drop(why);
        self.tell(call.user, &format!("commands.admin.why.{key}"), &[("name", name)]);
        Ok(())
    }

    /// `unregister <owner>`: the island keeps its blocks and loses its owner and team.
    pub(crate) fn admin_unregister<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        let [name] = call.args else { return Err(Fail::Usage) };
        let target = self.id_of(name)?;
        let mut island = self.island_of_named(name)?;
        if island.owner.as_ref() != Some(&target) {
            return Err(Fail::key("commands.admin.team.disband.use-disband-owner", &[("owner", &self.owner_name(&island))]));
        }
        self.ask_confirmation(&call, None)?;
        island.owner = None;
        island.members.retain(|_, rank| *rank < RanksManager::MEMBER_RANK);
        let at = Self::xyz(island.center);
        self.save_island(island)?;
        self.tell(call.user, "commands.admin.unregister.unregistered-island", &[("name", name), ("xyz", &at)]);
        Ok(())
    }

    /// `register <player>`: gives the ownerless island the sender stands on to a player.
    pub(crate) fn admin_register<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        let [name] = call.args else { return Err(Fail::Usage) };
        let target = self.id_of(name)?;
        if self.island_of(&target).is_some() {
            return Err(Fail::key("general.errors.player-has-island", &[]));
        }
        let at = call.user.position();
        let here = BlockPos::new(at[0].floor() as i32, at[1].floor() as i32, at[2].floor() as i32);
        let Some(mut island) = self.island_at(&call.user.world(), here) else {
            return Err(Fail::key("commands.admin.setspawn.no-island-here", &[]));
        };
        if island.owner.is_some() {
            return Err(Fail::key("commands.admin.register.already-owned", &[]));
        }
        island.owner = Some(target.clone());
        island.spawn = false;
        island.members.insert(target, RanksManager::OWNER_RANK);
        let at = Self::xyz(island.center);
        self.save_island(island)?;
        self.tell(call.user, "commands.admin.register.registered-island", &[("name", name), ("xyz", &at)]);
        Ok(())
    }
}
