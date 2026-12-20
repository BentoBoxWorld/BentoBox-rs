//! Panel templates: YAML files that say how a panel is laid out, in Java BentoBox's format,
//! so that an admin can move, restyle or remove its buttons.
//!
//! The framework's templates are in `panels/` in the data folder and a game mode's in
//! `<game mode>/panels/`, as `<name>.yml`. They are written there on first run and read
//! from there afterwards.
//!
//! A template places *buttons* by row and column. Each has a `data.type`, which says what
//! it is; code gives each type its meaning in [`BentoBox::build_panel`]. A button can name
//! an `icon`, `title` and `description` of its own (the last two are locale keys or plain
//! text), list the clicks it takes under `actions`, and name a `fallback` button to show
//! if it is not available.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use serde_yaml_ng::Value;

use crate::bentobox::BentoBox;
use crate::gamemode::GameMode;
use crate::panels::{Click, Panel, PanelItem};

/// A panel's layout.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PanelTemplate {
    /// A locale key, or text.
    pub title: String,
    /// What fills the slots nothing else is in.
    pub background: Option<ButtonTemplate>,
    /// What goes around the edge. With a border the panel has a row above and below
    /// its buttons.
    pub border: Option<ButtonTemplate>,
    /// Rows, counted from 1, that are shown even when they hold nothing.
    pub force_shown: Vec<u8>,
    /// The buttons, by row and column, both counted from 1.
    pub content: BTreeMap<(u8, u8), ButtonTemplate>,
    /// True for Java's `HOPPER` panels: one row of five. They are shown in the middle of
    /// a row of nine.
    pub hopper: bool,
}

/// One button of a [`PanelTemplate`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ButtonTemplate {
    /// An item id; anything after it in square brackets is left out.
    pub icon: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    /// `data:` as written, with upper-case keys left as they are and values as text.
    pub data: BTreeMap<String, String>,
    pub actions: Vec<ActionTemplate>,
    pub fallback: Option<Box<ButtonTemplate>>,
}

/// A click a button takes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ActionTemplate {
    pub name: String,
    /// `LEFT`, `RIGHT`, `SHIFT_LEFT`, `SHIFT_RIGHT`, or anything else for any click.
    pub click_type: String,
    /// A locale key, or text, shown under the button's description.
    pub tooltip: Option<String>,
}

/// What code makes of a button: see [`BentoBox::build_panel`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Button {
    /// The item shown unless the template names one.
    pub icon: String,
    /// The name unless the template gives a title.
    pub name: String,
    /// The description unless the template gives one.
    pub description: Vec<String>,
    /// Lines that always follow the description, e.g. the state of a setting.
    pub details: Vec<String>,
    /// Values for the `[placeholders]` in a title or description from the template.
    pub vars: Vec<(String, String)>,
    pub count: u8,
    pub glow: bool,
    /// Actions of the template, by name in upper case, that would do nothing just now:
    /// their clicks and tooltips are left out.
    pub without: Vec<String>,
    /// What a click means to the panel's maker; empty if clicking does nothing.
    pub id: String,
}

impl Button {
    pub fn new(icon: &str, name: &str) -> Self {
        Self { icon: icon.to_string(), name: name.to_string(), count: 1, ..Default::default() }
    }

    pub fn id(mut self, id: &str) -> Self {
        self.id = id.to_string();
        self
    }

    pub fn glowing(mut self, glow: bool) -> Self {
        self.glow = glow;
        self
    }

    /// Leaves out one of the actions the template gives the button.
    pub fn without(mut self, action: &str) -> Self {
        self.without.push(action.to_string());
        self
    }

    /// Adds description lines; a line with line breaks becomes several.
    pub fn describe(mut self, text: &str) -> Self {
        self.description.extend(text.trim_end().lines().map(str::to_string));
        self
    }

    /// Adds lines that stay even when the template has a description of its own.
    pub fn detail(mut self, text: &str) -> Self {
        self.details.extend(text.trim_end().lines().map(str::to_string));
        self
    }

    pub fn var(mut self, name: &str, value: &str) -> Self {
        self.vars.push((name.to_string(), value.to_string()));
        self
    }
}

impl ButtonTemplate {
    /// `data.type` in upper case: what the button is.
    pub fn kind(&self) -> String {
        self.data("type").unwrap_or_default().to_ascii_uppercase()
    }

    /// What the template says a click does: the action's `type`, or its name, in upper
    /// case. `None` if the button takes no such click.
    pub fn action_for(&self, click: Click) -> Option<&str> {
        let wanted = match click {
            Click::Left => "LEFT",
            Click::Right => "RIGHT",
            Click::ShiftLeft => "SHIFT_LEFT",
            Click::ShiftRight => "SHIFT_RIGHT",
            Click::Other => return None,
        };
        self.actions.iter().find(|a| a.click_type == wanted || a.click_type.is_empty()).map(|a| a.name.as_str())
    }

    /// A value from `data:`.
    pub fn data(&self, key: &str) -> Option<&str> {
        self.data.get(key).map(String::as_str)
    }

    /// The clicks the button takes. Empty means any.
    fn clicks(actions: &[&ActionTemplate]) -> Vec<Click> {
        let mut clicks = Vec::new();
        for action in actions {
            match action.click_type.as_str() {
                "LEFT" => clicks.push(Click::Left),
                "RIGHT" => clicks.push(Click::Right),
                "SHIFT_LEFT" => clicks.push(Click::ShiftLeft),
                "SHIFT_RIGHT" => clicks.push(Click::ShiftRight),
                _ => return Vec::new(),
            }
        }
        clicks
    }

    fn parse(value: &Value, reusable: &HashMap<String, ButtonTemplate>) -> Option<Self> {
        if let Some(name) = text(value) {
            return reusable.get(&name).cloned();
        }
        let get = |key: &str| value.get(key).and_then(text);
        let mut button = Self { icon: get("icon"), title: get("title"), description: get("description"), ..Default::default() };
        if let Some(Value::Mapping(data)) = value.get("data") {
            for (key, value) in data {
                if let (Some(key), Some(value)) = (text(key), text(value)) {
                    button.data.insert(key, value);
                }
            }
        }
        // Java's templates write actions two ways: named, with a `click-type`, or keyed
        // by the click (`left`, `shift_left`) with a `type` that names what it does. Some
        // say `action` for `actions`.
        if let Some(Value::Mapping(actions)) = value.get("actions").or_else(|| value.get("action")) {
            for (key, action) in actions {
                let key = text(key).unwrap_or_default();
                let click = action.get("click-type").and_then(text).unwrap_or_else(|| key.clone()).to_ascii_uppercase();
                let known = matches!(click.as_str(), "LEFT" | "RIGHT" | "SHIFT_LEFT" | "SHIFT_RIGHT");
                button.actions.push(ActionTemplate {
                    name: action.get("type").and_then(text).unwrap_or(key).to_ascii_uppercase(),
                    click_type: if known { click } else { String::new() },
                    tooltip: action.get("tooltip").and_then(text),
                });
            }
        }
        button.fallback = value.get("fallback").and_then(|f| Self::parse(f, reusable)).map(Box::new);
        Some(button)
    }
}

fn text(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

impl PanelTemplate {
    /// Reads a template file: one top-level key, the panel's name, holding the layout.
    pub fn parse(yaml: &str) -> Result<Self, String> {
        let root: Value = serde_yaml_ng::from_str(yaml).map_err(|e| e.to_string())?;
        let Value::Mapping(root) = root else { return Err("not a panel template".into()) };
        let Some((_, body)) = root.iter().next() else { return Err("the file is empty".into()) };
        let mut reusable = HashMap::new();
        if let Some(Value::Mapping(map)) = body.get("reusable") {
            for (name, value) in map {
                if let (Some(name), Some(button)) = (text(name), ButtonTemplate::parse(value, &HashMap::new())) {
                    reusable.insert(name, button);
                }
            }
        }
        let mut template = Self {
            title: body.get("title").and_then(text).unwrap_or_default(),
            background: body.get("background").and_then(|b| ButtonTemplate::parse(b, &reusable)),
            border: body.get("border").and_then(|b| ButtonTemplate::parse(b, &reusable)),
            hopper: body.get("type").and_then(text).is_some_and(|kind| kind.eq_ignore_ascii_case("HOPPER")),
            ..Default::default()
        };
        let row_number = |v: &Value| text(v).and_then(|t| t.trim().parse::<u8>().ok()).filter(|n| (1..=6).contains(n));
        match body.get("force-shown") {
            Some(Value::Sequence(rows)) => template.force_shown = rows.iter().filter_map(row_number).collect(),
            Some(row) => template.force_shown = row_number(row).into_iter().collect(),
            None => {}
        }
        let Some(Value::Mapping(rows)) = body.get("content") else { return Err("the panel has no content".into()) };
        for (row, columns) in rows {
            let Some(row) = row_number(row) else { return Err("rows are numbered 1 to 6".into()) };
            let Value::Mapping(columns) = columns else { continue };
            for (column, button) in columns {
                let column = text(column).and_then(|t| t.trim().parse::<u8>().ok()).filter(|n| (1..=9).contains(n));
                let Some(column) = column else { return Err(format!("row {row}: columns are numbered 1 to 9")) };
                match ButtonTemplate::parse(button, &reusable) {
                    Some(button) => drop(template.content.insert((row, column), button)),
                    None => return Err(format!("row {row}, column {column}: no reusable button of that name")),
                }
            }
        }
        Ok(template)
    }

    /// How many buttons of a type the template has room for: the size of a page.
    pub fn count(&self, kind: &str) -> usize {
        self.content.values().filter(|b| b.kind() == kind).count()
    }

    /// The first button of a type, e.g. to ask what its clicks do.
    pub fn first(&self, kind: &str) -> Option<&ButtonTemplate> {
        self.content.values().find(|b| b.kind() == kind)
    }
}

/// The panel templates in use, by name.
#[derive(Default)]
pub struct Templates {
    templates: HashMap<String, PanelTemplate>,
    /// Problems found while loading that an admin should see in the log.
    pub warnings: Vec<String>,
}

impl Templates {
    /// Adds templates: each shipped one is written to `dir` unless a file of its name is
    /// there, and the file there is the one used. A file that cannot be read as a template
    /// is reported and the shipped one used in its place. `dir` of `None` uses the shipped
    /// ones as they are.
    pub fn add(&mut self, dir: Option<&Path>, shipped: &[(&str, &str)]) {
        for (name, yaml) in shipped {
            let mut template = PanelTemplate::parse(yaml);
            if let Some(dir) = dir {
                let file = dir.join(format!("{name}.yml"));
                match std::fs::read_to_string(&file) {
                    Ok(edited) => match PanelTemplate::parse(&edited) {
                        Ok(edited) => template = Ok(edited),
                        Err(e) => self.warnings.push(format!("{}: {e}; using the built-in panel", file.display())),
                    },
                    Err(_) => {
                        let _ = std::fs::create_dir_all(dir);
                        let _ = std::fs::write(&file, yaml);
                    }
                }
            }
            match template {
                Ok(template) => drop(self.templates.insert((*name).to_string(), template)),
                Err(e) => self.warnings.push(format!("built-in panel {name}: {e}")),
            }
        }
    }

    pub fn get(&self, name: &str) -> Option<&PanelTemplate> {
        self.templates.get(name)
    }
}

impl<G: GameMode> BentoBox<G> {
    /// Problems found in panel template files that an admin should see in the log.
    pub fn panel_warnings(&self) -> &[String] {
        &self.templates.warnings
    }

    /// A panel template by name, e.g. `settings_panel`.
    pub fn template(&self, name: &str) -> Option<&PanelTemplate> {
        self.templates.get(name)
    }

    /// A template's own text: the message for a locale key, or the text itself. A key can
    /// have `[placeholders]` too.
    fn template_text(&self, language: &str, text: &str, vars: &[(String, String)]) -> String {
        let vars: Vec<(&str, &str)> = vars.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        if self.locales.has(text) {
            return self.tr(language, text, &vars);
        }
        let text = vars.iter().fold(text.to_string(), |text, (name, value)| text.replace(&format!("[{name}]"), value));
        if self.locales.has(&text) { self.tr(language, &text, &vars) } else { text }
    }

    /// Lays a panel out as its template says. `make` is asked for each button in turn,
    /// left to right and top to bottom, with how many buttons of the same type came
    /// before it, and returns what to show, or `None` to leave the button out (its
    /// fallback, if it has one, is then tried). The template's own icon, title and
    /// description replace the button's, and its tooltips follow a button that can be
    /// clicked.
    pub fn build_panel(
        &self,
        template: &str,
        name: &str,
        context: &str,
        language: &str,
        title_vars: &[(&str, &str)],
        mut make: impl FnMut(&ButtonTemplate, usize) -> Option<Button>,
    ) -> Panel {
        let Some(layout) = self.templates.get(template) else {
            return Panel { name: name.into(), context: context.into(), title: template.into(), rows: 1, items: Vec::new() };
        };
        let title_vars: Vec<(String, String)> = title_vars.iter().map(|(k, v)| ((*k).to_string(), (*v).to_string())).collect();
        let mut seen: HashMap<String, usize> = HashMap::new();
        let mut placed: BTreeMap<(u8, u8), PanelItem> = BTreeMap::new();
        let shift = if layout.hopper { 2 } else { 0 };
        for (&(row, column), button) in &layout.content {
            let mut tried = Some(button);
            while let Some(template) = tried {
                let nth = seen.entry(template.kind()).or_default();
                let made = make(template, *nth);
                *nth += 1;
                if let Some(made) = made {
                    placed.insert((row, column + shift), self.panel_item(language, template, made));
                    break;
                }
                tried = template.fallback.as_deref();
            }
        }
        let border = u8::from(layout.border.is_some());
        let last = placed.keys().map(|(row, _)| row + border).chain(layout.force_shown.iter().copied()).max().unwrap_or(1).min(6);
        let filler = |template: &ButtonTemplate| self.panel_item(language, template, Button::new("minecraft:black_stained_glass_pane", " "));
        let mut items = Vec::new();
        for row in 1..=last {
            for column in 1..=9 {
                let edge = row == 1 || row == last || column == 1 || column == 9;
                let item = placed.remove(&(row, column)).or_else(|| match (&layout.border, &layout.background) {
                    (Some(border), _) if edge => Some(filler(border)),
                    (_, Some(background)) => Some(filler(background)),
                    _ => None,
                });
                if let Some(mut item) = item {
                    item.slot = u32::from(row - 1) * 9 + u32::from(column - 1);
                    items.push(item);
                }
            }
        }
        Panel { name: name.into(), context: context.into(), title: self.template_text(language, &layout.title, &title_vars), rows: last, items }
    }

    fn panel_item(&self, language: &str, template: &ButtonTemplate, button: Button) -> PanelItem {
        let icon = match &template.icon {
            Some(icon) => crate::types::BlockSpec::parse(icon).name,
            None => button.icon.clone(),
        };
        let name = match &template.title {
            Some(title) => self.template_text(language, title, &button.vars),
            None => button.name.clone(),
        };
        let mut item = PanelItem::new(0, &icon, if crate::text::to_plain(&name).trim().is_empty() { " " } else { &name });
        match &template.description {
            Some(description) => {
                item = item.lore(&self.template_text(language, description, &button.vars));
                // A line that was all placeholders with nothing in them is no line.
                if button.vars.iter().any(|(_, value)| value.is_empty()) {
                    item.lore.retain(|line| !crate::text::to_plain(line).trim().is_empty());
                }
            }
            None => item.lore.extend(button.description.iter().cloned()),
        }
        item.lore.extend(button.details.iter().cloned());
        if !button.id.is_empty() {
            let actions: Vec<&ActionTemplate> = template.actions.iter().filter(|a| !button.without.contains(&a.name)).collect();
            let tips: Vec<String> = actions.iter().filter_map(|a| a.tooltip.as_ref()).map(|tip| self.template_text(language, tip, &button.vars)).collect();
            if !tips.is_empty() {
                item.lore.push(" ".to_string());
                item.lore.extend(tips.iter().flat_map(|tip| tip.trim_end().lines()).map(str::to_string));
            }
            item.clicks = ButtonTemplate::clicks(&actions);
        }
        item.count = button.count.max(1);
        item.glow = button.glow;
        item.id = button.id;
        item
    }
}
