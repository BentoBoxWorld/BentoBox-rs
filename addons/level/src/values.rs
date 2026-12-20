//! `blockconfig.yml`: what each block is worth, how many of it count, and which blocks the
//! panels leave out. A world can have values of its own.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde_yaml_ng::Value;

/// What a block that the file does not list is written into it with, as in Java.
const MISSING_VALUE: i64 = 1;

/// The settings in `blockconfig.yml`, by block name without `minecraft:`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BlockValues {
    pub values: HashMap<String, i64>,
    /// The most of a block that counts.
    pub limits: HashMap<String, u64>,
    /// The values that hold in one world only, by world name.
    pub worlds: HashMap<String, HashMap<String, i64>>,
    /// Blocks the panels do not show.
    pub hidden: HashSet<String>,
    /// Every block the server has, in order of name. Empty if that is not known.
    pub known: Vec<String>,
}

/// The blocks found in one world of an island.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Counted {
    pub world: String,
    /// How many of each block there are, those at or below sea level left out.
    pub regular: BTreeMap<String, u64>,
    /// How many of each are at or below sea level.
    pub underwater: BTreeMap<String, u64>,
}

/// For each block, how many of it count towards the level and the points they give.
pub type Points = BTreeMap<String, (u64, i64)>;

/// What the blocks of an island come to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tally {
    pub regular: Points,
    pub underwater: Points,
}

/// The points of one part of a [`Tally`].
pub fn total(points: &Points) -> i64 {
    points.values().fold(0, |sum, (_, points)| sum.saturating_add(*points))
}

fn bare(name: &str) -> &str {
    name.trim_start_matches("minecraft:")
}

fn name(key: &Value) -> Option<String> {
    key.as_str().map(|key| bare(&key.trim().to_ascii_lowercase()).to_string())
}

/// The whole numbers of a section, by block name.
fn numbers(section: Option<&Value>) -> HashMap<String, i64> {
    let Some(Value::Mapping(section)) = section else { return HashMap::new() };
    section.iter().filter_map(|(key, value)| Some((name(key)?, value.as_i64()?))).collect()
}

/// True for the value of one mob's spawner, such as `zombie_spawner`. Spawners are counted
/// as what they are, whatever mob they make.
fn is_mob_spawner(block: &str) -> bool {
    block.ends_with("_spawner") && block != "trial_spawner"
}

impl BlockValues {
    pub fn parse(yaml: &str) -> Result<Self, String> {
        let root: Value = serde_yaml_ng::from_str(yaml).map_err(|e| format!("blockconfig.yml: {e}"))?;
        let mut worlds = HashMap::new();
        if let Some(Value::Mapping(sections)) = root.get("worlds") {
            for (world, blocks) in sections {
                if let Some(world) = world.as_str() {
                    worlds.insert(world.to_string(), numbers(Some(blocks)));
                }
            }
        }
        Ok(Self {
            values: numbers(root.get("blocks")),
            limits: numbers(root.get("limits")).into_iter().filter_map(|(block, limit)| Some((block, u64::try_from(limit).ok()?))).collect(),
            worlds,
            hidden: root.get("hidden-blocks").and_then(Value::as_sequence).into_iter().flatten().filter_map(name).collect(),
            known: Vec::new(),
        })
    }

    /// Gives each of the server's `blocks` that has no value one of 1, as Java does, so
    /// that the blocks of a newer Minecraft are not worthless. Returns `yaml` with them
    /// added to its `blocks:` section, if there were any and it can be done without
    /// touching anything else in the file.
    pub fn add_missing(&mut self, blocks: &[String], yaml: &str) -> Option<String> {
        self.known = blocks.to_vec();
        self.known.sort_unstable();
        let missing: Vec<&String> = self.known.iter().filter(|block| !self.values.contains_key(*block)).collect();
        if missing.is_empty() {
            return None;
        }
        let mut lines: Vec<String> = yaml.lines().map(str::to_string).collect();
        let start = lines.iter().position(|line| line.trim_end() == "blocks:");
        let written = start.map(|start| {
            // The section ends with its last indented entry.
            let next =
                lines[start + 1..].iter().position(|line| !line.is_empty() && !line.starts_with([' ', '\t', '#'])).map_or(lines.len(), |at| start + 1 + at);
            let is_entry = |line: &String| line.starts_with([' ', '\t']) && !line.trim_start().starts_with('#') && !line.trim().is_empty();
            let last = lines[start..next].iter().rposition(is_entry).map_or(start, |at| start + at);
            let indent: String = if last == start { "  ".into() } else { lines[last].chars().take_while(|c| c.is_whitespace()).collect() };
            let mut added = vec![format!("{indent}# Blocks of this server that were not listed:")];
            added.extend(missing.iter().map(|block| format!("{indent}{block}: {MISSING_VALUE}")));
            lines.splice(last + 1..last + 1, added);
            lines.join("\n") + "\n"
        });
        let missing: Vec<String> = missing.into_iter().cloned().collect();
        self.values.extend(missing.into_iter().map(|block| (block, MISSING_VALUE)));
        written.filter(|yaml| Self::parse(yaml).is_ok_and(|parsed| Self { known: self.known.clone(), ..parsed } == *self))
    }

    /// What a block is worth in a world of the game mode whose overworld is `main`: the
    /// world's own value, or else the overworld's, or else the one for all worlds. `None`
    /// if it has none.
    pub fn value_in(&self, world: &str, main: &str, block: &str) -> Option<i64> {
        let block = bare(block);
        let own = |world: &str| self.worlds.get(world).and_then(|values| values.get(block));
        own(world).or_else(|| own(main)).or_else(|| self.values.get(block)).copied()
    }

    /// The most of a block that counts, if there is a limit.
    pub fn limit(&self, block: &str) -> Option<u64> {
        self.limits.get(bare(block)).copied()
    }

    /// What the blocks found in an island's worlds come to. A block's limit is for all the
    /// worlds together, and is used up by the ones under the sea first.
    pub fn tally(&self, main: &str, found: &[Counted]) -> Tally {
        let mut left = self.limits.clone();
        let mut add = |points: &mut Points, world: &str, counts: &BTreeMap<String, u64>| {
            for (block, count) in counts {
                let block = bare(block);
                let counted = match left.get_mut(block) {
                    Some(left) => {
                        let counted = (*count).min(*left);
                        *left -= counted;
                        counted
                    }
                    None => *count,
                };
                let value = self.value_in(world, main, block).unwrap_or(0);
                let entry = points.entry(block.to_string()).or_default();
                entry.0 += counted;
                entry.1 = entry.1.saturating_add(value.saturating_mul(i64::try_from(counted).unwrap_or(i64::MAX)));
            }
        };
        let mut tally = Tally::default();
        for part in found {
            add(&mut tally.underwater, &part.world, &part.underwater);
        }
        for part in found {
            add(&mut tally.regular, &part.world, &part.regular);
        }
        tally
    }

    /// Whether the panels leave a block out.
    pub fn is_hidden(&self, block: &str) -> bool {
        self.hidden.contains(bare(block))
    }

    /// The blocks the value panel lists: those with a value that the server has.
    pub fn listed(&self) -> impl Iterator<Item = &str> {
        let exists = |block: &str| self.known.is_empty() || self.known.binary_search_by(|known| known.as_str().cmp(block)).is_ok();
        self.values.keys().map(String::as_str).filter(move |block| !is_mob_spawner(block) && !self.is_hidden(block) && exists(block))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const YAML: &str = "limits:\n  dirt: 10\nhidden-blocks:\n- BEDROCK\nblocks:\n  # Soil\n  dirt: 2\n  STONE: 3\n  zombie_spawner: 5\n\n# By world\nworlds:\n  cave:\n    stone: 0\n  cave_nether:\n    dirt: 7\n";

    fn found(world: &str, block: &str, regular: u64, underwater: u64) -> Counted {
        Counted { world: world.into(), regular: [(block.to_string(), regular)].into(), underwater: [(block.to_string(), underwater)].into() }
    }

    #[test]
    fn a_world_can_have_values_of_its_own() {
        let values = BlockValues::parse(YAML).unwrap();
        // The nether goes by the overworld's values where it has none of its own.
        assert_eq!(values.value_in("cave", "cave", "minecraft:stone"), Some(0));
        assert_eq!(values.value_in("cave_nether", "cave", "stone"), Some(0));
        assert_eq!(values.value_in("cave_nether", "cave", "dirt"), Some(7));
        assert_eq!(values.value_in("cave", "cave", "dirt"), Some(2));
        assert_eq!(values.value_in("sky", "sky", "stone"), Some(3));
        assert_eq!(values.value_in("sky", "sky", "stick"), None);
    }

    #[test]
    fn a_limit_is_for_all_worlds_and_goes_to_the_sea_first() {
        let values = BlockValues::parse(YAML).unwrap();
        let tally = values.tally("cave", &[found("cave", "dirt", 5, 1), found("cave_nether", "dirt", 8, 2)]);
        // 1 of 2 points and 2 of 7 under the sea; then 5 of 2 points, and 2 of 7 are left.
        assert_eq!(tally.underwater["dirt"], (3, 16));
        assert_eq!(tally.regular["dirt"], (7, 24));
        assert_eq!((total(&tally.underwater), total(&tally.regular)), (16, 24));
    }

    #[test]
    fn blocks_the_file_misses_are_added_with_a_value_of_one() {
        let mut values = BlockValues::parse(YAML).unwrap();
        let blocks = ["stone", "dirt", "cinnabar", "bedrock"].map(String::from);
        let yaml = values.add_missing(&blocks, YAML).unwrap();
        assert_eq!(values.value_in("sky", "sky", "cinnabar"), Some(1));
        assert!(yaml.contains("  zombie_spawner: 5\n  # Blocks of this server that were not listed:\n  bedrock: 1\n  cinnabar: 1\n\n# By world\n"), "{yaml}");
        // Nothing to add the second time.
        let mut again = BlockValues::parse(&yaml).unwrap();
        assert_eq!(again.add_missing(&blocks, &yaml), None);
        assert_eq!(again, values);
        let mut listed: Vec<&str> = values.listed().collect();
        listed.sort_unstable();
        assert_eq!(listed, ["cinnabar", "dirt", "stone"], "not what is hidden, nor one mob's spawner");
    }

    #[test]
    fn a_file_that_cannot_be_added_to_is_left_alone() {
        let yaml = "blocks: {dirt: 2}\n";
        let mut values = BlockValues::parse(yaml).unwrap();
        assert_eq!(values.add_missing(&["stone".into()], yaml), None);
        assert_eq!(values.value_in("sky", "sky", "stone"), Some(1));
    }
}
