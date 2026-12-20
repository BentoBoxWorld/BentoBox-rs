//! Reading files again while the server runs: the `reload` admin command.

use std::ops::Deref;
use std::sync::{Arc, RwLock};

use crate::BentoBox;
use crate::addons::AddonSet;
use crate::commands::{CommandCall, Fail};
use crate::gamemode::GameMode;
use crate::platform::{Platform, PlayerHandle};

/// Something read from files that can be read again while it is in use, such as a
/// config. Reading it is as cheap as reading a plain field, and a reference to it stays
/// good after a reload.
///
/// The price is that a value that has been replaced is never freed. Use it for things
/// that are small and reloaded by hand, not for anything that changes as the game runs.
pub struct Reloadable<T: 'static>(RwLock<&'static T>);

impl<T> Reloadable<T> {
    pub fn new(value: T) -> Self {
        Self(RwLock::new(Box::leak(Box::new(value))))
    }

    /// Puts a new value in place of the old one.
    pub fn set(&self, value: T) {
        *self.0.write().unwrap() = Box::leak(Box::new(value));
    }
}

impl<T> Deref for Reloadable<T> {
    type Target = T;

    fn deref(&self) -> &T {
        *self.0.read().unwrap()
    }
}

impl<T: Default> Default for Reloadable<T> {
    fn default() -> Self {
        Self::new(T::default())
    }
}

impl<G: GameMode> BentoBox<G> {
    /// `reload`: reads the game mode's settings, the addons' settings, the blueprints,
    /// the panel templates and the locale files again. What is wrong in a file is told
    /// to the admin and what was loaded before stays in use.
    pub(crate) fn admin_reload<P: Platform, U: PlayerHandle>(self: &Arc<Self>, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        if !call.args.is_empty() {
            return Err(Fail::Usage);
        }
        let failed = |error: String| Fail::key("bentobox-rs.errors.general", &[("error", &error)]);
        let name = self.game_mode.name();
        let before = self.game_mode.settings();
        self.game_mode.reload(&self.env).map_err(failed)?;
        let now = self.game_mode.settings();
        // These are used once, when the server starts.
        let fixed = [
            ("world-name", before.world_name != now.world_name),
            ("player-command-aliases", before.player_command_aliases != now.player_command_aliases),
            ("admin-command-aliases", before.admin_command_aliases != now.admin_command_aliases),
            (
                "nether and end worlds",
                crate::Environment::ALL.iter().any(|e| before.world_for(*e) != now.world_for(*e) || before.standard_world(*e) != now.standard_world(*e)),
            ),
        ];
        for (setting, _) in fixed.iter().filter(|(_, changed)| *changed) {
            let warning = format!("{name}: {setting} has changed in the config. Restart the server for that to take effect.");
            call.platform.log(true, &warning);
            call.user.send_message(&format!("<red>{warning}</red>"));
        }
        self.blueprints.set(Self::read_blueprints(&self.env, &self.game_mode));
        for warning in &self.blueprints.warnings {
            call.platform.log(true, &format!("{name}: {warning}"));
        }
        self.tell(call.user, "commands.bentobox.reload.settings-reloaded", &[]);

        for (addon, result) in self.addons.reload(&self.env) {
            match result {
                Ok(()) => self.tell(call.user, "commands.bentobox.reload.addon-reloaded", &[("name", addon)]),
                Err(error) => return Err(failed(format!("{addon}: {error}"))),
            }
        }
        self.templates.set(Self::read_templates(&self.env, &self.game_mode, &self.addons));
        for warning in self.panel_warnings() {
            call.platform.log(true, &format!("{name}: {warning}"));
        }
        self.tell(call.user, "commands.bentobox.reload.addons-reloaded", &[]);

        self.locales.replace(Self::read_locales(&self.env, &self.game_mode, &self.addons).map_err(failed)?);
        self.tell(call.user, "commands.bentobox.reload.locales-reloaded", &[]);
        Ok(())
    }
}
