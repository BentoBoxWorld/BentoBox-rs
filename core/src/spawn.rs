//! The spawn island: an island with no owner that players go to with the spawn command,
//! and the spawn point an admin can give any island.

use std::sync::Arc;

use crate::BentoBox;
use crate::commands::{CommandCall, Fail};
use crate::gamemode::GameMode;
use crate::island::Island;
use crate::platform::{Platform, PlayerHandle};
use crate::types::{BlockPos, Environment};

impl<G: GameMode> BentoBox<G> {
    /// Where a player arrives on an island in one of its worlds when no home says
    /// otherwise: the spawn point its blueprint or an admin set, or the game mode's.
    pub fn arrival_point(&self, island: &Island, environment: Environment) -> [f64; 3] {
        let c = island.center;
        island.spawn_points.get(environment.id()).copied().unwrap_or_else(|| match environment {
            Environment::Normal => self.game_mode.spawn_point(island),
            _ => [f64::from(c.x) + 0.5, f64::from(c.y) + 1.0, f64::from(c.z) + 0.5],
        })
    }

    /// The world's spawn island, if an admin has made one.
    pub fn spawn_island(&self) -> Option<Island> {
        let islands = self.islands.lock().unwrap();
        islands.all().find(|island| island.spawn && island.game_mode == self.game_mode.name()).cloned()
    }

    fn island_under<U: PlayerHandle>(&self, user: &U) -> Option<Island> {
        let at = user.position();
        self.island_at(&user.world(), BlockPos::new(at[0].floor() as i32, at[1].floor() as i32, at[2].floor() as i32))
    }

    /// `spawn`: goes to the spawn island.
    pub(crate) fn spawn<P: Platform, U: PlayerHandle>(self: &Arc<Self>, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        if !call.args.is_empty() {
            return Err(Fail::Usage);
        }
        let spawn = self.spawn_island().ok_or_else(|| Fail::key("commands.island.spawn.no-spawn", &[]))?;
        if self.delays_teleports() {
            let (this, id) = (self.clone(), call.user.id());
            let go = move |platform: P| -> std::pin::Pin<Box<dyn std::future::Future<Output = ()>>> {
                Box::pin(async move {
                    if let Some(player) = platform.player(&id) {
                        this.tell(&player, "commands.island.spawn.teleporting", &[]);
                        this.send_to_island(&platform, &player, spawn, "");
                    }
                })
            };
            self.delay_teleport(call.platform, call.user, Box::new(go));
            return Ok(());
        }
        self.tell(call.user, "commands.island.spawn.teleporting", &[]);
        self.send_to_island(call.platform, call.user, spawn, "");
        Ok(())
    }

    /// `setspawn`: makes the island the sender stands on the world's spawn. Its owner and
    /// team lose it, it is protected right up to its edges, and players arrive where the
    /// sender stands.
    pub(crate) fn admin_set_spawn<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        if !call.args.is_empty() {
            return Err(Fail::Usage);
        }
        let mut island = self.island_under(call.user).ok_or_else(|| Fail::key("commands.admin.setspawn.no-island-here", &[]))?;
        let asked = self.pending.lock().unwrap().contains_key(&call.user.id());
        if island.spawn && !asked {
            // A warning only: the place players arrive may be what is changing.
            self.tell(call.user, "commands.admin.setspawn.already-spawn", &[]);
        }
        self.ask_confirmation(&call, Some("commands.admin.setspawn.confirmation"))?;
        // There is one spawn.
        if let Some(mut other) = self.spawn_island().filter(|other| other.unique_id != island.unique_id) {
            other.spawn = false;
            self.save_island(other)?;
        }
        island.owner = None;
        island.members.clear();
        island.spawn = true;
        island.spawn_points.insert(Environment::Normal.id().to_string(), call.user.position());
        island.protection_range = island.range;
        self.save_island(island)?;
        self.tell(call.user, "commands.admin.setspawn.success", &[]);
        Ok(())
    }

    /// `setspawnpoint`: players with no home to go to on the island the sender stands on
    /// arrive where the sender stands.
    pub(crate) fn admin_set_spawn_point<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        if !call.args.is_empty() {
            return Err(Fail::Usage);
        }
        let mut island = self.island_under(call.user).ok_or_else(|| Fail::key("commands.admin.setspawnpoint.no-island-here", &[]))?;
        self.ask_confirmation(&call, Some("commands.admin.setspawnpoint.confirmation"))?;
        let environment = self.game_mode.settings().environment_of(&call.user.world()).unwrap_or(Environment::Normal);
        island.spawn_points.insert(environment.id().to_string(), call.user.position());
        self.save_island(island.clone())?;
        self.tell(call.user, "commands.admin.setspawnpoint.success", &[]);
        if !island.spawn {
            for player in self.players_on(call.platform, &island) {
                self.tell(&player, "commands.admin.setspawnpoint.island-spawnpoint-changed", &[("user", &call.user.name())]);
            }
        }
        Ok(())
    }
}
