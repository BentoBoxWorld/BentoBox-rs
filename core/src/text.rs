//! Message text: MiniMessage, as used in Java BentoBox's locale files.
//!
//! Messages are written with MiniMessage tags (`<green>`, `<bold>`, `<#55FF55>`,
//! `<gradient:red:blue>`, `<click:run_command:'/x'>`, `<hover:show_text:'tip'>`). Legacy
//! `&a`/`§a` codes and `&#55FF55` still work, because phase files and old locale files use
//! them. [`parse`] turns either into [`Span`]s, which convert to the game's JSON chat
//! format, to plain text, or to legacy codes.

/// What clicking a piece of text does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Click {
    RunCommand(String),
    SuggestCommand(String),
    OpenUrl(String),
    CopyToClipboard(String),
}

/// A run of text with one style.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    /// A colour name such as `red`, or `#RRGGBB`.
    pub color: Option<String>,
    pub bold: bool,
    pub italic: bool,
    pub underlined: bool,
    pub strikethrough: bool,
    pub obfuscated: bool,
    pub click: Option<Click>,
    /// Text shown when the pointer is over this span, itself MiniMessage.
    pub hover: Option<String>,
}

/// The sixteen named colours: name, legacy code, RGB.
const COLORS: [(&str, char, u32); 16] = [
    ("black", '0', 0x000000),
    ("dark_blue", '1', 0x0000AA),
    ("dark_green", '2', 0x00AA00),
    ("dark_aqua", '3', 0x00AAAA),
    ("dark_red", '4', 0xAA0000),
    ("dark_purple", '5', 0xAA00AA),
    ("gold", '6', 0xFFAA00),
    ("gray", '7', 0xAAAAAA),
    ("dark_gray", '8', 0x555555),
    ("blue", '9', 0x5555FF),
    ("green", 'a', 0x55FF55),
    ("aqua", 'b', 0x55FFFF),
    ("red", 'c', 0xFF5555),
    ("light_purple", 'd', 0xFF55FF),
    ("yellow", 'e', 0xFFFF55),
    ("white", 'f', 0xFFFFFF),
];

fn named_color(name: &str) -> Option<&'static str> {
    let name = match name {
        "grey" => "gray",
        "dark_grey" => "dark_gray",
        other => other,
    };
    COLORS.iter().find(|c| c.0 == name).map(|c| c.0)
}

fn hex_color(text: &str) -> Option<String> {
    let hex = text.strip_prefix('#')?;
    (hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit())).then(|| format!("#{}", hex.to_ascii_uppercase()))
}

fn color(text: &str) -> Option<String> {
    named_color(text).map(String::from).or_else(|| hex_color(text))
}

fn rgb(color: &str) -> u32 {
    match color.strip_prefix('#') {
        Some(hex) => u32::from_str_radix(hex, 16).unwrap_or(0xFFFFFF),
        None => COLORS.iter().find(|c| c.0 == color).map_or(0xFFFFFF, |c| c.2),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Decoration {
    Bold,
    Italic,
    Underlined,
    Strikethrough,
    Obfuscated,
}

fn decoration(name: &str) -> Option<Decoration> {
    Some(match name {
        "bold" | "b" => Decoration::Bold,
        "italic" | "i" | "em" => Decoration::Italic,
        "underlined" | "u" => Decoration::Underlined,
        "strikethrough" | "st" => Decoration::Strikethrough,
        "obfuscated" | "obf" => Decoration::Obfuscated,
        _ => return None,
    })
}

/// An open tag and what it changed.
#[derive(Clone, Debug)]
enum Open {
    Color(Option<String>),
    Decoration(Decoration, bool),
    Gradient(Option<Vec<String>>),
    Click(Option<Click>),
    Hover(Option<String>),
}

#[derive(Default)]
struct Parser {
    out: Vec<Span>,
    style: Span,
    /// Colours of the gradient in force, if any.
    gradient: Option<Vec<String>>,
    /// Open tags by name, innermost last, each with the value it replaced.
    open: Vec<(String, Open)>,
}

impl Parser {
    fn push(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        if let Some(last) = self.out.last_mut().filter(|last| Span { text: String::new(), ..(*last).clone() } == self.style) {
            last.text.push_str(text);
        } else {
            self.out.push(Span { text: text.to_string(), ..self.style.clone() });
        }
    }

    fn set_decoration(&mut self, d: Decoration, on: bool) -> bool {
        let slot = match d {
            Decoration::Bold => &mut self.style.bold,
            Decoration::Italic => &mut self.style.italic,
            Decoration::Underlined => &mut self.style.underlined,
            Decoration::Strikethrough => &mut self.style.strikethrough,
            Decoration::Obfuscated => &mut self.style.obfuscated,
        };
        std::mem::replace(slot, on)
    }

    fn reset(&mut self) {
        self.style = Span::default();
        self.gradient = None;
        self.open.clear();
    }

    /// Applies an opening tag. Returns false if the tag is not known.
    fn open_tag(&mut self, tag: &str) -> bool {
        let mut parts = split_args(tag).into_iter();
        let name = parts.next().unwrap_or_default().to_ascii_lowercase();
        let args: Vec<String> = parts.collect();
        let opened = if let Some(c) = color(&name) {
            self.gradient = None;
            Open::Color(self.style.color.replace(c))
        } else if let Some(d) = decoration(&name) {
            Open::Decoration(d, self.set_decoration(d, true))
        } else {
            match (name.as_str(), args.as_slice()) {
                ("color" | "colour" | "c", [c]) => match color(&c.to_ascii_lowercase()) {
                    Some(c) => Open::Color(self.style.color.replace(c)),
                    None => return false,
                },
                ("gradient", colors) => {
                    let mut colors: Vec<String> = colors.iter().filter_map(|c| color(&c.to_ascii_lowercase())).collect();
                    if colors.is_empty() {
                        colors = vec!["white".into(), "black".into()];
                    }
                    Open::Gradient(self.gradient.replace(colors))
                }
                ("rainbow", _) => {
                    let colors = ["#FF0000", "#FFFF00", "#00FF00", "#00FFFF", "#0000FF", "#FF00FF"];
                    Open::Gradient(self.gradient.replace(colors.iter().map(ToString::to_string).collect()))
                }
                ("click", [action, value]) => {
                    let value = value.clone();
                    let click = match action.to_ascii_lowercase().as_str() {
                        "run_command" => Click::RunCommand(value),
                        "suggest_command" => Click::SuggestCommand(value),
                        "open_url" => Click::OpenUrl(value),
                        "copy_to_clipboard" => Click::CopyToClipboard(value),
                        _ => return false,
                    };
                    Open::Click(self.style.click.replace(click))
                }
                ("hover", [action, value]) if action.eq_ignore_ascii_case("show_text") => Open::Hover(self.style.hover.replace(value.clone())),
                ("reset", []) => {
                    self.reset();
                    return true;
                }
                ("newline" | "br", []) => {
                    self.push("\n");
                    return true;
                }
                _ => return false,
            }
        };
        let name = if color(&name).is_some() { "color".to_string() } else { canonical(&name) };
        self.open.push((name, opened));
        true
    }

    /// Applies a closing tag. Returns false if no such tag is open.
    fn close_tag(&mut self, name: &str) -> bool {
        let name = name.to_ascii_lowercase();
        let name = if color(&name).is_some() { "color".to_string() } else { canonical(&name) };
        let Some(at) = self.open.iter().rposition(|(open, _)| *open == name) else { return false };
        // Closing a tag closes the tags opened inside it too.
        for (_, opened) in self.open.drain(at..).rev().collect::<Vec<_>>() {
            match opened {
                Open::Color(previous) => self.style.color = previous,
                Open::Decoration(d, previous) => {
                    self.set_decoration(d, previous);
                }
                Open::Gradient(previous) => self.gradient = previous,
                Open::Click(previous) => self.style.click = previous,
                Open::Hover(previous) => self.style.hover = previous,
            }
        }
        true
    }

    /// A legacy code such as `a`, `l` or `r`. Returns false if `code` is not one.
    fn legacy(&mut self, code: char) -> bool {
        let code = code.to_ascii_lowercase();
        if let Some(c) = COLORS.iter().find(|c| c.1 == code) {
            // A legacy colour also switches every decoration off.
            let (click, hover) = (self.style.click.take(), self.style.hover.take());
            self.style = Span { color: Some(c.0.to_string()), click, hover, ..Default::default() };
            self.gradient = None;
            return true;
        }
        match code {
            'l' => self.style.bold = true,
            'o' => self.style.italic = true,
            'n' => self.style.underlined = true,
            'm' => self.style.strikethrough = true,
            'k' => self.style.obfuscated = true,
            'r' => self.reset(),
            _ => return false,
        }
        true
    }
}

/// Aliases to the one name a tag is tracked under.
fn canonical(name: &str) -> String {
    match name {
        "b" => "bold",
        "i" | "em" => "italic",
        "u" => "underlined",
        "st" => "strikethrough",
        "obf" => "obfuscated",
        "colour" | "c" => "color",
        "rainbow" => "gradient",
        other => other,
    }
    .to_string()
}

/// Splits `click:run_command:'/is go'` at colons, keeping quoted parts whole.
fn split_args(tag: &str) -> Vec<String> {
    let mut parts = vec![String::new()];
    let mut quote = None;
    for c in tag.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (None, '\'' | '"') => quote = Some(c),
            (None, ':') => parts.push(String::new()),
            _ => parts.last_mut().unwrap().push(c),
        }
    }
    parts
}

/// The number of characters before the `>` that ends a tag, skipping quoted arguments.
fn tag_length(chars: &[char]) -> Option<usize> {
    let mut quote = None;
    for (n, c) in chars.iter().enumerate() {
        match (quote, *c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '\'' | '"') => quote = Some(*c),
            (None, '>') => return Some(n),
            // A tag does not run on to another line or into another tag.
            (None, '<' | '\n') => return None,
            _ => {}
        }
    }
    None
}

/// Parses MiniMessage (and legacy colour codes) into styled spans.
pub fn parse(message: &str) -> Vec<Span> {
    let mut p = Parser::default();
    let chars: Vec<char> = message.chars().collect();
    let mut plain = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '\\' if chars.get(i + 1) == Some(&'<') => {
                plain.push('<');
                i += 2;
                continue;
            }
            '<' => {
                if let Some(len) = tag_length(&chars[i + 1..]) {
                    let tag: String = chars[i + 1..i + 1 + len].iter().collect();
                    let before = std::mem::take(&mut plain);
                    p.push_text(&before);
                    let known = match tag.strip_prefix('/') {
                        Some(name) => p.close_tag(name.trim()),
                        None => p.open_tag(tag.trim()),
                    };
                    if known {
                        i += len + 2;
                        continue;
                    }
                }
                plain.push('<');
            }
            '&' | '§' => {
                // Bukkit's `§x§R§R§G§G§B§B`, then &#RRGGBB, then single-letter codes.
                if let Some(color) = bukkit_hex(&chars[i + 1..]) {
                    p.push_text(&std::mem::take(&mut plain));
                    p.style = Span { color: Some(color), click: p.style.click.take(), hover: p.style.hover.take(), ..Default::default() };
                    p.gradient = None;
                    i += 14;
                    continue;
                }
                let hex: String = chars[i + 1..].iter().take(7).collect();
                if let Some(color) = hex_color(&hex) {
                    p.push_text(&std::mem::take(&mut plain));
                    p.style.color = Some(color);
                    p.gradient = None;
                    i += 8;
                    continue;
                }
                let before = std::mem::take(&mut plain);
                p.push_text(&before);
                if chars.get(i + 1).is_some_and(|code| p.legacy(*code)) {
                    i += 2;
                    continue;
                }
                plain.push(c);
            }
            _ => plain.push(c),
        }
        i += 1;
    }
    p.push_text(&plain);
    p.out
}

impl Parser {
    /// Adds text in the current style, spreading the gradient over it if there is one.
    fn push_text(&mut self, text: &str) {
        let Some(colors) = self.gradient.clone() else { return self.push(text) };
        let count = text.chars().count();
        for (n, c) in text.chars().enumerate() {
            // Position along the gradient, from 0 to the last colour.
            let at = if count < 2 { 0.0 } else { n as f64 / (count - 1) as f64 * (colors.len() - 1) as f64 };
            let (from, to) = (at.floor() as usize, (at.ceil() as usize).min(colors.len() - 1));
            let (a, b, t) = (rgb(&colors[from]), rgb(&colors[to]), at - at.floor());
            let mix = |shift: u32| {
                let (x, y) = (f64::from((a >> shift) & 0xFF), f64::from((b >> shift) & 0xFF));
                ((x + (y - x) * t).round() as u32) << shift
            };
            self.style.color = Some(format!("#{:06X}", mix(16) | mix(8) | mix(0)));
            self.push(&c.to_string());
        }
        self.style.color = None;
    }
}

/// The name a tag is tracked under while it is open: `aqua` and `color:aqua` are both
/// "color".
fn tracked_name(tag: &str) -> String {
    let name = split_args(tag).into_iter().next().unwrap_or_default().to_ascii_lowercase();
    if color(&name).is_some() { "color".to_string() } else { canonical(&name) }
}

/// The message as the lines of a description, which are shown one at a time: each line
/// opens again the tags and legacy codes still in force where the line before it ended,
/// as Java BentoBox's do. `<aqua>one\ntwo</aqua>` is `<aqua>one` and `<aqua>two</aqua>`.
pub fn lines(message: &str) -> Vec<String> {
    let mut out = Vec::new();
    // Open tags as written, with the name they close by, innermost last.
    let mut open: Vec<(String, String)> = Vec::new();
    let mut legacy = String::new();
    for line in message.lines() {
        let carried: String = open.iter().map(|(_, tag)| format!("<{tag}>")).collect();
        out.push(format!("{legacy}{carried}{line}"));
        let chars: Vec<char> = line.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            match chars[i] {
                '\\' if chars.get(i + 1) == Some(&'<') => i += 1,
                '<' => {
                    if let Some(len) = tag_length(&chars[i + 1..]) {
                        let tag: String = chars[i + 1..i + 1 + len].iter().collect();
                        let tag = tag.trim();
                        if let Some(name) = tag.strip_prefix('/') {
                            let name = tracked_name(name.trim());
                            if let Some(at) = open.iter().rposition(|(open, _)| *open == name) {
                                open.truncate(at);
                            }
                        } else if tag.eq_ignore_ascii_case("reset") {
                            open.clear();
                            legacy.clear();
                        } else if !matches!(tracked_name(tag).as_str(), "newline" | "br") && Parser::default().open_tag(tag) {
                            open.push((tracked_name(tag), tag.to_string()));
                        }
                        i += len + 1;
                    }
                }
                sign @ ('&' | '§') => {
                    let rest: String = chars[i + 1..].iter().take(13).collect();
                    if bukkit_hex(&chars[i + 1..]).is_some() {
                        legacy = format!("{sign}{rest}");
                        i += 13;
                    } else if hex_color(&rest.chars().take(7).collect::<String>()).is_some() {
                        legacy = format!("{sign}{}", rest.chars().take(7).collect::<String>());
                        i += 7;
                    } else if let Some(code) = chars.get(i + 1).map(char::to_ascii_lowercase) {
                        if COLORS.iter().any(|c| c.1 == code) {
                            legacy = format!("{sign}{code}");
                            i += 1;
                        } else if "lonmk".contains(code) {
                            legacy.push(sign);
                            legacy.push(code);
                            i += 1;
                        } else if code == 'r' {
                            legacy.clear();
                            i += 1;
                        }
                    }
                }
                _ => {}
            }
            i += 1;
        }
    }
    out
}

/// The message with all styling removed.
pub fn to_plain(message: &str) -> String {
    parse(message).into_iter().map(|s| s.text).collect()
}

/// The message with legacy `§` codes, for places that cannot take rich text. Hex colours
/// become the nearest named colour.
pub fn to_legacy(message: &str) -> String {
    let mut out = String::new();
    for span in parse(message) {
        out.push_str("§r");
        if let Some(color) = &span.color {
            let target = rgb(color);
            let distance = |c: u32| (0..3).map(|i| (((c >> (8 * i)) & 0xFF) as i64 - ((target >> (8 * i)) & 0xFF) as i64).pow(2)).sum::<i64>();
            let nearest = COLORS.iter().min_by_key(|c| distance(c.2)).unwrap();
            out.push('§');
            out.push(nearest.1);
        }
        for (on, code) in [(span.bold, 'l'), (span.italic, 'o'), (span.underlined, 'n'), (span.strikethrough, 'm'), (span.obfuscated, 'k')] {
            if on {
                out.push('§');
                out.push(code);
            }
        }
        out.push_str(&span.text);
    }
    out.strip_prefix("§r").map(String::from).unwrap_or(out)
}

/// The colour after the code sign in Bukkit's `§x§R§R§G§G§B§B`, if `after` starts with
/// the `x` of one.
fn bukkit_hex(after: &[char]) -> Option<String> {
    if after.len() < 13 || !after[0].eq_ignore_ascii_case(&'x') {
        return None;
    }
    let mut hex = String::from("#");
    for pair in after[1..13].chunks(2) {
        if !matches!(pair[0], '&' | '§') || !pair[1].is_ascii_hexdigit() {
            return None;
        }
        hex.push(pair[1].to_ascii_uppercase());
    }
    Some(hex)
}

/// Spans as text with legacy `§` codes, losing nothing but clicks and hovers: the form
/// Bukkit gives a sign's line or a mob's name in, and Java BentoBox saves in a blueprint.
/// A colour that has no code of its own is written as Bukkit does, `§x§R§R§G§G§B§B`.
pub fn spans_to_legacy(spans: &[Span]) -> String {
    let mut out = String::new();
    let mut styled = false;
    for span in spans.iter().filter(|span| !span.text.is_empty()) {
        // Codes only add to what came before, so a styled run is ended first.
        if styled {
            out.push_str("§r");
        }
        styled = false;
        if let Some(color) = &span.color {
            styled = true;
            match COLORS.iter().find(|c| c.0 == color) {
                Some(named) => out.extend(['§', named.1]),
                None => {
                    out.push_str("§x");
                    for digit in format!("{:06X}", rgb(color)).chars() {
                        out.extend(['§', digit]);
                    }
                }
            }
        }
        for (on, code) in [(span.bold, 'l'), (span.italic, 'o'), (span.underlined, 'n'), (span.strikethrough, 'm'), (span.obfuscated, 'k')] {
            if on {
                styled = true;
                out.extend(['§', code]);
            }
        }
        out.push_str(&span.text);
    }
    out
}

/// The spans of text that has legacy `§` codes and nothing else: `&` and `<` are text.
pub fn legacy_spans(text: &str) -> Vec<Span> {
    let mut p = Parser::default();
    let chars: Vec<char> = text.chars().collect();
    let mut plain = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '§' {
            if let Some(color) = bukkit_hex(&chars[i + 1..]) {
                p.push_text(&std::mem::take(&mut plain));
                p.style = Span { color: Some(color), ..Default::default() };
                i += 14;
                continue;
            }
            p.push_text(&std::mem::take(&mut plain));
            if chars.get(i + 1).is_some_and(|code| p.legacy(*code)) {
                i += 2;
                continue;
            }
        }
        plain.push(chars[i]);
        i += 1;
    }
    p.push_text(&plain);
    p.out
}

/// Text with legacy `§` codes as a JSON chat component. `italic` says whether the text
/// starts out slanted, which the game does to an item's name and description: `None`
/// leaves that to the game.
pub fn legacy_to_json(text: &str, italic: Option<bool>) -> String {
    let spans: Vec<_> = legacy_spans(text).iter().map(span_json).collect();
    let mut json = serde_json::json!({ "text": "", "extra": spans });
    if let Some(italic) = italic {
        json["italic"] = italic.into();
    }
    json.to_string()
}

/// The spans of a JSON chat component, each with the style it takes from the parts it
/// is inside. Text that is not JSON is one plain span.
pub fn component_spans(component: &str) -> Vec<Span> {
    fn flag(value: Option<&serde_json::Value>, inherited: bool) -> bool {
        match value {
            Some(serde_json::Value::Bool(on)) => *on,
            // Saved data keeps true and false as 1 and 0.
            Some(serde_json::Value::Number(n)) => n.as_i64() != Some(0),
            Some(serde_json::Value::String(text)) => text == "true",
            _ => inherited,
        }
    }
    fn collect(value: &serde_json::Value, style: &Span, out: &mut Vec<Span>) {
        match value {
            serde_json::Value::String(text) => out.push(Span { text: text.clone(), ..style.clone() }),
            // The first part of a list is the parent of the rest.
            serde_json::Value::Array(parts) => {
                let Some((first, rest)) = parts.split_first() else { return };
                let mut inner = Vec::new();
                collect(first, style, &mut inner);
                let parent = inner.first().map(|span| Span { text: String::new(), ..span.clone() }).unwrap_or_else(|| style.clone());
                out.append(&mut inner);
                rest.iter().for_each(|part| collect(part, &parent, out));
            }
            serde_json::Value::Object(map) => {
                let mut own = style.clone();
                if let Some(named) = map.get("color").and_then(|c| c.as_str()).and_then(color) {
                    own.color = Some(named);
                }
                own.bold = flag(map.get("bold"), own.bold);
                own.italic = flag(map.get("italic"), own.italic);
                own.underlined = flag(map.get("underlined"), own.underlined);
                own.strikethrough = flag(map.get("strikethrough"), own.strikethrough);
                own.obfuscated = flag(map.get("obfuscated"), own.obfuscated);
                // The text of a part is always first, even when it is empty.
                let text = map.get("text").and_then(|t| t.as_str()).unwrap_or_default();
                out.push(Span { text: text.to_string(), ..own.clone() });
                match map.get("extra") {
                    Some(serde_json::Value::Array(extra)) => extra.iter().for_each(|part| collect(part, &own, out)),
                    Some(extra) => collect(extra, &own, out),
                    None => {}
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    match serde_json::from_str::<serde_json::Value>(component) {
        Ok(json @ (serde_json::Value::Object(_) | serde_json::Value::Array(_) | serde_json::Value::String(_))) => collect(&json, &Span::default(), &mut out),
        _ => out.push(Span { text: component.to_string(), ..Default::default() }),
    }
    out
}

/// A JSON chat component as text with legacy `§` codes: see [`spans_to_legacy`].
pub fn component_to_legacy(component: &str) -> String {
    spans_to_legacy(&component_spans(component))
}

fn span_json(span: &Span) -> serde_json::Value {
    let mut json = serde_json::json!({ "text": span.text });
    let map = json.as_object_mut().unwrap();
    if let Some(color) = &span.color {
        map.insert("color".into(), color.clone().into());
    }
    for (on, key) in
        [(span.bold, "bold"), (span.italic, "italic"), (span.underlined, "underlined"), (span.strikethrough, "strikethrough"), (span.obfuscated, "obfuscated")]
    {
        if on {
            map.insert(key.into(), true.into());
        }
    }
    if let Some(click) = &span.click {
        let (action, field, value) = match click {
            Click::RunCommand(v) => ("run_command", "command", v),
            Click::SuggestCommand(v) => ("suggest_command", "command", v),
            Click::OpenUrl(v) => ("open_url", "url", v),
            Click::CopyToClipboard(v) => ("copy_to_clipboard", "value", v),
        };
        map.insert("click_event".into(), serde_json::json!({ "action": action, field: value }));
    }
    if let Some(hover) = &span.hover {
        let value = serde_json::Value::Array(parse(hover).iter().map(span_json).collect());
        map.insert("hover_event".into(), serde_json::json!({ "action": "show_text", "value": value }));
    }
    json
}

/// The message as a JSON chat component, the form the game sends to clients.
pub fn to_json(message: &str) -> String {
    let spans: Vec<_> = parse(message).iter().map(span_json).collect();
    // An empty first part stops later parts inheriting the first one's style.
    serde_json::json!({ "text": "", "extra": spans }).to_string()
}

/// The message as a JSON chat component for an item's name or description. The game
/// shows those in italics unless told otherwise, so this tells it otherwise.
pub fn to_item_json(message: &str) -> String {
    let spans: Vec<_> = parse(message).iter().map(span_json).collect();
    serde_json::json!({ "text": "", "italic": false, "extra": spans }).to_string()
}

/// Finds what a player meant by a name they typed, among names that each lead somewhere:
/// the name itself, else the one that is the same but for case, colours, underscores and
/// spaces, else the only one it is the beginning of. Nothing if that is not clear.
pub fn best_match<'a>(typed: &str, names: impl Iterator<Item = (&'a str, &'a str)>) -> Option<&'a str> {
    let plain = |name: &str| to_plain(name).to_lowercase().replace('_', " ").split_whitespace().collect::<Vec<_>>().join(" ");
    let names: Vec<(&str, &str, String)> = names.map(|(name, leads_to)| (name, leads_to, plain(name))).collect();
    if let Some((_, leads_to, _)) = names.iter().find(|(name, ..)| *name == typed) {
        return Some(leads_to);
    }
    let typed = plain(typed);
    if typed.is_empty() {
        return None;
    }
    let only = |matches: &dyn Fn(&str) -> bool| {
        let mut found: Vec<&str> = names.iter().filter(|(.., name)| matches(name)).map(|(_, leads_to, _)| *leads_to).collect();
        found.dedup();
        (found.len(), found.first().copied())
    };
    match only(&|name| name == typed) {
        (0, _) => Some(only(&|name| name.starts_with(&typed))).filter(|(count, _)| *count == 1).and_then(|(_, found)| found),
        (1, found) => found,
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn lines_carry_open_tags_and_codes() {
        assert_eq!(lines("<aqua>Rank that\nbreaks blocks.</aqua>"), ["<aqua>Rank that", "<aqua>breaks blocks.</aqua>"]);
        assert_eq!(lines("<b><red>a</red>\nb</b>\nc"), ["<b><red>a</red>", "<b>b</b>", "c"]);
        assert_eq!(lines("&ared &lbold\nstill\n&rplain"), ["&ared &lbold", "&a&lstill", "&a&l&rplain"]);
        assert_eq!(lines("<click:run_command:'/is go'>go\nhome</click>"), ["<click:run_command:'/is go'>go", "<click:run_command:'/is go'>home</click>"]);
        assert_eq!(to_plain(&lines("<aqua>a\nb</aqua>")[1]), "b");
        assert_eq!(lines("<player> said\nhi"), ["<player> said", "hi"]);
    }

    use super::*;

    fn styled(text: &str, color: &str) -> Span {
        Span { text: text.into(), color: Some(color.into()), ..Default::default() }
    }

    #[test]
    fn tags_set_and_restore_styles() {
        assert_eq!(
            parse("<green>You are on block </green><aqua>[number] </aqua>done"),
            [styled("You are on block ", "green"), styled("[number] ", "aqua"), Span { text: "done".into(), ..Default::default() }]
        );
        let nested = parse("<red>a<bold>b</bold>c<blue>d</blue>e</red>");
        let look: Vec<_> = nested.iter().map(|s| (s.text.as_str(), s.color.as_deref(), s.bold)).collect();
        assert_eq!(
            look,
            [("a", Some("red"), false), ("b", Some("red"), true), ("c", Some("red"), false), ("d", Some("blue"), false), ("e", Some("red"), false)]
        );
        // Closing an outer tag closes what was opened inside it.
        assert_eq!(to_plain("<red><bold>x</red>y"), "xy");
        assert!(!parse("<red><bold>x</red>y")[1].bold);
    }

    #[test]
    fn hex_colours_aliases_and_reset() {
        assert_eq!(parse("<#55ff55>a")[0].color.as_deref(), Some("#55FF55"));
        assert_eq!(parse("<color:#123456>a")[0].color.as_deref(), Some("#123456"));
        assert_eq!(parse("<c:gold>a")[0].color.as_deref(), Some("gold"));
        assert_eq!(parse("<grey>a")[0].color.as_deref(), Some("gray"));
        let spans = parse("<b><i><u><st><obf>x<reset>y");
        assert!(spans[0].bold && spans[0].italic && spans[0].underlined && spans[0].strikethrough && spans[0].obfuscated);
        assert_eq!(spans[1], Span { text: "y".into(), ..Default::default() });
    }

    #[test]
    fn unknown_tags_and_escapes_stay_as_text() {
        assert_eq!(to_plain("use <player> here"), "use <player> here");
        assert_eq!(to_plain("<player> [range]"), "<player> [range]");
        assert_eq!(to_plain("a \\<red> b"), "a <red> b");
        assert_eq!(to_plain("1 < 2 and </nothing>"), "1 < 2 and </nothing>");
        assert_eq!(to_plain("line<newline>two<br>three"), "line\ntwo\nthree");
    }

    #[test]
    fn legacy_codes_still_work() {
        assert_eq!(
            parse("&aGood &lLuck&r!"),
            [styled("Good ", "green"), Span { bold: true, ..styled("Luck", "green") }, Span { text: "!".into(), ..Default::default() }]
        );
        assert_eq!(parse("§cred")[0], styled("red", "red"));
        assert_eq!(parse("&#55FF55hex")[0], styled("hex", "#55FF55"));
        // A legacy colour switches decorations off; an ampersand that is not a code is text.
        assert!(!parse("&l&abold?")[0].bold);
        assert_eq!(to_plain("fish & chips"), "fish & chips");
    }

    #[test]
    fn chat_components_become_legacy_text_and_come_back() {
        // Styles are inherited from the part a part is inside, and can be switched off.
        let sign = r##"{"text":"","color":"red","bold":1,"extra":[{"text":"Hi "},{"text":"there","color":"#12AB3F","bold":false,"italic":true},"!"]}"##;
        let legacy = component_to_legacy(sign);
        assert_eq!(legacy, "§c§lHi §r§x§1§2§A§B§3§F§othere§r§c§l!");
        // Both readers take it back, Bukkit's hex colours included.
        for spans in [parse(&legacy), legacy_spans(&legacy)] {
            let look: Vec<_> = spans.iter().map(|s| (s.text.as_str(), s.color.as_deref(), s.bold, s.italic)).collect();
            assert_eq!(look, [("Hi ", Some("red"), true, false), ("there", Some("#12AB3F"), false, true), ("!", Some("red"), true, false)]);
        }
        // Plain text stays as it is, whatever form it comes in.
        assert_eq!(component_to_legacy(r#"{"text":"Welcome"}"#), "Welcome");
        assert_eq!(component_to_legacy(r#""Welcome""#), "Welcome");
        assert_eq!(component_to_legacy("[Welcome]"), "[Welcome]");
        assert_eq!(component_to_legacy(r#"["a",{"text":"b","color":"gold"}]"#), "a§6b");
        // Only the code sign counts in text that is legacy alone.
        assert_eq!(legacy_spans("fish & <chips>")[0].text, "fish & <chips>");
        assert_eq!(legacy_to_json("§aHoe", Some(false)), r#"{"extra":[{"color":"green","text":"Hoe"}],"italic":false,"text":""}"#);
    }

    #[test]
    fn gradients_run_from_the_first_colour_to_the_last() {
        let spans = parse("<gradient:#000000:#FFFFFF>abc</gradient>d");
        let colors: Vec<_> = spans.iter().map(|s| s.color.as_deref()).collect();
        assert_eq!(colors, [Some("#000000"), Some("#808080"), Some("#FFFFFF"), None]);
    }

    #[test]
    fn click_and_hover_are_kept() {
        let spans = parse("<click:run_command:'/ob team accept'><hover:show_text:'<green>Click'>[Accept]</hover></click> x");
        assert_eq!(spans[0].click, Some(Click::RunCommand("/ob team accept".into())));
        assert_eq!(spans[0].hover.as_deref(), Some("<green>Click"));
        assert_eq!(spans[1].click, None);
        let json: serde_json::Value = serde_json::from_str(&to_json("<click:run_command:'/x'><hover:show_text:'tip'>go")).unwrap();
        assert_eq!(json["extra"][0]["click_event"]["command"], "/x");
        assert_eq!(json["extra"][0]["hover_event"]["value"][0]["text"], "tip");
    }

    #[test]
    fn converts_to_json_plain_and_legacy() {
        let message = "<red>Stop <bold>now</bold></red>!";
        assert_eq!(to_plain(message), "Stop now!");
        assert_eq!(to_legacy(message), "§cStop §r§c§lnow§r!");
        assert_eq!(to_legacy("<#FF5454>x"), "§cx");
        let json: serde_json::Value = serde_json::from_str(&to_json(message)).unwrap();
        assert_eq!(json["extra"][0], serde_json::json!({"text": "Stop ", "color": "red"}));
        assert_eq!(json["extra"][1], serde_json::json!({"text": "now", "color": "red", "bold": true}));
        assert_eq!(json["extra"][2], serde_json::json!({"text": "!"}));
    }
}
