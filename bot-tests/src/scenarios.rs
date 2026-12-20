//! The scenarios. Each uses player names of its own, so that one scenario's islands and
//! teams do not get in the way of another's.

use std::future::Future;
use std::pin::Pin;

use azalea::BlockPos;
use azalea::core::direction::Direction;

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
    warp_sign_is_written_warped_to_and_broken,
    admin_hides_a_flag_and_opens_the_world_settings,
    challenge_is_completed_with_items,
    visitors_cannot_hurt_mobs,
    console_level_report,
    cooldown_refuses_a_reset_and_teleports_wait_for_standing_still,
    acidisland_water_burns,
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
    // A home can be set in the end, after confirming; the island command then leads there.
    bot.command("tp @s ~1 ~ ~");
    bot.pause(5000).await;
    let in_the_end = bot.position();
    bot.forget();
    bot.command("island sethome");
    bot.answer_dialog(0).await;
    bot.expect_chat("home has been set").await;
    // Out by a portal beside where they stand, which leads to where the island starts.
    bot.command("setblock ~1 ~ ~ minecraft:end_portal");
    bot.pause(500).await;
    bot.command("tp @s ~1 ~ ~");
    bot.pause(5000).await;
    assert!((bot.position().y - home.y).abs() < 1.0, "out of the end to the island, not to {:?}", bot.position());
    bot.forget();
    bot.command("island");
    bot.expect_chat("Teleporting you to your island").await;
    bot.pause(3000).await;
    let below = bot.block_at(bot.block_below());
    assert!(below.contains("EndStone"), "the home in the end, not {below} at {:?}", bot.position());
    assert!((bot.position().x - in_the_end.x).abs() < 1.0 && (bot.position().z - in_the_end.z).abs() < 1.0, "the home in the end, not {:?}", bot.position());
    bot.leave();
}

async fn acidisland_water_burns() {
    // A third game mode: an island in a sea of acid.
    let bot = Bot::join("Acie").await;
    bot.command("ai");
    let panel = bot.panel("Pick").await;
    assert!(panel.has("The Original AcidIsland"), "the game mode's own bundles are offered");
    panel.click("The Original AcidIsland");
    bot.expect_chat("Your island is ready").await;
    bot.pause(3000).await;
    let home = bot.position();
    assert!(home.y > 64.0, "the player stands on the island above the sea, not at {home:?}");
    assert_ne!(bot.block_at(bot.block_below()), "Air", "the island was built");
    // Dry land does not burn.
    bot.pause(4000).await;
    assert_eq!((bot.health(), bot.deaths()), (20.0, 0), "nobody is burned on their island");
    // The world is a sea up to its sea height, well away from the island too.
    let sea = BlockPos::new(home.x as i32 + 40, 63, home.z as i32);
    console(&format!("tp Acie {} 62 {}", sea.x, sea.z));
    bot.pause(1500).await;
    assert_eq!(bot.block_at(sea), "Water", "the sea is there at {sea:?}");
    // In it, after two seconds of grace, the acid burns every second.
    bot.pause(5000).await;
    assert!(bot.health() < 20.0 || bot.deaths() > 0, "the acid burns: health {} at {:?}", bot.health(), bot.position());
    // Home is dry again.
    bot.command("ai");
    bot.expect_chat("Teleporting you to your island").await;
    bot.leave();
}

/// How far apart two yaws are, in degrees.
fn turn_between(a: f32, b: f32) -> f32 {
    let apart = (a - b).rem_euclid(360.0);
    apart.min(360.0 - apart)
}

async fn warp_sign_is_written_warped_to_and_broken() {
    let owner = island("Wendy").await;
    // A block beside the magic block to stand the sign on, so that the place in front of
    // the sign, where warping players arrive, is the magic block.
    let magic = owner.block_below();
    owner.give("stone", 1).await;
    owner.give("oak_sign", 2).await;
    owner.place_against(magic, Direction::East).await;
    let stand = BlockPos::new(magic.x + 1, magic.y, magic.z);
    assert_eq!(owner.block_at(stand), "Stone", "the owner placed a block beside the magic block");
    owner.hold(1).await;
    owner.forget();
    let sign = owner.place_sign(stand, ["[Welcome]", "to Wendy's", "island", ""]).await;
    assert_eq!(sign, BlockPos::new(stand.x, stand.y + 1, stand.z), "the sign stands on the block");
    assert_eq!(owner.block_at(sign), "OakSign");
    // With the Level addon, a new island's level is too low for a warp: the sign is
    // refused, and its first line turns red a moment after it is written.
    owner.expect_chat("Your island level is not high enough").await;
    owner.pause(1000).await;
    let text = owner.block_entity(sign);
    assert!(text.contains("[Welcome]") && text.contains("red"), "a refused sign has a red first line: {text}");
    // Diamond blocks raise the level, and a new sign then makes the warp. (A sign with
    // a coloured line cannot be written again: Pumpkin opens no editor for it.)
    owner.break_block(sign).await;
    console("execute at Wendy run fill ~-1 ~4 ~-1 ~1 ~4 ~1 minecraft:diamond_block");
    owner.pause(1000).await;
    owner.command("ob level");
    let level = owner.expect_chat("Island level is").await;
    assert!(!level.contains("level is 0"), "the diamond blocks count: {level}");
    owner.forget();
    assert_eq!(owner.place_sign(stand, ["[Welcome]", "to Wendy's", "island", ""]).await, sign);
    owner.expect_chat("Success!").await;
    owner.pause(1000).await;
    let text = owner.block_entity(sign);
    assert!(text.contains("[Welcome]") && text.contains("green"), "the owner sees a green first line: {text}");

    // A visitor warps there, arriving in front of the sign and turned to read it.
    let visitor = Bot::join("Walt").await;
    visitor.command("ob warp Wendy");
    visitor.expect_chat("Warping to Wendy's sign").await;
    owner.expect_chat("Walt warped to your").await;
    visitor.pause(2000).await;
    let at = visitor.position();
    let (dx, dz) = (f64::from(sign.x) + 0.5 - at.x, f64::from(sign.z) + 0.5 - at.z);
    assert!(dx.hypot(dz) <= 2.0 && (at.y - f64::from(sign.y)).abs() <= 2.0, "the visitor arrives by the sign at {sign:?}: {at:?}");
    let (yaw, pitch) = visitor.facing();
    let towards = (-dx).atan2(dz).to_degrees() as f32;
    assert!(turn_between(yaw, towards) <= 25.0, "the visitor faces the sign: yaw {yaw}, the sign is at yaw {towards}");
    assert!((pitch - 30.0).abs() <= 5.0, "the visitor looks down at the sign: pitch {pitch}");
    let text = visitor.block_entity(sign);
    assert!(text.contains("[Welcome]") && text.contains("green"), "the visitor sees a green first line: {text}");
    // The warp is listed in the panel.
    visitor.command("ob warps");
    let panel = visitor.panel("Warp Signs").await;
    assert!(panel.has("Wendy"), "the panel lists Wendy's warp");
    panel.close();
    visitor.pause(500).await;

    // A sign on an island the player is not of is refused, and its first line goes red.
    // Only an op can place one there at all.
    console("op Walt");
    visitor.pause(1000).await;
    visitor.give("stone", 1).await;
    visitor.give("oak_sign", 1).await;
    visitor.place_against(magic, Direction::West).await;
    let other = BlockPos::new(magic.x - 1, magic.y, magic.z);
    assert_eq!(visitor.block_at(other), "Stone", "the op placed a block on the island");
    visitor.hold(1).await;
    visitor.forget();
    let refused = visitor.place_sign(other, ["Hello", "", "", ""]).await;
    visitor.edit_sign(refused, ["[Welcome]", "to mine", "", ""]).await;
    visitor.expect_chat("do not have the correct rank to set a warp").await;
    visitor.pause(1000).await;
    let text = visitor.block_entity(refused);
    assert!(text.contains("[Welcome]") && text.contains("red"), "a refused sign has a red first line: {text}");

    // Breaking the sign removes the warp.
    owner.forget();
    owner.break_block(sign).await;
    owner.expect_chat("Warp sign removed").await;
    owner.command_says("ob warps", "no warps available yet").await;
    owner.leave();
    visitor.leave();
}

async fn admin_hides_a_flag_and_opens_the_world_settings() {
    let player = island("Hattie").await;
    let boss = island("Hugo").await;
    console("op Hugo");
    boss.pause(1000).await;
    // An admin hides a flag from players with a shift-click, and still sees it.
    boss.command("ob settings");
    let panel = boss.panel("Protection").await;
    let before = panel.item("Place blocks").styled.clone();
    panel.shift_click("Place blocks");
    boss.pause(1000).await;
    let panel = boss.panel("Protection").await;
    assert_ne!(panel.item("Place blocks").styled, before, "the admin sees that the flag is hidden");
    player.command("ob settings");
    let theirs = player.panel("Protection").await;
    assert!(theirs.has("Break blocks") && !theirs.has("Place blocks"), "players no longer see the hidden flag");
    theirs.close();
    // Another shift-click shows it again.
    panel.shift_click("Place blocks");
    boss.pause(1000).await;
    let panel = boss.panel("Protection").await;
    assert_eq!(panel.item("Place blocks").styled, before, "the flag looks as it did");
    panel.close();
    player.pause(500).await;
    player.command("ob settings");
    let theirs = player.panel("Protection").await;
    assert!(theirs.has("Place blocks"), "players see the flag again");
    theirs.close();
    // The admin command with no player opens the world's settings.
    boss.pause(500).await;
    boss.command("oba settings");
    let world = boss.panel("OneBlock Settings").await;
    assert!(world.has("World Protections") && world.has("Island Defaults"), "the world's settings have their tabs");
    world.close();
    player.leave();
    boss.leave();
}

async fn challenge_is_completed_with_items() {
    let bot = island("Chloe").await;
    bot.give("apple", 5).await;
    assert_eq!(bot.count_of("Apple"), 5);
    bot.command("ob challenges");
    let panel = bot.panel("Challenges Menu").await;
    bot.forget();
    panel.click("Apple Picker");
    let said = bot.expect_chat("").await;
    // With the panel closed, what the bot counts is what it carries.
    panel.close();
    bot.pause(1000).await;
    assert!(said.contains("You completed the") && said.contains("Apple Picker"), "the challenge is completed and named: {said}");
    // The apples are taken and the reward given.
    assert_eq!(bot.count_of("Apple"), 0, "the apples are taken");
    assert_eq!(bot.count_of("SpruceSapling"), 4, "the reward is given");
    bot.leave();
}

async fn visitors_cannot_hurt_mobs() {
    let owner = island("Molly").await;
    let visitor = Bot::join("Vito").await;
    console("tp Vito Molly");
    visitor.pause(2000).await;
    console("execute at Molly run summon minecraft:cow ~ ~ ~");
    visitor.pause(2000).await;
    visitor.forget();
    visitor.attack_nearest("Cow");
    visitor.expect_action_bar("Animal hurting disabled").await;
    owner.leave();
    visitor.leave();
}

async fn console_level_report() {
    let bot = island("Larry").await;
    console("oba level Larry");
    bot.pause(4000).await;
    let log = Bot::server_log();
    let report: Vec<&str> = log.lines().skip_while(|line| !line.contains("Level Log for island in OneBlock")).collect();
    assert!(!report.is_empty(), "the console shows the level report");
    assert!(report.iter().any(|line| line.contains("Subtotal =")), "the report has a subtotal: {report:?}");
    bot.leave();
}

async fn cooldown_refuses_a_reset_and_teleports_wait_for_standing_still() {
    // BSkyBlock keeps its default cool downs here, and has a teleport delay of two seconds.
    let bot = Bot::join("Dee").await;
    bot.command("island");
    bot.panel("Pick").await.click("The Original SkyBlock");
    bot.expect_chat("Your island is ready").await;
    bot.pause(3000).await;
    // Making an island starts the reset cool down.
    bot.command_says("island reset", "You must wait").await;
    // A teleport command waits for the player to stand still.
    let home = bot.position();
    bot.command_says("island go", "Do not move! Teleporting in 2 seconds").await;
    bot.expect_chat("Teleporting you to your island").await;
    // Moving calls it off.
    bot.pause(2000).await;
    bot.forget();
    bot.command_says("island go", "Do not move!").await;
    console(&format!("tp Dee {} {} {}", home.x, home.y + 3.0, home.z));
    bot.expect_chat("You moved. Teleport cancelled!").await;
    bot.leave();
}
