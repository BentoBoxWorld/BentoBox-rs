//! Config files: TOML read on top of the defaults, and written with a comment over each
//! setting. The comments are the doc comments of the config struct's fields, through
//! `#[derive(ConfigComments)]`: Java BentoBox's `@ConfigComment`.

use std::marker::PhantomData;
use std::path::Path;

use serde::Serialize;
use serde::de::DeserializeOwned;

pub use bentobox_config_derive::ConfigComments;

/// A config struct that knows the comment of each of its settings.
pub trait ConfigComments {
    /// Adds `(setting, comment)` for each setting that has one. A setting is named by its
    /// place in the file, `world.sea-height`; `prefix` is what goes before the struct's own.
    fn comments(prefix: &str, out: &mut Vec<(String, String)>);
}

/// Lets the derive ask any field's type for its comments: a type that has none, such as
/// a number, answers with nothing. (The reference to a `Probe` of a type with comments is
/// found first; the `Probe` itself is the fallback.)
pub struct Probe<T>(PhantomData<T>);

impl<T> Probe<T> {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Probe(PhantomData)
    }
}

pub trait Nested {
    fn nested(&self, prefix: &str, out: &mut Vec<(String, String)>);
}

impl<T: ConfigComments> Nested for &Probe<T> {
    fn nested(&self, prefix: &str, out: &mut Vec<(String, String)>) {
        T::comments(prefix, out);
    }
}

pub trait NoComments {
    fn nested(&self, _prefix: &str, _out: &mut Vec<(String, String)>) {}
}

impl<T> NoComments for Probe<T> {}

fn overlay(base: &mut toml::Value, over: toml::Value) {
    match (base, over) {
        (toml::Value::Table(base), toml::Value::Table(over)) => {
            for (key, value) in over {
                match base.get_mut(&key) {
                    Some(slot) => overlay(slot, value),
                    None => {
                        base.insert(key, value);
                    }
                }
            }
        }
        (slot, value) => *slot = value,
    }
}

/// Parses TOML config text on top of `T::default()`, so a file may leave settings out.
pub fn parse_config<T: Serialize + DeserializeOwned + Default>(text: &str) -> Result<T, String> {
    let mut merged = toml::Value::try_from(T::default()).map_err(|e| e.to_string())?;
    overlay(&mut merged, toml::from_str(text).map_err(|e| e.to_string())?);
    merged.try_into().map_err(|e| e.to_string())
}

fn as_comment(comment: &str) -> String {
    comment.lines().map(|line| if line.trim().is_empty() { "#\n".to_string() } else { format!("# {}\n", line.trim_end()) }).collect()
}

/// The config as the text of its file: every setting, each under its comment.
pub fn to_commented_toml<T: Serialize + ConfigComments>(config: &T) -> Result<String, String> {
    let plain = toml::to_string_pretty(config).map_err(|e| e.to_string())?;
    let mut document: toml_edit::DocumentMut = plain.parse().map_err(|e: toml_edit::TomlError| e.to_string())?;
    let mut comments = Vec::new();
    T::comments("", &mut comments);
    for (setting, comment) in comments {
        let mut keys: Vec<&str> = setting.split('.').collect();
        let Some(last) = keys.pop() else { continue };
        let mut table = Some(document.as_table_mut());
        for key in keys {
            table = table.and_then(|table| table.get_mut(key)).and_then(toml_edit::Item::as_table_mut);
        }
        let Some(table) = table else { continue };
        let comment = as_comment(&comment);
        match table.get_mut(last) {
            // A table's comment goes over its `[header]`, after a blank line.
            Some(toml_edit::Item::Table(inner)) => inner.decor_mut().set_prefix(format!("\n{comment}")),
            Some(_) => {
                if let Some(mut key) = table.key_mut(last) {
                    key.leaf_decor_mut().set_prefix(comment);
                }
            }
            None => {}
        }
    }
    Ok(document.to_string().trim_start().to_string())
}

/// Loads a TOML config file, and writes it back with every setting and its comment: a
/// file that does not exist yet gets the defaults, and one from an older version gains
/// the settings and comments it lacks, as Java BentoBox's configs do. What the admin set
/// is kept; comments of their own are not.
pub fn load_config<T: Serialize + DeserializeOwned + Default + ConfigComments>(path: &Path) -> Result<T, String> {
    let in_file = |e: String| format!("{}: {e}", path.display());
    let (config, old) = match std::fs::read_to_string(path) {
        Ok(text) => (parse_config::<T>(&text).map_err(in_file)?, Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (T::default(), None),
        Err(e) => return Err(in_file(e.to_string())),
    };
    let text = to_commented_toml(&config).map_err(in_file)?;
    if old.as_deref() != Some(text.as_str()) {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| in_file(e.to_string()))?;
        }
        std::fs::write(path, text).map_err(|e| in_file(e.to_string()))?;
    }
    Ok(config)
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::*;

    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ConfigComments)]
    #[serde(default, rename_all = "kebab-case")]
    struct Inner {
        /// How deep.
        sea_height: i32,
        names: Vec<String>,
    }

    impl Default for Inner {
        fn default() -> Self {
            Self { sea_height: 64, names: vec!["a".into()] }
        }
    }

    #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ConfigComments)]
    #[serde(default, rename_all = "kebab-case")]
    struct Outer {
        /// Shown to players.
        ///
        /// Second paragraph: with "quotes".
        friendly_name: String,
        plain: bool,
        /// The world.
        world: Inner,
        map: std::collections::BTreeMap<String, bool>,
    }

    #[test]
    fn settings_are_written_under_their_doc_comments_and_read_back() {
        let text = to_commented_toml(&Outer::default()).unwrap();
        let expected = "# Shown to players.\n#\n# Second paragraph: with \"quotes\".\nfriendly-name = \"\"\nplain = false\n\n# The world.\n[world]\n# How deep.\nsea-height = 64\nnames = [\"a\"]\n\n[map]\n";
        assert_eq!(text, expected);
        assert_eq!(parse_config::<Outer>(&text).unwrap(), Outer::default());
    }

    #[test]
    fn an_old_file_gains_comments_and_new_settings_and_keeps_what_was_set() {
        let dir = std::env::temp_dir().join(format!("bentobox-config-{}", std::process::id()));
        let path = dir.join("config.toml");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, "plain = true\n[world]\nsea-height = 30\n").unwrap();
        let config: Outer = load_config(&path).unwrap();
        assert!(config.plain && config.world.sea_height == 30);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("# How deep.\nsea-height = 30\n") && text.contains("plain = true") && text.contains("names = ["), "{text}");
        // Loading again changes nothing.
        let again: Outer = load_config(&path).unwrap();
        assert_eq!((again, std::fs::read_to_string(&path).unwrap()), (config, text));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
