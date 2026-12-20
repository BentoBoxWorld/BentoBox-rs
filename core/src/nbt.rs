//! Data in the game's saved form (NBT), kept exactly: as what it is, not as plain JSON,
//! which knows fewer kinds of number. For things the plugin stores without looking inside,
//! such as a player's items.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// One value. Fractions are written as text, which keeps every digit (and `NaN`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Nbt {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(#[serde(with = "as_text")] f32),
    Double(#[serde(with = "as_text")] f64),
    Text(String),
    List(Vec<Nbt>),
    Compound(BTreeMap<String, Nbt>),
    Bytes(Vec<i8>),
    Ints(Vec<i32>),
    Longs(Vec<i64>),
}

impl Nbt {
    /// The text under a key of a compound, e.g. an item's `id`.
    pub fn text(&self, key: &str) -> Option<&str> {
        match self {
            Nbt::Compound(entries) => match entries.get(key)? {
                Nbt::Text(text) => Some(text),
                _ => None,
            },
            _ => None,
        }
    }
}

mod as_text {
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub fn serialize<T: std::fmt::Display, S: Serializer>(value: &T, to: S) -> Result<S::Ok, S::Error> {
        to.collect_str(value)
    }

    pub fn deserialize<'de, T: std::str::FromStr, D: Deserializer<'de>>(from: D) -> Result<T, D::Error> {
        String::deserialize(from)?.parse().map_err(|_| D::Error::custom("not a number"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_of_value_comes_back_exactly() {
        let all = vec![
            Nbt::Byte(-1),
            Nbt::Short(i16::MIN),
            Nbt::Int(i32::MAX),
            Nbt::Long(i64::MIN + 1),
            Nbt::Float(0.1),
            Nbt::Float(f32::INFINITY),
            Nbt::Double(1.0 / 3.0),
            Nbt::Text("§a\"quotes\"\n".into()),
            Nbt::Bytes(vec![-128, 127]),
            Nbt::Ints(vec![1]),
            Nbt::Longs(vec![i64::MAX]),
            Nbt::List(Vec::new()),
        ];
        let value = Nbt::Compound(BTreeMap::from([("id".to_string(), Nbt::Text("minecraft:stone".into())), ("all".to_string(), Nbt::List(all))]));
        let json = serde_json::to_string(&value).unwrap();
        assert_eq!(serde_json::from_str::<Nbt>(&json).unwrap(), value);
        assert_eq!(value.text("id"), Some("minecraft:stone"));
    }
}
