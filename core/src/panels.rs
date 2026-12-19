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

/// True if the tab lists the flag.
fn on_tab(tab: &str, flag: Flag) -> bool {
    let top_row = flag.mode() == Mode::TopRow;
    match (tab, flag.kind()) {
        ("PROTECTION" | "WORLD_DEFAULTS", FlagKind::Protection) => !top_row,
        ("SETTING", FlagKind::Setting) | ("WORLD_SETTING", FlagKind::WorldSetting) => true,
        ("ISLAND_DEFAULTS", FlagKind::Protection | FlagKind::Setting) => !top_row,
        _ => false,
    }
}

impl<G: GameMode> BentoBox<G> {
    /// Shows a panel to a player.
    pub async fn open_panel<P: Platform>(&self, platform: &P, player: &P::Player, panel: Panel) {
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

    async fn clicked<P: Platform>(self: &Arc<Self>, platform: &P, player: &P::Player, panel: &Panel, id: &str, click: Click) {
        if panel.name == SETTINGS {
            self.settings_click(platform, player, panel, id, click).await;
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
        let tabs: &[&str] = if island.is_some() { &ISLAND_TABS } else { &WORLD_TABS };
        let tab = if tabs.contains(&tab) { tab } else { tabs[0] };
        let mode = self.settings_modes.lock().unwrap().get(viewer).copied().unwrap_or(Mode::Basic);
        let shown = |flag: Flag| (admin || !self.is_hidden(flag)) && (flag.mode() == Mode::TopRow || flag.mode() <= mode);
        // In the order of their names, as Java BentoBox shows them.
        let name_of = |flag: Flag| tr(&format!("protection.flags.{}.name", flag.id()), &[]);
        let mut flags: Vec<(String, Flag)> = Flag::ALL.iter().filter(|f| on_tab(tab, **f) && shown(**f)).map(|f| (name_of(*f), *f)).collect();
        flags.sort_by_key(|(name, _)| crate::text::to_plain(name).to_lowercase());
        let flag_button = |name: &str, flag: Flag| {
            let description = tr(&format!("protection.flags.{}.description", flag.id()), &[]);
            let named = Button::new(flag.icon(), &tr("protection.panel.flag-item.name-layout", &[("name", name)])).id(flag.id());
            // What outside islands is on or off is, on an island, a rank.
            let toggles = flag.kind() != FlagKind::Protection || tab == "WORLD_DEFAULTS";
            let mut button = if toggles {
                let on = match (flag.kind(), island) {
                    (FlagKind::Setting, Some(island)) => self.setting_on(island, flag),
                    (FlagKind::Setting, None) => self.island_default(flag) >= crate::flags::ON,
                    _ => self.world_flag(flag),
                };
                let setting = tr(if on { "protection.panel.flag-item.setting-active" } else { "protection.panel.flag-item.setting-disabled" }, &[]);
                named.describe(&tr("protection.panel.flag-item.setting-layout", &[("description", description.trim_end()), ("setting", &setting)]))
            } else {
                let needed = island.map_or_else(|| self.island_default(flag), |island| self.flag_value(island, flag));
                let (lowest, highest) = flag.rank_range();
                let mut button = named.describe(&tr("protection.panel.flag-item.description-layout", &[("description", description.trim_end())]));
                for rank in FLAG_RANKS.into_iter().filter(|r| (lowest..=highest).contains(r)) {
                    let line = match rank.cmp(&needed) {
                        std::cmp::Ordering::Less => "blocked-rank",
                        std::cmp::Ordering::Equal => "minimal-rank",
                        std::cmp::Ordering::Greater => "allowed-rank",
                    };
                    let rank = tr(&format!("ranks.{}", RanksManager::name(rank)), &[]);
                    button = button.detail(&tr(&format!("protection.panel.flag-item.{line}"), &[("rank", &rank)]));
                }
                button
            };
            if self.is_hidden(flag) {
                // Java BentoBox marks a hidden flag with this enchantment.
                button = button.glowing(true).detail("<gray>Curse of Vanishing</gray>");
            }
            button
        };
        let template = if island.is_some() { SETTINGS_TEMPLATE } else { ADMIN_SETTINGS_TEMPLATE };
        let per_page = self.template(template).map_or(0, |t| t.content.values().filter(|b| b.kind() == "FLAG" && b.data("flag").is_none()).count()).max(1);
        let pages = flags.len().div_ceil(per_page).max(1);
        let page = page.min(pages - 1);
        let mut next_flag = page * per_page;
        let tab_title = |tab: &str| tr(&format!("protection.panel.{tab}.title"), &[("world_name", world_name)]);
        let turn = |which: &str, to: usize| Button::new("minecraft:arrow", &tr(&format!("protection.panel.{which}"), &[])).id(&format!("page:{to}"));
        let context = format!("{}|{tab}|{page}", island.map_or("", |i| i.unique_id.as_str()));
        self.build_panel(template, SETTINGS, &context, language, &[("tab", &tab_title(tab))], |button, _| match button.kind().as_str() {
            "TAB" => {
                let this = button.data("tab")?;
                tabs.contains(&this).then(|| {
                    let description = tr(&format!("protection.panel.{this}.description"), &[]);
                    Button::new("minecraft:shield", &tab_title(this)).describe(description.trim_end()).glowing(this == tab).id(&format!("tab:{this}"))
                })
            }
            "FLAG" => match button.data("flag") {
                // The top row's flags are an island's, so the world's panel shows them
                // where the defaults for islands are.
                Some(id) => Flag::by_id(id).filter(|f| shown(*f) && (island.is_some() || tab == "ISLAND_DEFAULTS")).map(|f| flag_button(&name_of(f), f)),
                None => {
                    let flag = flags.get(next_flag);
                    next_flag += 1;
                    flag.map(|(name, flag)| flag_button(name, *flag))
                }
            },
            "MODE" => {
                let icon = button.data(&format!("{}-icon", mode.id())).map_or_else(|| "minecraft:iron_ingot".to_string(), crate::items::material_id);
                let next = tr(&format!("protection.panel.mode.{}.name", mode.next().id()), &[]);
                Some(
                    Button::new(&icon, &tr(&format!("protection.panel.mode.{}.name", mode.id()), &[]))
                        .describe(tr(&format!("protection.panel.mode.{}.description", mode.id()), &[]).trim_end())
                        .detail("")
                        .detail(&tr("protection.panel.mode.click-to-switch", &[("next", &next)]))
                        .id("mode"),
                )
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

    async fn settings_click<P: Platform>(&self, platform: &P, player: &P::Player, panel: &Panel, id: &str, click: Click) {
        let mut parts = panel.context.split('|');
        let (island_id, tab, page) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""), parts.next().unwrap_or("0"));
        let page: usize = page.parse().unwrap_or(0);
        let mut island = match island_id {
            "" => None,
            id => match self.islands.lock().unwrap().get(id).cloned() {
                Some(island) => Some(island),
                None => return self.tell(player, "general.errors.not-on-island", &[]),
            },
        };
        let at = player.position();
        let sound = |name: &str| {
            if let Some(world) = platform.world(&player.world()) {
                world.play_sound(at, name, 1.0, 1.0);
            }
        };
        let admin = player.has_permission(&self.permission_node("admin.settings")).await;
        let language = player.locale();
        let redraw = |island: Option<&Island>, tab: &str, page: usize| self.settings_panel(&language, &player.id(), admin, island, tab, page);
        // Looking around is for anyone who has the panel open.
        if let Some(to) = id.strip_prefix("page:") {
            return self.open_panel(platform, player, redraw(island.as_ref(), tab, to.parse().unwrap_or(0))).await;
        }
        if let Some(to) = id.strip_prefix("tab:") {
            sound("minecraft:ui.button.click");
            return self.open_panel(platform, player, redraw(island.as_ref(), to, 0)).await;
        }
        if id == "mode" {
            {
                let mut modes = self.settings_modes.lock().unwrap();
                let mode = modes.get(&player.id()).copied().unwrap_or(Mode::Basic).next();
                modes.insert(player.id(), mode);
            }
            sound("minecraft:ui.button.click");
            return self.open_panel(platform, player, redraw(island.as_ref(), tab, 0)).await;
        }
        let failed = |error: std::io::Error| self.tell(player, "general.errors.general", &[("error", &error.to_string())]);
        let flag = Flag::by_id(id);
        // Admins hide a flag from players, and show it again, with a shift-click.
        if let (Some(flag), Click::ShiftLeft, true) = (flag, click, admin) {
            let hide = !self.is_hidden(flag);
            if let Err(error) = self.set_hidden(flag, hide) {
                return failed(error);
            }
            sound(if hide { "minecraft:block.glass.break" } else { "minecraft:block.note_block.chime" });
            return self.open_panel(platform, player, redraw(island.as_ref(), tab, page)).await;
        }
        // Changing an island's settings is for the ranks its CHANGE_SETTINGS flag allows,
        // and that flag itself for the owner; the world's are for admins. Admins change
        // anything.
        let rank = island.as_ref().map_or(RanksManager::VISITOR_RANK, |i| i.rank_of(&player.id()));
        let needed = match (&island, flag) {
            (None, _) => i32::MAX,
            (Some(_), Some(Flag::ChangeSettings)) => RanksManager::OWNER_RANK,
            (Some(island), _) => self.flag_value(island, Flag::ChangeSettings),
        };
        if rank < needed && !admin {
            self.tell(player, "general.errors.insufficient-rank", &[("rank", &self.tr(&language, &format!("ranks.{}", RanksManager::name(rank)), &[]))]);
            sound("minecraft:block.metal.hit");
            return;
        }
        if id == "reset" {
            let Some(island) = island.as_mut() else { return };
            island.flags.clear();
            if let Err(error) = self.islands.lock().unwrap().save(island.clone()) {
                return failed(error);
            }
            sound("minecraft:entity.tnt.primed");
            return self.open_panel(platform, player, redraw(Some(island), tab, page)).await;
        }
        let Some(flag) = flag else { return };
        let up = match click {
            Click::Left => true,
            Click::Right => false,
            _ => return,
        };
        let toggles = flag.kind() != FlagKind::Protection || tab == "WORLD_DEFAULTS";
        let old = match (&island, toggles) {
            (Some(island), _) => self.flag_value(island, flag),
            (None, true) if flag.kind() != FlagKind::Setting => {
                if self.world_flag(flag) {
                    crate::flags::ON
                } else {
                    crate::flags::OFF
                }
            }
            (None, _) => self.island_default(flag),
        };
        let new = if toggles {
            if old >= crate::flags::ON { crate::flags::OFF } else { crate::flags::ON }
        } else {
            // Up, and round to the lowest again; or down, and round to the highest.
            let (lowest, highest) = flag.rank_range();
            let ranks: Vec<i32> = FLAG_RANKS.into_iter().filter(|r| (lowest..=highest).contains(r)).collect();
            let at_rank = ranks.iter().position(|r| *r >= old).unwrap_or(ranks.len() - 1);
            ranks[(at_rank + if up { 1 } else { ranks.len() - 1 }) % ranks.len()]
        };
        let saved = match island.as_mut() {
            Some(island) => {
                // Some settings may not be changed again for a while.
                let key = (island.unique_id.clone(), flag.id());
                let waited = self.setting_changes.lock().unwrap().get(&key).is_none_or(|at| at.elapsed().as_secs() >= flag.cooldown());
                if !waited {
                    self.tell(player, "protection.panel.flag-item.setting-cooldown", &[]);
                    sound("minecraft:block.metal.hit");
                    return;
                }
                if flag.cooldown() > 0 {
                    self.setting_changes.lock().unwrap().insert(key, std::time::Instant::now());
                }
                island.flags.insert(flag.id().to_string(), new);
                self.islands.lock().unwrap().save(island.clone())
            }
            None if toggles && flag.kind() != FlagKind::Setting => self.set_world_flag(flag, new >= crate::flags::ON),
            None => self.set_island_default(flag, new),
        };
        if let Err(error) = saved {
            return failed(error);
        }
        sound(if up { "minecraft:block.stone_button.click_off" } else { "minecraft:block.stone_button.click_on" });
        // Everyone on the island hears that fighting is now allowed, or no longer.
        if let (Some(island), Flag::PvpOverworld) = (&island, flag) {
            let key = format!("protection.flags.{}.{}", flag.id(), if new >= crate::flags::ON { "enabled" } else { "disabled" });
            for other in self.players_on(platform, island) {
                self.tell(&other, &key, &[]);
            }
        }
        self.open_panel(platform, player, redraw(island.as_ref(), tab, page)).await;
    }
}
