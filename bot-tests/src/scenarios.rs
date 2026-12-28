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
    a_coop_player_mines_the_magic_block_and_nothing_else,
    admins_complete_and_reset_challenges_from_the_menu,
    level_and_top_ten,
    challenges_panel,
    a_game_has_its_own_challenges_also_in_its_nether,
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
    obsidian_is_scooped_back_into_lava,
    blueprint_is_copied_and_pasted_with_what_is_in_it,
    blueprint_is_saved_loaded_made_into_an_island_and_deleted,
    each_game_has_its_own_inventory,
    a_challenge_takes_blocks_and_mobs,
    magic_blocks_of_every_kind,
    a_nether_without_islands_and_one_with_a_roof,
    flags_guard_things_fire_and_blasts,
    visitors_come_and_go_unharmed,
    leavers_lose_their_things_and_some_commands_are_banned,
    an_island_comes_with_its_crafter_and_pot_filled,
    visitors_potions_touch_nobody_else,
    a_bat_is_gone_once_it_leaves_its_island,
    levels_menus_show_values_and_the_islands_blocks,
    admins_set_block_values_and_reset_a_challenge_for_everyone,
    help_works_by_plugin_name_and_names_are_taken_as_arguments,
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
    let magic = visitor.block_below();
    visitor.mine(magic).await;
    visitor.expect_action_bar("Your rank cannot break the magic block").await;
    owner.command_says("ob count", "block 0").await;
    owner.leave();
    visitor.leave();
}

async fn a_coop_player_mines_the_magic_block_and_nothing_else() {
    let owner = island("Cooper").await;
    let friend = Bot::join("Cora").await;
    console("op Cooper");
    console("tp Cora Cooper");
    friend.pause(2000).await;
    let magic = friend.block_below();
    let other = BlockPos::new(magic.x + 1, magic.y, magic.z);
    console(&format!("execute at Cooper run setblock {} {} {} minecraft:dirt", other.x, other.y, other.z));
    owner.command_says("ob team coop Cora", "cooped Cora").await;
    friend.pause(1000).await;
    friend.mine(other).await;
    friend.expect_action_bar("Block breaking disabled").await;
    assert_eq!(friend.block_at(other), "Dirt");
    friend.mine(magic).await;
    owner.command_says("ob count", "block 1").await;
    owner.leave();
    friend.leave();
}

async fn admins_complete_and_reset_challenges_from_the_menu() {
    let player = island("Mia").await;
    let admin = Bot::join("Adam").await;
    console("op Adam");
    admin.pause(1000).await;
    admin.command("oba challenges");
    admin.panel("Challenges Admin Menu").await.click("Complete User Challenge(-s)");
    admin.panel("Choose Player").await.click("Mia");
    // Shown by level, and one level at a time if asked.
    for _ in 0..3 {
        let pick = admin.panel("Challenge Selector").await;
        if pick.item("Level").lore.iter().any(|line| line.contains("Showing: Novice")) {
            break;
        }
        pick.click("Level");
        admin.pause(1000).await;
    }
    let pick = admin.panel("Challenge Selector").await;
    assert!(pick.item("Apple Picker").lore.first().is_some_and(|line| line.contains("Level: Novice")), "the level comes first: {:?}", pick.item("Apple Picker").lore);
    assert!(!pick.has("Animal farm"), "a Competent challenge is not shown");
    pick.click("Apple Picker");
    admin.pause(1000).await;
    admin.panel("Challenge Selector").await.click("Accept Selected");
    admin.expect_chat("You completed the challenge").await;
    admin.panel("Choose Player").await.click("Return");
    admin.panel("Challenges Admin Menu").await.click("Reset User Challenges");
    admin.panel("Choose Player").await.click("Mia");
    let pick = admin.panel("Challenge Selector").await;
    assert!(!pick.has("Cactus farm"), "only what is done can be reset");
    pick.click("Apple Picker");
    admin.pause(1000).await;
    admin.panel("Challenge Selector").await.click("Accept Selected");
    admin.expect_chat("You have reset the challenge").await;
    admin.panel("Choose Player").await.close();
    admin.leave();
    player.leave();
}

async fn level_and_top_ten() {
    let bot = island("Lena").await;
    // The new island's own blocks are counted first, which a slow machine may still be at.
    for _ in 0..10 {
        bot.command("ob level");
        if bot.expect_chat("alculat").await.contains("Calculating level") {
            break;
        }
        bot.pause(3000).await;
    }
    bot.expect_chat("Island level is 0").await;
    bot.command_says("ob value hand", "no blocks in your hand").await;
    bot.command("ob top");
    let panel = bot.panel("Top Islands").await;
    assert!(panel.has("1. place"));
    panel.close();
    bot.leave();
}

async fn challenges_panel() {
    // Not for those who have no island, or are away from it.
    let bot = Bot::join("Chad").await;
    bot.command_says("ob challenges", "do not have an island").await;
    bot.command("ob");
    bot.expect_chat("Your island is ready").await;
    bot.pause(2000).await;
    console("execute in minecraft:overworld run tp Chad 0 100 0");
    bot.pause(1500).await;
    bot.command_says("ob challenges", "must be on your island").await;
    bot.command("ob go");
    bot.pause(2500).await;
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
    boss.expect_action_bar("Your rank cannot break the magic block").await;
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
    visitor.expect_action_bar("Your rank cannot break the magic block").await;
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
    // An admin goes straight to an island's part of the nether.
    bot.command("bsbadmin tpnether Skye");
    bot.pause(5000).await;
    let below = bot.block_at(bot.block_below());
    assert!(!below.contains("EndStone") && !below.contains("Air"), "the nether island, not {below} at {:?}", bot.position());
    assert_eq!(bot.deaths(), 0, "going to the nether does not kill");
    bot.leave();
}

async fn obsidian_is_scooped_back_into_lava() {
    let bot = island("Scoop").await;
    // A lone obsidian block beside the magic block, as lava that met water leaves.
    let magic = bot.block_below();
    let obsidian = BlockPos::new(magic.x + 1, magic.y, magic.z);
    console(&format!("execute at Scoop run setblock {} {} {} minecraft:obsidian", obsidian.x, obsidian.y, obsidian.z));
    bot.give("bucket", 1).await;
    assert_eq!(bot.block_at(obsidian), "Obsidian", "the obsidian is there");
    // A click with the empty bucket turns it back into a bucket of lava.
    bot.forget();
    bot.place_against(obsidian, Direction::Up).await;
    bot.expect_chat("Be careful next time").await;
    bot.pause(1000).await;
    assert_eq!(bot.block_at(obsidian), "Air", "the obsidian is gone");
    assert_eq!((bot.count_of("LavaBucket"), bot.count_of("Bucket")), (1, 0), "the bucket holds the lava");
    assert_eq!(bot.held(), "LavaBucket", "it filled in the bot's hand");
    // Straight away again is refused: the player waits a minute.
    console(&format!("execute at Scoop run setblock {} {} {} minecraft:obsidian", obsidian.x, obsidian.y, obsidian.z));
    bot.give("bucket", 1).await;
    bot.hold(1).await;
    bot.place_against(obsidian, Direction::Up).await;
    bot.pause(1000).await;
    assert_eq!(bot.block_at(obsidian), "Obsidian", "the second block stays while the player waits");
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
    console(&format!("execute at Acie run tp Acie {} 62 {}", sea.x, sea.z));
    bot.pause(1500).await;
    assert_eq!(bot.block_at(sea), "Water", "the sea is there at {sea:?}");
    // The sea has sulfur vents: a cap of potent sulfur over magma, three under the surface.
    let chunk = (sea.x >> 4, sea.z >> 4);
    let cells = (0..16).flat_map(|x| (0..16).map(move |z| BlockPos::new((chunk.0 << 4) + x, 61, (chunk.1 << 4) + z)));
    let cap = cells.clone().find(|pos| bot.block_at(*pos) == "PotentSulfur");
    let cap = cap.unwrap_or_else(|| panic!("a vent in the chunk at {chunk:?}"));
    assert_eq!(bot.block_at(BlockPos::new(cap.x, 60, cap.z)), "MagmaBlock", "magma is under the cap at {cap:?}");
    // In it, after two seconds of grace, the acid burns every second.
    bot.pause(5000).await;
    assert!(bot.health() < 20.0 || bot.deaths() > 0, "the acid burns: health {} at {:?}", bot.health(), bot.position());
    // Lava running down into the acid makes no stone: the sea cannot be paved.
    // Watched from a dry perch over the water.
    console(&format!("execute at Acie run setblock {} 68 {} minecraft:glass", sea.x, sea.z));
    console(&format!("execute at Acie run tp Acie {} 69 {}", sea.x, sea.z));
    bot.pause(1500).await;
    let top = BlockPos::new(sea.x + 3, 64, sea.z);
    assert_eq!(bot.block_at(top), "Water", "the top of the sea at {top:?}");
    console(&format!("execute at Acie run setblock {} 66 {} minecraft:lava", top.x, top.z));
    bot.pause(6000).await;
    assert_eq!(bot.block_at(BlockPos::new(top.x, 65, top.z)), "Lava", "the lava ran down to the sea");
    assert_eq!(bot.block_at(top), "Water", "lava made no stone of the acid at {top:?}");
    console(&format!("execute at Acie run setblock {} 66 {} minecraft:air", top.x, top.z));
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

    // A sign that goes without being broken takes its warp with it, and one that another
    // sign replaces turns red.
    // Broken signs may or may not have been picked up, so the hand is emptied first.
    console("clear Wendy");
    owner.pause(500).await;
    owner.give("oak_sign", 3).await;
    owner.hold(0).await;
    owner.place_sign(stand, ["[Welcome]", "one", "", ""]).await;
    owner.expect_chat("Success!").await;
    console(&format!("execute at Wendy run setblock {} {} {} minecraft:air", sign.x, sign.y, sign.z));
    owner.pause(3000).await;
    owner.command_says("ob warps", "no warps available yet").await;
    owner.forget();
    owner.place_sign(stand, ["[Welcome]", "two", "", ""]).await;
    owner.expect_chat("Success!").await;
    let second = BlockPos::new(stand.x, stand.y, stand.z + 1);
    console(&format!("execute at Wendy run setblock {} {} {} minecraft:stone", second.x, second.y, second.z));
    owner.forget();
    owner.place_sign(second, ["[Welcome]", "three", "", ""]).await;
    owner.expect_chat("Old warp sign deactivated").await;
    owner.pause(3000).await;
    let text = owner.block_entity(sign);
    assert!(text.contains("red") && text.contains("two"), "the first sign is red and keeps its text: {text}");
    owner.leave();
    visitor.leave();
}

/// The plugin's data folder on the bots' server.
fn data_folder() -> std::path::PathBuf {
    let log = std::path::PathBuf::from(std::env::var("BOT_LOG").expect("BOT_LOG is not set: use run.sh"));
    log.parent().unwrap().join("plugins/data/bentobox")
}

async fn a_challenge_takes_blocks_and_mobs() {
    let bot = island("Tess").await;
    // A challenge like those of the file, added to it.
    let file = data_folder().join("challenges/default.json");
    let mut all: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).expect("the challenges")).unwrap();
    let challenge = serde_json::json!({
        "uniqueId": "offering", "friendlyName": "Offering", "deployed": true, "description": [], "icon": "", "order": 99, "challengeType": "ISLAND",
        "environment": [], "level": "", "repeatable": true,
        "requirements": {"parameters": {
            "requiredBlocks": {"GOLD_BLOCK": 2}, "removeBlocks": true, "requiredEntities": {"COW": 1}, "removeEntities": true, "searchRadius": 8
        }}
    });
    all["challengeList"].as_array_mut().unwrap().push(challenge);
    std::fs::write(&file, all.to_string()).unwrap();
    console("oba challenges reload");
    bot.pause(1000).await;
    let below = bot.block_below();
    let at = |dx: i32| BlockPos::new(below.x + dx, below.y + 3, below.z);
    for dx in [2, 3, 5] {
        let pos = at(dx);
        console(&format!("execute at Tess run setblock {} {} {} minecraft:gold_block", pos.x, pos.y, pos.z));
    }
    console("execute at Tess run setblock ~2 ~-1 ~2 minecraft:stone");
    console("execute at Tess run summon minecraft:cow ~2 ~ ~2");
    bot.pause(1500).await;
    assert_eq!(bot.mobs("Cow").len(), 1, "the cow is there");
    bot.command("ob challenges complete offering");
    bot.expect_chat("You completed the").await;
    bot.pause(1500).await;
    let left: Vec<String> = [2, 3, 5].map(|dx| bot.block_at(at(dx))).into();
    assert_eq!(left, ["Air", "Air", "GoldBlock"], "the nearest two are taken");
    assert!(bot.mobs("Cow").is_empty(), "and the cow");
    bot.command_says("ob challenges complete offering", "You still need").await;
    assert_eq!(bot.block_at(at(5)), "GoldBlock", "nothing is taken for nothing");
    bot.leave();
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

async fn a_game_has_its_own_challenges_also_in_its_nether() {
    let file = data_folder().join("challenges/bskyblock.json");
    // As Java writes its types, and for the nether only.
    let own = serde_json::json!({"challengeList": [{
        "uniqueId": "hotstone", "friendlyName": "Hot Stone", "deployed": true, "description": [], "icon": "", "order": 1, "challengeType": "ISLAND_TYPE",
        "environment": ["NETHER"], "level": "", "repeatable": true,
        "requirements": {"parameters": {"requiredBlocks": {"GOLD_BLOCK": 1}, "removeBlocks": true, "searchRadius": 5}}
    }], "challengeLevelList": []});
    std::fs::write(&file, own.to_string()).unwrap();
    console("bsbadmin challenges reload");
    let bot = Bot::join("Nils").await;
    console("op Nils");
    bot.pause(1000).await;
    bot.command("island create default");
    bot.expect_chat("Your island is ready").await;
    bot.pause(2000).await;
    bot.command("island challenges");
    let panel = bot.panel("Challenges Menu").await;
    assert!(panel.has("Hot Stone") && !panel.has("Apple Picker"), "BSkyBlock has its own");
    panel.close();
    bot.command_says("island challenges complete hotstone", "wrong environment").await;
    bot.command_says("ob challenges complete hotstone", "Unknown challenge").await;
    bot.command("bsbadmin tpnether Nils");
    bot.pause(5000).await;
    bot.command_says("island challenges complete hotstone", "You still need").await;
    let below = bot.block_below();
    let gold = BlockPos::new(below.x, below.y + 4, below.z);
    console(&format!("execute at Nils run setblock {} {} {} minecraft:gold_block", gold.x, gold.y, gold.z));
    bot.pause(1000).await;
    assert_eq!(bot.block_at(gold), "GoldBlock");
    bot.command_says("island challenges complete hotstone", "You completed the").await;
    bot.pause(1000).await;
    assert_eq!(bot.block_at(gold), "Air", "it is taken in the nether");
    bot.leave();
    // The others go back to the file they share.
    std::fs::remove_file(&file).unwrap();
    console("bsbadmin challenges reload");
}

async fn challenge_is_completed_with_items() {
    let bot = island("Chloe").await;
    // Apples with a name of their own are not the plain ones that are asked for.
    console("give Chloe minecraft:apple[custom_name=\"Odd\"] 5");
    bot.pause(1000).await;
    assert_eq!(bot.count_of("Apple"), 5);
    bot.command_says("ob challenges complete applecollector", "do not have enough").await;
    console("clear Chloe");
    bot.pause(500).await;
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
    let mut log = String::new();
    // Asked again if the new island's own blocks are still being counted.
    for _ in 0..8 {
        console("oba level Larry");
        bot.pause(4000).await;
        log = Bot::server_log();
        if log.contains("Level Log for island in OneBlock") {
            break;
        }
    }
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

/// Where the test box for the blueprint scenarios is, by its lowest corner, and what is
/// in it: a stone floor with a bedrock block in the middle, and on it a chest with a
/// named, enchanted sword, a sign with a red line, a wall torch on a block, a lit nether
/// portal in its frame and a red baby sheep called Dolly.
struct TestBox {
    x: i32,
    y: i32,
    z: i32,
    /// The place in the box that a paste puts where the admin stands.
    origin: (i32, i32, i32),
}

impl TestBox {
    const BEDROCK: (i32, i32, i32) = (2, 0, 2);
    const CHEST: (i32, i32, i32) = (1, 1, 1);
    const SIGN: (i32, i32, i32) = (2, 1, 1);
    const TORCH: (i32, i32, i32) = (3, 1, 1);
    const FRAME: (i32, i32, i32) = (0, 1, 4);
    const PORTAL: [(i32, i32, i32); 2] = [(1, 2, 4), (2, 4, 4)];
    const SHEEP: (i32, i32, i32) = (3, 1, 3);

    fn at(&self, (x, y, z): (i32, i32, i32)) -> BlockPos {
        BlockPos::new(self.x + x, self.y + y, self.z + z)
    }
}

/// Runs a command for an operator and gives the server a moment.
async fn run(bot: &Bot, command: &str) {
    bot.command(command);
    bot.pause(350).await;
}

/// Puts the bot in the middle of a block, on the block below it, and waits until it
/// stands there: on a busy machine the bot can hear of the teleport before it hears of
/// the block it is to stand on, and fall.
async fn stand_in(bot: &Bot, pos: BlockPos) {
    for _ in 0..5 {
        run(bot, &format!("tp @s {} {} {}", f64::from(pos.x) + 0.5, pos.y, f64::from(pos.z) + 0.5)).await;
        bot.pause(700).await;
        let at = bot.position();
        let there = |a: f64, b: i32| (a - f64::from(b) - 0.5).abs() < 0.3;
        if there(at.x, pos.x) && there(at.z, pos.z) && (at.y - f64::from(pos.y)).abs() < 0.2 {
            return;
        }
        bot.pause(1000).await;
    }
    panic!("{} could not stand in {pos:?}, but is at {:?}", bot.name, bot.position());
}

/// An operator with a BSkyBlock island, the test box built beside it, and the box copied
/// to the operator's clipboard with the bedrock block as its origin.
async fn copied_box(name: &str) -> (Bot, TestBox) {
    let bot = Bot::join(name).await;
    console(&format!("op {name}"));
    bot.command("island");
    bot.panel("Pick").await.click("The Original SkyBlock");
    bot.expect_chat("Your island is ready").await;
    bot.pause(2500).await;
    for _ in 0..50 {
        if bot.block_at(bot.block_below()) != "Air" && bot.block_at(bot.block_below()) != "" {
            break;
        }
        bot.pause(200).await;
    }
    assert_ne!(bot.block_at(bot.block_below()), "Air", "{name} stands on the new island");
    run(&bot, "gamemode creative").await;
    // Nothing is copied before the corners are set.
    bot.command_says("bsb blueprint copy", "Set pos1 and pos2 first!").await;
    bot.command_says("bsb blueprint origin", "Set pos1 and pos2 first!").await;

    let home = bot.block_below();
    let b = TestBox { x: home.x + 20, y: home.y + 10, z: home.z, origin: TestBox::BEDROCK };
    let (x, y, z) = (b.x, b.y, b.z);
    let (chest, sign, torch, sheep) = (b.at(TestBox::CHEST), b.at(TestBox::SIGN), b.at(TestBox::TORCH), b.at(TestBox::SHEEP));
    let bedrock = b.at(TestBox::BEDROCK);
    for command in [
        format!("fill {x} {y} {z} {} {y} {} minecraft:stone", x + 4, z + 4),
        format!("setblock {} {} {} minecraft:bedrock", bedrock.x, bedrock.y, bedrock.z),
        format!("setblock {} {} {} minecraft:chest[facing=south]", chest.x, chest.y, chest.z),
        format!(
            "item replace block {} {} {} container.0 with minecraft:diamond_sword[minecraft:custom_name='\"Bot Blade\"',minecraft:enchantments={{sharpness:3}}] 1",
            chest.x, chest.y, chest.z
        ),
        format!("setblock {} {} {} minecraft:oak_sign[rotation=0]", sign.x, sign.y, sign.z),
        format!("data merge block {} {} {} {{front_text:{{messages:[{{text:\"Hello\",color:\"red\"}},\"two\",\"\",\"\"]}}}}", sign.x, sign.y, sign.z),
        format!("setblock {} {} {} minecraft:stone", torch.x, torch.y, torch.z - 1),
        format!("setblock {} {} {} minecraft:wall_torch[facing=south]", torch.x, torch.y, torch.z),
        // A portal frame four wide and five high, with the portal inside it.
        format!("fill {x} {} {} {} {} {} minecraft:obsidian", y + 1, z + 4, x + 3, y + 5, z + 4),
        format!("fill {} {} {} {} {} {} minecraft:nether_portal[axis=x]", x + 1, y + 2, z + 4, x + 2, y + 4, z + 4),
        format!(
            "summon minecraft:sheep {} {} {} {{Age:-24000,Color:14b,CustomName:'\"Dolly\"',NoAI:1b}}",
            f64::from(sheep.x) + 0.5,
            sheep.y,
            f64::from(sheep.z) + 0.5
        ),
        // A block under each of the two corners to stand on, outside the box.
        format!("setblock {} {} {} minecraft:glass", x - 1, y - 1, z - 1),
        format!("setblock {} {} {} minecraft:glass", x + 5, y + 5, z + 5),
    ] {
        run(&bot, &command).await;
    }
    stand_in(&bot, BlockPos::new(x - 1, y, z - 1)).await;
    bot.command_says("bsb blueprint pos1", "Position 1 set at").await;
    // The same place cannot be both corners.
    bot.command_says("bsb blueprint pos2", "Set a different location").await;
    stand_in(&bot, BlockPos::new(x + 5, y + 6, z + 5)).await;
    bot.command_says("bsb blueprint pos2", "Position 2 set at").await;
    // The origin is the block looked at, and there is none in the sky.
    let up = bot.position();
    bot.look_at(azalea::Vec3::new(up.x, up.y + 50.0, up.z)).await;
    bot.command_says("bsb blueprint origin", "Look at block within 20 blocks").await;
    // Standing on the floor and looking down at the bedrock makes it the origin.
    stand_in(&bot, BlockPos::new(bedrock.x - 1, bedrock.y + 1, bedrock.z)).await;
    bot.look_at(azalea::Vec3::new(f64::from(bedrock.x) + 0.5, f64::from(bedrock.y) + 1.0, f64::from(bedrock.z) + 0.5)).await;
    bot.forget();
    bot.command("bsb blueprint origin");
    bot.pause(1500).await;
    assert!(bot.heard("Success"), "the bedrock looked at becomes the origin");
    let mut b = b;
    b.origin = TestBox::BEDROCK;
    bot.command_says("bsb blueprint copy", "blocks to clipboard").await;
    (bot, b)
}

/// Checks that a copy of the test box stands with its lowest corner at `corner`.
async fn check_box(bot: &Bot, corner: BlockPos, with_sheep: bool) {
    let at = |(x, y, z): (i32, i32, i32)| BlockPos::new(corner.x + x, corner.y + y, corner.z + z);
    assert_eq!(bot.block_at(at(TestBox::BEDROCK)), "Bedrock", "the bedrock in the floor");
    assert_eq!(bot.block_at(at((0, 0, 0))), "Stone", "the floor");
    assert_eq!(bot.block_at(at((4, 0, 4))), "Stone", "the floor's far corner");
    assert_eq!(bot.block_at(at(TestBox::TORCH)), "WallTorch", "the torch on its block");
    assert_eq!(bot.block_at(at(TestBox::FRAME)), "Obsidian", "the portal's frame");
    for cell in TestBox::PORTAL {
        assert_eq!(bot.block_at(at(cell)), "NetherPortal", "the portal inside its frame");
    }
    assert_eq!(bot.block_at(at(TestBox::SIGN)), "OakSign");
    let text = bot.block_entity(at(TestBox::SIGN));
    assert!(text.contains("Hello") && text.contains("red") && text.contains("two"), "the sign keeps its text and colour: {text}");
    assert_eq!(bot.block_at(at(TestBox::CHEST)), "Chest");
    let items = bot.container_at(at(TestBox::CHEST)).await;
    let sword = items.iter().find(|item| item.kind == "DiamondSword").unwrap_or_else(|| panic!("the chest holds the sword, not {items:?}"));
    assert_eq!(sword.slot, 0, "in the slot it was in");
    assert!(sword.name.contains("Bot Blade"), "the sword keeps its name: {sword:?}");
    assert!(sword.styled.contains("Sharpness: 3"), "the sword keeps its enchantment: {sword:?}");
    if with_sheep {
        // A pasted mob is made a baby a moment after it is spawned.
        bot.pause(3000).await;
        let place = at(TestBox::SHEEP);
        let sheep = bot.mobs("Sheep");
        let near = |mob: &&crate::bot::Mob| (mob.position.x - f64::from(place.x) - 0.5).abs() < 2.0 && (mob.position.z - f64::from(place.z) - 0.5).abs() < 2.0 && (mob.position.y - f64::from(place.y)).abs() < 3.0;
        let dolly = sheep.iter().find(near).unwrap_or_else(|| panic!("a sheep stands in the pasted box at {place:?}, of {sheep:?}"));
        assert!(dolly.name.contains("Dolly"), "the sheep keeps its name: {dolly:?}");
        assert_eq!(dolly.data.get(&18).map(String::as_str), Some("Byte(14)"), "the sheep is still red: {dolly:?}");
        assert!(dolly.baby, "the sheep is still a baby: {dolly:?}");
    }
}

async fn blueprint_is_copied_and_pasted_with_what_is_in_it() {
    let (bot, b) = copied_box("Copycat").await;
    // The box as built is what the checks expect, so a failure below is the paste's.
    check_box(&bot, b.at((0, 0, 0)), true).await;
    // Pasted somewhere else: the origin goes where the admin stands.
    let there = BlockPos::new(b.x + 2, b.y + 12, b.z + 14);
    run(&bot, &format!("setblock {} {} {} minecraft:glass", there.x, there.y - 1, there.z)).await;
    stand_in(&bot, there).await;
    bot.forget();
    bot.command("bsb blueprint paste");
    bot.expect_chat("Pasting...").await;
    bot.expect_chat("Success").await;
    bot.pause(1500).await;
    // The origin is where the admin stood.
    check_box(&bot, BlockPos::new(there.x - b.origin.0, there.y - b.origin.1, there.z - b.origin.2), true).await;
    bot.leave();
}

/// The bot server's folder of BSkyBlock blueprints.
fn blueprints_folder() -> std::path::PathBuf {
    let log = std::path::PathBuf::from(std::env::var("BOT_LOG").expect("BOT_LOG is not set: use run.sh"));
    log.parent().expect("the server's folder").join("plugins/data/bentobox/bskyblock/blueprints")
}

async fn blueprint_is_saved_loaded_made_into_an_island_and_deleted() {
    let (bot, b) = copied_box("Saver").await;
    let file = blueprints_folder().join("bottest.blueprint");
    bot.command_says("bsb blueprint save bottest", "Success").await;
    let saved = std::fs::read_to_string(&file).unwrap_or_else(|error| panic!("{} was written: {error}", file.display()));
    let json = saved.trim_start();
    assert!(json.starts_with('{') && json.contains("\"bedrock\"") && json.contains("minecraft:bedrock"), "the file is plain JSON with a bedrock block: {:.300}", json);
    assert!(json.contains("minecraft:nether_portal") && json.contains("Bot Blade"), "the file has the portal and the sword");
    let listed = bot.command_says("bsb blueprint list", "bottest").await;
    assert_eq!(listed.trim(), "bottest");
    // Saving over it asks first.
    bot.forget();
    bot.command("bsb blueprint save bottest");
    bot.answer_dialog(0).await;
    bot.expect_chat("Success").await;

    // Loaded into a fresh clipboard, it pastes as the copy did.
    bot.command_says("bsb blueprint load nosuchthing", "Could not load that file").await;
    bot.command_says("bsb blueprint load bottest", "Success").await;
    let there = BlockPos::new(b.x + 2, b.y + 12, b.z + 14);
    run(&bot, &format!("setblock {} {} {} minecraft:glass", there.x, there.y - 1, there.z)).await;
    stand_in(&bot, there).await;
    bot.forget();
    bot.command("bsb blueprint paste");
    bot.expect_chat("Success").await;
    bot.pause(1500).await;
    check_box(&bot, BlockPos::new(there.x - b.origin.0, there.y - b.origin.1, there.z - b.origin.2), false).await;

    // A bundle that names the blueprint makes islands of it, once the files are read again.
    let bundle = r#"{"uniqueId":"bottest","icon":"STONE","displayName":"Bot Test","description":["Made by a bot"],"requirePermission":false,"blueprints":{"NORMAL":"bottest"},"slot":5}"#;
    std::fs::write(blueprints_folder().join("bottest.json"), bundle).expect("write the bundle");
    bot.command_says("bsb reload", "Languages reloaded").await;
    let player = Bot::join("Settler").await;
    player.command("island create bottest");
    player.expect_chat("Your island is ready").await;
    player.pause(3000).await;
    let feet = player.block_below();
    assert_ne!(player.block_at(feet), "Air", "the player stands on the island at {:?}", player.position());
    let height = player.position().y;
    player.pause(1500).await;
    assert!((player.position().y - height).abs() < 0.1 && player.deaths() == 0, "the player stands safely");
    // The island is the box: its bedrock, chest and portal are around the player.
    let mut around = Vec::new();
    for x in -6..=6 {
        for y in -6..=6 {
            for z in -6..=6 {
                around.push(player.block_at(BlockPos::new(feet.x + x, feet.y + y, feet.z + z)));
            }
        }
    }
    for kind in ["Bedrock", "Chest", "Obsidian", "NetherPortal", "WallTorch", "OakSign"] {
        assert!(around.iter().any(|block| block == kind), "the island has the box's {kind}");
    }
    player.leave();

    // Deleted, after the admin says yes.
    bot.forget();
    bot.command("bsb blueprint delete bottest");
    bot.answer_dialog(0).await;
    bot.expect_chat("Successfully deleted blueprint").await;
    assert!(!file.exists(), "the file is gone");
    bot.command_says("bsb blueprint delete bottest", "does not exist").await;
    bot.leave();
}

async fn each_game_has_its_own_inventory() {
    let bot = Bot::join("Swan").await;
    // In the main world: plain items, one with data of its own, and experience.
    bot.give("apple", 5).await;
    bot.give("diamond_sword[custom_name='Excalibur',enchantments={sharpness:3}]", 1).await;
    console("experience add Swan 7 levels");
    bot.pause(1000).await;
    assert_eq!((bot.count_of("Apple"), bot.count_of("DiamondSword")), (5, 1), "the bot has its things");
    // A game starts with nothing.
    bot.command("ob");
    bot.expect_chat("Your island is ready").await;
    bot.pause(2500).await;
    assert_eq!((bot.count_of("Apple"), bot.count_of("DiamondSword")), (0, 0), "they stay behind");
    bot.give("bread", 3).await;
    // Another game does not have the first one's things.
    bot.command("island");
    bot.panel("Pick").await.click("The Original SkyBlock");
    bot.expect_chat("Your island is ready").await;
    bot.pause(3000).await;
    assert_eq!((bot.count_of("Apple"), bot.count_of("Bread")), (0, 0), "nor the first game's");
    bot.give("carrot", 2).await;
    bot.command("ob");
    bot.pause(4000).await;
    assert_eq!((bot.count_of("Bread"), bot.count_of("Carrot")), (3, 0), "back in the first game");
    // Leaving the server from a game and coming back changes nothing.
    bot.leave();
    tokio::time::sleep(std::time::Duration::from_secs(3)).await;
    let bot = Bot::join("Swan").await;
    bot.pause(5000).await;
    assert_eq!((bot.count_of("Bread"), bot.count_of("Apple")), (3, 0), "after joining again");
    // Back in the main world the bot has its first things again.
    let other = Bot::join("Lake").await;
    console("tp Swan Lake");
    bot.pause(4000).await;
    assert_eq!((bot.count_of("Apple"), bot.count_of("DiamondSword"), bot.count_of("Bread")), (5, 1, 0), "in the main world again");
    let saved = std::fs::read_to_string(saved_states()).expect("the record of the bot");
    assert!(saved.contains("Excalibur") && saved.contains("sharpness"), "the sword was saved with its name and enchantment");
    // The server's own answer about the experience: it was 7 levels.
    console("experience query Swan levels");
    bot.pause(1000).await;
    assert!(Bot::server_log().contains("Swan has 7 experience levels"), "the experience is back");
    other.leave();
    bot.leave();
}

/// The one record InvSwitcher has that mentions the sword.
fn saved_states() -> std::path::PathBuf {
    let folder = data_folder().join("database/InvSwitcher/InventoryStorage");
    let files = std::fs::read_dir(&folder).expect("InvSwitcher's records").flatten().map(|file| file.path());
    files.into_iter().find(|file| std::fs::read_to_string(file).is_ok_and(|text| text.contains("Excalibur"))).expect("a record with the sword")
}

/// The phase at the end of the index, made into one where each block is known beforehand.
const KNOWN_PHASE: &str = "'15500':
  name: Known
  icon: STONE
  biome: PLAINS
  fixedBlocks:
    0: STONE
    1: GLOW_LICHEN
    2: WATER
    3: STONE
  blocks:
    STONE: 1
  mobs:
    COW: 1000000
";

/// The middle of a block, as commands want it: -2 is from -2 to -1, so its middle is -1.5.
fn mid(block: i32) -> f64 {
    f64::from(block) + 0.5
}

async fn magic_blocks_of_every_kind() {
    let bot = island("Magda").await;
    console("op Magda");
    std::fs::write(data_folder().join("oneblock/phases/15500_dappled_forest.yml"), KNOWN_PHASE).unwrap();
    console("oba reload");
    bot.pause(2000).await;
    console("oba setcount Magda 15500");
    bot.pause(1000).await;
    let magic = bot.block_below();
    let up = |dy: i32| BlockPos::new(magic.x, magic.y + dy, magic.z);
    // Beside the magic block, to leave the space over it free.
    let stand = BlockPos::new(magic.x + 2, magic.y, magic.z);
    console(&format!("execute at Magda run setblock {} {} {} minecraft:bedrock", stand.x, stand.y, stand.z));
    console(&format!("execute at Magda run tp Magda {} {} {}", mid(stand.x), stand.y + 1, mid(stand.z)));
    bot.pause(1500).await;

    // A plant with nothing to cling to gets a block to grow on.
    bot.mine(magic).await;
    bot.pause(500).await;
    let around = [(0, 1, 0), (0, 0, -1), (1, 0, 0), (0, 0, 1), (-1, 0, 0), (0, -1, 0)];
    let around = around.map(|(x, y, z)| bot.block_at(BlockPos::new(magic.x + x, magic.y + y, magic.z + z)));
    assert_eq!((bot.block_at(magic), around[0].as_str()), ("MossBlock".into(), "GlowLichen"), "{around:?}");
    // Taking up a magic block of water with a bucket brings the next one.
    bot.mine(magic).await;
    bot.pause(500).await;
    assert_eq!(bot.block_at(magic), "Water");
    bot.give("bucket", 1).await;
    for slot in 0..9 {
        if bot.held() == "Bucket" {
            break;
        }
        bot.hold(slot).await;
    }
    bot.use_on_fluid(magic).await;
    assert_eq!(bot.block_at(magic), "Stone", "the next block is in place of the water");
    assert_eq!(bot.count_of("WaterBucket"), 1, "and the bucket is full");
    bot.command_says("ob count", "15503").await;

    // A mob leaves the magic block, is not counted, and breaks what it would be stuck in.
    // From one block lower, where the glass is not in the way: the bot's aim can slip to it.
    for (dy, block) in [(-1, "bedrock"), (0, "air")] {
        console(&format!("execute at Magda run setblock {} {} {} minecraft:{block}", stand.x, stand.y + dy, stand.z));
    }
    console(&format!("execute at Magda run setblock {} {} {} minecraft:glass", magic.x, magic.y + 1, magic.z));
    bot.pause(500).await;
    let began = std::time::Instant::now();
    bot.mine(magic).await;
    println!("  mined it in {:?} from {:?}", began.elapsed(), bot.position());
    bot.pause(1000).await;
    for waited in 1..=5 {
        if !bot.mobs("Cow").is_empty() {
            break;
        }
        println!("  no cow after {waited} s: {} over the magic block, which is {}", bot.block_at(up(1)), bot.block_at(magic));
        bot.pause(1000).await;
    }
    assert_eq!(bot.mobs("Cow").len(), 1, "a cow came out of the block");
    assert_eq!((bot.block_at(magic), bot.block_at(up(1))), ("Stone".into(), "Air".into()), "the block is still there and the glass is gone");
    bot.command_says("ob count", "15503").await;

    // A magic block that something has taken away can be put back.
    console(&format!("execute at Magda run setblock {} {} {} minecraft:air", magic.x, magic.y, magic.z));
    bot.pause(1000).await;
    bot.command_says("ob respawnblock", "respawned").await;
    bot.pause(500).await;
    assert_ne!(bot.block_at(magic), "Air", "the magic block is back");
    bot.leave();
}

async fn a_nether_without_islands_and_one_with_a_roof() {
    let portal = |bot: &Bot| {
        let at = bot.position();
        let (x, y, z) = (at.x.floor() as i32, at.y.floor() as i32, at.z.floor() as i32);
        let name = "Nell";
        console(&format!("execute at {name} run fill {} {} {z} {} {} {z} minecraft:obsidian", x - 1, y - 1, x + 2, y + 3));
        console(&format!("execute at {name} run fill {x} {y} {z} {} {} {z} minecraft:nether_portal", x + 1, y + 2));
    };
    // BSkyBlock's nether has islands, under a roof.
    let bot = Bot::join("Nell").await;
    console("op Nell");
    bot.pause(1000).await;
    bot.command("island create default");
    bot.expect_chat("Your island is ready").await;
    bot.pause(2000).await;
    portal(&bot);
    bot.pause(12000).await;
    let at = bot.position();
    assert_eq!(bot.block_at(BlockPos::new(at.x.floor() as i32, 255, at.z.floor() as i32)), "Bedrock", "there is a roof over {at:?}");
    // AcidIsland's, in these tests, is an ordinary one.
    bot.command("ai");
    let panel = bot.panel("Pick").await;
    panel.click("The Original AcidIsland");
    bot.forget();
    bot.expect_chat("Your island is ready").await;
    bot.pause(3000).await;
    let home = bot.position();
    portal(&bot);
    bot.pause(12000).await;
    let there = bot.position();
    assert!(there.x.abs() < 40.0 && there.z.abs() < 40.0, "everyone arrives near the middle of it: {there:?}");
    let around: Vec<String> = (1..30).map(|down| bot.block_at(BlockPos::new(there.x.floor() as i32, there.y.floor() as i32 - down, there.z.floor() as i32))).collect();
    assert!(around.iter().any(|block| block == "Netherrack"), "it has the server's own terrain: {around:?}");
    portal(&bot);
    let near_home = |at: &azalea::Vec3| (at.x - home.x).abs() < 20.0 && (at.z - home.z).abs() < 20.0;
    for waited in 0..40 {
        if near_home(&bot.position()) {
            println!("  [Nell] is home after {waited} seconds");
            break;
        }
        bot.pause(1000).await;
    }
    let back = bot.position();
    assert!(near_home(&back), "a portal leads home: {back:?}, not {home:?}");
    bot.leave();
}

async fn flags_guard_things_fire_and_blasts() {
    // The tests' config has TNT damage off, and picking up items for the team only.
    let owner = island("Percy").await;
    let magic = owner.block_below();
    let set = |dx: i32, dy: i32, dz: i32, block: &str| {
        console(&format!("execute at Percy run setblock {} {} {} minecraft:{block}", magic.x + dx, magic.y + dy, magic.z + dz));
        BlockPos::new(magic.x + dx, magic.y + dy, magic.z + dz)
    };
    for (dx, dz) in [(2, 0), (3, 0), (4, 0), (2, 1), (3, 1), (4, 1)] {
        set(dx, 0, dz, "bedrock");
    }
    let visitor = Bot::join("Verity").await;
    console(&format!("execute at Percy run tp Verity {} {} {}", mid(magic.x + 3), magic.y + 1, mid(magic.z)));
    visitor.pause(2500).await;

    // Fire.
    let stone = set(4, 1, 0, "stone");
    visitor.give("flint_and_steel", 1).await;
    visitor.hold(0).await;
    assert_eq!(visitor.held(), "FlintAndSteel");
    visitor.forget();
    visitor.place_against(stone, Direction::Up).await;
    visitor.expect_action_bar("protected").await;
    assert_eq!(visitor.block_at(BlockPos::new(stone.x, stone.y + 1, stone.z)), "Air", "nothing burns");

    // Armour stands.
    console(&format!("execute at Percy run summon minecraft:armor_stand {} {} {}", mid(magic.x + 2), magic.y + 1, mid(magic.z + 1)));
    visitor.pause(1500).await;
    visitor.forget();
    visitor.attack_nearest("ArmorStand");
    visitor.expect_action_bar("protected").await;
    visitor.attack_nearest("ArmorStand");
    visitor.pause(1000).await;
    assert_eq!(visitor.mobs("ArmorStand").len(), 1, "the armour stand is still there");

    // Items on the ground.
    let pick_up = format!("summon minecraft:item ~ ~ ~ {{Item:{{id:\"minecraft:apple\",count:1}}}}");
    console(&format!("execute at Verity run {pick_up}"));
    visitor.pause(3000).await;
    assert_eq!(visitor.count_of("Apple"), 0, "the visitor leaves the apple");
    console(&format!("execute at Percy run {pick_up}"));
    owner.pause(3000).await;
    assert!(owner.count_of("Apple") >= 1, "the owner may have it");

    // Ender pearls.
    visitor.give("ender_pearl", 1).await;
    for slot in 0..9 {
        if visitor.held() == "EnderPearl" {
            break;
        }
        visitor.hold(slot).await;
    }
    let before = visitor.position();
    visitor.forget();
    // Out of reach, or the client would click the block and keep the pearl.
    let wall = set(10, 2, 0, "bedrock");
    // Pearls do not fly straight, so there is a wall to hit all round it.
    console(&format!(
        "execute at Percy run fill {} {} {} {} {} {} minecraft:bedrock",
        wall.x,
        wall.y - 2,
        wall.z - 2,
        wall.x,
        wall.y + 2,
        wall.z + 2
    ));
    visitor.pause(1000).await;
    visitor.use_on_fluid(wall).await;
    visitor.pause(1000).await;
    println!("  {} pearls left, thrown from {before:?}, now at {:?}", visitor.count_of("EnderPearl"), visitor.position());
    visitor.expect_action_bar("Enderpearl use disabled").await;
    assert_eq!(visitor.count_of("EnderPearl"), 0, "it was thrown");
    visitor.pause(1000).await;
    let after = visitor.position();
    assert!((after.x - before.x).abs() < 0.5 && (after.z - before.z).abs() < 0.5, "the pearl takes nobody anywhere: {before:?}, {after:?}");

    // Campfires, and a burning arrow at TNT.
    let campfire = set(4, 1, 1, "campfire");
    visitor.pause(500).await;
    visitor.forget();
    visitor.place_against(campfire, Direction::Up).await;
    visitor.expect_action_bar("protected").await;
    console("clear Verity");
    console("give Verity minecraft:bow[enchantments={flame:1}]");
    visitor.give("arrow", 5).await;
    console(&format!("execute at Percy run fill {0} {1} {2} {0} {3} {4} minecraft:tnt", wall.x, wall.y - 2, wall.z - 2, wall.y + 2, wall.z + 2));
    visitor.hold(0).await;
    assert_eq!(visitor.held(), "Bow");
    visitor.forget();
    visitor.shoot_at(wall.center()).await;
    visitor.expect_action_bar("TNT").await;
    assert!(visitor.count_of("Arrow") < 5, "it was shot");
    assert!(visitor.mobs("Tnt").is_empty(), "no TNT is lit");
    // Nor does an arrow press a button.
    let button = set(5, 2, 0, "oak_button[face=wall,facing=west]");
    console(&format!("setblock {} {} {} minecraft:bedrock", button.x + 1, button.y, button.z));
    set(5, 2, 0, "oak_button[face=wall,facing=west]");
    visitor.pause(500).await;
    visitor.forget();
    visitor.shoot_at(azalea::Vec3::new(mid(button.x) + 0.4, f64::from(button.y) + 0.53, mid(button.z))).await;
    visitor.expect_action_bar("Button").await;
    visitor.leave();
    set(5, 2, 0, "air");
    set(6, 2, 0, "air");
    // The owner's arrow lights it.
    console("clear Percy");
    console("give Percy minecraft:bow[enchantments={flame:1}]");
    owner.give("arrow", 5).await;
    owner.hold(0).await;
    owner.shoot_at(wall.center()).await;
    assert!(!owner.mobs("Tnt").is_empty(), "the owner may light it");

    // TNT does nothing here, and a creeper takes blocks, but never the magic block.
    console(&format!("execute at Percy run tp Percy {} {} {}", mid(magic.x), magic.y + 30, mid(magic.z)));
    console("gamemode creative Percy");
    let glass = set(0, 1, 1, "glass");
    console(&format!("execute at Percy run summon minecraft:tnt {} {} {} {{fuse:20}}", mid(magic.x), magic.y + 1, mid(magic.z)));
    owner.pause(6000).await;
    assert_eq!((owner.block_at(glass), owner.block_at(magic)), ("Glass".into(), "GrassBlock".into()), "TNT damage is off");
    console(&format!("execute at Percy run summon minecraft:creeper {} {} {} {{ignited:1b}}", mid(magic.x), magic.y + 1, mid(magic.z)));
    owner.pause(5000).await;
    assert_eq!((owner.block_at(glass), owner.block_at(magic)), ("Air".into(), "GrassBlock".into()), "creeper damage is on");
    console("gamemode survival Percy");
    owner.leave();
}

async fn visitors_come_and_go_unharmed() {
    let owner = island("Odette").await;
    let magic = owner.block_below();
    // A floor to the island's edge, which is 50 blocks from the middle, and beyond.
    let (edge, high) = (magic.x + 50, magic.y + 1);
    let floor = format!("fill {} {} {} {} {} {} minecraft:bedrock", edge - 4, magic.y, magic.z - 1, edge + 4, magic.y, magic.z + 1);
    let visitor = Bot::join("Vasco").await;
    let put = |x: i32, y: i32| console(&format!("execute at Odette run tp Vasco {} {y} {}", mid(x), mid(magic.z)));

    // Told of arriving and leaving.
    visitor.forget();
    put(magic.x, high);
    visitor.expect_chat("Now entering Odette's island").await;
    console(&format!("execute at Odette run {floor}"));
    put(edge + 2, high);
    visitor.expect_chat("Now leaving Odette's island").await;

    // Neither falls nor the void hurt a visitor.
    put(magic.x, high + 20);
    visitor.pause(4000).await;
    assert_eq!((visitor.health(), visitor.deaths()), (20.0, 0), "a fall does not hurt a visitor");
    console(&format!("execute at Odette run tp Vasco {} -60 {}", mid(magic.x + 5), mid(magic.z)));
    // A bot that cannot keep up falls slowly, and the void begins at -128.
    for _ in 0..60 {
        visitor.pause(500).await;
        if visitor.position().y > 100.0 {
            break;
        }
    }
    visitor.pause(2000).await;
    assert_eq!(visitor.deaths(), 0, "nor does the void");
    assert!(visitor.position().y > 100.0, "they are brought back: {:?}", visitor.position());
    // And the owner sees them there: a teleport could leave others seeing them in the void.
    // The owner's own bot is among those it sees.
    let seen: Vec<_> = owner.mobs("Player").iter().map(|player| player.position).collect();
    assert!(seen.len() == 2 && seen.iter().all(|at| at.y > 100.0), "the owner sees the visitor back: {seen:?}");

    assert!(!visitor.heard("to your island"), "it is not theirs");

    // A visitor who dies all the same keeps what they had.
    visitor.give("diamond", 5).await;
    console("experience set Vasco 7 levels");
    visitor.pause(500).await;
    console("kill Vasco");
    visitor.pause(8000).await;
    assert!(visitor.deaths() > 0, "they died");
    assert!(owner.mobs("Item").is_empty(), "nothing was dropped");
    // They have no island, so they are at the game's spawn island or else the server's
    // spawn, where there is ground. What they had belongs to the game, and is there when
    // they are back.
    let stands = visitor.position();
    visitor.pause(1500).await;
    assert!((visitor.position().y - stands.y).abs() < 0.1, "they stand somewhere: {stands:?}, {:?}", visitor.position());
    assert!(!visitor.heard("in progress"), "sent there once");
    put(magic.x, high);
    visitor.pause(2500).await;
    assert_eq!(visitor.count_of("Diamond"), 5, "the visitor still has the diamonds");

    // Monsters near the owner's home are thrown back when they come home.
    console(&format!("execute at Odette run fill {} {} {} {} {} {} minecraft:bedrock", magic.x + 1, magic.y, magic.z - 2, magic.x + 20, magic.y, magic.z + 2));
    console(&format!("execute at Odette run tp Odette {} {high} {}", mid(magic.x + 18), mid(magic.z)));
    owner.pause(1500).await;
    console(&format!("execute at Odette run summon minecraft:husk {} {high} {}", mid(magic.x + 2), mid(magic.z)));
    owner.pause(500).await;
    owner.command("ob");
    owner.pause(1200).await;
    // The server knows where the husk is; the bot does not see it fly.
    console("execute at Odette unless entity @e[type=minecraft:husk,distance=..5] run say the husk was thrown back");
    owner.expect_chat("the husk was thrown back").await;

    // A locked island is closed at its edge.
    console(&format!("execute at Odette run {floor}"));
    put(edge + 2, high);
    visitor.pause(1500).await;
    owner.command("ob lock");
    owner.expect_chat("locked").await;
    visitor.forget();
    visitor.walk_to(BlockPos::new(edge - 3, high, magic.z), 3000).await;
    visitor.expect_chat("This island is locked").await;
    assert!(visitor.position().x >= f64::from(edge), "the visitor is kept out: {:?}", visitor.position());
    owner.leave();
    visitor.leave();
}

async fn leavers_lose_their_things_and_some_commands_are_banned() {
    let owner = Bot::join("Perdita").await;
    owner.command_says("ob", "Perdita is on the island of Perdita").await;
    owner.expect_chat("Your island is ready").await;
    owner.pause(2000).await;
    let high = owner.block_below().y + 1;
    let visit = |name: &str| console(&format!("execute at Perdita run tp {name} ~ {high} ~"));
    let friend = Bot::join("Quinn").await;
    // With no island, the settings are what the world allows, to look at.
    friend.command("ob settings");
    let panel = friend.panel("World Protections").await;
    assert!(!panel.items.iter().any(|item| item.name.trim() == "Settings"), "only the one tab");
    panel.close();
    friend.pause(500).await;
    let join = async |friend: &Bot| {
        owner.command(&format!("ob team invite {}", friend.name));
        friend.answer_dialog(0).await;
        friend.expect_chat(&format!("{} is on the island of Perdita", friend.name)).await;
        friend.pause(3000).await;
        friend.give("diamond", 3).await;
        friend.pause(500).await;
        assert_eq!(friend.count_of("Diamond"), 3, "given while in the game");
    };
    // One who leaves the team loses what they had in the game.
    join(&friend).await;
    friend.command("ob team leave");
    friend.answer_dialog(0).await;
    friend.expect_chat("Quinn left the island of Perdita").await;
    friend.pause(1000).await;
    visit("Quinn");
    friend.pause(2500).await;
    assert_eq!(friend.count_of("Diamond"), 0, "the diamonds are gone");

    // A visitor may not use some commands.
    friend.command("spawner pig");
    friend.expect_action_bar("Command is banned for visitors").await;

    friend.leave();

    // One who is kicked while away has lost it when they return.
    let friend = Bot::join("Quincy").await;
    join(&friend).await;
    friend.leave();
    owner.pause(1500).await;
    owner.command("ob team kick Quincy");
    owner.answer_dialog(0).await;
    owner.expect_chat("Quincy left the island of Perdita").await;
    let friend = Bot::join("Quincy").await;
    visit("Quincy");
    friend.pause(3000).await;
    assert_eq!(friend.count_of("Diamond"), 0, "the diamonds are gone after a kick too");

    // A home that is not safe any more: the block under it is gone.
    console(&format!("execute at Perdita run setblock ~6 {} ~ minecraft:stone", high - 1));
    owner.pause(500).await;
    console(&format!("execute at Perdita run tp Perdita ~6 {high} ~"));
    owner.pause(1500).await;
    let home = owner.position();
    owner.command("ob sethome");
    owner.expect_chat("home has been set").await;
    console(&format!("execute at Perdita run tp Perdita ~-6 {high} ~"));
    owner.pause(1500).await;
    console(&format!("execute at Perdita run setblock ~6 {} ~ minecraft:air", high - 1));
    owner.pause(500).await;
    owner.command("ob");
    owner.pause(3000).await;
    let at = owner.position();
    assert!(at.y > 100.0 && (home.x - at.x).abs() > 1.0 && owner.deaths() == 0, "beside the hole where home was, not {at:?}");

    // Commands at a respawn, and the framework's own command.
    console("kill Perdita");
    owner.expect_chat("Perdita lives again").await;
    owner.pause(1500).await;
    assert!(!owner.heard("Perdita lives again"), "once for each death");
    console("op Perdita");
    owner.pause(1000).await;
    owner.command_says("bentobox version", "Loaded Game Worlds").await;
    owner.expect_chat("oneblock").await;
    owner.expect_chat("ENABLED").await;
    owner.leave();
    friend.leave();
}

async fn an_island_comes_with_its_crafter_and_pot_filled() {
    let bot = Bot::join("Cherry").await;
    bot.command("ai");
    bot.panel("Pick").await.click("Cherry Grove Sanctuary");
    bot.expect_chat("Your island is ready").await;
    bot.pause(4000).await;
    // The hidden room has one crafter, and a pot beside it with an emerald.
    let at = bot.position();
    let (x, y, z) = (at.x.floor() as i32, at.y.floor() as i32, at.z.floor() as i32);
    let mut crafter = None;
    for dy in -16..=8 {
        for dx in -20..=20 {
            for dz in -20..=20 {
                let pos = BlockPos::new(x + dx, y + dy, z + dz);
                if bot.block_at(pos).contains("Crafter") {
                    crafter = Some(pos);
                }
            }
        }
    }
    let crafter = crafter.expect("the island has a crafter");
    let pot = BlockPos::new(crafter.x - 2, crafter.y, crafter.z + 2);
    assert!(bot.block_at(pot).contains("DecoratedPot"), "a pot beside it: {}", bot.block_at(pot));
    for (pos, holds) in [(crafter, "golden_apple"), (pot, "emerald")] {
        console(&format!("execute in minecraft:overworld run say look at {holds}"));
        console(&format!("execute as Cherry at Cherry run data get block {} {} {}", pos.x, pos.y, pos.z));
        bot.pause(1000).await;
        let log = Bot::server_log();
        let after = log.rsplit(&format!("look at {holds}")).next().unwrap_or_default();
        assert!(after.contains(&format!("minecraft:{holds}")), "the block at {pos:?} holds {holds}: {after}");
    }
    bot.leave();
}

/// What the console is told by a command, once it has had time to answer.
async fn console_says(bot: &Bot, command: &str) -> String {
    let before = Bot::server_log().len();
    console(command);
    bot.pause(1000).await;
    Bot::server_log().get(before..).unwrap_or_default().to_string()
}

async fn visitors_potions_touch_nobody_else() {
    let owner = island("Paula").await;
    let visitor = Bot::join("Vinny").await;
    console("gamemode creative Paula");
    // Room to stand apart: a click goes to whoever the bot stands in.
    console("execute at Paula run fill ~-3 ~-1 ~-3 ~3 ~-1 ~3 minecraft:stone keep");
    console("execute at Paula run tp Vinny ~2 ~ ~");
    visitor.pause(2000).await;
    console("execute at Paula run summon minecraft:cow ~1 ~ ~1 {NoAI:1b}");
    visitor.pause(1500).await;
    let cow = "execute as Paula at Paula run data get entity @e[type=minecraft:cow,limit=1,sort=nearest] active_effects";
    let poisoned = async |of: &str| console_says(&visitor, of).await.contains("poison");
    let visitors = "data get entity Vinny active_effects";
    for kind in ["splash", "lingering"] {
        visitor.give(&format!("minecraft:{kind}_potion[potion_contents={{potion:\"minecraft:long_poison\"}}]"), 1).await;
        visitor.forget();
        // Up, to come down on everyone: looking at a block would be a click on it.
        let at = visitor.position();
        let up = azalea::Vec3::new(at.x, at.y + 20.0, at.z);
        if kind == "splash" {
            visitor.shoot_at(up).await;
        } else {
            // Out from under it, as its cloud lies flat where it breaks, and then in.
            tokio::join!(visitor.shoot_at(up), async {
                for _ in 0..100 {
                    visitor.pause(50).await;
                    if !owner.mobs("LingeringPotion").is_empty() {
                        break;
                    }
                }
                console("execute at Paula run tp Vinny ~-3 ~ ~");
            });
            console("execute at Paula run tp Vinny ~2 ~ ~");
        }
        visitor.expect_action_bar("disabled").await;
        visitor.pause(2500).await;
        assert!(poisoned(visitors).await, "the {kind} potion does reach who threw it");
        assert!(!poisoned(cow).await, "the visitor's {kind} potion leaves the cow alone");
        console("effect clear Vinny");
        // The cloud is gone after thirty seconds.
        visitor.pause(if kind == "lingering" { 32_000 } else { 500 }).await;
    }
    // The owner's works on their own cow.
    owner.give("minecraft:splash_potion[potion_contents={potion:\"minecraft:long_poison\"}]", 1).await;
    let at = owner.position();
    owner.shoot_at(azalea::Vec3::new(at.x, at.y + 20.0, at.z)).await;
    owner.pause(1000).await;
    assert!(poisoned(cow).await, "the owner's potion reaches the cow");
    console("kill @e[type=minecraft:cow]");
    owner.leave();
    visitor.leave();
}

async fn a_bat_is_gone_once_it_leaves_its_island() {
    let bot = island("Batty").await;
    for kind in ["bat", "chicken"] {
        console(&format!("execute at Batty run summon minecraft:{kind} ~ ~1 ~ {{NoAI:1b,Tags:[\"strays\"]}}"));
    }
    bot.pause(2500).await;
    let there = async |kind: &str| {
        let said = console_says(&bot, &format!("execute as Batty at Batty if entity @e[type=minecraft:{kind},tag=strays] run say there is a {kind}")).await;
        said.contains(&format!("] there is a {kind}"))
    };
    assert!(there("bat").await && there("chicken").await, "both stay while they are on the island");
    // Out of the protected area, and still near enough to be loaded.
    console("execute at Batty run tp @e[tag=strays] ~60 ~ ~");
    bot.pause(3000).await;
    assert!(there("chicken").await, "other mobs may go where they like");
    assert!(!there("bat").await, "the bat is removed");
    console("kill @e[tag=strays]");
    bot.leave();
}

async fn levels_menus_show_values_and_the_islands_blocks() {
    let bot = island("Vally").await;
    // Named: a block with a value, one only the server's own list has, an item, and nothing.
    bot.command_says("ob value diamond_block", "The value of 'Diamond Block' is: 300").await;
    bot.command_says("ob value poplar_planks", "The value of 'Poplar Planks' is: 1").await;
    bot.command_says("ob value stick", "That item has no value").await;
    bot.command_says("ob value nonsense", "The 'nonsense' does not exist in game").await;

    bot.command("ob value");
    let panel = bot.panel("Block Values").await;
    assert!(panel.has("Acacia Button") && !panel.has("Previous Page"), "the first page, by name");
    panel.click("Next Page");
    bot.pause(1000).await;
    assert!(bot.panel("Block Values").await.has("Previous Page"), "the second page");
    bot.panel("Block Values").await.click("Search");
    bot.expect_chat("Please enter a search value").await;
    bot.say("wall_torch");
    bot.expect_chat("Search value updated").await;
    let panel = bot.panel("Block Values").await;
    for torch in ["Redstone Wall Torch", "Copper Wall Torch"] {
        assert!(panel.has(torch), "{torch} is found");
    }
    assert!(!panel.has("Acacia Button"), "and nothing else");
    panel.close();
    bot.pause(500).await;

    console("execute at Vally run fill ~3 ~ ~3 ~4 ~ ~3 minecraft:diamond_block");
    console("execute at Vally run setblock ~3 ~1 ~3 minecraft:wall_torch");
    bot.pause(500).await;
    bot.command("ob level");
    bot.expect_chat("Island level is").await;
    // From the top ten, the button of the player's own island leads to its blocks.
    bot.command("ob top");
    let top = bot.panel("Top Islands").await;
    let own = top.items.iter().rfind(|item| item.name.contains("Vally's Island")).expect("a button for Vally's own island");
    top.click_item(own);
    let panel = bot.panel("Vally's island").await;
    let diamonds = panel.item("2 x Diamond Block");
    assert!(diamonds.lore.iter().any(|line| line.contains("Calculated value: 600")), "{:?}", diamonds.lore);
    panel.close();
    bot.pause(500).await;
    bot.command("ob detail");
    bot.panel("Vally's island").await.click("All Blocks");
    bot.pause(1000).await;
    bot.panel("Vally's island").await.click("Sort by Name");
    bot.pause(1000).await;
    assert!(bot.panel("Vally's island").await.has("Sort by Value"), "the next order");
    bot.leave();
}

async fn admins_set_block_values_and_reset_a_challenge_for_everyone() {
    let player = island("Ruby").await;
    let admin = Bot::join("Vera").await;
    console("op Vera");
    admin.pause(1000).await;
    // Cancelled first: nothing changes.
    admin.command("oba level setvalue emerald_block 1234");
    admin.answer_dialog(1).await;
    admin.pause(500).await;
    assert!(!player.command_says("ob value emerald_block", "The value of 'Emerald Block' is").await.contains("1234"));
    admin.command("oba level setvalue emerald_block 1234");
    admin.answer_dialog(0).await;
    admin.expect_chat("emerald_block is now worth 1234").await;
    // The games share the file, and it holds the new value.
    player.command_says("ob value emerald_block", "The value of 'Emerald Block' is: 1234").await;
    player.command_says("is value emerald_block", "The value of 'Emerald Block' is: 1234").await;
    admin.command_says("oba reload", "Languages reloaded").await;
    player.command_says("ob value emerald_block", "The value of 'Emerald Block' is: 1234").await;

    admin.command_says("oba challenges complete Ruby cobblegenerator", "You completed the challenge").await;
    admin.command("oba challenges reset * cobblegenerator");
    admin.answer_dialog(0).await;
    admin.expect_chat("for everyone who completed it (1)").await;
    admin.command_says("oba challenges reset Ruby cobblegenerator", "has not been completed yet").await;
    player.leave();
    admin.leave();
}

async fn help_works_by_plugin_name_and_names_are_taken_as_arguments() {
    let owner = island("Hetty").await;
    let boss = Bot::join("Hugo").await;
    console("op Hugo");
    boss.pause(1000).await;
    // Every game answers to its own name, and the plugin to its own.
    for (command, line) in [("oneblock help", "/ob team invite"), ("skyblock help", "/island team invite"), ("acidisland help", "/ai team invite")] {
        owner.command_says(command, line).await;
    }
    boss.command_says("bentobox help", "/bentobox version").await;
    // The server only takes a player's name where it was told to expect one.
    owner.command("ob team invite Hugo");
    owner.pause(1000).await;
    owner.command_says("ob team uninvite Hugo", "Invitation to Hugo withdrawn").await;
    owner.command("ob setname Haven");
    owner.pause(500).await;
    boss.command_says("oba resetname Hetty", "reset Hetty's island name").await;
    owner.leave();
    boss.leave();
}
