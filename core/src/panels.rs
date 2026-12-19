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
use crate::flags::Flag;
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

/// The settings panel's name.
const SETTINGS: &str = "bentobox:settings";
/// The template that lays it out.
const SETTINGS_TEMPLATE: &str = "settings_panel";

/// The ranks a protection flag can be set to, lowest first.
const FLAG_RANKS: [i32; 6] = [
    RanksManager::VISITOR_RANK,
    RanksManager::COOP_RANK,
    RanksManager::TRUSTED_RANK,
    RanksManager::MEMBER_RANK,
    RanksManager::SUB_OWNER_RANK,
    RanksManager::OWNER_RANK,
];

/// The item Java BentoBox shows for a flag.
fn flag_icon(flag: Flag) -> &'static str {
    match flag {
        Flag::BreakBlocks => "minecraft:stone_pickaxe",
        Flag::PlaceBlocks => "minecraft:oak_planks",
        Flag::Bucket => "minecraft:bucket",
        Flag::Container => "minecraft:barrel",
        Flag::Furnace => "minecraft:furnace",
        Flag::Brewing => "minecraft:brewing_stand",
        Flag::Door => "minecraft:oak_door",
        Flag::Trapdoor => "minecraft:oak_trapdoor",
        Flag::Gate => "minecraft:oak_fence_gate",
        Flag::Button => "minecraft:oak_button",
        Flag::Lever => "minecraft:lever",
        Flag::Bed => "minecraft:red_bed",
        Flag::Anvil => "minecraft:anvil",
        Flag::Beacon => "minecraft:beacon",
        Flag::NoteBlock => "minecraft:note_block",
        Flag::Jukebox => "minecraft:jukebox",
        Flag::CraftingTable => "minecraft:crafting_table",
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

    /// Shows the protection settings of an island: one item for each flag, saying which
    /// ranks may do what it guards. A click changes the lowest rank allowed.
    pub async fn open_settings<P: Platform>(&self, platform: &P, player: &P::Player, island: &Island) {
        let panel = self.settings_panel(&player.locale(), island, 0);
        self.open_panel(platform, player, panel).await;
    }

    /// The settings panel, laid out by the `settings_panel` template. Its button types
    /// are `TAB` (only the protection tab exists so far), `FLAG` (one named flag, or the
    /// next flag of the page when none is named), `RESET`, `PREVIOUS` and `NEXT`; `MODE`
    /// and the flags and tabs this framework does not have are left out.
    fn settings_panel(&self, language: &str, island: &Island, page: usize) -> Panel {
        let tr = |key: &str, vars: &[(&str, &str)]| self.tr(language, key, vars);
        // In the order of their names, as Java BentoBox shows them.
        let mut flags: Vec<(String, Flag)> =
            Flag::ALL.iter().map(|f| (tr(&format!("protection.flags.{}.name", f.id()), &[]), *f)).collect();
        flags.sort_by_key(|(name, _)| crate::text::to_plain(name).to_lowercase());
        let flag_button = |name: &str, flag: Flag| {
            let needed = island.flags.get(flag.id()).copied().unwrap_or_else(|| flag.default_rank());
            let description = tr(&format!("protection.flags.{}.description", flag.id()), &[]);
            let layout = tr("protection.panel.flag-item.description-layout", &[("description", description.trim_end())]);
            let mut button = Button::new(flag_icon(flag), &tr("protection.panel.flag-item.name-layout", &[("name", name)])).describe(&layout).id(flag.id());
            for rank in FLAG_RANKS {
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
        let per_page = self.template(SETTINGS_TEMPLATE).map_or(0, |t| t.content.values().filter(|b| b.kind() == "FLAG" && b.data("flag").is_none()).count()).max(1);
        let pages = flags.len().div_ceil(per_page).max(1);
        let page = page.min(pages - 1);
        let mut next_flag = page * per_page;
        let tab = tr("protection.panel.PROTECTION.title", &[]);
        let turn = |which: &str, to: usize| Button::new("minecraft:arrow", &tr(&format!("protection.panel.{which}"), &[])).id(&format!("page:{to}"));
        self.build_panel(SETTINGS_TEMPLATE, SETTINGS, &format!("{}|{page}", island.unique_id), language, &[("tab", &tab)], |button, _| {
            match button.kind().as_str() {
                "TAB" if button.data("tab") == Some("PROTECTION") => Some(Button::new("minecraft:shield", &tab).glowing(true)),
                "FLAG" => match button.data("flag") {
                    Some(id) => flags.iter().find(|(_, f)| f.id().eq_ignore_ascii_case(id)).map(|(name, flag)| flag_button(name, *flag)),
                    None => {
                        let flag = flags.get(next_flag);
                        next_flag += 1;
                        flag.map(|(name, flag)| flag_button(name, *flag))
                    }
                },
                "RESET" => Some(
                    Button::new("minecraft:tnt", &tr("protection.panel.reset-to-default.name", &[]))
                        .describe(&tr("protection.panel.reset-to-default.description", &[]))
                        .id("reset"),
                ),
                "PREVIOUS" if page > 0 => Some(turn("previous", page - 1)),
                "NEXT" if page + 1 < pages => Some(turn("next", page + 1)),
                _ => None,
            }
        })
    }

    async fn settings_click<P: Platform>(&self, platform: &P, player: &P::Player, panel: &Panel, id: &str, click: Click) {
        let (island_id, page) = panel.context.split_once('|').unwrap_or((panel.context.as_str(), "0"));
        let page: usize = page.parse().unwrap_or(0);
        let island = self.islands.lock().unwrap().get(island_id).cloned();
        let Some(mut island) = island else {
            self.tell(player, "general.errors.not-on-island", &[]);
            return;
        };
        let at = player.position();
        let sound = |name: &str| {
            if let Some(world) = platform.world(&player.world()) {
                world.play_sound(at, name, 1.0, 1.0);
            }
        };
        // Changing settings is for the owner, and for admins.
        let rank = island.rank_of(&player.id());
        if rank < RanksManager::OWNER_RANK && !player.has_permission(&self.permission_node("admin.settings")).await {
            self.tell(player, "general.errors.insufficient-rank", &[("rank", &self.tr(&player.locale(), &format!("ranks.{}", RanksManager::name(rank)), &[]))]);
            sound("minecraft:block.metal.hit");
            return;
        }
        if let Some(to) = id.strip_prefix("page:") {
            let panel = self.settings_panel(&player.locale(), &island, to.parse().unwrap_or(0));
            return self.open_panel(platform, player, panel).await;
        }
        if id == "reset" {
            island.flags.clear();
            if let Err(error) = self.islands.lock().unwrap().save(island.clone()) {
                return self.tell(player, "general.errors.general", &[("error", &error.to_string())]);
            }
            sound("minecraft:entity.tnt.primed");
            let panel = self.settings_panel(&player.locale(), &island, page);
            return self.open_panel(platform, player, panel).await;
        }
        let Some(flag) = Flag::ALL.into_iter().find(|f| f.id() == id) else { return };
        let needed = island.flags.get(flag.id()).copied().unwrap_or_else(|| flag.default_rank());
        let at_rank = FLAG_RANKS.iter().position(|r| *r >= needed).unwrap_or(FLAG_RANKS.len() - 1);
        let new = match click {
            // Up, and round to the lowest again.
            Click::Left => FLAG_RANKS[(at_rank + 1) % FLAG_RANKS.len()],
            // Down, and round to the highest.
            Click::Right => FLAG_RANKS[(at_rank + FLAG_RANKS.len() - 1) % FLAG_RANKS.len()],
            _ => return,
        };
        island.flags.insert(flag.id().to_string(), new);
        let saved = self.islands.lock().unwrap().save(island.clone());
        if let Err(error) = saved {
            self.tell(player, "general.errors.general", &[("error", &error.to_string())]);
            return;
        }
        sound(if click == Click::Left { "minecraft:block.stone_button.click_off" } else { "minecraft:block.stone_button.click_on" });
        let panel = self.settings_panel(&player.locale(), &island, page);
        self.open_panel(platform, player, panel).await;
    }
}
