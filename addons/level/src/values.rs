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

/// The name on a line of YAML that starts an entry, as [`name`] would read it.
fn entry(line: &str) -> Option<String> {
    let line = line.trim();
    let end = line.match_indices(':').map(|(at, _)| at).find(|at| line[at + 1..].is_empty() || line[at + 1..].starts_with([' ', '\t']))?;
    (!line.starts_with(['#', '-'])).then(|| line[..end].trim_matches(['"', '\'']).to_string())
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// Where the section `name` is among `lines[within]`, and the places of its own entries.
fn section(lines: &[String], within: std::ops::Range<usize>, name: &str) -> Option<(usize, Vec<usize>)> {
    let is_text = |at: &usize| !lines[*at].trim().is_empty() && !lines[*at].trim_start().starts_with('#');
    let level = within.clone().find(is_text).map(|at| indent(&lines[at]))?;
    let start = within.clone().filter(is_text).find(|at| indent(&lines[*at]) == level && entry(&lines[*at]).as_deref() == Some(name))?;
    let inside: Vec<usize> = (start + 1..within.end).filter(is_text).take_while(|at| indent(&lines[*at]) > level).collect();
    let depth = inside.first().map_or(0, |at| indent(&lines[*at]));
    Some((start, inside.into_iter().filter(|at| indent(&lines[*at]) == depth).collect()))
}

/// Where the section of one world is, and the places of its entries.
fn world_section(lines: &[String], world: &str) -> Option<(usize, Vec<usize>)> {
    let (_, worlds) = section(lines, 0..lines.len(), "worlds")?;
    let first = *worlds.first()?;
    let end = (first..lines.len()).find(|at| indent(&lines[*at]) == 0 && entry(&lines[*at]).is_some()).unwrap_or(lines.len());
    section(lines, first..end, world)
}

fn is_block(line: &str, block: &str) -> bool {
    entry(line).is_some_and(|key| bare(&key.to_ascii_lowercase()) == block)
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

    /// The worlds that have a value of their own for a block, in order of name.
    pub fn worlds_with(&self, block: &str) -> Vec<&str> {
        let mut worlds: Vec<&str> = self.worlds.iter().filter(|(_, values)| values.contains_key(block)).map(|(world, _)| world.as_str()).collect();
        worlds.sort_unstable();
        worlds
    }

    /// Sets what a block is worth: in one world, or in all of them, which takes it out of
    /// the sections of single worlds. Returns the file's text with that changed and
    /// everything else in it as it was, or `None` if the text is laid out in a way this
    /// cannot change. Then nothing is set.
    pub fn set(&mut self, block: &str, value: i64, world: Option<&str>, yaml: &str) -> Option<String> {
        let mut wanted = self.clone();
        let mut lines: Vec<String> = yaml.lines().map(str::to_string).collect();
        if let Some(world) = world {
            wanted.worlds.entry(world.to_string()).or_default().insert(block.to_string(), value);
        } else {
            wanted.values.insert(block.to_string(), value);
            for world in self.worlds_with(block) {
                let (start, entries) = world_section(&lines, world)?;
                let (gone, left): (Vec<usize>, Vec<usize>) = entries.into_iter().partition(|at| is_block(&lines[*at], block));
                for at in gone.into_iter().rev() {
                    lines.remove(at);
                }
                let values = wanted.worlds.get_mut(world)?;
                values.remove(block);
                // A section with nothing left in it goes too.
                if left.is_empty() {
                    lines.remove(start);
                    wanted.worlds.remove(world);
                }
            }
        }
        let found = match world {
            None => section(&lines, 0..lines.len(), "blocks"),
            Some(world) => world_section(&lines, world),
        };
        let (start, entries) = match (found, world) {
            (Some(found), _) => found,
            (None, None) => {
                lines.push("blocks:".into());
                (lines.len() - 1, Vec::new())
            }
            (None, Some(world)) => {
                let (at, worlds) = section(&lines, 0..lines.len(), "worlds").unwrap_or_else(|| {
                    lines.push("worlds:".into());
                    (lines.len() - 1, Vec::new())
                });
                let depth = worlds.first().map_or(2, |at| indent(&lines[*at]));
                lines.insert(at + 1, format!("{}{world}:", " ".repeat(depth)));
                (at + 1, Vec::new())
            }
        };
        let depth = entries.first().map_or(indent(&lines[start]) + 2, |at| indent(&lines[*at]));
        let same: Vec<usize> = entries.iter().copied().filter(|at| is_block(&lines[*at], block)).collect();
        let written = format!("{}{block}: {value}", " ".repeat(depth));
        match same.split_first() {
            None => lines.insert(entries.last().unwrap_or(&start) + 1, written),
            Some((first, others)) => {
                let note = lines[*first].find(" #").map(|at| lines[*first][at..].to_string()).unwrap_or_default();
                lines[*first] = written + &note;
                for at in others.iter().rev() {
                    lines.remove(*at);
                }
            }
        }
        let yaml = lines.join("\n") + "\n";
        let parsed = Self { known: self.known.clone(), ..Self::parse(&yaml).ok()? };
        (parsed == wanted).then(|| {
            *self = wanted;
            yaml
        })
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
    fn setting_a_value_changes_its_line_and_no_other() {
        let set = |yaml: &str, block: &str, value: i64, world: Option<&str>| BlockValues::parse(yaml).unwrap().set(block, value, world, yaml);
        // In place, whatever the spelling, with its section's other lines as they were.
        let yaml = YAML.replace("dirt: 2", "dirt: 2 # cheap");
        assert_eq!(set(&yaml, "sand", 9, None).unwrap(), yaml.replace("zombie_spawner: 5\n", "zombie_spawner: 5\n  sand: 9\n"));
        // For all worlds: the worlds' own values go, and a section that leaves empty.
        assert_eq!(set(&yaml, "dirt", 4, None).unwrap(), yaml.replace("dirt: 2 #", "dirt: 4 #").replace("  cave_nether:\n    dirt: 7\n", ""));
        assert_eq!(set(&yaml, "stone", -1, None).unwrap(), yaml.replace("STONE: 3", "stone: -1").replace("  cave:\n    stone: 0\n", ""));
        // For one world.
        assert_eq!(set(&yaml, "dirt", 8, Some("cave_nether")).unwrap(), yaml.replace("dirt: 7", "dirt: 8"));
        assert_eq!(set(&yaml, "dirt", 8, Some("cave")).unwrap(), yaml.replace("stone: 0\n", "stone: 0\n    dirt: 8\n"));
        assert_eq!(set(&yaml, "dirt", 8, Some("sky")).unwrap(), yaml.replace("worlds:\n", "worlds:\n  sky:\n    dirt: 8\n"));
        assert_eq!(set("blocks:\n  dirt: 2\n", "dirt", 8, Some("sky")).unwrap(), "blocks:\n  dirt: 2\nworlds:\n  sky:\n    dirt: 8\n");
        // What cannot be changed line by line is left alone.
        let mut values = BlockValues::parse("blocks: {dirt: 2}\n").unwrap();
        assert_eq!(values.set("dirt", 3, None, "blocks: {dirt: 2}\n"), None);
        assert_eq!(values.value_in("sky", "sky", "dirt"), Some(2));
    }

    #[test]
    fn a_file_that_cannot_be_added_to_is_left_alone() {
        let yaml = "blocks: {dirt: 2}\n";
        let mut values = BlockValues::parse(yaml).unwrap();
        assert_eq!(values.add_missing(&["stone".into()], yaml), None);
        assert_eq!(values.value_in("sky", "sky", "stone"), Some(1));
    }
}
