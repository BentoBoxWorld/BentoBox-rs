//! Panels: menus shown as a chest of items a player clicks.
//!
//! Build a [`Panel`] and show it with [`BentoBox::open_panel`]. A click on an item that
//! has an `id` comes back to whoever made the panel: the framework's own panels are
//! handled here, a game mode's in [`GameMode::on_panel_click`]. Showing a panel to a
//! player who is looking at one with the same title and size changes the items in place.
//!
//! The adapter passes clicks to [`BentoBox::panel_click`] and tells
//! [`BentoBox::panel_closed`] when the menu goes away.

use std::sync::Arc;

use crate::addons::AddonSet;
use crate::bentobox::BentoBox;
use crate::flags::{Flag, FlagKind, Mode};
use crate::gamemode::GameMode;
use crate::island::Island;
use crate::platform::{Platform, PlayerHandle, WorldAccess};
use crate::ranks::RanksManager;
use crate::templates::Button;
use crate::types::PlayerId;

/// A menu of items.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Panel {
    /// Says whose panel this is and which one, e.g. `phases`. Names that start with
    /// `bentobox:` are the framework's.
    pub name: String,
    /// Whatever the panel's maker needs to remember, e.g. the island it is about.
    pub context: String,
    /// The title, as MiniMessage.
    pub title: String,
    /// Rows of nine slots, 1 to 6.
    pub rows: u8,
    pub items: Vec<PanelItem>,
}

/// One item in a [`Panel`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PanelItem {
    /// Where it goes, counted from 0 at the top left.
    pub slot: u32,
    /// The item shown, e.g. `minecraft:oak_door`.
    pub icon: String,
    pub count: u8,
    /// Name and description lines, as MiniMessage.
    pub name: String,
    pub lore: Vec<String>,
    /// True to make it shimmer like an enchanted item.
    pub glow: bool,
    /// What a click on it means to the panel's maker. Empty if clicking does nothing.
    pub id: String,
    /// The kinds of click it takes. Empty means any.
    pub clicks: Vec<Click>,
}

impl PanelItem {
    pub fn new(slot: u32, icon: &str, name: &str) -> Self {
        Self { slot, icon: icon.to_string(), count: 1, name: name.to_string(), ..Default::default() }
    }

    /// Adds description lines; a line with line breaks becomes several.
    pub fn lore(mut self, text: &str) -> Self {
        self.lore.extend(text.trim_end().lines().map(str::to_string));
        self
    }

    pub fn id(mut self, id: &str) -> Self {
        self.id = id.to_string();
        self
    }

    pub fn glowing(mut self, glow: bool) -> Self {
        self.glow = glow;
        self
    }
}

impl Panel {
    /// The slots inside the border of a [`bordered`](Self::bordered) panel of five rows,
    /// for a page of things.
    pub const PAGE_SLOTS: [u32; 21] = [10, 11, 12, 13, 14, 15, 16, 19, 20, 21, 22, 23, 24, 25, 28, 29, 30, 31, 32, 33, 34];

    /// A panel with a border of `icon` all round and nothing in it yet. It is for panels
    /// that Java lays out in code; the others have templates.
    pub fn bordered(name: &str, context: &str, title: &str, rows: u8, icon: &str) -> Self {
        let last = u32::from(rows) * 9 - 1;
        let edge = (0..=last).filter(|slot| slot / 9 == 0 || slot / 9 == last / 9 || slot % 9 == 0 || slot % 9 == 8);
        let items = edge.map(|slot| PanelItem::new(slot, icon, " ")).collect();
        Self { name: name.into(), context: context.into(), title: title.into(), rows, items }
    }

    /// Puts an item in its slot, in place of any that is there.
    pub fn put(&mut self, item: PanelItem) {
        self.items.retain(|other| other.slot != item.slot);
        self.items.push(item);
    }
}

/// How an item was clicked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    Left,
    Right,
    ShiftLeft,
    ShiftRight,
    Other,
}

/// The settings panel's name. Its context is `island|tab|page`; the island is empty for
/// the world's own settings.
const SETTINGS: &str = "bentobox:settings";
/// The template that lays out an island's settings, and the one for the world's.
const SETTINGS_TEMPLATE: &str = "settings_panel";
const ADMIN_SETTINGS_TEMPLATE: &str = "admin_settings_panel";

/// The ranks a protection flag can be set to, lowest first.
const FLAG_RANKS: [i32; 6] = [
    RanksManager::VISITOR_RANK,
    RanksManager::COOP_RANK,
    RanksManager::TRUSTED_RANK,
    RanksManager::MEMBER_RANK,
    RanksManager::SUB_OWNER_RANK,
    RanksManager::OWNER_RANK,
];

/// The tabs of an island's settings, and of the world's.
const ISLAND_TABS: [&str; 2] = ["PROTECTION", "SETTING"];
const WORLD_TABS: [&str; 3] = ["WORLD_SETTING", "WORLD_DEFAULTS", "ISLAND_DEFAULTS"];

/// What is allowed outside islands, for a player who has none to look at. Nothing on it
/// can be changed.
const OUTSIDE_TAB: &str = "WORLD_PROTECTION";

/// True if the tab lists the flag.
fn on_tab(tab: &str, flag: Flag) -> bool {
    let top_row = flag.mode() == Mode::TopRow;
    match (tab, flag.kind()) {
        ("PROTECTION" | "WORLD_DEFAULTS" | OUTSIDE_TAB, FlagKind::Protection) => !top_row,
        ("SETTING", FlagKind::Setting) | ("WORLD_SETTING", FlagKind::WorldSetting) => true,
        ("ISLAND_DEFAULTS", FlagKind::Protection | FlagKind::Setting) => !top_row,
        _ => false,
    }
}

impl<G: GameMode> BentoBox<G> {
    /// Shows a panel to a player.
    pub async fn open_panel<P: Platform>(&self, platform: &P, player: &P::Player, panel: Panel) {
        let mut panel = panel;
        self.fill_panel(player, &mut panel);
        // Showing it can close the panel the player had open, which forgets that one;
        // remember the new one afterwards.
        platform.show_panel(player, &panel).await;
        self.panels.lock().unwrap().insert(player.id(), panel);
    }

    /// The panel a player is looking at.
    pub fn panel_of(&self, player: &PlayerId) -> Option<Panel> {
        self.panels.lock().unwrap().get(player).cloned()
    }

    /// Call when a player's menu has gone away.
    pub fn panel_closed(&self, player: &PlayerId) {
        self.panels.lock().unwrap().remove(player);
    }

    /// Call when a player clicks slot `slot` of the menu they have open. True if that menu
    /// is a panel, in which case the click must not move anything. What the click does
    /// happens a tick later, when the server is done with the click itself.
    pub fn panel_click<P: Platform>(self: &Arc<Self>, platform: &P, player: &PlayerId, slot: u32, click: Click) -> bool {
        let Some(panel) = self.panel_of(player) else { return false };
        if let Some(item) = panel.items.iter().find(|i| i.slot == slot && !i.id.is_empty() && (i.clicks.is_empty() || i.clicks.contains(&click))).cloned() {
            let (this, player) = (self.clone(), player.clone());
            platform.run_later(
                1,
                Box::new(move |platform: P| {
                    Box::pin(async move {
                        // Still the same panel?
                        if this.panel_of(&player).is_some_and(|p| p.name == panel.name && p.context == panel.context)
                            && let Some(player) = platform.player(&player)
                        {
                            this.clicked(&platform, &player, &panel, &item.id, click).await;
                        }
                    })
                }),
            );
        }
        true
    }

    pub(crate) async fn clicked<P: Platform>(self: &Arc<Self>, platform: &P, player: &P::Player, panel: &Panel, id: &str, click: Click) {
        if panel.name == SETTINGS {
            self.settings_click(platform, player, panel, id, click).await;
        } else if panel.name == crate::visitors::VISITORS {
            self.invincible_visitors_click(platform, player, id).await;
        } else if panel.name == crate::mob_limits::LIMITED_MOBS {
            self.limited_mobs_click(platform, player, id).await;
        } else if panel.name == crate::creation::CREATION {
            self.creation_click(platform, player, id, click).await;
        } else if !self.addons.on_panel_click(self, platform, player, panel, id, click).await {
            self.game_mode.on_panel_click(self, platform, player, panel, id, click).await;
        }
    }

    // ----- the settings panel ----------------------------------------------------------

    /// Shows the settings of an island: its protection flags, saying which ranks may do
    /// what each guards, and its settings.
    pub async fn open_settings<P: Platform>(&self, platform: &P, player: &P::Player, island: &Island) {
        let admin = player.has_permission(&self.permission_node("admin.settings")).await;
        let panel = self.settings_panel(&player.locale(), &player.id(), admin, Some(island), "PROTECTION", 0);
        self.open_panel(platform, player, panel).await;
    }

    /// Shows a player what is allowed outside islands.
    pub async fn open_outside_settings<P: Platform>(&self, platform: &P, player: &P::Player) {
        let panel = self.settings_panel(&player.locale(), &player.id(), false, None, OUTSIDE_TAB, 0);
        self.open_panel(platform, player, panel).await;
    }

    /// Shows the world's settings to an admin: world settings, what is allowed outside
    /// islands, and the defaults for islands that have not chosen for themselves.
    pub async fn open_world_settings<P: Platform>(&self, platform: &P, player: &P::Player) {
        let panel = self.settings_panel(&player.locale(), &player.id(), true, None, "WORLD_SETTING", 0);
        self.open_panel(platform, player, panel).await;
    }

    /// The settings panel, laid out by the `settings_panel` template, or for the world's
    /// settings the `admin_settings_panel` one. Their button types are `TAB`, `FLAG`
    /// (one named flag, or the next flag of the page when none is named), `MODE`,
    /// `RESET`, `PREVIOUS` and `NEXT`. Tabs this panel does not have are left out, as are
    /// flags the server cannot enforce yet.
    fn settings_panel(&self, language: &str, viewer: &PlayerId, admin: bool, island: Option<&Island>, tab: &str, page: usize) -> Panel {
        let world_name = &self.game_mode.settings().friendly_name;
        let tr = |key: &str, vars: &[(&str, &str)]| self.tr(language, key, vars);
        let outside = island.is_none() && tab == OUTSIDE_TAB;
        let tabs: &[&str] = match island {
            Some(_) => &ISLAND_TABS,
            None if outside => &[OUTSIDE_TAB],
            None => &WORLD_TABS,
        };
        let tab = if tabs.contains(&tab) { tab } else { tabs[0] };
        let mode = self.settings_modes.lock().unwrap().get(viewer).copied().unwrap_or(Mode::Basic);
        // A flag about the nether or the end is for game modes with islands there.
        let has_world = |flag: Flag| flag.environment().is_none_or(|environment| self.game_mode.settings().world_for(environment).is_some());
        let shown = |flag: Flag| has_world(flag) && (admin || !self.is_hidden(flag)) && (flag.mode() == Mode::TopRow || flag.mode() <= mode);
        // In the order of their names, as Java BentoBox shows them.
        let name_of = |flag: Flag| tr(&format!("protection.flags.{}.name", flag.id()), &[]);
        let mut flags: Vec<(String, Flag)> = self.flags().into_iter().filter(|f| on_tab(tab, *f) && shown(*f)).map(|f| (name_of(f), f)).collect();
        flags.sort_by_key(|(name, _)| crate::text::to_plain(name).to_lowercase());
        let flag_button = |name: &str, flag: Flag| {
            let button = self.flag_button(language, island, tab, name, flag);
            if outside { button.id("") } else { button }
        };
        let template = if island.is_some() || outside { SETTINGS_TEMPLATE } else { ADMIN_SETTINGS_TEMPLATE };
        let per_page = self.template(template).map_or(0, |t| t.content.values().filter(|b| b.kind() == "FLAG" && b.data("flag").is_none()).count()).max(1);
        let pages = flags.len().div_ceil(per_page).max(1);
        let page = page.min(pages - 1);
        let mut next_flag = page * per_page;
        let words_of = |tab: &str| if tab == OUTSIDE_TAB { "WORLD_DEFAULTS".to_string() } else { tab.to_string() };
        let tab_title = |tab: &str| tr(&format!("protection.panel.{}.title", words_of(tab)), &[("world_name", world_name)]);
        let turn = |which: &str, to: usize| Button::new("minecraft:arrow", &tr(&format!("protection.panel.{which}"), &[])).id(&format!("page:{to}"));
        let context = format!("{}|{tab}|{page}", island.map_or("", |i| i.unique_id.as_str()));
        self.build_panel(template, SETTINGS, &context, language, &[("tab", &tab_title(tab))], |button, _| match button.kind().as_str() {
            "TAB" => {
                let this = button.data("tab")?;
                tabs.contains(&this).then(|| {
                    let description = tr(&format!("protection.panel.{}.description", words_of(this)), &[]);
                    Button::new("minecraft:shield", &tab_title(this)).describe(description.trim_end()).glowing(this == tab).id(&format!("tab:{this}"))
                })
            }
            "FLAG" => match button.data("flag") {
                // The top row's flags are an island's, so the world's panel shows them
                // where the defaults for islands are.
                Some(id) => self.flag(id).filter(|f| shown(*f) && (island.is_some() || tab == "ISLAND_DEFAULTS")).map(|f| flag_button(&name_of(f), f)),
                None => {
                    let flag = flags.get(next_flag);
                    next_flag += 1;
                    flag.map(|(name, flag)| flag_button(name, *flag))
                }
            },
            "MODE" => {
                let icon = button.data(&format!("{}-icon", mode.id())).map_or_else(|| "minecraft:iron_ingot".to_string(), crate::items::material_id);
                Some(self.mode_button(language, mode, &icon))
            }
            "RESET" if island.is_some() => Some(
                Button::new("minecraft:tnt", &tr("protection.panel.reset-to-default.name", &[]))
                    .describe(&tr("protection.panel.reset-to-default.description", &[]))
                    .id("reset"),
            ),
            "PREVIOUS" if page > 0 => Some(turn("previous", page - 1)),
            "NEXT" if page + 1 < pages => Some(turn("next", page + 1)),
            _ => None,
        })
    }

    /// A flag's button: its name, what it is for, and how it is set now.
    fn flag_button(&self, language: &str, island: Option<&Island>, tab: &str, name: &str, flag: Flag) -> Button {
        let tr = |key: &str, vars: &[(&str, &str)]| self.tr(language, &format!("protection.panel.flag-item.{key}"), vars);
        let description = self.tr(language, &format!("protection.flags.{}.description", flag.id()), &[]);
        let named = Button::new(flag.icon(), &tr("name-layout", &[("name", name)])).id(flag.id());
        let mut button = if crate::mob_limits::opens_a_panel(flag) {
            named.describe(&tr("description-layout", &[("description", description.trim_end())]))
        } else if toggles(flag, tab) {
            let on = match (flag.kind(), island) {
                (FlagKind::Setting, Some(island)) => self.setting_on(island, flag),
                (FlagKind::Setting, None) => self.island_default(flag) >= crate::flags::ON,
                _ => self.world_flag(flag),
            };
            let setting = tr(if on { "setting-active" } else { "setting-disabled" }, &[]);
            named.describe(&tr("setting-layout", &[("description", description.trim_end()), ("setting", &setting)]))
        } else {
            let needed = island.map_or_else(|| self.island_default(flag), |island| self.flag_value(island, flag));
            let mut button = named.describe(&tr("description-layout", &[("description", description.trim_end())]));
            for rank in ranks_of(flag) {
                let line = match rank.cmp(&needed) {
                    std::cmp::Ordering::Less => "blocked-rank",
                    std::cmp::Ordering::Equal => "minimal-rank",
                    std::cmp::Ordering::Greater => "allowed-rank",
                };
                let rank = self.tr(language, &format!("ranks.{}", RanksManager::name(rank)), &[]);
                button = button.detail(&tr(line, &[("rank", &rank)]));
            }
            button
        };
        if self.is_hidden(flag) {
            // Java BentoBox marks a hidden flag with this enchantment.
            button = button.glowing(true).detail("<gray>Curse of Vanishing</gray>");
        }
        button
    }

    /// The button that says which settings are shown and switches to the next lot.
    fn mode_button(&self, language: &str, mode: Mode, icon: &str) -> Button {
        let tr = |key: &str, vars: &[(&str, &str)]| self.tr(language, &format!("protection.panel.mode.{key}"), vars);
        let next = tr(&format!("{}.name", mode.next().id()), &[]);
        Button::new(icon, &tr(&format!("{}.name", mode.id()), &[]))
            .describe(tr(&format!("{}.description", mode.id()), &[]).trim_end())
            .detail("")
            .detail(&tr("click-to-switch", &[("next", &next)]))
            .id("mode")
    }

    async fn settings_click<P: Platform>(&self, platform: &P, player: &P::Player, panel: &Panel, id: &str, click: Click) {
        let mut parts = panel.context.split('|');
        let (island_id, tab, page) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""), parts.next().unwrap_or("0"));
        let island = match island_id {
            "" => None,
            id => match self.islands.lock().unwrap().get(id).cloned() {
                Some(island) => Some(island),
                None => return self.tell(player, "general.errors.not-on-island", &[]),
            },
        };
        let admin = player.has_permission(&self.permission_node("admin.settings")).await;
        // Each of an island's settings has a permission of its own, which everyone has.
        if let Some(flag) = self.flag(id).filter(|_| island.is_some() && !admin) {
            let node = self.permission_node(&format!("settings.{}", flag.id()));
            if !player.has_permission(&node).await {
                return self.tell(player, "general.errors.no-permission", &[("permission", &node)]);
            }
        }
        let mut view = SettingsView { island, tab: tab.to_string(), page: page.parse().unwrap_or(0), admin, viewer: player.id(), language: player.locale() };
        let outcome = self.settings_action(&mut view, id, click);
        if let Some((key, vars)) = &outcome.message {
            let vars: Vec<(&str, &str)> = vars.iter().map(|(name, value)| (*name, value.as_str())).collect();
            self.tell(player, key, &vars);
        }
        if let (Some(sound), Some(world)) = (outcome.sound, platform.world(&player.world())) {
            world.play_sound(player.position(), sound, 1.0, 1.0);
        }
        // Everyone on the island hears that fighting is now allowed, or no longer.
        if let (Some(key), Some(island)) = (&outcome.announce, &view.island) {
            for other in self.players_on(platform, island) {
                self.tell(&other, key, &[]);
            }
        }
        if outcome.opens == Some(Flag::GeoLimitMobs) {
            self.open_limited_mobs(platform, player, 0).await;
        } else if outcome.opens.is_some() {
            self.open_invincible_visitors(platform, player).await;
        } else if outcome.redraw {
            let panel = self.settings_panel(&view.language, &view.viewer, view.admin, view.island.as_ref(), &view.tab, view.page);
            self.open_panel(platform, player, panel).await;
        }
    }

    /// What a click in the settings panel does, and what the player is then shown.
    fn settings_action(&self, view: &mut SettingsView, id: &str, click: Click) -> Outcome {
        // Looking around is for anyone who has the panel open.
        if let Some(to) = id.strip_prefix("page:") {
            view.page = to.parse().unwrap_or(0);
            return Outcome::redraw(None);
        }
        if let Some(to) = id.strip_prefix("tab:") {
            (view.tab, view.page) = (to.to_string(), 0);
            return Outcome::redraw(Some("minecraft:ui.button.click"));
        }
        if id == "mode" {
            let mut modes = self.settings_modes.lock().unwrap();
            let mode = modes.get(&view.viewer).copied().unwrap_or(Mode::Basic).next();
            modes.insert(view.viewer.clone(), mode);
            view.page = 0;
            return Outcome::redraw(Some("minecraft:ui.button.click"));
        }
        if view.island.is_none() && view.tab == OUTSIDE_TAB {
            return Outcome::default();
        }
        let flag = self.flag(id);
        // Admins hide a flag from players, and show it again, with a shift-click.
        if let (Some(flag), Click::ShiftLeft, true) = (flag, click, view.admin) {
            let hide = !self.is_hidden(flag);
            return match self.set_hidden(flag, hide) {
                Ok(()) => Outcome::redraw(Some(if hide { "minecraft:block.glass.break" } else { "minecraft:block.note_block.chime" })),
                Err(error) => Outcome::failed(&error),
            };
        }
        if let Some(rank) = self.rank_too_low(view, flag) {
            let rank = self.tr(&view.language, &format!("ranks.{}", RanksManager::name(rank)), &[]);
            return Outcome::refused("general.errors.insufficient-rank", vec![("rank", rank)]);
        }
        match (id, flag, click) {
            (_, Some(flag), Click::Left | Click::Right) if crate::mob_limits::opens_a_panel(flag) => Outcome { opens: Some(flag), ..Outcome::default() },
            ("reset", ..) => self.reset_settings(view),
            (_, Some(flag), Click::Left) => self.change_setting(view, flag, true),
            (_, Some(flag), Click::Right) => self.change_setting(view, flag, false),
            _ => Outcome::default(),
        }
    }

    /// The viewer's rank, if it is too low to change this setting. Changing an island's
    /// settings is for the ranks its CHANGE_SETTINGS flag allows, and that flag itself for
    /// the owner; the world's are for admins. Admins change anything.
    fn rank_too_low(&self, view: &SettingsView, flag: Option<Flag>) -> Option<i32> {
        let rank = view.island.as_ref().map_or(RanksManager::VISITOR_RANK, |i| i.rank_of(&view.viewer));
        let needed = match (&view.island, flag) {
            (None, _) => i32::MAX,
            (Some(_), Some(Flag::ChangeSettings)) => RanksManager::OWNER_RANK,
            (Some(island), _) => self.flag_value(island, Flag::ChangeSettings),
        };
        (rank < needed && !view.admin).then_some(rank)
    }

    /// Puts an island's settings back to the defaults.
    fn reset_settings(&self, view: &mut SettingsView) -> Outcome {
        let Some(island) = view.island.as_mut() else { return Outcome::default() };
        island.flags.clear();
        match self.islands.lock().unwrap().save(island.clone()) {
            Ok(()) => Outcome::redraw(Some("minecraft:entity.tnt.primed")),
            Err(error) => Outcome::failed(&error),
        }
    }

    /// Moves a setting on: a rank up or down, or on and off.
    fn change_setting(&self, view: &mut SettingsView, flag: Flag, up: bool) -> Outcome {
        let toggles = toggles(flag, &view.tab);
        let of_world = toggles && flag.kind() != FlagKind::Setting;
        let old = match &view.island {
            Some(island) => self.flag_value(island, flag),
            None if of_world => {
                if self.world_flag(flag) {
                    crate::flags::ON
                } else {
                    crate::flags::OFF
                }
            }
            None => self.island_default(flag),
        };
        let new = if toggles {
            if old >= crate::flags::ON { crate::flags::OFF } else { crate::flags::ON }
        } else {
            // Up, and round to the lowest again; or down, and round to the highest.
            let ranks: Vec<i32> = ranks_of(flag).collect();
            let at_rank = ranks.iter().position(|r| *r >= old).unwrap_or(ranks.len() - 1);
            ranks[(at_rank + if up { 1 } else { ranks.len() - 1 }) % ranks.len()]
        };
        let saved = match view.island.as_mut() {
            Some(island) => {
                if !self.setting_may_change_again(island, flag) {
                    return Outcome::refused("protection.panel.flag-item.setting-cooldown", Vec::new());
                }
                island.flags.insert(flag.id().to_string(), new);
                self.islands.lock().unwrap().save(island.clone())
            }
            None if of_world => self.set_world_flag(flag, new >= crate::flags::ON),
            None => self.set_island_default(flag, new),
        };
        if let Err(error) = saved {
            return Outcome::failed(&error);
        }
        let mut outcome = Outcome::redraw(Some(if up { "minecraft:block.stone_button.click_off" } else { "minecraft:block.stone_button.click_on" }));
        if flag.is_pvp() && view.island.is_some() {
            outcome.announce = Some(format!("protection.flags.{}.{}", flag.id(), if new >= crate::flags::ON { "enabled" } else { "disabled" }));
        }
        outcome
    }

    /// Some settings may not be changed again for a while. True if this one may be
    /// changed now, which starts its wait again.
    fn setting_may_change_again(&self, island: &Island, flag: Flag) -> bool {
        let key = (island.unique_id.clone(), flag.id());
        let mut changes = self.setting_changes.lock().unwrap();
        if changes.get(&key).is_some_and(|at| at.elapsed().as_secs() < flag.cooldown()) {
            return false;
        }
        if flag.cooldown() > 0 {
            changes.insert(key, std::time::Instant::now());
        }
        true
    }
}

/// The settings panel a player has open.
struct SettingsView {
    /// The island whose settings they are, or none for the world's.
    island: Option<Island>,
    tab: String,
    page: usize,
    /// True if the viewer may change anything and hide flags.
    admin: bool,
    viewer: PlayerId,
    language: String,
}

/// What a click in the settings panel leads to.
#[derive(Default)]
struct Outcome {
    /// A sound for the player.
    sound: Option<&'static str>,
    /// A message for the player: a locale key and what goes in it.
    message: Option<(&'static str, Vec<(&'static str, String)>)>,
    /// A locale key to tell everyone on the island.
    announce: Option<String>,
    /// The flag whose own panel is shown instead.
    opens: Option<Flag>,
    /// True if the panel is shown again.
    redraw: bool,
}

impl Outcome {
    fn redraw(sound: Option<&'static str>) -> Self {
        Self { sound, redraw: true, ..Self::default() }
    }

    fn refused(key: &'static str, vars: Vec<(&'static str, String)>) -> Self {
        Self { sound: Some("minecraft:block.metal.hit"), message: Some((key, vars)), ..Self::default() }
    }

    fn failed(error: &std::io::Error) -> Self {
        Self { message: Some(("general.errors.general", vec![("error", error.to_string())])), ..Self::default() }
    }
}

/// True if the flag is on or off where it is shown, rather than a rank: what is allowed
/// outside islands is, on an island, a rank.
fn toggles(flag: Flag, tab: &str) -> bool {
    flag.kind() != FlagKind::Protection || matches!(tab, "WORLD_DEFAULTS" | OUTSIDE_TAB)
}

/// The ranks a flag can be set to, lowest first.
fn ranks_of(flag: Flag) -> impl Iterator<Item = i32> {
    let (lowest, highest) = flag.rank_range();
    FLAG_RANKS.into_iter().filter(move |rank| (lowest..=highest).contains(rank))
}
