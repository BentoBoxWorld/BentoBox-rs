use std::collections::HashMap;

/// A table of messages. Missing keys come back as the key itself, so they are easy to spot.
#[derive(Clone, Debug, Default)]
pub struct Locale {
    messages: HashMap<String, String>,
}

impl Locale {
    /// The built-in English messages.
    pub fn en_us() -> Self {
        Self::from_toml(include_str!("../locales/en-US.toml")).expect("built-in locale parses")
    }

    /// Parses a flat TOML table of `"key" = "message"`.
    pub fn from_toml(text: &str) -> Result<Self, toml::de::Error> {
        Ok(Self { messages: toml::from_str(text)? })
    }

    /// Adds or replaces messages from another locale.
    pub fn merge(&mut self, other: Locale) {
        self.messages.extend(other.messages);
    }

    /// The message for `key` with each `[name]` placeholder replaced.
    pub fn get(&self, key: &str, vars: &[(&str, &str)]) -> String {
        let mut msg = self.messages.get(key).cloned().unwrap_or_else(|| key.to_string());
        for (name, value) in vars {
            msg = msg.replace(&format!("[{name}]"), value);
        }
        msg
    }
}
