//! The scenarios. Each uses player names of its own, so that one scenario's islands and
//! teams do not get in the way of another's.

use std::future::Future;
use std::pin::Pin;

use crate::bot::{Bot, console};

type Scenario = fn() -> Pin<Box<dyn Future<Output = ()>>>;

macro_rules! scenarios {
    ($($name:ident),* $(,)?) => {
        pub fn all() -> Vec<(&'static str, Scenario)> {
            vec![$((stringify!($name), (|| Box::pin($name())) as Scenario)),*]
        }
    };
}

scenarios!(
    island_and_magic_block, settings_panel, team_invite_and_kick_by_dialog, visitors_cannot_break_blocks,
    level_and_top_ten,
    challenges_panel,
    warps_without_signs,
    homes_are_renamed_in_chat_and_picked_by_dialog,
    settings_tabs,
    pvp_is_off_and_a_locked_island_expels_visitors,
    reset_by_dialog,
    admin_commands_and_the_bypass_switch,
    player_counts_and_the_spawn_island,
    bskyblock_island_from_a_bundle_and_its_end,
);

/// A new island for the bot, standing on it.
async fn island(name: &str) -> Bot {
    let bot = Bot::join(name).await;
    bot.command("ob");
    bot.expect_chat("Your island is ready").await;
    bot.pause(2000).await;
    bot
}

async fn island_and_magic_block() {
    let bot = island("Miner").await;
    bot.command_says("ob count", "block 0").await;
    let block = bot.block_below();
    bot.mine(block).await;
    bot.command_says("ob count", "block 1").await;
    assert_ne!(bot.block_at(block), "Air", "the magic block comes back");
    bot.leave();
}

async fn settings_panel() {
    let bot = island("Settler").await;
    bot.command("ob settings");
    let panel = bot.panel("Protection").await;
    for name in ["Break blocks", "Place blocks", "All containers", "Lock island", "Change Settings", "Basic Settings", "Reset to default"] {
        assert!(panel.has(name), "the panel has {name}");
    }
    // Clicking a protection moves it to the next rank, which shows as a change of colour.
    let before = panel.item("Break blocks").styled.clone();
    panel.click("Break blocks");
    bot.pause(1000).await;
    let panel = bot.panel("Protection").await;
    assert_ne!(panel.item("Break blocks").styled, before, "the ranks shown change");
    // The mode button shows more settings.
    let basic = panel.items.len();
    assert!(!panel.has("Beacons"), "basic mode leaves out the less useful settings");
    panel.click("Basic Settings");
    bot.pause(1000).await;
    let panel = bot.panel("Protection").await;
    assert!(panel.has("Advanced Settings"), "the mode button now says advanced");
    assert_eq!(panel.items.len(), basic, "the panel keeps its size");
    panel.close();
    bot.leave();
}

async fn team_invite_and_kick_by_dialog() {
    let owner = island("Olive").await;
    let friend = Bot::join("Fred").await;
    owner.command("ob team invite Fred");
    // Accept is the first button.
    friend.answer_dialog(0).await;
    friend.expect_chat("You joined an island").await;
    owner.expect_chat("Fred joined your island").await;
    owner.pause(1000).await;
    owner.command("ob team kick Fred");
    owner.answer_dialog(0).await;
    owner.expect_chat("Fred has been kicked").await;
    assert_eq!(owner.deaths(), 0, "the owner is unharmed");
    owner.leave();
    friend.leave();
}

async fn visitors_cannot_break_blocks() {
    let owner = island("Holly").await;
    let visitor = Bot::join("Vince").await;
    console("tp Vince Holly");
    visitor.pause(2000).await;
    visitor.mine(visitor.block_below()).await;
    visitor.expect_action_bar("Block breaking disabled").await;
    owner.command_says("ob count", "block 0").await;
    owner.leave();
    visitor.leave();
}

async fn level_and_top_ten() {
    let bot = island("Lena").await;
    bot.command("ob level");
    bot.expect_chat("Calculating level").await;
    bot.expect_chat("Island level is 0").await;
    bot.command_says("ob value", "no blocks in your hand").await;
    bot.command("ob top");
    let panel = bot.panel("Top Islands").await;
    assert!(panel.has("1. place"));
    panel.close();
    bot.leave();
}

async fn challenges_panel() {
    let bot = island("Chad").await;
    bot.command("ob challenges");
    let panel = bot.panel("Challenges Menu").await;
    for name in ["Cobble Stone Generator", "Cactus farm", "Apple Picker"] {
        assert!(panel.has(name), "the panel has {name}");
    }
    // Without the items, a challenge cannot be completed.
    bot.forget();
    panel.click("Apple Picker");
    let said = bot.expect_chat("").await;
    assert!(!said.contains("completed"), "no apples, no challenge: {said}");
    panel.close();
    bot.leave();
}

async fn warps_without_signs() {
    let bot = island("Wanda").await;
    bot.command_says("ob warps", "no warps available yet").await;
    bot.leave();
}

async fn homes_are_renamed_in_chat_and_picked_by_dialog() {
    let bot = island("Homer").await;
    bot.command_says("ob sethome farm", "home has been set").await;
    bot.command("ob renamehome farm");
    bot.expect_chat("Enter the new name").await;
    bot.say("barn");
    bot.expect_chat("Success").await;
    bot.command("ob homes");
    bot.expect_chat("barn").await;
    // With more than one home, go asks which.
    bot.forget();
    bot.command("ob go");
    let buttons = bot.dialog().await;
    assert_eq!(buttons.len(), 2, "the default home and barn");
    bot.click_dialog(&buttons[1]);
    bot.expect_chat("home barn").await;
    bot.leave();
}

async fn settings_tabs() {
    let bot = island("Tabby").await;
    bot.command("ob settings");
    bot.panel("Protection").await.click("Settings");
    let panel = bot.panel("Settings").await;
    let pvp = panel.item("Overworld PVP");
    assert!(pvp.lore.iter().any(|line| line.contains("Disabled")), "PVP starts off: {:?}", pvp.lore);
    panel.click("Overworld PVP");
    bot.expect_chat("PVP in the Overworld has been enabled").await;
    panel.close();
    bot.leave();
}

async fn pvp_is_off_and_a_locked_island_expels_visitors() {
    let owner = island("Petra").await;
    let visitor = Bot::join("Vera").await;
    console("tp Vera Petra");
    visitor.pause(2000).await;
    visitor.client.entity_by_uuid(owner.client.uuid()).expect("the owner is in sight").attack();
    visitor.expect_action_bar("PVP disabled").await;
    owner.command("ob lock");
    owner.expect_chat("Your island is now locked").await;
    visitor.expect_chat("You have been expelled").await;
    visitor.pause(5000).await;
    assert_eq!(visitor.deaths(), 0, "being expelled does not kill");
    owner.leave();
    visitor.leave();
}

async fn reset_by_dialog() {
    let bot = island("Rita").await;
    bot.command("ob reset");
    // Cancel first: nothing happens.
    bot.answer_dialog(1).await;
    bot.pause(1000).await;
    bot.forget();
    bot.command("ob reset");
    bot.answer_dialog(0).await;
    bot.expect_chat("Your island is ready").await;
    bot.leave();
}

async fn admin_commands_and_the_bypass_switch() {
    let owner = island("Owen").await;
    let boss = Bot::join("Boss").await;
    console("op Boss");
    boss.pause(1000).await;
    boss.command_says("oba setmaxhomes Owen 3", "max homes to 3").await;
    owner.command_says("ob sethome farm", "home has been set").await;
    boss.command_says("oba range set Owen 60", "protection range to 60").await;
    // Reading the files again leaves everything working.
    boss.command_says("oba reload", "Languages reloaded").await;
    owner.command_says("ob count", "block 0").await;
    // An op may break blocks anywhere, until they switch that off.
    console("tp Boss Owen");
    boss.pause(2000).await;
    boss.command_says("oba switch", "Removing protection bypass").await;
    boss.mine(boss.block_below()).await;
    boss.expect_action_bar("Block breaking disabled").await;
    owner.command_says("ob count", "block 0").await;
    owner.leave();
    boss.leave();
}

async fn player_counts_and_the_spawn_island() {
    let owner = island("Sam").await;
    let boss = Bot::join("Chief").await;
    console("op Chief");
    boss.pause(1000).await;
    // Deaths in the game world are counted; admins change the count.
    boss.command_says("oba deaths set Sam 2", "Sam's deaths to 2").await;
    console("kill Sam");
    owner.pause(3000).await;
    assert!(owner.position().y > 100.0, "a player who dies comes back on their island, not at {:?}", owner.position());
    boss.command_says("oba info Sam", "Deaths: 3").await;
    boss.command_says("oba resets add Sam 1", "increasing the total to 1").await;
    boss.command_says("ob spawn", "no spawn").await;
    // The island the admin stands on becomes the spawn, and its owner loses it.
    console("tp Chief Sam");
    boss.pause(2000).await;
    boss.command("oba setspawn");
    boss.answer_dialog(0).await;
    boss.expect_chat("as the spawn for this world").await;
    let visitor = Bot::join("Vic").await;
    visitor.command_says("ob spawn", "Teleporting you to the spawn").await;
    visitor.pause(3000).await;
    visitor.mine(visitor.block_below()).await;
    visitor.expect_action_bar("Block breaking disabled").await;
    assert_eq!(visitor.deaths(), 0, "arriving at spawn does not kill");
    owner.command("ob");
    owner.expect_chat("Your island is ready").await;
    owner.leave();
    visitor.leave();
    boss.leave();
}

async fn bskyblock_island_from_a_bundle_and_its_end() {
    // A second game mode in the same plugin: its islands are pasted from blueprints.
    let bot = Bot::join("Skye").await;
    bot.command("island");
    let panel = bot.panel("Pick").await;
    assert!(panel.has("Double Island") && panel.has("Harder Island"), "every bundle is offered");
    panel.click("The Original SkyBlock");
    bot.expect_chat("Your island is ready").await;
    bot.pause(3000).await;
    let home = bot.position();
    assert!(home.y > 80.0, "the player stands on the island, not at {home:?}");
    assert_ne!(bot.block_at(bot.block_below()), "Air", "the island was built");
    bot.command_says("island create default", "already have an island").await;
    // An end portal leads to the same island's part of the end, which is built on arrival.
    console("op Skye");
    bot.pause(1000).await;
    // The portal goes beside where the player arrives, or coming home would lead straight back.
    bot.command("setblock ~1 ~ ~ minecraft:end_portal");
    bot.pause(500).await;
    bot.command("tp @s ~1 ~ ~");
    bot.pause(5000).await;
    let below = bot.block_at(bot.block_below());
    assert!(below.contains("EndStone"), "the player stands on the end island, not on {below} at {:?}", bot.position());
    assert_eq!(bot.deaths(), 0, "going to the end does not kill");
    // The island command brings them home again.
    bot.command("island");
    bot.expect_chat("Teleporting you to your island").await;
    bot.pause(3000).await;
    assert!((bot.position().x - home.x).abs() < 1.0 && (bot.position().y - home.y).abs() < 1.0, "home again, not at {:?}", bot.position());
    bot.leave();
}
