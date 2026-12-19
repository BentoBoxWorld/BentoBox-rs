//! Locales: Java BentoBox's YAML locale files, one per language.
//!
//! Message keys are the YAML path joined with dots (`general.errors.no-island`). Text is
//! MiniMessage (see [`crate::text`]). `[name]` placeholders are filled in by the caller;
//! `[prefix_xxx]` placeholders are filled from the same file's `prefixes` section, as in
//! Java BentoBox.

use std::collections::HashMap;
use std::path::Path;

use serde_yaml_ng::Value;

/// The language used when a player's own is not available.
pub const DEFAULT_LANGUAGE: &str = "en-US";

/// One language's messages.
#[derive(Clone, Debug, Default)]
pub struct Locale {
    messages: HashMap<String, String>,
}

impl Locale {
    /// Parses a YAML locale file.
    pub fn from_yaml(text: &str) -> Result<Self, String> {
        fn flatten(prefix: &str, value: &Value, out: &mut HashMap<String, String>) {
            match value {
                Value::Mapping(map) => {
                    for (key, value) in map {
                        let key = match key {
                            Value::String(s) => s.clone(),
                            Value::Number(n) => n.to_string(),
                            Value::Bool(b) => b.to_string(),
                            _ => continue,
                        };
                        let path = if prefix.is_empty() { key } else { format!("{prefix}.{key}") };
                        flatten(&path, value, out);
                    }
                }
                Value::String(s) => {
                    out.insert(prefix.to_string(), s.clone());
                }
                Value::Number(n) => {
                    out.insert(prefix.to_string(), n.to_string());
                }
                // Lists (author names and the like) are not messages.
                _ => {}
            }
        }
        let value: Value = serde_yaml_ng::from_str(text).map_err(|e| e.to_string())?;
        let mut messages = HashMap::new();
        flatten("", &value, &mut messages);
        Ok(Self { messages })
    }

    /// Adds or replaces messages from another locale.
    pub fn merge(&mut self, other: Locale) {
        self.messages.extend(other.messages);
    }

    fn raw(&self, key: &str) -> Option<&str> {
        self.messages.get(key).map(String::as_str)
    }
}

/// The messages in use, which can be replaced while the server runs.
#[derive(Debug, Default)]
pub struct LiveLocales(std::sync::RwLock<Locales>);

impl LiveLocales {
    pub fn new(locales: Locales) -> Self {
        Self(std::sync::RwLock::new(locales))
    }

    /// Puts newly read messages in place of the old ones.
    pub fn replace(&self, locales: Locales) {
        *self.0.write().unwrap() = locales;
    }

    /// See [`Locales::get`].
    pub fn get(&self, language: &str, key: &str, vars: &[(&str, &str)]) -> String {
        self.0.read().unwrap().get(language, key, vars)
    }

    /// See [`Locales::has`].
    pub fn has(&self, key: &str) -> bool {
        self.0.read().unwrap().has(key)
    }

    pub fn languages(&self) -> Vec<String> {
        self.0.read().unwrap().languages().into_iter().map(str::to_string).collect()
    }
}

/// Every language's messages.
#[derive(Clone, Debug, Default)]
pub struct Locales {
    /// By file name without `.yml`, e.g. `en-US`, `fr`, `pt-BR`.
    languages: HashMap<String, Locale>,
}

impl Locales {
    /// Adds a language file's messages on top of any already loaded for that language.
    pub fn add(&mut self, language: &str, yaml: &str) -> Result<(), String> {
        let locale = Locale::from_yaml(yaml).map_err(|e| format!("locale {language}: {e}"))?;
        self.languages.entry(language.to_string()).or_default().merge(locale);
        Ok(())
    }

    /// Adds every `.yml` file in a folder, named by language. A missing folder adds nothing.
    pub fn add_dir(&mut self, dir: &Path) -> Result<(), String> {
        let Ok(entries) = std::fs::read_dir(dir) else { return Ok(()) };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "yml")
                && let (Some(language), Ok(text)) = (path.file_stem().and_then(std::ffi::OsStr::to_str), std::fs::read_to_string(&path))
            {
                self.add(language, &text)?;
            }
        }
        Ok(())
    }

    pub fn languages(&self) -> Vec<&str> {
        let mut all: Vec<&str> = self.languages.keys().map(String::as_str).collect();
        all.sort_unstable();
        all
    }

    /// The loaded language that best fits a client language such as `fr_fr` or `pt_br`:
    /// the same language and region, else the language alone, else any region of it.
    pub fn resolve(&self, client: &str) -> &str {
        let wanted = client.replace('_', "-").to_ascii_lowercase();
        let language = wanted.split('-').next().unwrap_or_default().to_string();
        let find = |test: &dyn Fn(&str) -> bool| self.languages.keys().find(|name| test(&name.to_ascii_lowercase())).map(String::as_str);
        find(&|name| name == wanted)
            .or_else(|| find(&|name| name == language))
            .or_else(|| {
                let mut regions: Vec<&str> = self.languages.keys().map(String::as_str).collect();
                regions.sort_unstable();
                regions.into_iter().find(|name| name.to_ascii_lowercase().starts_with(&format!("{language}-")))
            })
            .unwrap_or(DEFAULT_LANGUAGE)
    }

    fn raw(&self, language: &str, key: &str) -> Option<&str> {
        let own = self.languages.get(self.resolve(language)).and_then(|l| l.raw(key));
        own.or_else(|| self.languages.get(DEFAULT_LANGUAGE).and_then(|l| l.raw(key)))
    }

    /// True if the key has a message in the default language.
    pub fn has(&self, key: &str) -> bool {
        self.raw(DEFAULT_LANGUAGE, key).is_some()
    }

    /// The message for `key` in `language`, with `[name]` and `[prefix_xxx]` placeholders
    /// filled in. Falls back to the default language, then to the key itself, which makes
    /// a missing message easy to spot.
    pub fn get(&self, language: &str, key: &str, vars: &[(&str, &str)]) -> String {
        let Some(message) = self.raw(language, key) else { return key.to_string() };
        let mut message = message.to_string();
        for (name, value) in vars {
            message = message.replace(&format!("[{name}]"), value);
        }
        while let Some(start) = message.find("[prefix_") {
            let Some(len) = message[start..].find(']') else { break };
            let name = &message[start + "[prefix_".len()..start + len];
            let value = self.raw(language, &format!("prefixes.{name}")).unwrap_or(name).to_string();
            message.replace_range(start..=start + len, &value);
        }
        message
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn locales() -> Locales {
        let mut l = Locales::default();
        l.add(
            "en-US",
            "prefixes:\n  island: island\n  Island: Island\ngeneral:\n  hi: '<green>Hi [name] on your [prefix_island]</green>'\n  only-english: English\n",
        )
        .unwrap();
        l.add("fr", "prefixes:\n  island: île\ngeneral:\n  hi: '<green>Salut [name] sur ton [prefix_island]</green>'\n").unwrap();
        l.add("pt-BR", "general:\n  hi: Oi\n").unwrap();
        l.add("pt", "general:\n  hi: Olá\n").unwrap();
        l.add("zh-CN", "general:\n  hi: 你好\n").unwrap();
        l
    }

    #[test]
    fn client_languages_map_to_the_nearest_file() {
        let l = locales();
        assert_eq!(l.resolve("fr_fr"), "fr");
        assert_eq!(l.resolve("fr_ca"), "fr");
        assert_eq!(l.resolve("pt_br"), "pt-BR");
        assert_eq!(l.resolve("pt_pt"), "pt");
        assert_eq!(l.resolve("zh_cn"), "zh-CN");
        assert_eq!(l.resolve("zh_tw"), "zh-CN", "another region of the language beats English");
        assert_eq!(l.resolve("en_gb"), "en-US");
        assert_eq!(l.resolve("tlh_aa"), "en-US");
    }

    #[test]
    fn messages_fill_placeholders_and_fall_back_to_english() {
        let l = locales();
        assert_eq!(l.get("fr_fr", "general.hi", &[("name", "Bob")]), "<green>Salut Bob sur ton île</green>");
        assert_eq!(l.get("en_us", "general.hi", &[("name", "Bob")]), "<green>Hi Bob on your island</green>");
        assert_eq!(l.get("fr_fr", "general.only-english", &[]), "English");
        assert_eq!(l.get("fr_fr", "general.missing", &[]), "general.missing");
        // A later file for the same language adds to it and overrides it.
        let mut l = l;
        l.add("fr", "general:\n  only-english: Français\n").unwrap();
        assert_eq!(l.get("fr_fr", "general.only-english", &[]), "Français");
        assert!(l.get("fr_fr", "general.hi", &[]).starts_with("<green>Salut"));
    }
}
