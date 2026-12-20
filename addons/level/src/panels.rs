//! Level's panels besides the top ten: what each block is worth (`value`), and the blocks
//! counted on the player's island (`detail`). Both are laid out by Java Level's templates.

use std::sync::Arc;

use bentobox_core::items::{item_for_block, pretty};
use bentobox_core::{Addon, BentoBox, Button, ButtonTemplate, Click, Fail, GameMode, Panel, Platform, PlayerHandle, PromptAction};

use crate::{IslandLevels, Level};

const VALUE: &str = "value";
const DETAIL: &str = "detail";

/// The orders the detail panel can be in, in the order its button cycles through them.
const FILTERS: [&str; 3] = ["NAME", "VALUE", "COUNT"];

/// A block on one of the panels.
struct Row {
    block: String,
    name: String,
    count: u64,
    /// What one of it is worth, and how many count.
    value: i64,
    limit: Option<u64>,
}

impl Row {
    /// What those that count come to.
    fn points(&self) -> i64 {
        let counted = self.limit.map_or(self.count, |limit| self.count.min(limit));
        self.value.saturating_mul(i64::try_from(counted).unwrap_or(i64::MAX))
    }
}

/// The button to the page before or after this one, if there is such a page. `to` gives
/// the panel's context for a page.
fn page_button(template: &ButtonTemplate, page: usize, pages: usize, to: impl Fn(usize) -> String) -> Option<Button> {
    let other = if template.kind() == "PREVIOUS" { page.checked_sub(1)? } else { Some(page + 1).filter(|next| *next < pages)? };
    let number = other + 1;
    let mut button = Button::new("minecraft:arrow", "").var("number", &number.to_string()).id(&format!("show:{}", to(other)));
    if template.data("indexing") == Some("true") {
        button.count = u8::try_from(number).unwrap_or(1).min(64);
    }
    Some(button)
}

impl Level {
    /// Shows what each block is worth. `context` is `order|page|search`, the order being
    /// `NAME` or `VALUE` with `_ASC` or `_DESC`.
    pub(crate) async fn open_values<G: GameMode, P: Platform>(&self, bentobox: &BentoBox<G>, platform: &P, player: &P::Player, context: &str) {
        let panel = self.value_panel(bentobox, &player.locale(), player.is_op(), context);
        bentobox.open_panel(platform, player, panel).await;
    }

    fn value_panel<G: GameMode>(&self, bentobox: &BentoBox<G>, language: &str, op: bool, context: &str) -> Panel {
        let tr = |key: &str, vars: &[(&str, &str)]| bentobox.tr(language, &format!("level.gui.buttons.{key}"), vars);
        let mut parts = context.splitn(3, '|');
        let order = parts.next().filter(|order| !order.is_empty()).unwrap_or("NAME_ASC").to_string();
        let page: usize = parts.next().and_then(|page| page.parse().ok()).unwrap_or(0);
        let search = parts.next().unwrap_or_default();
        let (by, descending) = (order.split('_').next().unwrap_or("NAME"), order.ends_with("_DESC"));

        let values = self.values();
        let world = &bentobox.game_mode.settings().world_name;
        let wanted = search.to_lowercase();
        let rows = values.listed().map(|block| Row {
            name: pretty(block),
            count: 0,
            value: values.value_in(world, world, block).unwrap_or(0),
            limit: values.limit(block),
            block: block.to_string(),
        });
        let mut rows: Vec<Row> = rows.filter(|row| row.block.contains(&wanted) || row.name.to_lowercase().contains(&wanted)).collect();
        rows.sort_by(|a, b| {
            let by_name = a.name.to_lowercase().cmp(&b.name.to_lowercase());
            match (by, descending) {
                ("VALUE", false) => a.value.cmp(&b.value).then(by_name),
                ("VALUE", true) => b.value.cmp(&a.value).then(by_name),
                (_, false) => by_name,
                (_, true) => by_name.reverse(),
            }
        });

        let per_page = bentobox.template("value_panel").map_or(0, |template| template.count("BLOCK")).max(1);
        let pages = rows.len().div_ceil(per_page).max(1);
        let page = page.min(pages - 1);
        let underwater = self.config().underwater;
        bentobox.build_panel("value_panel", &Self::panel_name(VALUE), &format!("{order}|{page}|{search}"), language, &[], |button, nth| {
            match button.kind().as_str() {
                "BLOCK" => {
                    let row = rows.get(page * per_page + nth)?;
                    let number = row.value.to_string();
                    let below =
                        if underwater == 1.0 { String::new() } else { tr("value.underwater", &[("number", &(row.value as f64 * underwater).to_string())]) };
                    Some(
                        Button::new(&item_for_block(&row.block), &row.name)
                            .var("material", &row.name)
                            .var("number", &number)
                            .var("description", "")
                            .var("value", &tr("value.value", &[("number", &number)]))
                            .var("underwater", &below)
                            .var("limit", &row.limit.map_or(String::new(), |limit| tr("value.limit", &[("number", &limit.to_string())])))
                            .var("id", &if op { tr("value.id", &[("id", &row.block)]) } else { String::new() }),
                    )
                }
                // A click sorts by this, or turns the order round if it is sorted by this.
                "FILTER" => {
                    let filter = button.data("filter").unwrap_or("NAME").to_ascii_uppercase();
                    let active = filter == by;
                    let (next, not) = if active && !descending { ("DESC", "ASC") } else { ("ASC", "DESC") };
                    Some(Button::new("minecraft:paper", &filter).glowing(active).without(not).id(&format!("show:{filter}_{next}|0|{search}")))
                }
                "SEARCH" => {
                    let button = Button::new("minecraft:map", "").var("text", search).glowing(!search.is_empty()).id("search");
                    Some(if search.is_empty() { button.without("CLEAR") } else { button.detail(&tr("search.search", &[("value", search)])) })
                }
                "PREVIOUS" | "NEXT" => page_button(button, page, pages, |page| format!("{order}|{page}|{search}")),
                _ => None,
            }
        })
    }

    /// Shows a player the blocks counted on their island. `context` is `tab|order|page`.
    pub(crate) async fn open_detail<G: GameMode, P: Platform>(
        &self,
        bentobox: &BentoBox<G>,
        platform: &P,
        player: &P::Player,
        context: &str,
    ) -> Result<(), Fail> {
        let island = bentobox.own_island(&player.id())?;
        let record = self.record(&island.unique_id).filter(|record| !record.md_count.is_empty() || !record.uw_count.is_empty());
        let record = record.ok_or_else(|| Fail::key("level.conversations.no-data", &[]))?;
        let panel = self.detail_panel(bentobox, &player.locale(), player.is_op(), &player.name(), &record, context);
        bentobox.open_panel(platform, player, panel).await;
        Ok(())
    }

    fn detail_panel<G: GameMode>(&self, bentobox: &BentoBox<G>, language: &str, op: bool, player: &str, record: &IslandLevels, context: &str) -> Panel {
        let tr = |key: &str, vars: &[(&str, &str)]| bentobox.tr(language, &format!("level.gui.buttons.material.{key}"), vars);
        let mut parts = context.split('|');
        let tab = parts.next().filter(|tab| !tab.is_empty()).unwrap_or("VALUE_BLOCKS").to_string();
        let order = parts.next().filter(|order| !order.is_empty()).unwrap_or("NAME").to_string();
        let page: usize = parts.next().and_then(|page| page.parse().ok()).unwrap_or(0);

        let values = self.values();
        let world = &bentobox.game_mode.settings().world_name;
        let mut counts = std::collections::BTreeMap::new();
        let parts = [(&record.md_count, tab != "UNDERWATER"), (&record.uw_count, tab != "ABOVE_SEA_LEVEL")];
        for (block, count) in parts.into_iter().filter(|(_, shown)| *shown).flat_map(|(part, _)| part) {
            *counts.entry(block.trim_start_matches("minecraft:")).or_insert(0u64) += count;
        }
        let rows = counts.into_iter().filter(|(block, count)| *count > 0 && !values.is_hidden(block)).map(|(block, count)| Row {
            block: block.to_string(),
            name: pretty(block),
            count,
            value: values.value_in(world, world, block).unwrap_or(0),
            limit: values.limit(block),
        });
        let mut rows: Vec<Row> = rows.filter(|row| tab != "VALUE_BLOCKS" || row.value != 0).collect();
        rows.sort_by(|a, b| {
            let first = match order.as_str() {
                "VALUE" => b.points().cmp(&a.points()),
                "COUNT" => b.count.cmp(&a.count),
                _ => std::cmp::Ordering::Equal,
            };
            first.then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });

        let template = bentobox.template("detail_panel");
        let per_page = template.map_or(0, |template| template.count("BLOCK")).max(1);
        let several_filters = template.is_some_and(|template| template.count("FILTER") > 1);
        let pages = rows.len().div_ceil(per_page).max(1);
        let page = page.min(pages - 1);
        bentobox.build_panel("detail_panel", &Self::panel_name(DETAIL), &format!("{tab}|{order}|{page}"), language, &[("name", player)], |button, nth| {
            match button.kind().as_str() {
                "BLOCK" => {
                    let row = rows.get(page * per_page + nth)?;
                    let line = |key: &str, number: i64| if number > 0 { tr(key, &[("number", &number.to_string())]) } else { String::new() };
                    let mut shown = Button::new(&item_for_block(&row.block), &row.name)
                        .var("number", &row.count.to_string())
                        .var("material", &row.name)
                        .var("description", "")
                        .var("count", &tr("count", &[("number", &row.count.to_string())]))
                        .var("value", &line("value", row.value))
                        .var("calculated", &line("calculated", row.points()))
                        .var("limit", &line("limit", row.limit.and_then(|limit| i64::try_from(limit).ok()).unwrap_or(0)))
                        .var("id", &if op { tr("id", &[("id", &row.block)]) } else { String::new() });
                    if row.count < 64 {
                        shown.count = row.count as u8;
                    }
                    Some(shown)
                }
                // Spawners are not counted by mob, and nothing is donated: no such tabs.
                "TAB" => {
                    let name = button.data("tab").filter(|name| ["VALUE_BLOCKS", "ALL_BLOCKS", "ABOVE_SEA_LEVEL", "UNDERWATER"].contains(name))?;
                    let shown = Button::new("minecraft:stone", name).glowing(name == tab);
                    Some(if name == tab { shown } else { shown.id(&format!("show:{name}|{order}|0")) })
                }
                // One button shows the order in use and goes through them; of several, each
                // is for its own.
                "FILTER" => {
                    let filter = if several_filters { button.data("filter").unwrap_or("NAME").to_ascii_uppercase() } else { order.clone() };
                    Some(
                        Button::new("minecraft:iron_trapdoor", &filter)
                            .var("filter", &filter.to_lowercase())
                            .glowing(filter == order)
                            .id(&format!("order:{filter}")),
                    )
                }
                "PREVIOUS" | "NEXT" => page_button(button, page, pages, |page| format!("{tab}|{order}|{page}")),
                _ => None,
            }
        })
    }

    /// A click on one of these panels. False if it was another of the addon's.
    pub(crate) async fn blocks_panel_click<G: GameMode, P: Platform>(
        &self,
        bentobox: &Arc<BentoBox<G>>,
        platform: &P,
        player: &P::Player,
        panel: &Panel,
        id: &str,
        click: Click,
    ) -> bool {
        let action = |template: &str, kind: &str| {
            bentobox.template(template).and_then(|template| template.first(kind)).and_then(|button| button.action_for(click)).unwrap_or_default().to_string()
        };
        if panel.name == Self::panel_name(VALUE) {
            let order = panel.context.split('|').next().unwrap_or_default();
            if let Some(context) = id.strip_prefix("show:") {
                self.open_values(bentobox, platform, player, context).await;
            } else if let Some(text) = id.strip_prefix("answer:") {
                bentobox.tell(player, "level.conversations.search-updated", &[]);
                self.open_values(bentobox, platform, player, &format!("{order}|0|{text}")).await;
            } else if id == "search" {
                match action("value_panel", "SEARCH").as_str() {
                    "CLEAR" => self.open_values(bentobox, platform, player, &format!("{order}|0|")).await,
                    "INPUT" => {
                        platform.close_panel(player).await;
                        let answer = PromptAction::Panel { name: panel.name.clone(), context: panel.context.clone() };
                        bentobox.ask(platform, player, "level.conversations.write-search", answer);
                    }
                    _ => {}
                }
            }
            return true;
        }
        if panel.name == Self::panel_name(DETAIL) {
            let tab = panel.context.split('|').next().unwrap_or_default();
            let context = if let Some(context) = id.strip_prefix("show:") {
                context.to_string()
            } else {
                let filter = id.strip_prefix("order:").unwrap_or_default();
                let at = FILTERS.iter().position(|name| *name == filter).unwrap_or(0);
                let next = match action("detail_panel", "FILTER").as_str() {
                    "UP" => (at + 1) % FILTERS.len(),
                    "DOWN" => (at + FILTERS.len() - 1) % FILTERS.len(),
                    "SELECT" => at,
                    _ => return true,
                };
                format!("{tab}|{}|0", FILTERS[next])
            };
            if let Err(Fail::Key(key, _)) = self.open_detail(bentobox, platform, player, &context).await {
                bentobox.tell(player, &key, &[]);
            }
            return true;
        }
        false
    }
}
