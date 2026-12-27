//! BentoBox-rs core: islands, grid, ranks, storage and locales.
//!
//! This crate knows nothing about Pumpkin. The server is reached only through the traits
//! in [`platform`], which the adapter crate implements and tests replace with fakes.

// So that what `#[derive(ConfigComments)]` writes also works inside this crate.
extern crate self as bentobox_core;

mod about;
pub mod addons;
mod admin_commands;
mod banned_commands;
pub mod bentobox;
pub mod blueprint_admin;
pub mod blueprints;
pub mod bosses;
pub mod commands;
pub mod config;
pub mod cooldowns;
mod counts;
mod creation;
pub mod deletion;
pub mod dialogs;
pub mod effects;
pub mod flags;
pub mod gamemode;
pub mod grid;
mod invites;
pub mod island;
pub mod islands_manager;
pub mod items;
pub mod limits;
pub mod locale;
mod mob_limits;
pub mod nbt;
pub mod panels;
pub mod placeholders;
pub mod placing;
pub mod platform;
pub mod player_state;
pub mod prompts;
mod protection;
pub mod ranks;
pub mod reload;
pub mod resets;
pub mod roof;
pub mod safety;
mod scooping;
pub mod sea;
mod spawn;
pub mod standard_worlds;
pub mod status;
pub mod storage;
pub mod templates;
pub mod text;
pub mod types;
pub mod vents;
mod visitors;
mod visits;
pub mod world_flags;

#[cfg(any(test, feature = "testing"))]
pub mod testing;
#[cfg(test)]
mod tests;

pub use about::{COMMAND as ABOUT_COMMAND, GameInfo, HELP as ABOUT_HELP, VERSION as ABOUT_VERSION};
pub use addons::{Addon, AddonSet, NoAddon};
pub use bentobox::BentoBox;
pub use blueprint_admin::BlueprintCommand;
pub use blueprints::{Blueprint, BlueprintBundle, Blueprints};
pub use bosses::{BOSS_TICKS, BossSpec, Hurt, MobId, MobSpec, MobState};
pub use commands::{Action, CommandCall, CommandSpec, Completes, EXTRA_PERMISSIONS, Fail, RangeChange, RankChange, Root};
pub use dialogs::{Dialog, DialogAction, DialogSettings};
pub use effects::{Effect, set_biome_around};
pub use flags::{Flag, FlagKind, Mode, OwnFlag};
pub use gamemode::{BreakOutcome, ChestItem, Env, GameMode, Replacement, Sea, WorldSettings};
pub use island::Island;
pub use islands_manager::IslandsManager;
pub use locale::{Locale, Locales};
pub use nbt::Nbt;
pub use panels::{Click, Panel, PanelItem};
pub use placeholders::Viewer;
pub use platform::{
    ARMOR_SLOTS, BlockContents, Bounds, Creature, EntityAt, EntityDetail, FoundEntity, Platform, PlatformError, PlayerHandle, SignText, Task, WorldAccess,
};
pub use player_state::{PlayerState, StateParts};
pub use prompts::PromptAction;
pub use ranks::RanksManager;
pub use reload::Reloadable;
pub use resets::PlayerReset;
pub use status::{HIDE_ACTION_BAR, HIDE_BAR, IslandStatus, StatusBar};
pub use storage::{JsonFileStorage, MemoryStorage, Storage};
pub use templates::{Button, ButtonTemplate, PanelTemplate, Templates};
pub use types::{BlockPos, BlockSpec, Environment, PlayerId};
