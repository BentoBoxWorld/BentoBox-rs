//! Challenges and levels as Java Challenges writes them (`default.json`), and what is
//! saved about a player's or island's progress.

use std::collections::{BTreeMap, BTreeSet};

use bentobox_core::ChestItem;
use bentobox_core::items::{ItemMatch, bukkit_item_text, entity_id, material_id};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The team challenges in the shipped `default.json`, which wait until teams can do them.
const SHIPPED_TEAM_CHALLENGES: [&str; 5] = ["allhandsondeck", "pooledtribute", "synchronizedbuild", "combinedeffort", "rollcallfeast"];

/// What a challenge asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Requirements {
    /// Items the player carries, each kind once with how many.
    Inventory { items: Vec<(ItemMatch, u32)>, take: bool },
    /// Blocks and mobs near the player, as `(id, how many)`.
    Island(Surroundings),
    /// Experience points and island level.
    Other { experience: i32, take_experience: bool, level: i64 },
    /// Statistics by Bukkit name, as `(name, at least)`.
    Statistic { list: Vec<(String, i64)> },
}

/// What must be near the player, and whether completing the challenge removes it.
#[derive(Clone, Debug, PartialEq)]
pub struct Surroundings {
    pub blocks: Vec<(String, u32)>,
    pub entities: Vec<(String, u32)>,
    pub radius: i32,
    pub remove_blocks: bool,
    pub remove_entities: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Challenge {
    pub id: String,
    /// The name shown, with colour codes.
    pub friendly_name: String,
    /// False for a challenge that is still being written: it cannot be completed and
    /// is not shown.
    pub deployed: bool,
    pub description: Vec<String>,
    /// Item id.
    pub icon: String,
    pub order: i64,
    /// `NORMAL`, `NETHER`, `THE_END`; empty for anywhere.
    pub environment: Vec<String>,
    /// The id of the level it belongs to; empty for a free challenge.
    pub level: String,
    pub requirements: Requirements,
    pub permissions: Vec<String>,
    pub reward_text: String,
    pub reward_items: Vec<ChestItem>,
    pub reward_experience: i32,
    pub reward_commands: Vec<String>,
    pub repeatable: bool,
    pub repeat_reward_text: String,
    /// How many times it can be done; 0 for no end.
    pub max_times: u32,
    pub repeat_experience_reward: i32,
    pub repeat_item_reward: Vec<ChestItem>,
    pub repeat_reward_commands: Vec<String>,
    /// Milliseconds between completions; 0 for none.
    pub timeout: u64,
    /// If true, a one-time challenge disappears from the panel once done.
    pub remove_when_completed: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Level {
    pub id: String,
    pub friendly_name: String,
    pub icon: String,
    pub order: i64,
    /// How many of its challenges may be left undone to unlock the next level.
    pub waiver_amount: i64,
    pub unlock_message: String,
    pub reward_text: String,
    pub reward_items: Vec<ChestItem>,
    pub reward_experience: i32,
    pub reward_commands: Vec<String>,
    /// Ids of its challenges.
    pub challenges: Vec<String>,
}

/// What completing a challenge or level gives.
pub(crate) struct Reward<'a> {
    pub text: &'a str,
    pub items: &'a [ChestItem],
    pub experience: i32,
    pub commands: &'a [String],
}

impl Challenge {
    /// What the first completion gives.
    pub(crate) fn first_reward(&self) -> Reward<'_> {
        Reward { text: &self.reward_text, items: &self.reward_items, experience: self.reward_experience, commands: &self.reward_commands }
    }

    /// What every completion after the first gives.
    pub(crate) fn repeat_reward(&self) -> Reward<'_> {
        Reward {
            text: &self.repeat_reward_text,
            items: &self.repeat_item_reward,
            experience: self.repeat_experience_reward,
            commands: &self.repeat_reward_commands,
        }
    }
}

impl Level {
    /// What completing the level gives.
    pub(crate) fn reward(&self) -> Reward<'_> {
        Reward { text: &self.reward_text, items: &self.reward_items, experience: self.reward_experience, commands: &self.reward_commands }
    }
}

/// Every challenge and level, each in the order they are shown.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Definitions {
    pub challenges: Vec<Challenge>,
    pub levels: Vec<Level>,
    pub warnings: Vec<String>,
}

fn text(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or_default().to_string()
}

fn number(v: &Value, key: &str) -> i64 {
    v.get(key).and_then(|n| n.as_i64().or_else(|| n.as_f64().map(|f| f as i64))).unwrap_or(0)
}

fn flag(v: &Value, key: &str) -> bool {
    v.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn texts(v: &Value, key: &str) -> Vec<String> {
    match v.get(key) {
        Some(Value::Array(list)) => list.iter().filter_map(|s| s.as_str().map(str::to_string)).collect(),
        _ => Vec::new(),
    }
}

/// A count per name, e.g. `{"COBBLESTONE": 1}`, with names turned into ids.
fn counts(v: &Value, key: &str, id: fn(&str) -> String) -> Vec<(String, u32)> {
    match v.get(key) {
        Some(Value::Object(map)) => map.iter().filter_map(|(name, n)| Some((id(name), u32::try_from(n.as_u64()?).ok()?))).collect(),
        _ => Vec::new(),
    }
}

impl Definitions {
    /// Reads Java Challenges' `default.json`: `challengeList` and `challengeLevelList`.
    pub fn parse(json: &str) -> Result<Self, String> {
        let root: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
        let mut out = Self::default();
        let mut unread = 0;
        // Nothing here knows about teams yet, and one player could do these alone.
        let mut team: Vec<String> = Vec::new();
        let mut read_items = |v: &Value, key: &str| -> Vec<(ChestItem, bool)> {
            let mut list = Vec::new();
            for text in texts(v, key) {
                match bukkit_item_text(&text) {
                    Some((item, understood)) => {
                        unread += usize::from(!understood);
                        list.push((item, understood));
                    }
                    None => unread += 1,
                }
            }
            list
        };
        let plain = |items: Vec<(ChestItem, bool)>| items.into_iter().map(|(item, _)| item).collect::<Vec<_>>();
        let icon = |v: &Value| bukkit_item_text(&text(v, "icon")).map_or_else(|| "minecraft:paper".to_string(), |(item, _)| item.item);
        for c in root.get("challengeList").and_then(Value::as_array).into_iter().flatten() {
            let id = text(c, "uniqueId");
            if flag(c, "teamChallenge") {
                team.push(id);
                continue;
            }
            let parameters = c.get("requirements").and_then(|r| r.get("parameters")).cloned().unwrap_or(Value::Null);
            let p = &parameters;
            // Java writes `INVENTORY_TYPE` now, and wrote `INVENTORY` before.
            let kind = text(c, "challengeType");
            let requirements = match kind.strip_suffix("_TYPE").unwrap_or(&kind) {
                "INVENTORY" => {
                    let ignored: Vec<String> = texts(p, "ignoreMetaData").iter().map(|name| material_id(name)).collect();
                    // An item with data that is not understood could never be matched by it.
                    let mut wanted: Vec<(ItemMatch, u32)> = Vec::new();
                    for (item, understood) in read_items(p, "requiredItems") {
                        let (count, any_data) = (u32::from(item.count), !understood || ignored.contains(&item.item));
                        let item = ChestItem { count: 1, ..item };
                        match wanted.iter_mut().find(|(other, _)| other.any_data == any_data && other.matches(&item, false)) {
                            Some((_, total)) => *total += count,
                            None => wanted.push((ItemMatch { item, any_data }, count)),
                        }
                    }
                    Requirements::Inventory { items: wanted, take: flag(p, "takeItems") }
                }
                "ISLAND" => Requirements::Island(Surroundings {
                    blocks: counts(p, "requiredBlocks", material_id),
                    entities: counts(p, "requiredEntities", entity_id),
                    radius: i32::try_from(number(p, "searchRadius")).unwrap_or(10).max(1),
                    remove_blocks: flag(p, "removeBlocks"),
                    remove_entities: flag(p, "removeEntities"),
                }),
                "OTHER" => Requirements::Other {
                    experience: i32::try_from(number(p, "requiredExperience")).unwrap_or(0),
                    take_experience: flag(p, "takeExperience"),
                    level: number(p, "requiredIslandLevel"),
                },
                "STATISTIC" => {
                    let list = p.get("statisticList").and_then(Value::as_array).into_iter().flatten();
                    Requirements::Statistic { list: list.map(|s| (text(s, "statistic"), number(s, "amount"))).collect() }
                }
                other => {
                    out.warnings.push(format!("challenge {id}: unknown type '{other}'; left out"));
                    continue;
                }
            };
            out.challenges.push(Challenge {
                friendly_name: text(c, "friendlyName"),
                deployed: flag(c, "deployed"),
                description: texts(c, "description"),
                icon: icon(c),
                order: number(c, "order"),
                environment: texts(c, "environment"),
                level: text(c, "level"),
                requirements,
                permissions: texts(p, "requiredPermissions"),
                reward_text: text(c, "rewardText"),
                reward_items: plain(read_items(c, "rewardItems")),
                reward_experience: i32::try_from(number(c, "rewardExperience")).unwrap_or(0),
                reward_commands: texts(c, "rewardCommands"),
                repeatable: flag(c, "repeatable"),
                repeat_reward_text: text(c, "repeatRewardText"),
                max_times: u32::try_from(number(c, "maxTimes")).unwrap_or(0),
                repeat_experience_reward: i32::try_from(number(c, "repeatExperienceReward")).unwrap_or(0),
                repeat_item_reward: plain(read_items(c, "repeatItemReward")),
                repeat_reward_commands: texts(c, "repeatRewardCommands"),
                timeout: u64::try_from(number(c, "timeout")).unwrap_or(0),
                id,
                remove_when_completed: flag(c, "removeWhenCompleted"),
            });
        }
        for l in root.get("challengeLevelList").and_then(Value::as_array).into_iter().flatten() {
            out.levels.push(Level {
                id: text(l, "uniqueId"),
                friendly_name: text(l, "friendlyName"),
                icon: icon(l),
                order: number(l, "order"),
                waiver_amount: number(l, "waiverAmount"),
                unlock_message: text(l, "unlockMessage"),
                reward_text: text(l, "rewardText"),
                reward_items: plain(read_items(l, "rewardItems")),
                reward_experience: i32::try_from(number(l, "rewardExperience")).unwrap_or(0),
                reward_commands: texts(l, "rewardCommands"),
                challenges: texts(l, "challenges").into_iter().filter(|id| !team.contains(id)).collect(),
            });
        }
        // The shipped ones are in the docs: an admin who has not touched the file is not told.
        team.retain(|id| !SHIPPED_TEAM_CHALLENGES.contains(&id.as_str()));
        if !team.is_empty() {
            out.warnings.push(format!("{} team challenges are left out, as they are not supported yet: {}", team.len(), team.join(", ")));
        }
        if unread > 0 {
            out.warnings.push(format!("{unread} items have extra data that is not applied yet"));
        }
        out.challenges.sort_by(|a, b| a.order.cmp(&b.order).then_with(|| a.id.cmp(&b.id)));
        out.levels.sort_by(|a, b| a.order.cmp(&b.order).then_with(|| a.id.cmp(&b.id)));
        Ok(out)
    }

    pub fn challenge(&self, id: &str) -> Option<&Challenge> {
        self.challenges.iter().find(|c| c.id.eq_ignore_ascii_case(id))
    }

    pub fn level(&self, id: &str) -> Option<&Level> {
        self.levels.iter().find(|l| l.id == id)
    }

    /// A level's challenges, in order. An empty id gives the free challenges.
    pub fn challenges_of(&self, level: &str) -> Vec<&Challenge> {
        match self.level(level) {
            Some(level) => self.challenges.iter().filter(|c| level.challenges.contains(&c.id)).collect(),
            None => self.challenges.iter().filter(|c| c.level.is_empty()).collect(),
        }
    }

    /// The level that `challenge` was the last of, if it was: all its challenges are done
    /// and it has not been completed before.
    pub fn level_completed_by(&self, challenge: &Challenge, progress: &Progress) -> Option<&Level> {
        let level = self.level(&challenge.level).filter(|level| !progress.levels_done.contains(&level.id))?;
        self.challenges_of(&level.id).iter().all(|c| progress.is_done(&c.id)).then_some(level)
    }
}

/// Progress, kept for an island or for a player as the config says. The layout is Java's
/// `ChallengesPlayerData`.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Progress {
    pub unique_id: String,
    /// How many times each challenge has been completed.
    pub challenge_status: BTreeMap<String, u32>,
    /// When each challenge was last completed, in milliseconds.
    pub challenges_timestamp: BTreeMap<String, u64>,
    pub levels_done: BTreeSet<String>,
}

impl Progress {
    pub fn times(&self, challenge: &str) -> u32 {
        self.challenge_status.get(challenge).copied().unwrap_or(0)
    }

    pub fn is_done(&self, challenge: &str) -> bool {
        self.times(challenge) > 0
    }
}

/// Where a player stands with a level.
#[derive(Clone, Debug, PartialEq)]
pub struct LevelStatus<'a> {
    pub level: &'a Level,
    /// Challenges of the level before that still stand between the player and this one.
    pub to_do: i64,
    pub done: usize,
    pub total: usize,
    pub unlocked: bool,
}

impl LevelStatus<'_> {
    pub fn complete(&self) -> bool {
        self.done == self.total
    }
}

impl Definitions {
    /// Every level's status for some progress, as Java works it out: a level opens when
    /// the one before is open and enough of its challenges are done, give or take its
    /// waiver.
    pub fn level_status(&self, progress: &Progress) -> Vec<LevelStatus<'_>> {
        let mut result = Vec::new();
        let mut previous: Option<(&Level, usize, usize)> = None;
        let mut previous_unlocked = true;
        for level in &self.levels {
            let to_do = previous.map_or(0, |(before, total, done)| total as i64 - done as i64 - before.waiver_amount);
            let challenges = self.challenges_of(&level.id);
            let done = challenges.iter().filter(|c| progress.is_done(&c.id)).count();
            let unlocked = previous_unlocked && to_do <= 0;
            result.push(LevelStatus { level, to_do, done, total: challenges.len(), unlocked });
            previous = Some((level, challenges.len(), done));
            previous_unlocked = unlocked;
        }
        result
    }
}
