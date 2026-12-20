/// A block as written in commands and data files, `name[key=value,...]{nbt}`, taken apart.
/// The name is lower case and has a namespace. `nbt` is the text in braces, if any.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BlockSpec {
    pub name: String,
    pub properties: Vec<(String, String)>,
    pub nbt: Option<String>,
}

impl BlockSpec {
    /// Reads `minecraft:bee_nest[honey_level=0,facing=north]{...}`, `STONE` and the like.
    pub fn parse(data: &str) -> Self {
        let data = data.trim();
        let (rest, nbt) = match data.find('{') {
            Some(at) => (&data[..at], Some(data[at..].to_string())),
            None => (data, None),
        };
        let (name, properties) = match rest.split_once('[') {
            Some((name, list)) => (name, list.trim_end().trim_end_matches(']')),
            None => (rest, ""),
        };
        let name = name.trim().to_ascii_lowercase();
        let pair = |p: &str| p.split_once('=').map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_ascii_lowercase()));
        Self { name: if name.contains(':') { name } else { format!("minecraft:{name}") }, properties: properties.split(',').filter_map(pair).collect(), nbt }
    }

    /// The block without its NBT, as [`WorldAccess::set_block`](crate::WorldAccess::set_block) takes it.
    pub fn id(&self) -> String {
        if self.properties.is_empty() {
            return self.name.clone();
        }
        let properties: Vec<String> = self.properties.iter().map(|(k, v)| format!("{k}={v}")).collect();
        format!("{}[{}]", self.name, properties.join(","))
    }
}

use serde::{Deserialize, Serialize};

/// The kind of world: a game mode can have one of each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Environment {
    Normal,
    Nether,
    TheEnd,
}

impl Environment {
    pub const ALL: [Environment; 3] = [Environment::Normal, Environment::Nether, Environment::TheEnd];

    /// Bukkit's name for it, which Java BentoBox's files use.
    pub fn id(self) -> &'static str {
        match self {
            Environment::Normal => "NORMAL",
            Environment::Nether => "NETHER",
            Environment::TheEnd => "THE_END",
        }
    }
}

/// A block position in a world.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BlockPos {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl BlockPos {
    pub const fn new(x: i32, y: i32, z: i32) -> Self {
        Self { x, y, z }
    }
}

/// A player's UUID in its usual hyphenated text form.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PlayerId(pub String);

impl std::fmt::Display for PlayerId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
