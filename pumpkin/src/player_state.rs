//! A player's state, read from and given back to the server: see [`bentobox_core::PlayerState`].

use std::cell::Cell;
use std::collections::BTreeMap;

use bentobox_core::Nbt;
use bentobox_core::player_state::{FIRST_ARMOR_SLOT, Items, OFF_HAND_SLOT, PlayerState, StateParts};
use pumpkin_plugin_api::host::common::{NbtEntry, NbtTag, NbtTree};
use pumpkin_plugin_api::host::game_rules::{GameRule, GameRuleValue};
use pumpkin_plugin_api::{CustomStatistic, ItemStack, Player, Server, World};

use super::{Shared, game_mode, game_mode_name, snake_case};

/// The value at `index` of the server's form of saved data, as ours.
fn from_tree(tree: &NbtTree, index: u32) -> Option<Nbt> {
    Some(match tree.tags.get(index as usize)? {
        NbtTag::Byte(n) => Nbt::Byte(*n),
        NbtTag::Short(n) => Nbt::Short(*n),
        NbtTag::Int(n) => Nbt::Int(*n),
        NbtTag::Long(n) => Nbt::Long(*n),
        NbtTag::Float(n) => Nbt::Float(*n),
        NbtTag::Double(n) => Nbt::Double(*n),
        NbtTag::StringTag(text) => Nbt::Text(text.clone()),
        NbtTag::ListTag(items) => Nbt::List(items.iter().map(|item| from_tree(tree, *item)).collect::<Option<_>>()?),
        NbtTag::Compound(entries) => Nbt::Compound(entries.iter().map(|e| Some((e.key.clone(), from_tree(tree, e.value)?))).collect::<Option<_>>()?),
        NbtTag::ByteArray(all) => Nbt::Bytes(all.clone()),
        NbtTag::IntArray(all) => Nbt::Ints(all.clone()),
        NbtTag::LongArray(all) => Nbt::Longs(all.clone()),
    })
}

/// The opposite of [`from_tree`].
fn to_tree(value: &Nbt) -> NbtTree {
    fn add(value: &Nbt, tags: &mut Vec<NbtTag>) -> u32 {
        let tag = match value {
            Nbt::Byte(n) => NbtTag::Byte(*n),
            Nbt::Short(n) => NbtTag::Short(*n),
            Nbt::Int(n) => NbtTag::Int(*n),
            Nbt::Long(n) => NbtTag::Long(*n),
            Nbt::Float(n) => NbtTag::Float(*n),
            Nbt::Double(n) => NbtTag::Double(*n),
            Nbt::Text(text) => NbtTag::StringTag(text.clone()),
            Nbt::List(items) => NbtTag::ListTag(items.iter().map(|item| add(item, tags)).collect()),
            Nbt::Compound(entries) => NbtTag::Compound(entries.iter().map(|(key, value)| NbtEntry { key: key.clone(), value: add(value, tags) }).collect()),
            Nbt::Bytes(all) => NbtTag::ByteArray(all.clone()),
            Nbt::Ints(all) => NbtTag::IntArray(all.clone()),
            Nbt::Longs(all) => NbtTag::LongArray(all.clone()),
        };
        tags.push(tag);
        tags.len() as u32 - 1
    }
    let mut tags = Vec::new();
    let root = add(value, &mut tags);
    NbtTree { root, tags }
}

/// The item that was saved, if the server can still make it.
pub fn item_stack(item: &Nbt) -> Option<ItemStack> {
    ItemStack::from_nbt(&to_tree(item))
}

async fn data_of(stack: &ItemStack) -> Result<Option<Nbt>, String> {
    let Some(tree) = stack.to_nbt().await? else { return Ok(None) };
    from_tree(&tree, tree.root).map(Some).ok_or_else(|| "the server gave an item's data with a part missing".to_string())
}

/// Items as saved data. Each is made again from its data and compared, because what is
/// saved here is all there will be of it.
async fn items(stacks: Vec<(u8, Option<ItemStack>)>) -> Result<Items, String> {
    let mut items = Items::new();
    for (slot, stack) in stacks {
        let Some(stack) = stack else { continue };
        let Some(data) = data_of(&stack).await? else { continue };
        let again = match item_stack(&data) {
            Some(stack) => data_of(&stack).await?,
            None => None,
        };
        if again.as_ref() != Some(&data) {
            return Err(format!("{} in slot {slot} cannot be saved exactly", data.text("id").unwrap_or("an item")));
        }
        items.insert(slot, data);
    }
    Ok(items)
}

fn numbered(first: u8, stacks: Vec<Option<ItemStack>>) -> impl Iterator<Item = (u8, Option<ItemStack>)> {
    (first..).zip(stacks)
}

pub async fn save(player: &Player, parts: &StateParts) -> Result<PlayerState, String> {
    let mut state = PlayerState::default();
    if parts.inventory {
        let inventory = player.get_inventory();
        let mut stacks: Vec<_> = numbered(0, inventory.get_storage_contents()).collect();
        stacks.extend(numbered(FIRST_ARMOR_SLOT, inventory.get_armor_contents()));
        stacks.push((OFF_HAND_SLOT, inventory.get_off_hand()));
        state.inventory = Some(items(stacks).await?);
    }
    if parts.ender_chest {
        state.ender_chest = Some(items(numbered(0, player.get_ender_chest().get_all_items()).collect()).await?);
    }
    state.health = parts.health.then(|| player.get_health());
    state.food = parts.food.then(|| i32::from(player.get_food_level()));
    state.experience = parts.experience.then(|| (player.get_experience_level(), player.get_experience_points()));
    state.game_mode = parts.game_mode.then(|| game_mode_name(player.get_gamemode()).to_string());
    state.advancements = parts.advancements.then(|| advancements(player));
    if parts.statistics {
        let value = |stat: &CustomStatistic| (statistic_name(*stat), player.get_custom_statistic(*stat));
        state.statistics = Some(STATISTICS.iter().map(value).filter(|(_, value)| *value != 0).collect());
    }
    Ok(state)
}

/// The ids of every advancement. Only the server can list them, and not every event about
/// a player comes with it.
static ADVANCEMENTS: Shared<Vec<String>> = Shared::new();

/// Call with the server before a player's state is saved or restored.
pub fn learn_advancements(server: &Server) {
    if ADVANCEMENTS.with(|ids| ids.borrow().is_empty()) {
        let all = server.get_all_advancement_ids();
        ADVANCEMENTS.with(|ids| *ids.borrow_mut() = all);
    }
}

/// The criteria the player has met, of each advancement with any.
fn advancements(player: &Player) -> BTreeMap<String, Vec<String>> {
    let ids = ADVANCEMENTS.with(|ids| ids.borrow().clone());
    let progress = ids.iter().filter_map(|id| player.get_advancement_progress(id));
    progress.filter(|progress| !progress.awarded_criteria.is_empty()).map(|progress| (progress.advancement_id, progress.awarded_criteria)).collect()
}

pub async fn restore(player: &Player, state: &PlayerState, parts: &StateParts) {
    // First what can have effects on the rest: an advancement can give experience.
    if parts.advancements {
        restore_advancements(player, state.advancements.as_ref()).await;
    }
    if parts.statistics {
        for stat in STATISTICS {
            let value = state.statistics.as_ref().and_then(|all| all.get(&statistic_name(*stat))).copied().unwrap_or(0);
            if player.get_custom_statistic(*stat) != value {
                player.set_custom_statistic(*stat, value);
            }
        }
        player.send_stats();
    }
    let stacks = |items: &Option<Items>, slots: std::ops::Range<u8>| -> Vec<Option<ItemStack>> {
        slots.map(|slot| items.as_ref().and_then(|items| items.get(&slot)).and_then(item_stack)).collect()
    };
    if parts.inventory {
        let inventory = player.get_inventory();
        inventory.set_storage_contents(stacks(&state.inventory, 0..FIRST_ARMOR_SLOT)).await;
        inventory.set_armor_contents(stacks(&state.inventory, FIRST_ARMOR_SLOT..OFF_HAND_SLOT)).await;
        inventory.set_off_hand(stacks(&state.inventory, OFF_HAND_SLOT..OFF_HAND_SLOT + 1).pop().flatten()).await;
        inventory.sync();
    }
    if parts.ender_chest {
        let chest = player.get_ender_chest();
        let size = chest.get_size() as u8;
        chest.set_all_items(stacks(&state.ender_chest, 0..size)).await;
    }
    if parts.experience {
        let (level, points) = state.experience.unwrap_or_default();
        player.set_experience_level(level).await;
        // The server works out the bar from the points, but only when they change.
        player.set_experience_points(0).await;
        player.set_experience_progress(0.0).await;
        player.set_experience_points(points).await;
    }
    if parts.game_mode {
        let wanted = game_mode(state.game_mode.as_deref().unwrap_or("SURVIVAL"));
        if player.get_gamemode() != wanted {
            player.set_gamemode(wanted).await;
        }
    }
    if parts.food {
        player.set_food_level(state.food.unwrap_or(20).clamp(0, 20) as u8).await;
    }
    if parts.health {
        player.set_health(state.health_for(player.get_max_health()));
    }
    player.send_health();
}

/// The game rules being held: the world, the rule, by how many, and what it was before.
static HELD_RULES: Shared<Vec<(String, String, u32, bool)>> = Shared::new();

/// Keeps one of a world's game rules, of those that are on or off, at a value until it is
/// dropped. Several can hold the same rule at once, at the same value.
pub struct HeldRule {
    world: World,
    rule: GameRule,
    ended: Cell<bool>,
}

impl HeldRule {
    pub fn hold(world: World, rule: GameRule, value: bool) -> Self {
        let (name, id) = (world.get_name(), format!("{rule:?}"));
        HELD_RULES.with(|held| {
            let mut held = held.borrow_mut();
            if let Some(entry) = held.iter_mut().find(|entry| entry.0 == name && entry.1 == id) {
                entry.2 += 1;
                return;
            }
            let before = match world.get_game_rule(rule) {
                GameRuleValue::Bool(before) => before,
                _ => !value,
            };
            world.set_game_rule(rule, GameRuleValue::Bool(value));
            held.push((name, id, 1, before));
        });
        Self { world, rule, ended: Cell::new(false) }
    }
}

impl Drop for HeldRule {
    fn drop(&mut self) {
        if self.ended.replace(true) {
            return;
        }
        let (name, id) = (self.world.get_name(), format!("{:?}", self.rule));
        HELD_RULES.with(|held| {
            let mut held = held.borrow_mut();
            let Some(at) = held.iter().position(|entry| entry.0 == name && entry.1 == id) else { return };
            held[at].2 -= 1;
            if held[at].2 == 0 {
                let before = held.remove(at).3;
                self.world.set_game_rule(self.rule, GameRuleValue::Bool(before));
            }
        });
    }
}

/// Only what differs is changed: there are over a thousand, most of them recipes.
async fn restore_advancements(player: &Player, wanted: Option<&BTreeMap<String, Vec<String>>>) {
    let has = advancements(player);
    let none = BTreeMap::new();
    let wanted = wanted.unwrap_or(&none);
    let missing = |from: &BTreeMap<String, Vec<String>>, id: &str, criterion: &String| !from.get(id).is_some_and(|all| all.contains(criterion));
    for (id, criteria) in &has {
        for criterion in criteria.iter().filter(|criterion| missing(wanted, id, criterion)) {
            player.revoke_advancement_criterion(id, criterion);
        }
    }
    let to_award: Vec<(&String, &String)> =
        wanted.iter().flat_map(|(id, criteria)| criteria.iter().map(move |c| (id, c))).filter(|(id, c)| missing(&has, id, c)).collect();
    if to_award.is_empty() {
        return;
    }
    // The server announces each in chat as if it had just been made.
    let _quiet = HeldRule::hold(player.get_world(), GameRule::ShowAdvancementMessages, false);
    for (id, criterion) in to_award {
        player.award_advancement_criterion(id.clone(), criterion.clone()).await;
    }
}

fn statistic_name(stat: CustomStatistic) -> String {
    snake_case(&format!("{stat:?}"))
}

/// Every general statistic.
const STATISTICS: &[CustomStatistic] = {
    use CustomStatistic as S;
    &[
        S::LeaveGame,
        S::PlayTime,
        S::TotalWorldTime,
        S::TimeSinceDeath,
        S::TimeSinceRest,
        S::SneakTime,
        S::WalkOneCm,
        S::CrouchOneCm,
        S::SprintOneCm,
        S::WalkOnWaterOneCm,
        S::FallOneCm,
        S::ClimbOneCm,
        S::FlyOneCm,
        S::WalkUnderWaterOneCm,
        S::MinecartOneCm,
        S::BoatOneCm,
        S::PigOneCm,
        S::HappyGhastOneCm,
        S::HorseOneCm,
        S::AviateOneCm,
        S::SwimOneCm,
        S::StriderOneCm,
        S::NautilusOneCm,
        S::Jump,
        S::Drop,
        S::DamageDealt,
        S::DamageDealtAbsorbed,
        S::DamageDealtResisted,
        S::DamageTaken,
        S::DamageBlockedByShield,
        S::DamageAbsorbed,
        S::DamageResisted,
        S::Deaths,
        S::MobKills,
        S::AnimalsBred,
        S::PlayerKills,
        S::FishCaught,
        S::TalkedToVillager,
        S::TradedWithVillager,
        S::EatCakeSlice,
        S::FillCauldron,
        S::UseCauldron,
        S::CleanArmor,
        S::CleanBanner,
        S::CleanShulkerBox,
        S::InteractWithBrewingstand,
        S::InteractWithBeacon,
        S::InspectDropper,
        S::InspectHopper,
        S::InspectDispenser,
        S::PlayNoteblock,
        S::TuneNoteblock,
        S::PotFlower,
        S::TriggerTrappedChest,
        S::OpenEnderchest,
        S::EnchantItem,
        S::PlayRecord,
        S::InteractWithFurnace,
        S::InteractWithCraftingTable,
        S::OpenChest,
        S::SleepInBed,
        S::SleepInStrawBed,
        S::OpenShulkerBox,
        S::OpenBarrel,
        S::InteractWithBlastFurnace,
        S::InteractWithSmoker,
        S::InteractWithLectern,
        S::InteractWithCampfire,
        S::InteractWithCartographyTable,
        S::InteractWithLoom,
        S::InteractWithStonecutter,
        S::BellRing,
        S::RaidTrigger,
        S::RaidWin,
        S::InteractWithAnvil,
        S::InteractWithGrindstone,
        S::TargetHit,
        S::InteractWithSmithingTable,
    ]
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_data_goes_to_the_servers_form_and_back() {
        let nested = Nbt::Compound(BTreeMap::from([
            ("a".to_string(), Nbt::List(vec![Nbt::Int(1), Nbt::Int(2)])),
            ("b".to_string(), Nbt::Compound(BTreeMap::from([("c".to_string(), Nbt::Longs(vec![3]))]))),
            ("d".to_string(), Nbt::Float(0.3)),
        ]));
        let tree = to_tree(&nested);
        assert_eq!(from_tree(&tree, tree.root), Some(nested));
        assert_eq!(from_tree(&NbtTree { root: 0, tags: vec![NbtTag::ListTag(vec![7])] }, 0), None, "a part is missing");
    }

    #[test]
    fn statistics_have_names_of_their_own() {
        let names: std::collections::BTreeSet<String> = STATISTICS.iter().map(|stat| statistic_name(*stat)).collect();
        assert_eq!(names.len(), STATISTICS.len());
        assert!(names.contains("mob_kills"));
    }
}
