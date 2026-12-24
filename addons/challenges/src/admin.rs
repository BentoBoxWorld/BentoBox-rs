//! The admin menu: completing challenges for players and resetting them. Java lays these
//! panels out in code, so they have no templates; the buttons and their texts are Java's.

use std::sync::Arc;

use bentobox_core::{Addon, BentoBox, Click, GameMode, Panel, PanelItem, Platform, PlayerHandle, PlayerId, PromptAction};
use serde::{Deserialize, Serialize};

use crate::{Challenge, Challenges};

const ADMIN: &str = "admin";
const PLAYERS: &str = "admin-players";
const PICK: &str = "admin-pick";
const BORDER: &str = "minecraft:black_stained_glass_pane";
/// The admin panel's context while its reset button is set to reset everything.
const ALL: &str = "all";

/// What is done for the player who is picked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
enum Task {
    #[default]
    Complete,
    Reset,
    ResetAll,
}

/// Which players are listed, in the order the button goes through them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
enum View {
    #[default]
    Online,
    WithIsland,
    InWorld,
}

impl View {
    const ALL: [(View, &'static str); 3] = [(View::Online, "online"), (View::WithIsland, "with_island"), (View::InWorld, "in_world")];

    /// The one after this, or before it.
    fn turned(self, back: bool) -> Self {
        let at = Self::ALL.iter().position(|(view, _)| *view == self).unwrap_or(0);
        Self::ALL[(at + if back { 2 } else { 1 }) % 3].0
    }
}

/// What the list of players shows: the panel's context, as JSON.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Players {
    task: Task,
    view: View,
    page: usize,
    search: String,
    /// The player clicked once already, whose challenges a second click resets.
    sure: Option<PlayerId>,
}

/// What the list of challenges to pick from shows: the panel's context, as JSON.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Pick {
    /// The list to go back to.
    players: Players,
    player: PlayerId,
    page: usize,
    search: String,
    chosen: Vec<String>,
    /// The level whose challenges are shown: `None` for all, an empty id for the free ones.
    #[serde(default)]
    level: Option<String>,
}

fn context(of: &impl Serialize) -> String {
    serde_json::to_string(of).unwrap_or_default()
}

/// A lore line that separates what something is from what clicks do.
fn tips(item: PanelItem, lines: &[String]) -> PanelItem {
    lines.iter().fold(item.lore(" \n"), |item, line| item.lore(line))
}

impl Challenges {
    /// Completes a challenge for a player, without its rewards, and its level if that was
    /// the last of it. False if it was complete already.
    pub(crate) fn mark_complete<G: GameMode>(&self, bentobox: &BentoBox<G>, player: &PlayerId, challenge: &Challenge, now: u64) -> bool {
        let mut progress = self.progress_of(bentobox, player);
        if progress.is_done(&challenge.id) {
            return false;
        }
        progress.challenge_status.insert(challenge.id.clone(), 1);
        progress.challenges_timestamp.insert(challenge.id.clone(), now);
        if let Some(level) = self.definitions().level_completed_by(challenge, &progress) {
            progress.levels_done.insert(level.id.clone());
        }
        self.store(progress);
        true
    }

    /// Makes a challenge one the player has never completed. False if it was.
    pub(crate) fn mark_undone<G: GameMode>(&self, bentobox: &BentoBox<G>, player: &PlayerId, challenge: &Challenge) -> bool {
        let mut progress = self.progress_of(bentobox, player);
        if progress.challenge_status.remove(&challenge.id).is_none() {
            return false;
        }
        progress.challenges_timestamp.remove(&challenge.id);
        progress.levels_done.remove(&challenge.level);
        self.store(progress);
        true
    }

    /// Makes a challenge one that nobody has ever completed, whether they are online or
    /// not. Returns how many players or islands had completed it.
    pub(crate) fn mark_undone_for_everyone(&self, challenge: &Challenge) -> usize {
        let done: Vec<_> = self.progress.lock().unwrap().values().filter(|progress| progress.is_done(&challenge.id)).cloned().collect();
        let count = done.len();
        for mut progress in done {
            progress.challenge_status.remove(&challenge.id);
            progress.challenges_timestamp.remove(&challenge.id);
            progress.levels_done.remove(&challenge.level);
            self.store(progress);
        }
        count
    }

    /// Shows the admin menu. `context` is empty, or [`ALL`].
    pub(crate) async fn open_admin<G: GameMode, P: Platform>(&self, bentobox: &BentoBox<G>, platform: &P, player: &P::Player, context: &str) {
        let language = player.locale();
        let tr = |key: &str| bentobox.tr(&language, &format!("challenges.gui.{key}"), &[]);
        let button =
            |slot: u32, icon: &str, key: &str| PanelItem::new(slot, icon, &tr(&format!("buttons.{key}.name"))).lore(&tr(&format!("buttons.{key}.description")));
        let mut panel = Panel::bordered(&Self::panel_name(ADMIN), context, &tr("titles.admin-gui"), 3, BORDER);
        panel.put(tips(button(12, "minecraft:written_book", "complete_user_challenges"), &[tr("tips.click-to-open")]).id("complete"));
        let reset = button(14, "minecraft:writable_book", "reset_user_challenges").glowing(context == ALL);
        panel.put(tips(reset, &[tr("tips.left-click-to-open"), tr("tips.right-click-to-reset-all")]).id("reset"));
        panel.put(tips(button(26, "minecraft:oak_door", "quit"), &[tr("tips.click-to-quit")]).id("quit"));
        bentobox.open_panel(platform, player, panel).await;
    }

    /// Puts a page of things on a panel: the items, the buttons to the pages before and
    /// after, and, where there is more than a page, the one to search.
    fn fill_page<G: GameMode, T>(
        bentobox: &BentoBox<G>,
        language: &str,
        panel: &mut Panel,
        (page, search): (usize, &str),
        things: &[T],
        show: impl Fn(u32, &T) -> PanelItem,
    ) {
        let tr = |key: &str, vars: &[(&str, &str)]| bentobox.tr(language, &format!("challenges.gui.{key}"), vars);
        let per_page = Panel::PAGE_SLOTS.len();
        let pages = things.len().div_ceil(per_page).max(1);
        let page = page.min(pages - 1);
        for (slot, thing) in Panel::PAGE_SLOTS.into_iter().zip(things.iter().skip(page * per_page)) {
            panel.put(show(slot, thing));
        }
        let mut turn = |slot: u32, which: &str, to: usize| {
            let number = (to + 1).to_string();
            let sign = PanelItem::new(slot, "minecraft:oak_sign", &tr(&format!("buttons.{which}.name"), &[]));
            let sign = sign.lore(&tr(&format!("buttons.{which}.description"), &[("number", &number)])).id(&format!("page:{to}"));
            let mut sign = tips(sign, &[tr(&format!("tips.click-to-{which}"), &[])]);
            sign.count = u8::try_from(to + 1).unwrap_or(64).min(64);
            panel.put(sign);
        };
        if page > 0 {
            turn(18, "previous", page - 1);
        }
        if page + 1 < pages {
            turn(26, "next", page + 1);
        }
        if !search.is_empty() || pages > 1 {
            let mut find = PanelItem::new(40, "minecraft:anvil", &tr("buttons.search.name", &[])).lore(&tr("buttons.search.description", &[])).id("search");
            let mut clicks = vec![tr("tips.left-click-to-edit", &[])];
            if !search.is_empty() {
                find = find.lore(&tr("buttons.search.search", &[("value", search)]));
                clicks.push(tr("tips.right-click-to-clear", &[]));
            }
            panel.put(tips(find, &clicks));
        }
    }

    /// The players of a view, by name.
    fn players_in<G: GameMode, P: Platform>(bentobox: &BentoBox<G>, platform: &P, view: View) -> Vec<(PlayerId, String)> {
        let settings = bentobox.game_mode.settings();
        let mut players: Vec<(PlayerId, String)> = match view {
            View::WithIsland => bentobox.players_with_island().into_iter().map(|id| (id.clone(), bentobox.name_of(&id))).collect(),
            _ => {
                let online = platform.online_players().into_iter();
                online.filter(|p| view == View::Online || settings.has_world(&p.world())).map(|p| (p.id(), p.name())).collect()
            }
        };
        players.sort_by_key(|(_, name)| name.to_lowercase());
        players
    }

    /// Shows the players to pick from.
    async fn open_players<G: GameMode, P: Platform>(&self, bentobox: &BentoBox<G>, platform: &P, admin: &P::Player, list: &Players) {
        let language = admin.locale();
        let tr = |key: &str, vars: &[(&str, &str)]| bentobox.tr(&language, &format!("challenges.gui.{key}"), vars);
        let wanted = list.search.to_lowercase();
        let mut players = Self::players_in(bentobox, platform, list.view);
        players.retain(|(_, name)| name.to_lowercase().contains(&wanted));

        let mut panel = Panel::bordered(&Self::panel_name(PLAYERS), &context(list), &tr("titles.choose-player", &[]), 5, BORDER);
        Self::fill_page(bentobox, &language, &mut panel, (list.page, &list.search), &players, |slot, (id, name)| {
            let title = tr("buttons.player.name", &[("name", name)]);
            let Ok(island) = bentobox.own_island(id) else {
                return PanelItem::new(slot, "minecraft:barrier", &title).lore(&tr("buttons.player.no-island", &[]));
            };
            let owner = island.owner.as_ref().map(|owner| bentobox.name_of(owner)).unwrap_or_default();
            let mut head = PanelItem::new(slot, "minecraft:player_head", &title).lore(&tr("buttons.player.description", &[("owner", &owner)]));
            let others: Vec<&PlayerId> = island.team().filter(|member| island.owner.as_ref() != Some(*member)).collect();
            if !others.is_empty() {
                head = head.lore(&tr("buttons.player.members", &[]));
                for member in others {
                    head = head.lore(&tr("buttons.player.member", &[("name", &bentobox.name_of(member))]));
                }
            }
            let sure = list.sure.as_ref() == Some(id);
            let tip = if sure { "tips.click-to-reset-all" } else { "tips.click-to-choose" };
            tips(head, &[tr(tip, &[])]).glowing(sure).id(&format!("player:{id}"))
        });

        let mut views = PanelItem::new(4, "minecraft:stone_button", &tr("buttons.player_list.name", &[])).lore(&tr("buttons.player_list.description", &[]));
        for (view, key) in View::ALL {
            let colour = tr(if view == list.view { "buttons.player_list.enabled" } else { "buttons.player_list.disabled" }, &[]);
            views = views.lore(&format!("{colour}{}", tr(&format!("buttons.player_list.{key}"), &[])));
        }
        panel.put(tips(views, &[tr("tips.left-click-to-cycle", &[]), tr("tips.right-click-to-cycle", &[])]).id("view"));
        let back = PanelItem::new(44, "minecraft:oak_door", &tr("buttons.return.name", &[])).lore(&tr("buttons.return.description", &[]));
        panel.put(tips(back, &[tr("tips.click-to-return", &[])]).id("return"));
        bentobox.open_panel(platform, admin, panel).await;
    }

    /// Shows the challenges to pick from: those the player has yet to complete, or those
    /// they have completed.
    async fn open_pick<G: GameMode, P: Platform>(&self, bentobox: &BentoBox<G>, platform: &P, admin: &P::Player, pick: &Pick) {
        let language = admin.locale();
        let tr = |key: &str, vars: &[(&str, &str)]| bentobox.tr(&language, &format!("challenges.gui.{key}"), vars);
        let definitions = self.definitions();
        let progress = self.progress_of(bentobox, &pick.player);
        let complete = pick.players.task == Task::Complete;
        let wanted = pick.search.to_lowercase();
        let found = |c: &&Challenge| c.id.to_lowercase().contains(&wanted) || bentobox_core::text::to_plain(&c.friendly_name).to_lowercase().contains(&wanted);
        let shown = |c: &&Challenge| pick.level.as_ref().is_none_or(|level| *level == c.level);
        let mut challenges: Vec<&Challenge> =
            definitions.challenges.iter().filter(|c| progress.is_done(&c.id) != complete).filter(found).filter(shown).collect();
        // By level, as players see them: the free challenges, then each level in order.
        let rank = |c: &&Challenge| definitions.levels.iter().position(|level| level.id == c.level).map_or(0, |at| at + 1);
        challenges.sort_by_key(rank);
        let level_name = |id: &str| {
            let name = definitions.level(id).map_or_else(|| tr("buttons.free-challenges.name", &[]), |level| level.friendly_name.clone());
            bentobox_core::text::to_plain(&name).trim().to_string()
        };

        let border = if complete { "minecraft:lime_stained_glass_pane" } else { "minecraft:orange_stained_glass_pane" };
        let mut panel = Panel::bordered(&Self::panel_name(PICK), &context(pick), &tr("titles.challenge-selector", &[]), 5, border);
        let now = platform.now_ms();
        Self::fill_page(bentobox, &language, &mut panel, (pick.page, &pick.search), &challenges, |slot, challenge| {
            let (lore, _) = self.challenge_lore(bentobox, &language, challenge, &progress, now);
            let level = tr("descriptions.challenge.level", &[("level", &level_name(&challenge.level))]);
            let item = PanelItem::new(slot, &challenge.icon, &challenge.friendly_name).lore(&level).lore(&lore).id(&format!("challenge:{}", challenge.id));
            if pick.chosen.contains(&challenge.id) {
                tips(item, &[tr("buttons.entity.selected", &[]), tr("tips.click-to-deselect", &[])]).glowing(true)
            } else {
                tips(item, &[tr("tips.click-to-select", &[])])
            }
        });

        let button = |slot: u32, icon: &str, key: &str| {
            PanelItem::new(slot, icon, &tr(&format!("buttons.{key}.name"), &[])).lore(&tr(&format!("buttons.{key}.description"), &[]))
        };
        let mut accept = button(3, "minecraft:command_block", "accept_selected");
        if !pick.chosen.is_empty() {
            accept = accept.lore(&tr("buttons.accept_selected.title", &[]));
            for challenge in pick.chosen.iter().filter_map(|id| definitions.challenge(id)) {
                accept = accept.lore(&tr("buttons.accept_selected.element", &[("element", &challenge.friendly_name)]));
            }
        }
        panel.put(tips(accept, &[tr("tips.click-to-save", &[])]).id("accept"));
        panel.put(tips(button(5, "minecraft:iron_door", "cancel"), &[tr("tips.click-to-cancel", &[])]).id("cancel"));
        if !definitions.levels.is_empty() {
            let showing = pick.level.as_deref().map_or_else(|| tr("buttons.level_filter.all", &[]), level_name);
            let icon = pick.level.as_deref().and_then(|id| definitions.level(id)).map_or("minecraft:hopper", |level| level.icon.as_str());
            let filter = button(38, icon, "level_filter").lore(&tr("buttons.level_filter.value", &[("level", &showing)])).id("level");
            panel.put(tips(filter, &[tr("tips.left-click-to-cycle", &[]), tr("tips.right-click-to-cycle", &[])]));
        }
        bentobox.open_panel(platform, admin, panel).await;
    }

    /// Asks in chat what to search for; the answer comes back as a click on the panel.
    async fn ask_search<G: GameMode, P: Platform>(bentobox: &BentoBox<G>, platform: &P, admin: &P::Player, panel: &Panel) {
        platform.close_panel(admin).await;
        let answer = PromptAction::Panel { name: panel.name.clone(), context: panel.context.clone() };
        bentobox.ask(platform, admin, "challenges.conversations.write-search", answer);
    }

    /// Does what a click on one of the admin panels says. False if it is another panel.
    pub(crate) async fn admin_click<G: GameMode, P: Platform>(
        &self,
        bentobox: &Arc<BentoBox<G>>,
        platform: &P,
        admin: &P::Player,
        panel: &Panel,
        id: &str,
        click: Click,
    ) -> bool {
        let right = matches!(click, Click::Right | Click::ShiftRight);
        if panel.name == Self::panel_name(ADMIN) {
            let all = panel.context == ALL;
            let task = match id {
                "complete" => Task::Complete,
                "reset" if right => {
                    self.open_admin(bentobox, platform, admin, if all { "" } else { ALL }).await;
                    return true;
                }
                "reset" if all => Task::ResetAll,
                "reset" => Task::Reset,
                _ => {
                    platform.close_panel(admin).await;
                    return true;
                }
            };
            self.open_players(bentobox, platform, admin, &Players { task, ..Players::default() }).await;
        } else if panel.name == Self::panel_name(PLAYERS) {
            if let Ok(list) = serde_json::from_str(&panel.context) {
                self.players_click(bentobox, platform, admin, panel, list, id, right).await;
            }
        } else if panel.name == Self::panel_name(PICK) {
            if let Ok(pick) = serde_json::from_str(&panel.context) {
                self.pick_click(bentobox, platform, admin, panel, pick, id, right).await;
            }
        } else {
            return false;
        }
        true
    }

    #[allow(clippy::too_many_arguments)]
    async fn players_click<G: GameMode, P: Platform>(
        &self,
        bentobox: &BentoBox<G>,
        platform: &P,
        admin: &P::Player,
        panel: &Panel,
        mut list: Players,
        id: &str,
        right: bool,
    ) {
        let sure = list.sure.take();
        match id.split_once(':').unwrap_or((id, "")) {
            ("return", _) => return self.open_admin(bentobox, platform, admin, if list.task == Task::ResetAll { ALL } else { "" }).await,
            ("view", _) => list = Players { task: list.task, view: list.view.turned(right), ..Players::default() },
            ("page", page) => list.page = page.parse().unwrap_or(0),
            ("search", _) if right => (list.search, list.page) = (String::new(), 0),
            ("search", _) => return Self::ask_search(bentobox, platform, admin, panel).await,
            ("answer", text) => (list.search, list.page) = (text.to_string(), 0),
            ("player", player) => {
                let player = PlayerId(player.to_string());
                if list.task != Task::ResetAll {
                    let pick = Pick { players: list, player, page: 0, search: String::new(), chosen: Vec::new(), level: None };
                    return self.open_pick(bentobox, platform, admin, &pick).await;
                }
                // The first click picks a player, the second is to be sure.
                if sure.as_ref() == Some(&player) {
                    self.forget(&self.key(bentobox, &player));
                    bentobox.tell(admin, "challenges.messages.reset-all", &[("player", &bentobox.name_of(&player))]);
                } else {
                    list.sure = Some(player);
                }
            }
            _ => return,
        }
        self.open_players(bentobox, platform, admin, &list).await;
    }

    #[allow(clippy::too_many_arguments)]
    async fn pick_click<G: GameMode, P: Platform>(
        &self,
        bentobox: &BentoBox<G>,
        platform: &P,
        admin: &P::Player,
        panel: &Panel,
        mut pick: Pick,
        id: &str,
        right: bool,
    ) {
        match id.split_once(':').unwrap_or((id, "")) {
            ("cancel", _) => return self.open_players(bentobox, platform, admin, &pick.players).await,
            ("accept", _) => {
                let (definitions, name) = (self.definitions(), bentobox.name_of(&pick.player));
                for challenge in pick.chosen.iter().filter_map(|id| definitions.challenge(id)) {
                    let (done, message) = if pick.players.task == Task::Complete {
                        (self.mark_complete(bentobox, &pick.player, challenge, platform.now_ms()), "challenges.messages.completed")
                    } else {
                        (self.mark_undone(bentobox, &pick.player, challenge), "challenges.messages.reset")
                    };
                    if done {
                        bentobox.tell(admin, message, &[("name", &challenge.friendly_name), ("player", &name)]);
                    }
                }
                return self.open_players(bentobox, platform, admin, &pick.players).await;
            }
            ("page", page) => pick.page = page.parse().unwrap_or(0),
            ("level", _) => {
                // All, the free challenges, then each level, and round again.
                let definitions = self.definitions();
                let mut choices: Vec<Option<String>> = vec![None];
                if definitions.challenges.iter().any(|c| c.level.is_empty()) {
                    choices.push(Some(String::new()));
                }
                choices.extend(definitions.levels.iter().map(|level| Some(level.id.clone())));
                let at = choices.iter().position(|choice| *choice == pick.level).unwrap_or(0);
                let next = if right { at + choices.len() - 1 } else { at + 1 };
                (pick.level, pick.page) = (choices[next % choices.len()].clone(), 0);
            }
            ("search", _) if right => (pick.search, pick.page) = (String::new(), 0),
            ("search", _) => return Self::ask_search(bentobox, platform, admin, panel).await,
            ("answer", text) => (pick.search, pick.page) = (text.to_string(), 0),
            ("challenge", challenge) => match pick.chosen.iter().position(|chosen| chosen == challenge) {
                Some(at) => drop(pick.chosen.remove(at)),
                None => pick.chosen.push(challenge.to_string()),
            },
            _ => return,
        }
        self.open_pick(bentobox, platform, admin, &pick).await;
    }
}
