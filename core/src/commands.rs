//! Commands, the BentoBox way.
//!
//! Every command, player or admin, is one [`CommandSpec`] in a tree, as with Java
//! BentoBox's `CompositeCommand`. The tree is the single source of truth: the platform
//! registers it for tab completion, and [`BentoBox::command`] walks it to run a command.
//! Everything a command needs around its own logic is done here, the same way for all:
//!
//! - **Permission**: `<gamemode>.<permission>`, e.g. `oneblock.island.team.invite`.
//! - **Player only**: commands that make no sense from the console say so.
//! - **Help**: `help` under each root lists the commands the sender may use. Text comes
//!   from the locale keys `commands.<permission>.description` and `.parameters`.
//! - **Wrong arguments**: an action returns [`Fail::Usage`] and the help line is shown.
//! - **Confirmation**: [`BentoBox::ask_confirmation`] makes the sender repeat the same
//!   command within a few seconds, as Java's `ConfirmableCommand` does.
//!
//! To add a command: add an [`Action`], put a spec in the tree, write its locale keys, and
//! handle the action in [`BentoBox::run`].

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::addons::AddonSet;
use crate::bentobox::BentoBox;
use crate::blueprint_admin::BlueprintCommand;
use crate::dialogs::DialogAction;
use crate::gamemode::GameMode;
use crate::invites::{Invite, InviteKind};
use crate::island::Island;
use crate::platform::{Platform, PlayerHandle};
use crate::ranks::RanksManager;
use crate::storage;
use crate::types::{BlockPos, Environment, PlayerId};

/// Which command tree: the player command (`/ob`) or the admin command (`/oba`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Root {
    Player,
    Admin,
}

/// What a command does. One per command in the trees.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// The bare island command: go home, or make an island.
    Island,
    Go,
    SetHome,
    RenameHome,
    Lock,
    Near,
    TeamUninvite,
    Homes,
    DeleteHome,
    Settings,
    Ban,
    Unban,
    BanList,
    Expel,
    SetName,
    ResetName,
    AdminResetName,
    Reset,
    Team,
    /// A command that changes one player's rank on the sender's island.
    TeamRank(RankChange),
    TeamInvite,
    TeamAccept,
    TeamReject,
    TeamLeave,
    TeamKick,
    Help,
    Info,
    AdminInfo,
    AdminDelete,
    AdminSetRange,
    AdminTeleport,
    AdminTeleportNether,
    AdminTeleportEnd,
    AdminGetRank,
    AdminSetRank,
    AdminSettings,
    AdminResetFlags,
    AdminVersion,
    AdminReload,
    AdminPlaceholders,
    AdminTeamAdd,
    AdminTeamKick,
    AdminTeamSetOwner,
    AdminTeamDisband,
    AdminTeamDisbandAll,
    AdminTeamMaxSize,
    AdminTeleportUser,
    AdminMaxHomes,
    AdminResetHome,
    AdminDeleteHomes,
    /// A command that changes an island's protection range.
    AdminRange(RangeChange),
    AdminCount(Counter, RangeChange),
    AdminSetSpawn,
    AdminSetSpawnPoint,
    Spawn,
    Create,
    AdminSwitch,
    AdminWhy,
    AdminRegister,
    AdminUnregister,
    /// One of the blueprint commands.
    AdminBlueprint(BlueprintCommand),
    /// A command added by the game mode, named by it.
    GameMode(&'static str),
    /// A command of an addon, as `Addon:name`.
    Addon(&'static str),
}

/// One command in a tree.
#[derive(Clone, Debug)]
pub struct CommandSpec {
    /// The word typed for this command. The root's label is not used: the game mode's
    /// settings name the roots.
    pub label: &'static str,
    /// Permission without the game mode, e.g. `island.team.invite`. Also the middle of the
    /// command's locale keys.
    pub permission: &'static str,
    /// True if only a player can run it.
    pub only_player: bool,
    pub action: Action,
    /// Other words that run the command, as with Java's `bp` for `blueprint`.
    pub aliases: Vec<&'static str>,
    /// Start of the command's locale keys, when it is not `commands.<permission>`.
    pub locale_key: Option<&'static str>,
    /// What tab completion offers for each argument, in order. Arguments past the end of
    /// the list get nothing.
    pub completes: Vec<Completes>,
    pub children: Vec<CommandSpec>,
    /// True if only operators have the permission unless it is given to others. Admin
    /// commands are always so.
    pub ops_only: bool,
}

/// What is counted for a player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Counter {
    Resets,
    Deaths,
}

/// The ways an admin command changes an island's protection range or a player's count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RangeChange {
    Set,
    Reset,
    Add,
    Remove,
}

/// The ways a team command changes a player's rank.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RankChange {
    Trust,
    Untrust,
    Coop,
    Uncoop,
    Promote,
    Demote,
    SetOwner,
}

/// What tab completion offers for one argument of a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Completes {
    Nothing,
    /// The players who are online.
    Players,
    /// The players who are online, or `*` for everyone.
    PlayersOrAll,
    /// The other members of the sender's island.
    TeamMembers,
    /// The named homes of the sender's island.
    Homes,
    /// The players banned from the sender's island.
    Banned,
    /// The ranks an admin can give.
    Ranks,
    /// The blueprint bundles an island can be made from.
    Bundles,
    /// The blueprints in the game mode's folder.
    Blueprints,
    /// One of a few fixed words.
    Words(&'static [&'static str]),
    /// Whatever the game mode's [`complete`](crate::GameMode::complete) returns.
    GameMode,
}

impl CommandSpec {
    pub fn new(label: &'static str, permission: &'static str, only_player: bool, action: Action) -> Self {
        Self { label, permission, only_player, action, aliases: Vec::new(), locale_key: None, completes: Vec::new(), children: Vec::new(), ops_only: false }
    }

    /// A command added by an addon. `name` is `Addon:name`: the part after the colon is
    /// handed back to [`Addon::command`](crate::Addon::command) to run it.
    pub fn addon(label: &'static str, permission: &'static str, only_player: bool, name: &'static str, locale_key: &'static str) -> Self {
        Self { locale_key: Some(locale_key), ..Self::new(label, permission, only_player, Action::Addon(name)) }
    }

    /// A command added by a game mode. `name` is handed back to
    /// [`GameMode::command`](crate::GameMode::command) to run it.
    pub fn game_mode(label: &'static str, permission: &'static str, only_player: bool, name: &'static str, locale_key: &'static str) -> Self {
        Self { locale_key: Some(locale_key), ..Self::new(label, permission, only_player, Action::GameMode(name)) }
    }

    /// Names the start of this command's locale keys, where Java BentoBox keeps them
    /// somewhere other than `commands.<permission>`.
    pub fn key(mut self, locale_key: &'static str) -> Self {
        self.locale_key = Some(locale_key);
        self
    }

    /// Adds other words that run the command.
    pub fn aliased(mut self, aliases: &[&'static str]) -> Self {
        self.aliases = aliases.to_vec();
        self
    }

    /// True if `word` is the command's label or one of its aliases, whatever its case.
    pub fn is_called(&self, word: &str) -> bool {
        self.label.eq_ignore_ascii_case(word) || self.aliases.iter().any(|alias| alias.eq_ignore_ascii_case(word))
    }

    /// Makes this a command that only operators may use unless given its permission.
    pub fn for_ops(mut self) -> Self {
        self.ops_only = true;
        self
    }

    /// Says what tab completion offers for each argument, in order.
    pub fn completing(mut self, completes: &[Completes]) -> Self {
        self.completes = completes.to_vec();
        self
    }

    /// The start of this command's locale keys.
    pub fn locale_key(&self) -> String {
        self.locale_key.map_or_else(|| format!("commands.{}", self.permission), String::from)
    }

    /// Adds the game mode's commands, keeping `help` last.
    pub(crate) fn extended(mut self, extra: Vec<CommandSpec>) -> Self {
        let at = self.children.iter().position(|c| c.action == Action::Help).unwrap_or(self.children.len());
        self.children.splice(at..at, extra);
        self
    }

    pub fn with(mut self, children: Vec<CommandSpec>) -> Self {
        self.children = children;
        self
    }

    /// The player command tree.
    pub fn player_root() -> Self {
        let c = Self::new;
        c("", "island", true, Action::Island).key("commands.island.help").with(vec![
            c("create", "island.create", true, Action::Create).aliased(&["new"]).completing(&[Completes::Bundles]),
            c("go", "island.home", true, Action::Go).aliased(&["home", "h"]).key("commands.island.go").completing(&[Completes::Homes]),
            c("sethome", "island.sethome", true, Action::SetHome).completing(&[Completes::Homes]),
            c("homes", "island.homes", true, Action::Homes),
            c("deletehome", "island.deletehome", true, Action::DeleteHome).completing(&[Completes::Homes]),
            c("renamehome", "island.renamehome", true, Action::RenameHome).completing(&[Completes::Homes]),
            c("lock", "island.lock", true, Action::Lock),
            c("near", "island.near", true, Action::Near),
            c("reset", "island.reset", true, Action::Reset).aliased(&["restart"]).completing(&[Completes::Bundles]),
            c("settings", "island.settings", true, Action::Settings).aliased(&["flags", "options"]),
            c("spawn", "island.spawn", true, Action::Spawn),
            c("team", "island.team", true, Action::Team).with(vec![
                c("invite", "island.team.invite", true, Action::TeamInvite).completing(&[Completes::Players]),
                c("uninvite", "island.team.invite", true, Action::TeamUninvite).completing(&[Completes::Players]).key("commands.island.team.invite.cancel"),
                c("accept", "island.team.accept", true, Action::TeamAccept).key("commands.island.team.invite.accept"),
                c("reject", "island.team.reject", true, Action::TeamReject).key("commands.island.team.invite.reject"),
                c("leave", "island.team.leave", true, Action::TeamLeave),
                c("kick", "island.team.kick", true, Action::TeamKick).completing(&[Completes::TeamMembers]),
                c("trust", "island.team.trust", true, Action::TeamRank(RankChange::Trust)).completing(&[Completes::Players]),
                c("untrust", "island.team.trust", true, Action::TeamRank(RankChange::Untrust))
                    .key("commands.island.team.untrust")
                    .completing(&[Completes::Players]),
                c("coop", "island.team.coop", true, Action::TeamRank(RankChange::Coop)).completing(&[Completes::Players]),
                c("uncoop", "island.team.coop", true, Action::TeamRank(RankChange::Uncoop))
                    .key("commands.island.team.uncoop")
                    .completing(&[Completes::Players]),
                c("promote", "island.team.promote", true, Action::TeamRank(RankChange::Promote)).completing(&[Completes::TeamMembers]),
                c("demote", "island.team.promote", true, Action::TeamRank(RankChange::Demote))
                    .key("commands.island.team.demote")
                    .completing(&[Completes::TeamMembers]),
                c("setowner", "island.team.setowner", true, Action::TeamRank(RankChange::SetOwner)).completing(&[Completes::TeamMembers]),
            ]),
            c("setname", "island.name", true, Action::SetName).key("commands.island.setname"),
            c("resetname", "island.name", true, Action::ResetName).key("commands.island.resetname"),
            c("ban", "island.ban", true, Action::Ban).completing(&[Completes::Players]),
            c("unban", "island.ban", true, Action::Unban).aliased(&["pardon"]).key("commands.island.unban").completing(&[Completes::Banned]),
            c("banlist", "island.ban", true, Action::BanList).aliased(&["banned", "bans"]).key("commands.island.banlist"),
            c("expel", "island.expel", true, Action::Expel).completing(&[Completes::Players]),
            c("info", "island.info", false, Action::Info).aliased(&["who"]).completing(&[Completes::Players]),
            c("help", "island.help", false, Action::Help).key("commands.help"),
        ])
    }

    /// The admin command tree.
    pub fn admin_root() -> Self {
        let c = Self::new;
        c("", "admin", false, Action::Help).key("commands.admin.help").with(vec![
            c("info", "mod.info", false, Action::AdminInfo).key("commands.admin.info").completing(&[Completes::Players]),
            c("delete", "admin.delete", false, Action::AdminDelete).completing(&[Completes::Players]),
            c("setrange", "admin.setrange", false, Action::AdminSetRange).completing(&[Completes::Players]),
            c("tp", "admin.tp", true, Action::AdminTeleport).completing(&[Completes::Players]),
            c("tpnether", "admin.tp", true, Action::AdminTeleportNether).completing(&[Completes::Players]),
            c("tpend", "admin.tp", true, Action::AdminTeleportEnd).completing(&[Completes::Players]),
            c("resetname", "mod.resetname", false, Action::AdminResetName).key("commands.admin.resetname").completing(&[Completes::Players]),
            c("getrank", "admin.getrank", false, Action::AdminGetRank).completing(&[Completes::Players, Completes::Players]),
            c("setrank", "admin.setrank", false, Action::AdminSetRank).completing(&[Completes::Players, Completes::Ranks, Completes::Players]),
            c("settings", "admin.settings", true, Action::AdminSettings).aliased(&["flags", "options"]).completing(&[Completes::Players]),
            c("resetflags", "admin.resetflags", false, Action::AdminResetFlags),
            c("version", "admin.version", false, Action::AdminVersion).aliased(&["v", "ver"]),
            c("reload", "admin.reload", false, Action::AdminReload).aliased(&["rl"]),
            c("placeholders", "admin.placeholders", false, Action::AdminPlaceholders).key("bentobox-rs.placeholders").completing(&[Completes::Players]),
            c("team", "mod.team", false, Action::Help).key("commands.admin.team").with(vec![
                c("add", "mod.team.add", false, Action::AdminTeamAdd).key("commands.admin.team.add").completing(&[Completes::Players, Completes::Players]),
                c("kick", "mod.team.kick", false, Action::AdminTeamKick).key("commands.admin.team.kick").completing(&[Completes::Players]),
                c("setowner", "mod.team.setowner", false, Action::AdminTeamSetOwner).key("commands.admin.team.setowner").completing(&[Completes::Players]),
                c("disband", "mod.team.disband", false, Action::AdminTeamDisband).key("commands.admin.team.disband").completing(&[Completes::Players]),
                c("disbandall", "mod.team.disbandall", false, Action::AdminTeamDisbandAll).key("commands.admin.team.disbandall"),
                c("maxsize", "mod.team.maxsize", false, Action::AdminTeamMaxSize).key("commands.admin.team.maxsize").completing(&[Completes::Players]),
            ]),
            c("tpuser", "admin.tpuser", false, Action::AdminTeleportUser).completing(&[Completes::Players, Completes::Players]),
            c("setmaxhomes", "mod.maxhomes", false, Action::AdminMaxHomes).key("commands.admin.maxhomes").completing(&[Completes::Players]),
            c("resethome", "mod.resethome", false, Action::AdminResetHome).key("commands.admin.resethome").completing(&[Completes::Players]),
            c("deletehomes", "mod.deletehomes", false, Action::AdminDeleteHomes).key("commands.admin.deletehomes").completing(&[Completes::Players]),
            c("range", "admin.range", false, Action::Help).with(vec![
                c("set", "admin.range.set", false, Action::AdminRange(RangeChange::Set)).completing(&[Completes::Players]),
                c("reset", "admin.range.reset", false, Action::AdminRange(RangeChange::Reset)).completing(&[Completes::Players]),
                c("add", "admin.range.add", false, Action::AdminRange(RangeChange::Add)).completing(&[Completes::Players]),
                c("remove", "admin.range.remove", false, Action::AdminRange(RangeChange::Remove)).completing(&[Completes::Players]),
            ]),
            c("resets", "admin.resets", false, Action::Help).with(vec![
                c("set", "admin.resets.set", false, Action::AdminCount(Counter::Resets, RangeChange::Set)).completing(&[Completes::Players]),
                c("reset", "admin.resets.remove", false, Action::AdminCount(Counter::Resets, RangeChange::Reset)).completing(&[Completes::Players]),
                c("add", "admin.resets.add", false, Action::AdminCount(Counter::Resets, RangeChange::Add)).completing(&[Completes::Players]),
                c("remove", "admin.resets.remove", false, Action::AdminCount(Counter::Resets, RangeChange::Remove)).completing(&[Completes::Players]),
            ]),
            c("deaths", "admin.deaths", false, Action::Help).with(vec![
                c("set", "admin.deaths.set", false, Action::AdminCount(Counter::Deaths, RangeChange::Set)).completing(&[Completes::Players]),
                c("reset", "admin.deaths.reset", false, Action::AdminCount(Counter::Deaths, RangeChange::Reset)).completing(&[Completes::Players]),
                c("add", "admin.deaths.add", false, Action::AdminCount(Counter::Deaths, RangeChange::Add)).completing(&[Completes::Players]),
                c("remove", "admin.deaths.remove", false, Action::AdminCount(Counter::Deaths, RangeChange::Remove)).completing(&[Completes::Players]),
            ]),
            c("setspawn", "admin.setspawn", true, Action::AdminSetSpawn),
            c("setspawnpoint", "admin.setspawnpoint", true, Action::AdminSetSpawnPoint),
            c("switch", "mod.switch", true, Action::AdminSwitch).key("commands.admin.switch"),
            c("why", "admin.why", false, Action::AdminWhy).completing(&[Completes::Players]),
            c("register", "admin.register", true, Action::AdminRegister).completing(&[Completes::Players]),
            c("unregister", "admin.unregister", false, Action::AdminUnregister).completing(&[Completes::Players]),
            Self::blueprint_commands(),
            c("help", "admin.help", false, Action::Help).key("commands.help"),
        ])
    }

    /// The blueprint commands, as Java BentoBox's `AdminBlueprintCommand` has them.
    fn blueprint_commands() -> Self {
        use BlueprintCommand as B;
        // Java also takes `biome`, which is not copied here.
        const COPY_WORDS: &[&str] = &["air", "nowater"];
        let c = |label, permission, only_player, command| Self::new(label, permission, only_player, Action::AdminBlueprint(command));
        c("blueprint", "admin.blueprint", true, B::Group).aliased(&["bp", "blu"]).with(vec![
            c("load", "admin.blueprint.load", true, B::Load).completing(&[Completes::Blueprints]),
            c("paste", "admin.blueprint.paste", true, B::Paste),
            c("origin", "admin.blueprint.origin", true, B::Origin),
            c("copy", "admin.blueprint.copy", true, B::Copy).completing(&[Completes::Words(COPY_WORDS), Completes::Words(COPY_WORDS)]),
            c("save", "admin.blueprint.save", true, B::Save),
            c("rename", "admin.blueprint.rename", false, B::Rename).completing(&[Completes::Blueprints]),
            c("delete", "admin.blueprint.delete", false, B::Delete).aliased(&["remove"]).completing(&[Completes::Blueprints]),
            c("pos1", "admin.blueprint.pos1", true, B::Pos1),
            c("pos2", "admin.blueprint.pos2", true, B::Pos2),
            c("list", "admin.blueprint.list", false, B::List),
        ])
    }

    /// This command and every command under it.
    pub fn all(&self) -> Vec<&CommandSpec> {
        let mut all = vec![self];
        for child in &self.children {
            all.extend(child.all());
        }
        all
    }

    /// Every permission in this tree.
    pub fn permissions(&self) -> Vec<&'static str> {
        let mut all = vec![self.permission];
        for child in &self.children {
            all.extend(child.permissions());
        }
        all
    }
}

/// The ranks the admin setrank command gives.
const SETTABLE_RANKS: [i32; 4] = [RanksManager::COOP_RANK, RanksManager::TRUSTED_RANK, RanksManager::MEMBER_RANK, RanksManager::SUB_OWNER_RANK];

/// Permissions that belong to no command, with what each allows. They are for operators
/// by default. Like command permissions they go through
/// [`BentoBox::permission_node`].
pub const EXTRA_PERMISSIONS: [(&str, &str); 8] = [
    ("mod.bypasscooldowns", "do not wait out command cooldowns"),
    ("mod.bypassdelays", "do not stand still before a teleport"),
    ("mod.bypassprotect", "may do what the protection of islands and the world forbids"),
    ("admin.noban", "cannot be banned from islands"),
    ("admin.noexpel", "cannot be expelled from islands"),
    ("mod.bypassexpel", "cannot be expelled from islands"),
    ("mod.bypassban", "may be on islands they are banned from"),
    ("mod.bypasslock", "may be on locked islands"),
];

/// Why a command did not go through.
#[derive(Debug, PartialEq, Eq)]
pub enum Fail {
    /// Show this text as it is.
    Message(String),
    /// Show the locale message for this key, in the sender's language.
    Key(String, Vec<(String, String)>),
    /// The arguments were wrong: show the command's help line.
    Usage,
    /// The sender has already been told.
    Told,
}

impl Fail {
    /// A refusal that shows a locale message.
    pub fn key(key: &str, vars: &[(&str, &str)]) -> Self {
        Fail::Key(key.to_string(), vars.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect())
    }
}

impl From<String> for Fail {
    fn from(message: String) -> Self {
        Fail::Message(message)
    }
}

/// How long a confirmation dialog may stay open before its answer no longer counts.
pub const DIALOG_CONFIRM_SECONDS: u64 = 300;

/// A command waiting to be confirmed.
pub(crate) struct Pending {
    pub(crate) command: String,
    pub(crate) expires_ms: u64,
}

pub(crate) const PLAYERS: &str = "Players";

/// A player's last known name, kept so that offline players can be named.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PlayerRecord {
    pub unique_id: PlayerId,
    pub player_name: String,
    /// Where the player was when they left the server, if that was in the game world.
    #[serde(default)]
    pub logout_location: Option<[f64; 3]>,
    /// Which of the game mode's worlds that was, if not the game world itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logout_world: Option<String>,
    /// Settings kept for the player, by name. See [`BentoBox::player_meta`].
    #[serde(default)]
    pub meta: std::collections::BTreeMap<String, String>,
    /// How many times the player has reset their island.
    #[serde(default)]
    pub resets: u32,
    /// How many times the player has died in the game world.
    #[serde(default)]
    pub deaths: u32,
    /// What is still to be cleared, because they left a team while they were offline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_reset: Option<crate::resets::PlayerReset>,
    /// When the player was last on the server, in milliseconds since the Unix epoch.
    #[serde(default)]
    pub last_seen: u64,
}

/// A command being run: who sent it, the words that led to it and the words after it.
pub struct CommandCall<'a, P: Platform, U: PlayerHandle> {
    pub platform: &'a P,
    pub user: &'a U,
    /// The whole command as typed, e.g. `ob team invite bob`.
    pub line: String,
    /// The words after the command.
    pub args: &'a [&'a str],
    /// True if the sender does not wait out cool downs: see [`BentoBox::skips_cooldowns`].
    pub skips_cooldowns: bool,
}

impl<G: GameMode> BentoBox<G> {
    pub fn command_tree(&self, root: Root) -> &CommandSpec {
        match root {
            Root::Player => &self.player_commands,
            Root::Admin => &self.admin_commands,
        }
    }

    /// The word typed for a root command, e.g. `ob`.
    pub fn root_label(&self, root: Root) -> String {
        let settings = self.game_mode.settings();
        let aliases = match root {
            Root::Player => &settings.player_command_aliases,
            Root::Admin => &settings.admin_command_aliases,
        };
        aliases.first().cloned().unwrap_or_default()
    }

    /// The command a path of subcommand words leads to.
    pub fn spec_at(&self, root: Root, path: &[&str]) -> Option<&CommandSpec> {
        path.iter().try_fold(self.command_tree(root), |spec, word| spec.children.iter().find(|c| c.is_called(word)))
    }

    /// The names of a command's arguments, from the `parameters` text that its help line
    /// shows: `<player> [island name]` gives `player` and `island name`.
    pub fn parameters(&self, spec: &CommandSpec) -> Vec<String> {
        let key = format!("{}.parameters", spec.locale_key());
        if !self.locales.has(&key) {
            return Vec::new();
        }
        let text = crate::text::to_plain(&self.tr(crate::locale::DEFAULT_LANGUAGE, &key, &[]));
        let mut names = Vec::new();
        let mut rest = text.as_str();
        while let Some(start) = rest.find(['<', '[']) {
            let close = if rest[start..].starts_with('<') { '>' } else { ']' };
            let Some(len) = rest[start + 1..].find(close) else { break };
            names.push(rest[start + 1..start + 1 + len].trim().to_string());
            rest = &rest[start + 2 + len..];
        }
        names
    }

    /// What to offer a sender who is typing argument `index` (from 0) of the command at
    /// `path` and has typed `typed` of it so far.
    pub fn tab_complete<P: Platform, U: PlayerHandle>(&self, platform: &P, user: &U, root: Root, path: &[&str], index: usize, typed: &str) -> Vec<String> {
        let Some(spec) = self.spec_at(root, path) else { return Vec::new() };
        let mut options = match spec.completes.get(index) {
            None | Some(Completes::Nothing) => Vec::new(),
            Some(Completes::Players) => platform.online_players().iter().map(|p| p.name()).collect(),
            Some(Completes::PlayersOrAll) => {
                let online = platform.online_players();
                online.iter().map(|p| p.name()).chain(["*".to_string()]).collect()
            }
            Some(Completes::TeamMembers) => {
                let me = user.id();
                let island = self.island_of(&me);
                island.map(|i| i.team().filter(|m| **m != me).map(|m| self.name_of(m)).collect()).unwrap_or_default()
            }
            Some(Completes::Bundles) => self.blueprints.bundles().iter().map(|bundle| bundle.unique_id.clone()).collect(),
            Some(Completes::Blueprints) => self.blueprint_files(),
            Some(Completes::Words(words)) => words.iter().map(|word| word.to_string()).collect(),
            Some(Completes::Ranks) => SETTABLE_RANKS.iter().map(|rank| RanksManager::name(*rank).to_string()).collect(),
            Some(Completes::Banned) => {
                let island = self.island_of(&user.id());
                island.map(|i| self.banned(&i).iter().map(|b| self.name_of(b)).collect()).unwrap_or_default()
            }
            Some(Completes::Homes) => {
                let island = self.island_of(&user.id());
                island.map(|i| i.homes.keys().filter(|h| !h.is_empty()).cloned().collect()).unwrap_or_default()
            }
            Some(Completes::GameMode) => match spec.action {
                Action::GameMode(name) => self.game_mode.complete(name, index),
                Action::Addon(name) => self.addons.complete(self, name, index),
                _ => Vec::new(),
            },
        };
        let typed = typed.to_lowercase();
        options.retain(|o| o.to_lowercase().starts_with(&typed));
        options.sort();
        options
    }

    /// The full permission node for a command, e.g. `oneblock.island.team.invite`.
    pub fn permission_node(&self, permission: &str) -> String {
        format!("{}.{permission}", self.game_mode.name().to_lowercase())
    }

    /// True for those who do not wait out a command cooldown: the console, and as in
    /// Java BentoBox ops and holders of `mod.bypasscooldowns` (which ops have).
    pub async fn skips_cooldowns<U: PlayerHandle>(&self, user: &U) -> bool {
        !user.is_player() || user.has_permission(&self.permission_node("mod.bypasscooldowns")).await
    }

    /// Runs a command. `words` are the words after the root command's name.
    pub async fn command<P: Platform, U: PlayerHandle>(self: &Arc<Self>, platform: &P, user: &U, root: Root, words: &[&str]) {
        if user.is_player() {
            self.remember(user);
        }
        // Walk down the tree as far as the words match.
        let mut spec = self.command_tree(root);
        let mut path = vec![self.root_label(root)];
        let mut used = 0;
        while let Some(child) = words.get(used).and_then(|w| spec.children.iter().find(|c| c.is_called(w))) {
            spec = child;
            path.push(child.label.to_string());
            used += 1;
        }
        let args = &words[used..];
        let line = path.iter().map(String::as_str).chain(args.iter().copied()).collect::<Vec<_>>().join(" ");

        let result = if spec.only_player && !user.is_player() {
            Err(Fail::key("general.errors.use-in-game", &[]))
        } else if !user.has_permission(&self.permission_node(spec.permission)).await {
            let node = self.permission_node(spec.permission);
            Err(Fail::key("general.errors.no-permission", &[("permission", &node)]))
        } else {
            self.refresh_limits_for(platform, user, spec.action).await;
            let skips_cooldowns = self.skips_cooldowns(user).await;
            self.run(spec.action, root, CommandCall { platform, user, line, args, skips_cooldowns }).await
        };
        match result {
            Ok(()) | Err(Fail::Told) => {}
            Err(Fail::Message(message)) => user.send_message(&message),
            Err(Fail::Key(key, vars)) => {
                let vars: Vec<(&str, &str)> = vars.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
                self.tell(user, &key, &vars);
            }
            Err(Fail::Usage) => user.send_message(&self.help_line(&user.locale(), &path.join(" "), spec)),
        }
    }

    async fn run<P: Platform, U: PlayerHandle>(self: &Arc<Self>, action: Action, root: Root, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        match action {
            Action::Island if !call.args.is_empty() => Err(Fail::Usage),
            Action::Island => {
                self.island_command(call.platform, call.user);
                Ok(())
            }
            Action::Go => self.go(call),
            Action::SetHome => self.set_home(call),
            Action::Homes => self.homes(call),
            Action::Ban => self.ban(call).await,
            Action::SetName => self.set_name(call),
            Action::ResetName => self.reset_name(call, false),
            Action::AdminResetName => self.reset_name(call, true),
            Action::Unban => self.unban(call),
            Action::BanList => self.ban_list(call),
            Action::Expel => self.expel(call).await,
            Action::Settings => {
                if !call.args.is_empty() {
                    return Err(Fail::Usage);
                }
                // The island they are on, whoever's it is, or else their own.
                let here = self.island_at(&call.user.world(), crate::visits::block_at(call.user.position()));
                let island = here.or_else(|| self.island_of(&call.user.id()));
                if let Some(player) = call.platform.player(&call.user.id()) {
                    match island {
                        Some(island) => self.open_settings(call.platform, &player, &island).await,
                        None => self.open_outside_settings(call.platform, &player).await,
                    }
                }
                Ok(())
            }
            Action::DeleteHome => self.delete_home(call),
            Action::RenameHome => self.rename_home_command(call),
            Action::Lock => self.lock(call),
            Action::Near => self.near(call),
            Action::TeamUninvite => self.team_uninvite(call),
            Action::Reset => self.reset(call).await,
            Action::Team => self.team_info(call),
            Action::TeamInvite => self.team_invite(call),
            Action::TeamAccept => self.team_accept(call).await,
            Action::TeamReject => self.team_reject(call),
            Action::TeamLeave => self.team_leave(call).await,
            Action::TeamKick => self.team_kick(call).await,
            Action::Help => self.help(root, call).await,
            Action::TeamRank(change) => self.team_rank(call, change),
            Action::Info => self.info(call, false),
            Action::AdminInfo => self.info(call, true),
            Action::AdminDelete => self.admin_delete(call).await,
            Action::AdminSetRange => self.admin_set_range(call),
            Action::AdminTeleport => self.admin_teleport(call),
            Action::AdminTeleportNether => self.admin_teleport_to(call, Environment::Nether),
            Action::AdminTeleportEnd => self.admin_teleport_to(call, Environment::TheEnd),
            Action::AdminGetRank => self.admin_get_rank(call),
            Action::AdminSetRank => self.admin_set_rank(call),
            Action::AdminSettings => self.admin_settings(call).await,
            Action::AdminResetFlags => self.admin_reset_flags(call),
            Action::AdminVersion => self.admin_version(call),
            Action::AdminReload => self.admin_reload(call),
            Action::AdminPlaceholders => self.admin_placeholders(call),
            Action::AdminTeamAdd => self.admin_team_add(call),
            Action::AdminTeamKick => self.admin_team_kick(call),
            Action::AdminTeamSetOwner => self.admin_team_set_owner(call),
            Action::AdminTeamDisband => self.admin_team_disband(call),
            Action::AdminTeamDisbandAll => self.admin_team_disband_all(call),
            Action::AdminTeamMaxSize => self.admin_team_max_size(call),
            Action::AdminTeleportUser => self.admin_teleport_user(call),
            Action::AdminMaxHomes => self.admin_max_homes(call),
            Action::AdminResetHome => self.admin_reset_home(call),
            Action::AdminDeleteHomes => self.admin_delete_homes(call),
            Action::AdminRange(change) => self.admin_range(call, change),
            Action::AdminCount(counter, change) => self.admin_count(call, counter, change),
            Action::AdminSetSpawn => self.admin_set_spawn(call),
            Action::AdminSetSpawnPoint => self.admin_set_spawn_point(call),
            Action::Spawn => self.may_teleport(call.user).and_then(|()| self.spawn(call)),
            Action::Create => self.create(call).await,
            Action::AdminSwitch => self.admin_switch(call),
            Action::AdminWhy => self.admin_why(call),
            Action::AdminRegister => self.admin_register(call),
            Action::AdminUnregister => self.admin_unregister(call),
            Action::AdminBlueprint(command) => self.admin_blueprint(call, command).await,
            Action::GameMode(name) => self.game_mode.command(name, self, &call).await,
            Action::Addon(name) => self.addons.command(name, self, &call).await,
        }
    }

    // ----- shared behaviour ------------------------------------------------------------

    /// One line of help: the command, its parameters and what it does.
    fn help_line(&self, language: &str, usage: &str, spec: &CommandSpec) -> String {
        let text = |part: &str| {
            let key = format!("{}.{part}", spec.locale_key());
            if self.locales.has(&key) { self.tr(language, &key, &[]) } else { String::new() }
        };
        let (parameters, description) = (text("parameters"), text("description"));
        let key = if parameters.is_empty() { "commands.help.syntax-no-parameters" } else { "commands.help.syntax" };
        let usage = format!("/{usage}");
        self.tr(language, key, &[("usage", &usage), ("parameters", &parameters), ("description", &description)])
    }

    async fn help<P: Platform, U: PlayerHandle>(&self, root: Root, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        let label = self.root_label(root);
        self.tell(call.user, "commands.help.header", &[("label", &self.game_mode.settings().friendly_name)]);
        let mut stack = vec![(label, self.command_tree(root))];
        while let Some((usage, spec)) = stack.pop() {
            if spec.action != Action::Help && call.user.has_permission(&self.permission_node(spec.permission)).await {
                call.user.send_message(&self.help_line(&call.user.locale(), &usage, spec));
            }
            for child in spec.children.iter().rev() {
                stack.push((format!("{usage} {}", child.label), child));
            }
        }
        self.tell(call.user, "commands.help.end", &[]);
        Ok(())
    }

    /// Asks the sender to repeat the command to confirm it, as Java's `ConfirmableCommand`
    /// does. Returns `Ok` when this call is the repeat. `prompt` is shown the first time,
    /// before the instruction to repeat.
    pub fn ask_confirmation<P: Platform, U: PlayerHandle>(&self, call: &CommandCall<'_, P, U>, prompt: Option<&str>) -> Result<(), Fail> {
        self.ask_confirmation_saying(call, prompt.map(|key| self.tr(&call.user.locale(), key, &[])).into_iter().collect())
    }

    /// [`ask_confirmation`](Self::ask_confirmation), with the lines of the prompt already
    /// in the sender's language.
    pub fn ask_confirmation_saying<P: Platform, U: PlayerHandle>(&self, call: &CommandCall<'_, P, U>, prompt: Vec<String>) -> Result<(), Fail> {
        let now = call.platform.now_ms();
        let mut pending = self.pending.lock().unwrap();
        let id = call.user.id();
        match pending.remove(&id) {
            Some(p) if p.command == call.line && now <= p.expires_ms => return Ok(()),
            Some(p) if now <= p.expires_ms => {
                self.tell(call.user, "commands.confirmation.previous-request-cancelled", &[]);
            }
            _ => {}
        }
        // A dialog waits for its answer; the chat prompt gives a few seconds.
        let dialog = self.uses_dialog(call.user, |d| d.confirmations);
        let given = self.game_mode.settings().confirmation_time;
        let seconds = if dialog { DIALOG_CONFIRM_SECONDS } else { given };
        pending.insert(id.clone(), Pending { command: call.line.clone(), expires_ms: now + seconds * 1000 });
        drop(pending);
        if dialog {
            let tr = |key: &str| self.tr(&call.user.locale(), key, &[]);
            // The command as typed: its first word says which tree it is in.
            let mut words = call.line.split_whitespace().map(str::to_string);
            let label = words.next().unwrap_or_default();
            let root = if self.game_mode.settings().admin_command_aliases.contains(&label) { Root::Admin } else { Root::Player };
            let body = prompt.into_iter().chain([tr("commands.confirmation.dialog-body")]).collect();
            let buttons = vec![
                (tr("commands.confirmation.buttons.confirm"), DialogAction::Run { root, words: words.collect(), twice: false }),
                (tr("commands.confirmation.buttons.cancel"), DialogAction::Cancel),
            ];
            self.show_dialog(call.platform, &id, tr("commands.confirmation.title"), body, buttons, true);
            return Err(Fail::Told);
        }
        for line in prompt {
            call.user.send_message(&self.replace_placeholders(call.user, &line));
        }
        self.tell(call.user, "commands.confirmation.confirm", &[("seconds", &given.to_string())]);
        Err(Fail::Told)
    }

    /// Records the player's name for later.
    fn remember<U: PlayerHandle>(&self, player: &U) {
        let (id, name) = (player.id(), player.name());
        let mut players = self.players.lock().unwrap();
        if players.get(&id).map(|p| &p.player_name) != Some(&name) {
            let record = players.entry(id.clone()).or_insert_with(|| PlayerRecord {
                unique_id: id.clone(),
                player_name: String::new(),
                logout_location: None,
                logout_world: None,
                meta: Default::default(),
                resets: 0,
                deaths: 0,
                pending_reset: None,
                last_seen: 0,
            });
            record.player_name = name;
            // Losing a name only costs a nicer message later.
            let _ = storage::save(&*self.storage, PLAYERS, &id.0, record);
        }
    }

    /// Call when a player leaves the server. If they are in the game world, where they
    /// stand is saved so that [`player_joined`](Self::player_joined) can put them back.
    pub fn player_left<P: Platform>(&self, platform: &P, player: &P::Player) {
        self.remember(player);
        self.panel_closed(&player.id());
        self.clipboards.lock().unwrap().remove(&player.id());
        self.stop_waiting(&player.id());
        self.stop_visiting(&player.id());
        self.drop_coops_if_team_gone(platform, &player.id());
        let settings = self.game_mode.settings();
        let world = Some(player.world()).filter(|world| settings.has_world(world));
        let here = world.is_some().then(|| player.position());
        let world = world.filter(|world| *world != settings.world_name);
        let now = platform.now_ms();
        self.change_player(&player.id(), |record| (record.logout_location, record.logout_world, record.last_seen) = (here, world, now));
    }

    /// As in Java BentoBox, coop players lose their rank when the last member of the
    /// island's team logs off. `leaving` is the player on their way out.
    fn drop_coops_if_team_gone<P: Platform>(&self, platform: &P, leaving: &PlayerId) {
        let Some(mut island) = self.island_of(leaving) else { return };
        let coops: Vec<PlayerId> = island.members.iter().filter(|(_, rank)| **rank == RanksManager::COOP_RANK).map(|(p, _)| p.clone()).collect();
        if coops.is_empty() || island.team().any(|m| m != leaving && platform.player(m).is_some()) {
            return;
        }
        let owner = island.owner.as_ref().map(|o| self.name_of(o)).unwrap_or_default();
        island.members.retain(|_, rank| *rank != RanksManager::COOP_RANK);
        if self.save_island(island).is_ok() {
            for coop in coops.iter().filter_map(|c| platform.player(c)) {
                self.tell(&coop, "commands.island.team.uncoop.all-members-logged-off", &[("name", &owner)]);
            }
        }
    }

    /// Call when a player joins the server. A player who left from the game world is put
    /// back where they were, as long as an island is still there. Servers do not always
    /// remember which world a player was in.
    /// Returns the world they are put back in, if they are.
    pub fn player_joined<P: Platform>(self: &Arc<Self>, platform: &P, player: &P::Player) -> Option<String> {
        self.remember(player);
        let id = player.id();
        self.forget_resets_before_epoch(&id);
        self.look_for_kept(&id);
        self.refresh_limits_on_join(platform, &id);
        let left = self.players.lock().unwrap().get(&id).and_then(|r| Some((r.logout_location?, r.logout_world.clone())));
        let (at, world) = left?;
        let game_world = self.game_mode.settings().world_name.clone();
        let world = world.unwrap_or_else(|| game_world.clone());
        let block = crate::types::BlockPos::new(at[0].floor() as i32, at[1].floor() as i32, at[2].floor() as i32);
        let on_an_island = {
            let islands = self.islands.lock().unwrap();
            islands.island_at(&game_world, block.x, block.z, self.game_mode.settings()).is_some()
        };
        if !on_an_island {
            return None;
        }
        let returning_to = world.clone();
        // On a later tick: the join is not finished while this callback runs.
        platform.run_later(
            1,
            Box::new(move |platform: P| {
                Box::pin(async move {
                    if let Some(player) = platform.player(&id) {
                        let _ = platform.teleport(&player, &world, at).await;
                    }
                })
            }),
        );
        Some(returning_to)
    }

    /// The player's last known name, or their id if they have never been seen.
    pub fn name_of(&self, id: &PlayerId) -> String {
        self.players.lock().unwrap().get(id).map_or_else(|| id.0.clone(), |p| p.player_name.clone())
    }

    /// Something kept for a player under a name, as Java BentoBox's user metadata is.
    pub fn player_meta(&self, player: &PlayerId, key: &str) -> Option<String> {
        self.players.lock().unwrap().get(player)?.meta.get(key).cloned()
    }

    /// Keeps `value` for a player under a name, or forgets it with `None`. The player
    /// must have been seen before.
    pub fn set_player_meta(&self, player: &PlayerId, key: &str, value: Option<&str>) {
        let mut players = self.players.lock().unwrap();
        if let Some(record) = players.get_mut(player) {
            match value {
                Some(value) => record.meta.insert(key.to_string(), value.to_string()),
                None => record.meta.remove(key),
            };
            let _ = storage::save(&*self.storage, PLAYERS, &player.0, record);
        }
    }

    /// The id of a player seen before, by name, ignoring case.
    pub fn id_of(&self, name: &str) -> Result<PlayerId, Fail> {
        let players = self.players.lock().unwrap();
        let found = players.values().find(|p| p.player_name.eq_ignore_ascii_case(name)).map(|p| p.unique_id.clone());
        found.ok_or_else(|| Fail::key("general.errors.unknown-player", &[("name", name)]))
    }

    pub(crate) fn island_of(&self, player: &PlayerId) -> Option<Island> {
        self.islands.lock().unwrap().island_of(self.game_mode.name(), player).cloned()
    }

    /// The island the player owns or is a member of, or the refusal to show them.
    pub fn own_island(&self, player: &PlayerId) -> Result<Island, Fail> {
        self.island_of(player).ok_or_else(|| Fail::key("general.errors.no-island", &[]))
    }

    /// Everyone who owns an island of this game mode or is a member of one.
    pub fn players_with_island(&self) -> Vec<PlayerId> {
        let islands = self.islands.lock().unwrap();
        let ours = islands.all().filter(|island| island.game_mode == self.game_mode.name());
        ours.flat_map(|island| island.team().cloned().collect::<Vec<_>>()).collect()
    }

    fn owned_island(&self, player: &PlayerId) -> Result<Island, Fail> {
        let island = self.own_island(player)?;
        if island.owner.as_ref() == Some(player) { Ok(island) } else { Err(Fail::key("general.errors.not-owner", &[])) }
    }

    pub(crate) fn save_island(&self, island: Island) -> Result<(), Fail> {
        let saved = self.islands.lock().unwrap().save(island);
        saved.map_err(|e| Fail::key("general.errors.general", &[("error", &e.to_string())]))
    }

    /// Removes an island for good: the game mode's part, its record, then everything built on it.
    async fn remove_island<P: Platform>(self: &Arc<Self>, platform: &P, island: &Island) -> Result<(), Fail> {
        self.stop_boss(platform, &island.unique_id).await;
        if let Some(world) = platform.world(&island.world) {
            self.game_mode.remove_island(&world, island).await;
        }
        let deleted = self.islands.lock().unwrap().delete_island(&island.unique_id);
        deleted.map_err(|e| Fail::key("general.errors.general", &[("error", &e.to_string())]))?;
        self.addons.on_island_removed(self, island);
        self.delete_chunks_of(platform, island);
        Ok(())
    }

    // ----- player commands -------------------------------------------------------------

    fn go<P: Platform, U: PlayerHandle>(self: &Arc<Self>, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        self.may_teleport(call.user)?;
        match call.args {
            // With several homes to choose from, ask which.
            [] if self.uses_dialog(call.user, |d| d.go_picker) && self.island_of(&call.user.id()).is_some_and(|i| i.homes.keys().any(|h| !h.is_empty())) => {
                let island = self.own_island(&call.user.id())?;
                let language = call.user.locale();
                let default = self.tr(&language, "bentobox-rs.homes.default", &[]);
                let names = std::iter::once("").chain(island.homes.keys().filter(|name| !name.is_empty()).map(String::as_str));
                let buttons =
                    names.map(|name| (if name.is_empty() { default.clone() } else { name.to_string() }, DialogAction::Home(name.to_string()))).collect();
                self.show_dialog(call.platform, &call.user.id(), self.tr(&language, "commands.island.go.picker.title", &[]), Vec::new(), buttons, true);
            }
            [] => self.island_command(call.platform, call.user),
            // A home's name may be several words.
            words => {
                let island = self.own_island(&call.user.id())?;
                // The island's own name, and the word for its home without a name, lead to
                // where the island starts.
                let default = self.tr(&call.user.locale(), "bentobox-rs.homes.default", &[]);
                let start = [Some(default), island.name.clone()].into_iter().flatten();
                let named = island.homes.keys().filter(|name| !name.is_empty()).map(|name| (name.clone(), name.clone()));
                let names: Vec<(String, String)> = named.chain(start.map(|name| (name, String::new()))).collect();
                let Some(home) = crate::text::best_match(&words.join(" "), names.iter().map(|(shown, home)| (shown.as_str(), home.as_str()))) else {
                    self.tell(call.user, "commands.island.go.unknown-home", &[]);
                    self.list_homes(call.user, &island);
                    return Ok(());
                };
                self.go_home(call.platform, call.user, home);
            }
        }
        Ok(())
    }

    /// Tells the player the names of the island's homes, each one a click away.
    fn list_homes<U: PlayerHandle>(&self, user: &U, island: &Island) {
        self.tell(user, "commands.island.sethome.homes-are", &[]);
        let label = self.game_mode.settings().player_command_aliases.first().cloned().unwrap_or_default();
        // The default home has no name. Java BentoBox leaves it out, which shows an empty
        // list to a player with one home; here it is listed first, under a word for it.
        let default = self.tr(&user.locale(), "bentobox-rs.homes.default", &[]);
        let names = std::iter::once("").chain(island.homes.keys().filter(|name| !name.is_empty()).map(String::as_str));
        for name in names {
            let shown = if name.is_empty() { default.as_str() } else { name };
            let line = self.tr(&user.locale(), "commands.island.sethome.home-list-syntax", &[("name", shown)]);
            let hover = self.tr(&user.locale(), "commands.island.sethome.click-to-teleport", &[]).replace('\'', "\u{2019}");
            let command = format!("/{label} go {name}");
            user.send_message(&format!("<click:run_command:'{}'><hover:show_text:'{hover}'>{line}</hover></click>", command.trim_end()));
        }
    }

    fn homes<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        if !call.args.is_empty() {
            return Err(Fail::Usage);
        }
        let island = self.own_island(&call.user.id())?;
        self.list_homes(call.user, &island);
        Ok(())
    }

    fn delete_home<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        let name = call.args.join(" ");
        let mut island = self.own_island(&call.user.id())?;
        if name.is_empty() {
            // Only named homes can go: the island always has its default one.
            self.tell(call.user, "bentobox-rs.homes.cannot-delete-default", &[]);
            self.list_homes(call.user, &island);
            return Ok(());
        }
        if !island.homes.contains_key(&name) {
            self.tell(call.user, "commands.island.go.unknown-home", &[]);
            self.list_homes(call.user, &island);
            return Ok(());
        }
        self.ask_confirmation(&call, None)?;
        island.remove_home(&name);
        self.save_island(island)?;
        self.tell(call.user, "general.success", &[]);
        Ok(())
    }

    fn set_home<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        let name = call.args.join(" ");
        let mut island = self.own_island(&call.user.id())?;
        let at = call.user.position();
        let (x, z) = (at[0].floor() as i32, at[2].floor() as i32);
        let settings = self.game_mode.settings();
        // The island's part of the nether and of the end are the island too.
        let environment = settings.environment_of(&call.user.world()).filter(|_| island.on_island(x, z));
        let Some(environment) = environment else {
            return Err(Fail::key("commands.island.sethome.must-be-on-your-island", &[]));
        };
        // As in Java BentoBox the default home counts as one, whether or not it was moved.
        let max = self.max_homes(&island);
        let named = island.homes.keys().filter(|h| !h.is_empty()).count();
        if !name.is_empty() && !island.homes.contains_key(&name) && named + 2 > max {
            self.tell(call.user, "commands.island.sethome.too-many-homes", &[("number", &max.to_string())]);
            self.list_homes(call.user, &island);
            return Ok(());
        }
        // As in Java BentoBox, a home in the nether or the end is for worlds that allow
        // it, and is asked about first where the config says so.
        let (allowed, confirm, key) = match environment {
            Environment::Normal => (true, false, ""),
            Environment::Nether => (settings.allow_set_home_in_nether, settings.require_confirmation_to_set_home_in_nether, "nether"),
            Environment::TheEnd => (settings.allow_set_home_in_the_end, settings.require_confirmation_to_set_home_in_the_end, "the-end"),
        };
        if !allowed {
            return Err(Fail::key(&format!("commands.island.sethome.{key}.not-allowed"), &[]));
        }
        if confirm {
            self.ask_confirmation(&call, Some(&format!("commands.island.sethome.{key}.confirmation")))?;
        }
        island.set_home(&name, at, environment);
        self.save_island(island.clone())?;
        self.tell(call.user, "commands.island.sethome.home-set", &[]);
        if island.homes.keys().any(|h| !h.is_empty()) {
            self.list_homes(call.user, &island);
        }
        Ok(())
    }

    /// `renamehome [home]`: asks for the new name, as Java BentoBox does.
    fn rename_home_command<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        let old = call.args.join(" ");
        let island = self.own_island(&call.user.id())?;
        if old.is_empty() || !island.homes.contains_key(&old) {
            self.tell(call.user, "commands.island.go.unknown-home", &[]);
            self.list_homes(call.user, &island);
            return Ok(());
        }
        self.need_member(&island, call.user)?;
        self.ask(call.platform, call.user, "commands.island.renamehome.enter-new-name", crate::prompts::PromptAction::RenameHome { old });
        Ok(())
    }

    /// Gives a home a new name and tells the player how it went.
    pub(crate) fn rename_home<U: PlayerHandle>(&self, user: &U, old: &str, new: &str) {
        let result = self.own_island(&user.id()).and_then(|mut island| {
            // Names differ by more than their case.
            if island.homes.keys().any(|h| h.eq_ignore_ascii_case(new)) {
                return Err(Fail::key("commands.island.renamehome.already-exists", &[]));
            }
            let (at, environment) = island.remove_home(old).ok_or_else(|| Fail::key("commands.island.go.unknown-home", &[]))?;
            island.set_home(new, at, environment);
            self.save_island(island)?;
            Ok(())
        });
        match result {
            Ok(()) => self.tell(user, "general.success", &[]),
            Err(Fail::Key(key, _)) => self.tell(user, &key, &[]),
            Err(Fail::Message(message)) => user.send_message(&message),
            Err(_) => {}
        }
    }

    /// Refuses players below member rank, as Java's rank commands do by default.
    fn need_member<U: PlayerHandle>(&self, island: &Island, user: &U) -> Result<(), Fail> {
        let rank = island.rank_of(&user.id());
        if rank < RanksManager::MEMBER_RANK {
            let rank = self.tr(&user.locale(), &format!("ranks.{}", RanksManager::name(rank)), &[]);
            return Err(Fail::key("general.errors.insufficient-rank", &[("rank", &rank)]));
        }
        Ok(())
    }

    /// `lock`: locks the island to everyone below member rank, or opens it again. It is
    /// the settings panel's `LOCK` flag, a command away.
    fn lock<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        if !call.args.is_empty() {
            return Err(Fail::Usage);
        }
        let mut island = self.own_island(&call.user.id())?;
        self.need_member(&island, call.user)?;
        let locked = self.flag_value(&island, crate::Flag::Lock) > RanksManager::VISITOR_RANK;
        let (rank, key) = if locked { (RanksManager::VISITOR_RANK, "unlocked") } else { (RanksManager::MEMBER_RANK, "locked") };
        island.flags.insert(crate::Flag::Lock.id().to_string(), rank);
        self.save_island(island.clone())?;
        self.tell(call.user, &format!("commands.island.lock.{key}"), &[]);
        // Those now locked out are told why they are about to leave.
        if !locked {
            for visitor in self.players_on(call.platform, &island) {
                if self.locked_out(&island, &visitor.id()) {
                    self.tell(&visitor, "commands.island.lock.you-are-locked-out", &[]);
                }
            }
        }
        Ok(())
    }

    /// `near`: the islands next to the player's own, by compass direction.
    fn near<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        if !call.args.is_empty() {
            return Err(Fail::Usage);
        }
        let island = self.own_island(&call.user.id())?;
        let step = self.game_mode.settings().distance_between_islands * 2;
        let language = call.user.locale();
        let mut found = false;
        for (direction, dx, dz) in [("north", 0, -1), ("south", 0, 1), ("east", 1, 0), ("west", -1, 0)] {
            let at = BlockPos::new(island.center.x + dx * step, island.center.y, island.center.z + dz * step);
            let Some(neighbour) = self.island_at(&island.world, at) else { continue };
            if !found {
                self.tell(call.user, "commands.island.near.the-following-islands", &[]);
                found = true;
            }
            let name = match (&neighbour.name, &neighbour.owner) {
                (Some(name), _) => name.clone(),
                (None, Some(owner)) => self.name_of(owner),
                (None, None) => self.tr(&language, "commands.admin.info.unowned", &[]),
            };
            let direction = self.tr(&language, &format!("commands.island.near.{direction}"), &[]);
            self.tell(call.user, "commands.island.near.syntax", &[("direction", &direction), ("name", &name)]);
        }
        if !found {
            self.tell(call.user, "commands.island.near.no-neighbors", &[]);
        }
        Ok(())
    }

    /// `team uninvite <player>`: withdraws an invitation to the sender's island.
    fn team_uninvite<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        let [name] = call.args else { return Err(Fail::Usage) };
        let island = self.own_island(&call.user.id())?;
        let target = self.id_of(name)?;
        let Some(invite) = self.invite_of(&target, call.platform.now_ms()).filter(|invite| invite.island_id == island.unique_id) else {
            return Err(Fail::key("commands.island.team.invite.cancel.no-invite", &[("name", name)]));
        };
        // The inviter may take their own invitation back; so may the team's higher ranks.
        if invite.inviter != call.user.id() && island.rank_of(&call.user.id()) < RanksManager::SUB_OWNER_RANK {
            let rank = self.tr(&call.user.locale(), &format!("ranks.{}", RanksManager::name(island.rank_of(&call.user.id()))), &[]);
            return Err(Fail::key("general.errors.insufficient-rank", &[("rank", &rank)]));
        }
        self.remove_invite(&target);
        self.tell(call.user, "commands.island.team.invite.cancel.success", &[("name", name)]);
        Ok(())
    }

    async fn reset<P: Platform, U: PlayerHandle>(self: &Arc<Self>, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        // As in Java BentoBox, the new island's bundle can be named.
        let bundle = match call.args {
            [] => None,
            [name] if !self.blueprints.is_empty() => Some(self.bundle_for(call.user, name).await?),
            _ => return Err(Fail::Usage),
        };
        let id = call.user.id();
        let now = call.platform.now_ms();
        self.check_cooldown(call.skips_cooldowns, now, "reset", &id.0, None)?;
        let island = self.owned_island(&id)?;
        self.check_resets_left(call.user)?;
        if self.game_mode.settings().reset_confirmation {
            self.ask_confirmation(&call, Some("commands.island.reset.confirmation"))?;
        }
        self.set_cooldown(now, "reset", &id.0, None, self.game_mode.settings().reset_cooldown);
        self.change_player(&id, |record| record.resets += 1);
        // As in Java BentoBox, the team goes with the island.
        for member in island.team().filter(|m| **m != id) {
            if let Some(member) = call.platform.player(member) {
                self.tell(&member, "commands.island.reset.kicked-from-island", &[("gamemode", &self.game_mode.settings().friendly_name)]);
            }
        }
        self.remove_island(call.platform, &island).await?;
        for member in island.team() {
            self.left_island(call.platform, member, island.owner.as_ref(), false).await;
        }
        // With no island left, this makes a new one, asking which kind if there is a choice.
        let made = self.start_go_or_create(call.platform, call.user, "", bundle.as_deref());
        made.map_err(|error| Fail::key("bentobox-rs.errors.general", &[("error", &error)]))
    }

    fn team_info<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        if !call.args.is_empty() {
            return Err(Fail::Usage);
        }
        let island = self.own_island(&call.user.id())?;
        if island.owner.as_ref() == Some(&call.user.id()) && !self.game_mode.settings().teams_disabled {
            match self.max_team_size(&island).saturating_sub(island.team().count()) {
                0 => self.tell(call.user, "commands.island.team.invite.errors.island-is-full", &[]),
                left => self.tell(call.user, "commands.island.team.invite.you-can-invite", &[("number", &left.to_string())]),
            }
        }
        let online = island.team().filter(|m| call.platform.player(m).is_some()).count();
        self.tell(
            call.user,
            "commands.island.team.info.header",
            &[("total", &island.team().count().to_string()), ("max", &self.max_team_size(&island).to_string()), ("online", &online.to_string())],
        );
        // Members under a heading for each rank, highest rank first.
        let mut ranks: Vec<i32> = island.members.values().copied().filter(|rank| *rank > RanksManager::VISITOR_RANK).collect();
        ranks.sort_unstable_by(|a, b| b.cmp(a));
        ranks.dedup();
        for rank in ranks {
            let members: Vec<_> = island.members.iter().filter(|(_, r)| **r == rank).map(|(m, _)| m).collect();
            let name = self.rank_name(&call.user.locale(), rank);
            if rank == RanksManager::OWNER_RANK {
                self.tell(call.user, "commands.island.team.info.rank-layout.owner", &[("rank", &name)]);
            } else {
                let vars = [("rank", name.as_str()), ("number", &members.len().to_string())];
                self.tell(call.user, "commands.island.team.info.rank-layout.generic", &vars);
            }
            for member in members {
                // Only the team's own members are said to have been away for so long.
                let seen = if rank >= RanksManager::MEMBER_RANK { self.last_seen(call.user, member, call.platform.now_ms()) } else { None };
                let layout = match &seen {
                    _ if call.platform.player(member).is_some() => "online",
                    Some(_) => "offline",
                    None => "offline-not-last-seen",
                };
                let key = format!("commands.island.team.info.member-layout.{layout}");
                self.tell(call.user, &key, &[("name", &self.name_of(member)), ("last_seen", &seen.unwrap_or_default())]);
            }
        }
        Ok(())
    }

    /// How long ago a player was last on the server, in words, if it is known.
    fn last_seen<U: PlayerHandle>(&self, reader: &U, player: &PlayerId, now: u64) -> Option<String> {
        let seen = self.players.lock().unwrap().get(player).map(|record| record.last_seen).filter(|seen| *seen > 0)?;
        let minutes = now.saturating_sub(seen) / 60_000;
        let (number, unit) = match minutes {
            0..60 => (minutes, "minutes"),
            60..1440 => (minutes / 60, "hours"),
            _ => (minutes / 1440, "days"),
        };
        let tr = |key: &str, vars: &[(&str, &str)]| self.tr(&reader.locale(), &format!("commands.island.team.info.last-seen.{key}"), vars);
        Some(tr("layout", &[("number", &number.to_string()), ("unit", &tr(unit, &[]))]))
    }

    /// Fails if this world has no teams.
    fn check_teams_enabled(&self) -> Result<(), Fail> {
        if self.game_mode.settings().teams_disabled { Err(Fail::key("commands.island.team.errors.teams-disabled", &[])) } else { Ok(()) }
    }

    /// The name of a rank in a language.
    fn rank_name(&self, language: &str, rank: i32) -> String {
        self.tr(language, &format!("ranks.{}", RanksManager::name(rank)), &[])
    }

    fn team_invite<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        self.check_teams_enabled()?;
        let [name] = call.args else { return Err(Fail::Usage) };
        let id = call.user.id();
        let island = self.owned_island(&id)?;
        if island.team().count() >= self.max_team_size(&island) {
            return Err(Fail::key("commands.island.team.invite.errors.island-is-full", &[]));
        }
        let Some(target) = call.platform.player_by_name(name) else {
            return Err(Fail::key("general.errors.offline-player", &[]));
        };
        self.remember(&target);
        let target_id = target.id();
        if target_id == id {
            return Err(Fail::key("commands.island.team.invite.errors.cannot-invite-self", &[]));
        }
        self.check_cooldown(call.skips_cooldowns, call.platform.now_ms(), "invite", &island.unique_id, Some(&target_id.0))?;
        if island.is_team_member(&target_id) {
            return Err(Fail::key("commands.island.team.invite.errors.already-on-team", &[]));
        }
        self.invite(&call, target_id, InviteKind::Team, island.unique_id)?;
        self.tell(call.user, "commands.island.team.invite.invitation-sent", &[("name", &target.name())]);
        self.tell(&target, "commands.island.team.invite.name-has-invited-you", &[("name", &call.user.name())]);
        let label = self.root_label(Root::Player);
        self.tell(&target, "commands.island.team.invite.to-accept-or-reject", &[("label", &label)]);
        let loses = self.island_of(&target.id()).is_some();
        if loses {
            self.tell(&target, "commands.island.team.invite.you-will-lose-your-island", &[]);
        }
        // As well as the messages, buttons to answer with.
        if self.uses_dialog(&target, |d| d.team_invites) {
            let name = call.user.name();
            let tr = |key: &str| self.tr(&target.locale(), &format!("commands.island.team.invite.{key}"), &[("name", &name)]);
            let body = [tr("dialog.body")].into_iter().chain(loses.then(|| tr("you-will-lose-your-island"))).collect();
            let run = |word: &str, twice: bool| DialogAction::Run { root: Root::Player, words: vec!["team".into(), word.into()], twice };
            // The dialog has said what accepting costs, so its button also confirms.
            let buttons = vec![(tr("dialog.accept"), run("accept", true)), (tr("dialog.decline"), run("reject", false))];
            self.show_dialog(call.platform, &target.id(), tr("dialog.title"), body, buttons, true);
        }
        Ok(())
    }

    /// Saves an invitation from the sender. One the player has from someone else, or of
    /// another kind, is replaced; the same one again is refused.
    fn invite<P: Platform, U: PlayerHandle>(&self, call: &CommandCall<'_, P, U>, player: PlayerId, kind: InviteKind, island_id: String) -> Result<(), Fail> {
        let (inviter, created) = (call.user.id(), call.platform.now_ms());
        if let Some(before) = self.invite_of(&player, created) {
            if before.inviter == inviter && before.kind == kind {
                return Err(Fail::key("commands.island.team.invite.errors.you-have-already-invited", &[]));
            }
            self.tell(call.user, "commands.island.team.invite.removing-invite", &[]);
        }
        self.add_invite(Invite { unique_id: player, kind, island_id, inviter, created })
    }

    /// Accepts an invitation to be trusted or cooped.
    fn accept_rank<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>, invite: Invite) -> Result<(), Fail> {
        let id = call.user.id();
        let mut island = self.own_island(&invite.inviter)?;
        let (rank, sender, target) = match invite.kind {
            InviteKind::Coop => (RanksManager::COOP_RANK, "coop.success", "coop.you-are-a-coop-member"),
            _ => (RanksManager::TRUSTED_RANK, "trust.success", "trust.you-are-trusted"),
        };
        self.remove_invite(&id);
        self.check_room_for_rank(&island, Some(rank))?;
        // They may have been given a higher rank since they were invited.
        if island.rank_of(&id) < rank {
            island.members.insert(id, rank);
            self.save_island(island)?;
        }
        if let Some(inviter) = call.platform.player(&invite.inviter) {
            self.tell(&inviter, &format!("commands.island.team.{sender}"), &[("name", &call.user.name())]);
        }
        self.tell(call.user, &format!("commands.island.team.{target}"), &[("name", &self.name_of(&invite.inviter))]);
        Ok(())
    }

    async fn team_accept<P: Platform, U: PlayerHandle>(self: &Arc<Self>, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        if !call.args.is_empty() {
            return Err(Fail::Usage);
        }
        let id = call.user.id();
        let no_invite = || Fail::key("commands.island.team.invite.errors.none-invited-you", &[]);
        let invite = self.invite_of(&id, call.platform.now_ms()).ok_or_else(no_invite)?;
        if invite.kind != InviteKind::Team {
            return self.accept_rank(call, invite);
        }
        if let Err(disabled) = self.check_teams_enabled() {
            self.remove_invite(&id);
            return Err(disabled);
        }
        let mut island = self.islands.lock().unwrap().get(&invite.island_id).cloned().ok_or_else(no_invite)?;
        if island.team().count() >= self.max_team_size(&island) {
            return Err(Fail::key("commands.island.team.invite.errors.island-is-full", &[]));
        }
        // Joining a team means giving up your own island.
        if let Some(old) = self.island_of(&id) {
            if old.owner.as_ref() != Some(&id) || old.team().count() > 1 {
                return Err(Fail::key("commands.island.team.invite.errors.you-already-are-in-team", &[]));
            }
            self.ask_confirmation(&call, Some("commands.island.team.invite.accept.confirmation"))?;
            self.remove_island(call.platform, &old).await?;
        }
        self.remove_invite(&id);
        if self.game_mode.settings().deaths_team_join_reset {
            self.change_player(&id, |record| record.deaths = 0);
        }
        island.members.insert(id.clone(), RanksManager::MEMBER_RANK);
        let owner = island.owner.clone();
        self.save_island(island)?;
        self.joined_island(call.platform, &id, owner.as_ref()).await;
        self.tell(call.user, "commands.island.team.invite.accept.you-joined-island", &[("label", &self.root_label(Root::Player))]);
        if let Some(inviter) = call.platform.player(&invite.inviter) {
            let key = "commands.island.team.invite.accept.name-joined-your-island";
            self.tell(&inviter, key, &[("name", &call.user.name())]);
        }
        self.island_command(call.platform, call.user);
        call.user.set_game_mode(&self.game_mode.settings().default_game_mode).await;
        Ok(())
    }

    fn team_reject<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        if !call.args.is_empty() {
            return Err(Fail::Usage);
        }
        let Some(invite) = self.invite_of(&call.user.id(), call.platform.now_ms()) else {
            return Err(Fail::key("commands.island.team.invite.errors.none-invited-you", &[]));
        };
        self.remove_invite(&call.user.id());
        self.tell(call.user, "commands.island.team.invite.reject.you-rejected-invite", &[]);
        if let Some(inviter) = call.platform.player(&invite.inviter) {
            let key = "commands.island.team.invite.reject.name-rejected-your-invite";
            self.tell(&inviter, key, &[("name", &call.user.name())]);
        }
        Ok(())
    }

    async fn team_leave<P: Platform, U: PlayerHandle>(self: &Arc<Self>, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        self.check_teams_enabled()?;
        if !call.args.is_empty() {
            return Err(Fail::Usage);
        }
        let id = call.user.id();
        let mut island = self.own_island(&id)?;
        if island.owner.as_ref() == Some(&id) {
            return Err(Fail::key("commands.island.team.leave.cannot-leave", &[]));
        }
        let lose_reset = self.game_mode.settings().leavers_lose_reset;
        if lose_reset && !self.pending.lock().unwrap().contains_key(&id) {
            self.tell_resets_left(call.user);
        }
        if self.game_mode.settings().leave_confirmation {
            self.ask_confirmation(&call, None)?;
        }
        island.members.remove(&id);
        let owner = island.owner.clone();
        self.save_island(island.clone())?;
        self.addons.on_team_left(self, &island, &id);
        self.set_cooldown(call.platform.now_ms(), "invite", &island.unique_id, Some(&id.0), self.game_mode.settings().invite_cooldown * 60);
        self.tell(call.user, "commands.island.team.leave.success", &[]);
        if lose_reset {
            self.change_player(&id, |record| record.resets += 1);
            self.tell_resets_left(call.user);
        }
        self.left_island(call.platform, &id, owner.as_ref(), false).await;
        if let Some(owner) = owner.and_then(|o| call.platform.player(&o)) {
            self.tell(&owner, "commands.island.team.leave.left-your-island", &[("name", &call.user.name())]);
        }
        Ok(())
    }

    async fn team_kick<P: Platform, U: PlayerHandle>(self: &Arc<Self>, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        self.check_teams_enabled()?;
        let [name] = call.args else { return Err(Fail::Usage) };
        let id = call.user.id();
        let mut island = self.owned_island(&id)?;
        let found = island.team().find(|m| self.name_of(m).eq_ignore_ascii_case(name)).cloned();
        let Some(target) = found else {
            return Err(Fail::key("general.errors.not-in-team", &[]));
        };
        if target == id {
            return Err(Fail::key("commands.island.team.kick.cannot-kick", &[]));
        }
        if self.game_mode.settings().kick_confirmation {
            self.ask_confirmation(&call, None)?;
        }
        island.members.remove(&target);
        self.save_island(island.clone())?;
        self.addons.on_team_left(self, &island, &target);
        self.set_cooldown(call.platform.now_ms(), "invite", &island.unique_id, Some(&target.0), self.game_mode.settings().invite_cooldown * 60);
        self.tell(call.user, "commands.island.team.kick.success", &[("name", &self.name_of(&target))]);
        if let Some(kicked) = call.platform.player(&target) {
            let vars = [("name", call.user.name()), ("gamemode", self.game_mode.settings().friendly_name.clone())];
            let vars: Vec<(&str, &str)> = vars.iter().map(|(k, v)| (*k, v.as_str())).collect();
            self.tell(&kicked, "commands.island.team.kick.player-kicked", &vars);
        }
        self.left_island(call.platform, &target, island.owner.as_ref(), true).await;
        Ok(())
    }

    /// Trust, coop, promote and their opposites, and handing the island over: each changes
    /// one named player's rank on the sender's island, with Java BentoBox's checks.
    fn team_rank<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>, change: RankChange) -> Result<(), Fail> {
        use RankChange::*;
        use RanksManager as R;
        let [name] = call.args else { return Err(Fail::Usage) };
        let id = call.user.id();
        let mut island = self.own_island(&id)?;
        let team = |key: &str| format!("commands.island.team.{key}");
        let fail = |key: &str| Err(Fail::key(&team(key), &[]));
        if matches!(change, Promote | Demote | SetOwner) && island.team().count() < 2 {
            return Err(Fail::key("general.errors.no-team", &[]));
        }
        // These commands are for the owner unless the island's settings say otherwise,
        // and those settings do not exist yet.
        let my_rank = island.rank_of(&id);
        if change == SetOwner && my_rank < R::OWNER_RANK {
            return Err(Fail::key("general.errors.not-owner", &[]));
        }
        if my_rank < R::OWNER_RANK {
            return Err(Fail::key("general.errors.insufficient-rank", &[("rank", &self.rank_name(&call.user.locale(), my_rank))]));
        }
        let target = self.id_of(name)?;
        // Taking the coop or trusted rank away starts a cool down on giving it back.
        let settings = self.game_mode.settings();
        let (cooldown, minutes) = match change {
            Coop | Uncoop => ("coop", settings.coop_cooldown),
            Trust | Untrust => ("trust", settings.trust_cooldown),
            _ => ("", 0),
        };
        let now = call.platform.now_ms();
        if matches!(change, Coop | Trust) {
            self.check_cooldown(call.skips_cooldowns, now, cooldown, &island.unique_id, Some(&target.0))?;
        }
        let rank = island.rank_of(&target);
        let member = island.is_team_member(&target);
        let itself = target == id;
        // The new rank (None takes the player's rank away), and what to tell the two of them.
        let (new_rank, told_sender, told_target) = match change {
            Trust if itself => return fail("trust.trust-in-yourself"),
            Trust if rank >= R::TRUSTED_RANK => return fail("trust.player-already-trusted"),
            Trust => (Some(R::TRUSTED_RANK), "trust.success", Some("trust.you-are-trusted")),
            Coop if itself => return fail("coop.cannot-coop-yourself"),
            Coop if rank > R::VISITOR_RANK => return fail("coop.already-has-rank"),
            Coop => (Some(R::COOP_RANK), "coop.success", Some("coop.you-are-a-coop-member")),
            Untrust if itself => return fail("untrust.cannot-untrust-yourself"),
            Untrust if member => return fail("untrust.cannot-untrust-member"),
            Untrust if rank != R::TRUSTED_RANK => return fail("untrust.player-not-trusted"),
            Untrust => (None, "untrust.success", Some("untrust.you-are-no-longer-trusted")),
            Uncoop if itself => return fail("uncoop.cannot-uncoop-yourself"),
            Uncoop if member => return fail("uncoop.cannot-uncoop-member"),
            Uncoop if rank != R::COOP_RANK => return fail("uncoop.player-not-cooped"),
            Uncoop => (None, "uncoop.success", Some("uncoop.you-are-no-longer-a-coop-member")),
            Promote if !member => return fail("promote.errors.must-be-member"),
            Promote if itself => return fail("promote.errors.cant-promote-yourself"),
            Promote if rank >= my_rank => return fail("promote.errors.cant-promote"),
            // The ranks of a team are member and sub-owner; promotion stops short of owner.
            Promote if rank >= R::SUB_OWNER_RANK => return fail("promote.failure"),
            Promote => (Some(R::SUB_OWNER_RANK), "promote.success", None),
            Demote if !member => return fail("demote.errors.must-be-member"),
            Demote if itself => return fail("demote.errors.cant-demote-yourself"),
            Demote if rank >= my_rank => return fail("demote.errors.cant-demote"),
            Demote if rank <= R::MEMBER_RANK => return fail("demote.failure"),
            Demote => (Some(R::MEMBER_RANK), "demote.success", None),
            SetOwner if itself => return fail("setowner.errors.cant-transfer-to-yourself"),
            SetOwner if !member => return fail("setowner.errors.target-is-not-member"),
            SetOwner => (Some(R::OWNER_RANK), "setowner.name-is-the-owner", Some("setowner.you-are-the-owner")),
        };
        self.check_room_for_rank(&island, new_rank)?;
        if settings.invite_confirmation && matches!(change, Coop | Trust) {
            let (kind, word) = if change == Coop { (InviteKind::Coop, "coop") } else { (InviteKind::Trust, "trust") };
            self.invite(&call, target.clone(), kind, island.unique_id)?;
            self.tell(call.user, &team("invite.invitation-sent"), &[("name", &self.name_of(&target))]);
            if let Some(target) = call.platform.player(&target) {
                self.tell(&target, &team(&format!("{word}.name-has-invited-you")), &[("name", &call.user.name())]);
                self.tell(&target, &team("invite.to-accept-or-reject"), &[("label", &self.root_label(Root::Player))]);
            }
            return Ok(());
        }
        match new_rank {
            Some(rank) => island.members.insert(target.clone(), rank),
            None => island.members.remove(&target),
        };
        if change == SetOwner {
            // As in Java BentoBox, the old owner stays on as sub-owner.
            island.members.insert(id.clone(), R::SUB_OWNER_RANK);
            island.owner = Some(target.clone());
        }
        if matches!(change, Uncoop | Untrust) {
            self.set_cooldown(now, cooldown, &island.unique_id, Some(&target.0), minutes * 60);
        }
        self.save_island(island)?;
        let rank_name = self.rank_name(&call.user.locale(), new_rank.unwrap_or(R::VISITOR_RANK));
        self.tell(call.user, &team(told_sender), &[("name", &self.name_of(&target)), ("rank", &rank_name)]);
        if let (Some(key), Some(target)) = (told_target, call.platform.player(&target)) {
            self.tell(&target, &team(key), &[("name", &call.user.name())]);
        }
        Ok(())
    }

    // ----- island names ----------------------------------------------------------------

    /// `setname <name>`: the owner names the island. The name may be several words.
    fn set_name<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        let name = call.args.join(" ");
        if name.is_empty() {
            return Err(Fail::Usage);
        }
        let mut island = self.owned_island(&call.user.id())?;
        let settings = self.game_mode.settings();
        let key = |key: &str| format!("commands.island.setname.{key}");
        let length = name.chars().count();
        if length < settings.name_min_length {
            return Err(Fail::key(&key("name-too-short"), &[("number", &settings.name_min_length.to_string())]));
        }
        if length > settings.name_max_length {
            return Err(Fail::key(&key("name-too-long"), &[("number", &settings.name_max_length.to_string())]));
        }
        let taken = |other: &Island| {
            other.unique_id != island.unique_id && other.game_mode == island.game_mode && other.name.as_ref().is_some_and(|n| n.eq_ignore_ascii_case(&name))
        };
        if settings.name_uniqueness && self.islands.lock().unwrap().all().any(taken) {
            return Err(Fail::key(&key("name-already-exists"), &[]));
        }
        island.name = Some(name.clone());
        self.save_island(island)?;
        self.tell(call.user, &key("success"), &[("name", &name)]);
        Ok(())
    }

    /// `resetname` for the owner, and `resetname <player>` for admins.
    fn reset_name<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>, admin: bool) -> Result<(), Fail> {
        let (mut island, key, owner) = match (admin, call.args) {
            (false, []) => (self.owned_island(&call.user.id())?, "commands.island.resetname.success", String::new()),
            (true, [name]) => (self.island_of_named(name)?, "commands.admin.resetname.success", self.name_of(&self.id_of(name)?)),
            _ => return Err(Fail::Usage),
        };
        island.name = None;
        self.save_island(island)?;
        self.tell(call.user, key, &[("name", &owner)]);
        Ok(())
    }

    // ----- keeping players off an island ---------------------------------------------

    fn banned(&self, island: &Island) -> Vec<PlayerId> {
        island.members.iter().filter(|(_, rank)| **rank == RanksManager::BANNED_RANK).map(|(p, _)| p.clone()).collect()
    }

    /// Sends a player off someone else's island: to their own if they have one, else to
    /// where new players arrive.
    pub async fn send_away<P: Platform>(self: &Arc<Self>, platform: &P, player: &P::Player) {
        if self.island_of(&player.id()).is_some() {
            self.island_command(platform, player);
        } else if let Some(spawn) = self.spawn_island() {
            self.send_to_island(platform, player, spawn, "");
        } else if let Err(error) = platform.send_to_spawn(player).await {
            platform.log(true, &format!("Could not send {} to spawn: {error}", player.name()));
        }
    }

    fn stands_on<U: PlayerHandle>(player: &U, island: &Island) -> bool {
        let at = player.position();
        let world = player.world();
        let in_its_worlds = world.strip_prefix(island.world.as_str()).is_some_and(|rest| matches!(rest, "" | "_nether" | "_the_end"));
        in_its_worlds && island.on_island(at[0].floor() as i32, at[2].floor() as i32)
    }

    async fn ban<P: Platform, U: PlayerHandle>(self: &Arc<Self>, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        let [name] = call.args else { return Err(Fail::Usage) };
        let id = call.user.id();
        let mut island = self.owned_island(&id)?;
        let target = self.id_of(name)?;
        let fail = |key: &str| Err(Fail::key(&format!("commands.island.ban.{key}"), &[]));
        if target == id {
            return fail("cannot-ban-yourself");
        }
        if island.is_team_member(&target) {
            return fail("cannot-ban-member");
        }
        if island.rank_of(&target) == RanksManager::BANNED_RANK {
            return fail("player-already-banned");
        }
        self.check_cooldown(call.skips_cooldowns, call.platform.now_ms(), "ban", &island.unique_id, Some(&target.0))?;
        let online = call.platform.player(&target);
        if let Some(online) = &online
            && online.has_permission(&self.permission_node("admin.noban")).await
        {
            return fail("cannot-ban");
        }
        island.members.insert(target.clone(), RanksManager::BANNED_RANK);
        self.save_island(island.clone())?;
        self.tell(call.user, "commands.island.ban.player-banned", &[("name", &self.name_of(&target))]);
        if let Some(online) = online {
            self.tell(&online, "commands.island.ban.owner-banned-you", &[("name", &call.user.name())]);
            if Self::stands_on(&online, &island) {
                self.send_away(call.platform, &online).await;
            }
        }
        Ok(())
    }

    fn unban<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        let [name] = call.args else { return Err(Fail::Usage) };
        let id = call.user.id();
        let mut island = self.owned_island(&id)?;
        let target = self.id_of(name)?;
        if target == id {
            return Err(Fail::key("commands.island.unban.cannot-unban-yourself", &[]));
        }
        if island.rank_of(&target) != RanksManager::BANNED_RANK {
            return Err(Fail::key("commands.island.unban.player-not-banned", &[]));
        }
        island.members.remove(&target);
        self.set_cooldown(call.platform.now_ms(), "ban", &island.unique_id, Some(&target.0), self.game_mode.settings().ban_cooldown * 60);
        self.save_island(island)?;
        self.tell(call.user, "commands.island.unban.player-unbanned", &[("name", &self.name_of(&target))]);
        if let Some(online) = call.platform.player(&target) {
            self.tell(&online, "commands.island.unban.you-are-unbanned", &[("name", &call.user.name())]);
        }
        Ok(())
    }

    fn ban_list<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        if !call.args.is_empty() {
            return Err(Fail::Usage);
        }
        let island = self.own_island(&call.user.id())?;
        let mut names: Vec<String> = self.banned(&island).iter().map(|b| self.name_of(b)).collect();
        if names.is_empty() {
            self.tell(call.user, "commands.island.banlist.noone", &[]);
            return Ok(());
        }
        names.sort();
        self.tell(call.user, "commands.island.banlist.the-following", &[]);
        self.tell(call.user, "commands.island.banlist.names", &[("line", &names.join(", "))]);
        Ok(())
    }

    async fn expel<P: Platform, U: PlayerHandle>(self: &Arc<Self>, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        let [name] = call.args else { return Err(Fail::Usage) };
        let id = call.user.id();
        let island = self.owned_island(&id)?;
        let Some(target) = call.platform.player_by_name(name) else {
            return Err(Fail::key("general.errors.offline-player", &[]));
        };
        let fail = |key: &str| Err(Fail::key(&format!("commands.island.expel.{key}"), &[]));
        if target.id() == id {
            return fail("cannot-expel-yourself");
        }
        if island.is_team_member(&target.id()) {
            return fail("cannot-expel-member");
        }
        if !Self::stands_on(&target, &island) {
            return fail("not-on-island");
        }
        for node in ["admin.noexpel", "mod.bypassexpel"] {
            if target.has_permission(&self.permission_node(node)).await {
                return fail("cannot-expel");
            }
        }
        self.tell(call.user, "commands.island.expel.success", &[("name", &target.name())]);
        self.tell(&target, "commands.island.expel.player-expelled-you", &[("name", &call.user.name())]);
        self.send_away(call.platform, &target).await;
        Ok(())
    }

    // ----- admin commands --------------------------------------------------------------

    /// The island of the player named in an admin command.
    pub fn island_of_named(&self, name: &str) -> Result<Island, Fail> {
        let id = self.id_of(name)?;
        self.island_of(&id).ok_or_else(|| Fail::key("general.errors.player-has-no-island", &[]))
    }

    /// The island a command is about: the named player's, or with no name the one the
    /// sender is standing on.
    pub(crate) fn island_named_or_here<P: Platform, U: PlayerHandle>(&self, call: &CommandCall<'_, P, U>) -> Result<Island, Fail> {
        match call.args {
            [name] => self.island_of_named(name),
            [] if call.user.is_player() => {
                let at = call.user.position();
                let found = self.island_at(&call.user.world(), BlockPos::new(at[0].floor() as i32, at[1].floor() as i32, at[2].floor() as i32));
                found.ok_or_else(|| Fail::key("commands.admin.info.no-island", &[]))
            }
            _ => Err(Fail::Usage),
        }
    }

    /// `info` for players and admins, as Java's `IslandInfo` shows it.
    fn info<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>, admin: bool) -> Result<(), Fail> {
        let island = self.island_named_or_here(&call)?;
        let send = |key: &str, vars: &[(&str, &str)]| self.tell(call.user, &format!("commands.admin.info.{key}"), vars);
        send("title", &[]);
        if let Some(name) = &island.name {
            send("island-name", &[("name", name)]);
        }
        if admin {
            send("island-uuid", &[("uuid", &island.unique_id)]);
        }
        match &island.owner {
            Some(owner) => {
                send("owner", &[("owner", &self.name_of(owner)), ("uuid", &owner.0)]);
                if admin {
                    let limit = self.game_mode.settings().reset_limit;
                    let total = if limit < 0 { "Unlimited".to_string() } else { limit.to_string() };
                    send("deaths", &[("number", &self.deaths(owner).to_string())]);
                    send("resets-left", &[("number", &self.resets(owner).to_string()), ("total", &total)]);
                }
            }
            None if island.spawn => send("is-spawn", &[]),
            None => send("unowned", &[]),
        }
        send("team-members-title", &[]);
        let mut members: Vec<_> = island.members.iter().collect();
        members.sort_by_key(|(_, rank)| -**rank);
        for (member, rank) in members {
            let format = if *rank == RanksManager::OWNER_RANK { "team-owner-format" } else { "team-member-format" };
            send(format, &[("name", &self.name_of(member)), ("rank", &self.rank_name(&call.user.locale(), *rank))]);
        }
        let (c, r) = (island.center, island.protection_range);
        if admin {
            send("max-team-size", &[("number", &self.max_team_size(&island).to_string())]);
            send("max-coop-size", &[("number", &self.max_members(&island, RanksManager::COOP_RANK).to_string())]);
            send("max-trusted-size", &[("number", &self.max_members(&island, RanksManager::TRUSTED_RANK).to_string())]);
        }
        send("island-center", &[("xyz", &format!("{},{},{}", c.x, c.y, c.z))]);
        send("protection-range", &[("range", &r.to_string())]);
        if admin {
            send("max-protection-range", &[("range", &island.range.to_string())]);
        } else {
            let (from, to) = (format!("{},{}", c.x - r, c.z - r), format!("{},{}", c.x + r - 1, c.z + r - 1));
            send("protection-coords", &[("xz1", &from), ("xz2", &to)]);
        }
        Ok(())
    }

    async fn admin_delete<P: Platform, U: PlayerHandle>(self: &Arc<Self>, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        let island = self.island_named_or_here(&call)?;
        self.ask_confirmation(&call, None)?;
        self.remove_island(call.platform, &island).await?;
        let c = island.center;
        self.tell(call.user, "commands.admin.delete.deleted-island", &[("xyz", &format!("{},{},{}", c.x, c.y, c.z))]);
        Ok(())
    }

    fn admin_set_range<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        let [name, range] = call.args else { return Err(Fail::Usage) };
        let mut island = self.island_of_named(name)?;
        let Ok(range) = range.parse::<i32>() else {
            return Err(Fail::key("general.errors.must-be-positive-number", &[("number", range)]));
        };
        if range < 1 || range > island.range {
            if range < 1 {
                return Err(Fail::key("commands.admin.range.invalid-value.too-low", &[]));
            }
            let limit = island.range.to_string();
            return Err(Fail::key("commands.admin.range.invalid-value.too-high", &[("number", &limit)]));
        }
        island.protection_range = range;
        self.save_island(island)?;
        self.tell(call.user, "commands.admin.setrange.range-updated", &[("number", &range.to_string())]);
        Ok(())
    }

    /// `tp <player> [home]`: go to a player's island.
    fn admin_teleport<P: Platform, U: PlayerHandle>(self: &Arc<Self>, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        let (name, home) = match call.args {
            [name] => (name, ""),
            [name, home] => (name, *home),
            _ => return Err(Fail::Usage),
        };
        let island = self.island_of_named(name)?;
        if !home.is_empty() && !island.homes.contains_key(home) {
            return Err(Fail::key("commands.island.go.unknown-home", &[]));
        }
        self.send_to_island(call.platform, call.user, island, home);
        Ok(())
    }

    /// `tpnether <player>` and `tpend <player>`: go to a player's island in the nether or
    /// the end, whose part there is built if nobody has been there yet.
    fn admin_teleport_to<P: Platform, U: PlayerHandle>(self: &Arc<Self>, call: CommandCall<'_, P, U>, environment: Environment) -> Result<(), Fail> {
        let [name] = call.args else { return Err(Fail::Usage) };
        let island = self.island_of_named(name)?;
        if self.game_mode.settings().world_for(environment).is_none() {
            return Err(Fail::key("general.errors.no-safe-location-found", &[]));
        }
        self.travel(call.platform, call.user, island, environment, "");
        Ok(())
    }

    /// The island a rank command is about: the named owner's, or else the player's own.
    fn island_for_rank(&self, player: &PlayerId, owner: Option<&&str>) -> Result<Island, Fail> {
        match owner {
            Some(owner) => self.island_of_named(owner),
            None => self.island_of(player).ok_or_else(|| Fail::key("general.errors.player-has-no-island", &[])),
        }
    }

    pub(crate) fn owner_name(&self, island: &Island) -> String {
        island.owner.as_ref().map(|owner| self.name_of(owner)).unwrap_or_default()
    }

    fn admin_get_rank<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        let [name, owner @ ..] = call.args else { return Err(Fail::Usage) };
        if owner.len() > 1 {
            return Err(Fail::Usage);
        }
        let target = self.id_of(name)?;
        let island = self.island_for_rank(&target, owner.first())?;
        let rank = self.rank_name(&call.user.locale(), island.rank_of(&target));
        self.tell(call.user, "commands.admin.getrank.rank-is", &[("rank", &rank), ("name", &self.owner_name(&island))]);
        Ok(())
    }

    fn admin_set_rank<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        use RanksManager as R;
        let [name, rank, owner @ ..] = call.args else { return Err(Fail::Usage) };
        if owner.len() > 1 {
            return Err(Fail::Usage);
        }
        let target = self.id_of(name)?;
        let key = |key: &str| format!("commands.admin.setrank.{key}");
        let language = call.user.locale();
        // A rank is named as the locale files name it, in any language, or by its key.
        let wanted = [R::BANNED_RANK, R::VISITOR_RANK, R::COOP_RANK, R::TRUSTED_RANK, R::MEMBER_RANK, R::SUB_OWNER_RANK, R::OWNER_RANK]
            .into_iter()
            .find(|r| R::name(*r).eq_ignore_ascii_case(rank) || crate::text::to_plain(&self.rank_name(&language, *r)).eq_ignore_ascii_case(rank));
        let Some(wanted) = wanted else {
            let ranks: Vec<&str> = SETTABLE_RANKS.iter().map(|r| R::name(*r)).collect();
            return Err(Fail::key(&key("unknown-rank"), &[("rank", rank), ("ranks", &ranks.join(", "))]));
        };
        if wanted <= R::VISITOR_RANK {
            return Err(Fail::key(&key("not-possible"), &[]));
        }
        let mut island = self.island_for_rank(&target, owner.first())?;
        let current = island.rank_of(&target);
        if wanted >= R::OWNER_RANK || current >= R::OWNER_RANK {
            return Err(Fail::key(&key("cannot-set-owner"), &[]));
        }
        let rank_name = self.rank_name(&language, wanted);
        if current == wanted {
            return Err(Fail::key(&key("already-rank"), &[("name", &self.name_of(&target)), ("rank", &rank_name)]));
        }
        // Nobody is on two teams.
        if wanted >= R::MEMBER_RANK && self.island_of(&target).is_some_and(|other| other.unique_id != island.unique_id) {
            return Err(Fail::key("commands.admin.team.add.name-has-island", &[("name", &self.name_of(&target))]));
        }
        island.members.insert(target.clone(), wanted);
        let owner = self.owner_name(&island);
        self.save_island(island)?;
        let from = self.rank_name(&language, current);
        self.tell(call.user, &key("rank-set"), &[("from", &from), ("to", &rank_name), ("name", &owner)]);
        if let Some(online) = call.platform.player(&target) {
            let rank_name = self.rank_name(&online.locale(), wanted);
            self.tell(&online, &key("admin-changed-rank"), &[("name", &owner), ("rank", &rank_name)]);
        }
        Ok(())
    }

    /// `settings <player>`: open the settings of a player's island.
    async fn admin_settings<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        let Some(player) = call.platform.player(&call.user.id()) else {
            return Err(Fail::key("general.errors.use-in-game", &[]));
        };
        // With no player named, the world's own settings.
        match call.args {
            [] => self.open_world_settings(call.platform, &player).await,
            [name] => self.open_settings(call.platform, &player, &self.island_of_named(name)?).await,
            _ => return Err(Fail::Usage),
        }
        Ok(())
    }

    /// `resetflags [flag]`: put every island's settings, or one of them, back to default.
    fn admin_reset_flags<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        let flag = match call.args {
            [] => None,
            [flag] => Some(self.flag(flag).ok_or_else(|| Fail::key("commands.admin.settings.unknown-setting", &[]))?),
            _ => return Err(Fail::Usage),
        };
        self.ask_confirmation(&call, Some("commands.admin.resetflags.confirm"))?;
        let changed: Vec<Island> =
            self.islands.lock().unwrap().all().filter(|i| i.game_mode == self.game_mode.name() && !i.flags.is_empty()).cloned().collect();
        for mut island in changed {
            match flag {
                Some(flag) => drop(island.flags.remove(flag.id())),
                None => island.flags.clear(),
            }
            self.save_island(island)?;
        }
        match flag {
            Some(flag) => self.tell(call.user, "commands.admin.resetflags.success-one", &[("name", flag.id())]),
            None => self.tell(call.user, "commands.admin.resetflags.success", &[]),
        }
        Ok(())
    }

    fn admin_version<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        let islands = self.islands.lock().unwrap().all().filter(|i| i.game_mode == self.game_mode.name()).count();
        call.user.send_message(&format!("<gold>BentoBox-rs</gold> <aqua>{}</aqua>", env!("CARGO_PKG_VERSION")));
        let settings = self.game_mode.settings();
        call.user.send_message(&format!("<gold>{}</gold> <aqua>{}</aqua>: {islands} islands", settings.friendly_name, settings.world_name));
        Ok(())
    }

    /// `team add <owner> <player>`
    fn admin_team_add<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        let [owner, name] = call.args else { return Err(Fail::Usage) };
        let (owner_id, target) = (self.id_of(owner)?, self.id_of(name)?);
        let mut island = self.island_of_named(owner)?;
        if island.owner.as_ref() != Some(&owner_id) {
            return Err(Fail::key("commands.admin.team.add.name-not-owner", &[("name", &self.name_of(&owner_id))]));
        }
        if self.island_of(&target).is_some() {
            return Err(Fail::key("commands.admin.team.add.name-has-island", &[("name", &self.name_of(&target))]));
        }
        island.members.insert(target.clone(), RanksManager::MEMBER_RANK);
        self.save_island(island)?;
        let vars = [("name", self.name_of(&target)), ("owner", self.name_of(&owner_id))];
        let vars: Vec<(&str, &str)> = vars.iter().map(|(k, v)| (*k, v.as_str())).collect();
        self.tell(call.user, "commands.admin.team.add.success", &vars);
        Ok(())
    }

    /// `team kick <player>`
    fn admin_team_kick<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        let [name] = call.args else { return Err(Fail::Usage) };
        let target = self.id_of(name)?;
        let key = |key: &str| format!("commands.admin.team.kick.{key}");
        let Some(mut island) = self.island_of(&target).filter(|island| island.team().count() > 1) else {
            return Err(Fail::key(&key("not-in-team"), &[]));
        };
        if island.owner.as_ref() == Some(&target) {
            return Err(Fail::key(&key("cannot-kick-owner"), &[]));
        }
        island.members.remove(&target);
        let owner = self.owner_name(&island);
        self.save_island(island.clone())?;
        self.addons.on_team_left(self, &island, &target);
        self.tell(call.user, &key("success"), &[("name", &self.name_of(&target)), ("owner", &owner)]);
        if let Some(online) = call.platform.player(&target) {
            self.tell(&online, &key("admin-kicked"), &[]);
        }
        Ok(())
    }

    /// `team setowner <player> [island owner]`: the player's own team island, or the
    /// named owner's island, becomes the player's. The old owner stays as sub-owner.
    fn admin_team_set_owner<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        let [name, owner @ ..] = call.args else { return Err(Fail::Usage) };
        if owner.len() > 1 {
            return Err(Fail::Usage);
        }
        let target = self.id_of(name)?;
        let key = |key: &str| format!("commands.admin.team.setowner.{key}");
        let mut island = match (owner.first(), self.island_of(&target)) {
            (Some(owner), _) => self.island_of_named(owner)?,
            (None, Some(island)) => island,
            (None, None) => return Err(Fail::key(&key("specify-island"), &[])),
        };
        let name = self.name_of(&target);
        if island.owner.as_ref() == Some(&target) {
            return Err(Fail::key(&key("already-owner"), &[("name", &name)]));
        }
        if self.island_of(&target).is_some_and(|other| other.unique_id != island.unique_id) {
            return Err(Fail::key("commands.admin.team.add.name-has-island", &[("name", &name)]));
        }
        if let Some(old) = island.owner.replace(target.clone()) {
            island.members.insert(old, RanksManager::SUB_OWNER_RANK);
        }
        island.members.insert(target.clone(), RanksManager::OWNER_RANK);
        self.save_island(island)?;
        self.tell(call.user, &key("success"), &[("name", &name)]);
        if let Some(online) = call.platform.player(&target) {
            self.tell(&online, "commands.island.team.setowner.you-are-the-owner", &[]);
        }
        Ok(())
    }

    /// `team disband <owner>`: everyone but the owner leaves the team.
    fn admin_team_disband<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        let [name] = call.args else { return Err(Fail::Usage) };
        let target = self.id_of(name)?;
        let mut island = self.island_of_named(name)?;
        let key = |key: &str| format!("commands.admin.team.disband.{key}");
        if island.owner.as_ref() != Some(&target) {
            return Err(Fail::key(&key("use-disband-owner"), &[("owner", &self.owner_name(&island))]));
        }
        let team: Vec<PlayerId> = island.team().filter(|member| **member != target).cloned().collect();
        if team.is_empty() {
            return Err(Fail::key("general.errors.no-team", &[]));
        }
        for member in &team {
            island.members.remove(member);
        }
        self.save_island(island.clone())?;
        // As in Java BentoBox, each member of a disbanded team has been kicked.
        for member in &team {
            self.addons.on_team_left(self, &island, member);
        }
        for member in team.iter().chain([&target]) {
            if let Some(online) = call.platform.player(member) {
                self.tell(&online, &key("disbanded"), &[]);
            }
        }
        self.tell(call.user, &key("success"), &[("name", &self.name_of(&target))]);
        Ok(())
    }
}
