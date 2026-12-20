//! Placeholders: `%<game mode>_<name>%` in text an admin writes, filled in for the player
//! who reads it.
//!
//! The names are Java BentoBox's `GameModePlaceholder` list, e.g. `%oneblock_island_name%`.
//! `island_…` is about the island the player owns or is a member of, `visited_island_…`
//! about the island they are standing on. Addons add their own with
//! [`Addon::placeholders`](crate::Addon::placeholders) and
//! [`Addon::placeholder`](crate::Addon::placeholder).
//!
//! There is no PlaceholderAPI on Pumpkin, so the placeholders work in this plugin's own
//! text: locale messages, panels, holograms, the commands of [`Effect::Commands`] and the
//! welcome sign of an island. [`BentoBox::replace_placeholders`] does it for any other
//! text. A placeholder nobody knows is left as it is.
//!
//! [`Effect::Commands`]: crate::Effect::Commands

use crate::addons::AddonSet;
use crate::bentobox::BentoBox;
use crate::commands::{CommandCall, Fail};
use crate::gamemode::GameMode;
use crate::island::Island;
use crate::platform::{Platform, PlayerHandle};
use crate::ranks::RanksManager;
use crate::types::{BlockPos, PlayerId};

/// Who a placeholder is filled in for.
#[derive(Clone, Debug, PartialEq)]
pub struct Viewer {
    pub id: PlayerId,
    /// Their language, for the values that are translated.
    pub language: String,
    /// The world and block they are standing in, if they are online.
    pub place: Option<(String, BlockPos)>,
}

impl Viewer {
    /// A player or the console, where they are now.
    pub fn of<U: PlayerHandle>(user: &U) -> Self {
        let at = user.position();
        let place = user.is_player().then(|| (user.world(), BlockPos::new(at[0].floor() as i32, at[1].floor() as i32, at[2].floor() as i32)));
        Self { id: user.id(), language: user.locale(), place }
    }

    /// A player who is not online, or whose place does not matter.
    pub fn away(id: &PlayerId, language: &str) -> Self {
        Self { id: id.clone(), language: language.to_string(), place: None }
    }

    /// A player taken to be standing at a spot.
    pub fn at(id: &PlayerId, language: &str, world: &str, pos: BlockPos) -> Self {
        Self { place: Some((world.to_string(), pos)), ..Self::away(id, language) }
    }
}

/// What a placeholder about an island can be asked: the part of its name after `island_`,
/// what it is (ending where "the player's island" or "the island the player is standing
/// on" follows), and whether Java has it for the island a player stands on too.
const ISLAND: [(&str, &str, bool); 25] = [
    ("bans_count", "Number of players banned from", true),
    ("center", "Coordinates (x,y,z) of the center of", true),
    ("center_x", "X coordinate of the center of", true),
    ("center_y", "Y coordinate of the center of", true),
    ("center_z", "Z coordinate of the center of", true),
    ("coop_list", "Comma-separated list of coop players on", true),
    ("coops_count", "Number of coop players on", true),
    ("creation_date", "Creation date of", true),
    ("creation_time", "Creation time of", false),
    ("location", "Coordinates (x,y,z) of the protection center of", true),
    ("location_x", "X coordinate of the protection center of", true),
    ("location_y", "Y coordinate of the protection center of", true),
    ("location_z", "Z coordinate of the protection center of", true),
    ("max_homes", "Maximum number of homes on", true),
    ("members_count", "Number of members (rank member and above) on", true),
    ("members_list", "Comma-separated list of the members of", true),
    ("members_max", "Maximum number of members allowed on", true),
    ("coop_max", "Maximum number of coop players allowed on", true),
    ("trust_max", "Maximum number of trusted players allowed on", true),
    ("name", "Name of", true),
    ("owner", "Name of the owner of", true),
    ("protection_range", "Protection range (radius) of", true),
    ("protection_range_diameter", "Protection diameter (twice the range) of", true),
    ("trusted_list", "Comma-separated list of trusted players on", true),
    ("trustees_count", "Number of trusted players on", true),
];

/// The placeholders that are not about one island's own data, with what they are.
const OTHERS: [(&str, &str); 15] = [
    ("deaths", "Number of times the player has died"),
    ("has_island", "Whether the player has an island (true/false)"),
    ("island_distance", "Island spacing distance (half the distance between island centers)"),
    ("island_distance_diameter", "Island spacing diameter (twice the island distance)"),
    ("island_rank", "Rank of the player on their own island"),
    ("island_uuid", "Unique ID of the player's island"),
    ("on_island", "Whether the player is currently on their own island (true/false)"),
    ("owns_island", "Whether the player is the owner of their island (true/false)"),
    ("rank", "Translated rank name of the player on their island"),
    ("resets", "Number of times the player has reset their island"),
    ("resets_left", "Number of island resets the player has remaining (-1 = unlimited)"),
    ("visited_island_rank", "Rank of the player on the island they are standing on"),
    ("visited_island_uuid", "Unique ID of the island the player is standing on"),
    ("world_friendly_name", "Friendly display name of the game mode world"),
    ("world_islands", "Total number of islands in the game mode world"),
];

/// A time in milliseconds since the Unix epoch as `(yyyy-mm-dd, hh:mm)`, in UTC.
fn date_and_time(ms: u64) -> (String, String) {
    let seconds = ms / 1000;
    let (days, of_day) = (seconds / 86_400, seconds % 86_400);
    // Days to a date in the Gregorian calendar, counted in eras of 400 years that start
    // on 1 March.
    let z = days + 719_468;
    let (era, day_of_era) = (z / 146_097, z % 146_097);
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 { shifted_month + 3 } else { shifted_month - 9 };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    (format!("{year:04}-{month:02}-{day:02}"), format!("{:02}:{:02}", of_day / 3600, of_day % 3600 / 60))
}

impl<G: GameMode> BentoBox<G> {
    /// What every placeholder name starts with: the game mode's name in lower case and
    /// an underscore, as in Java.
    pub fn placeholder_prefix(&self) -> String {
        format!("{}_", self.game_mode.name().to_lowercase())
    }

    /// The island a viewer owns or is a member of.
    pub fn viewers_island(&self, viewer: &Viewer) -> Option<Island> {
        self.island_of(&viewer.id)
    }

    /// The island a viewer is standing on: the one whose space they are in, in the game
    /// world or its nether or end.
    pub fn visited_island(&self, viewer: &Viewer) -> Option<Island> {
        let (world, pos) = viewer.place.as_ref()?;
        self.island_at(world, *pos)
    }

    /// Every placeholder there is, as `(name, description)`. The name is whole but for
    /// the `%` around it, e.g. `oneblock_island_name`. The framework's come first, then
    /// each addon's.
    pub fn placeholders(&self) -> Vec<(String, String)> {
        let prefix = self.placeholder_prefix();
        let mut all: Vec<(String, String)> = OTHERS.iter().map(|(name, what)| ((*name).to_string(), (*what).to_string())).collect();
        for (name, what, visited) in ISLAND {
            all.push((format!("island_{name}"), format!("{what} the player's island")));
            if visited {
                all.push((format!("visited_island_{name}"), format!("{what} the island the player is standing on")));
            }
        }
        all.sort();
        all.extend(self.addons.placeholders());
        all.into_iter().map(|(name, what)| (format!("{prefix}{name}"), what)).collect()
    }

    /// The value of one placeholder for a viewer. `name` is without the game mode in
    /// front: `island_name`. `None` if nobody knows it. A placeholder about an island the
    /// viewer does not have, or is not standing on, is empty, as in Java.
    pub fn placeholder(&self, viewer: &Viewer, name: &str) -> Option<String> {
        self.core_placeholder(viewer, name).or_else(|| self.addons.placeholder(self, name, viewer))
    }

    fn core_placeholder(&self, viewer: &Viewer, name: &str) -> Option<String> {
        let settings = self.game_mode.settings();
        let own = || self.viewers_island(viewer);
        let rank = |island: Option<Island>| {
            island.map(|island| self.tr(&viewer.language, &format!("ranks.{}", RanksManager::name(island.rank_of(&viewer.id))), &[])).unwrap_or_default()
        };
        Some(match name {
            "deaths" => self.deaths(&viewer.id).to_string(),
            "resets" => self.resets(&viewer.id).to_string(),
            "resets_left" => self.resets_left(&viewer.id).map_or_else(|| "-1".to_string(), |left| left.to_string()),
            "has_island" => own().is_some().to_string(),
            "owns_island" => own().is_some_and(|island| island.owner.as_ref() == Some(&viewer.id)).to_string(),
            "on_island" => self.visited_island(viewer).is_some_and(|island| self.is_on_own(viewer, &island)).to_string(),
            "rank" | "island_rank" => rank(own()),
            "visited_island_rank" => rank(self.visited_island(viewer)),
            "island_uuid" => own().map(|island| island.unique_id).unwrap_or_default(),
            "visited_island_uuid" => self.visited_island(viewer).map(|island| island.unique_id).unwrap_or_default(),
            "island_distance" => settings.distance_between_islands.to_string(),
            "island_distance_diameter" => (2 * settings.distance_between_islands).to_string(),
            "world_friendly_name" => settings.friendly_name.clone(),
            "world_islands" => self.islands.lock().unwrap().all().filter(|island| island.game_mode == self.game_mode.name()).count().to_string(),
            _ => {
                let (key, visited) = match name.strip_prefix("visited_island_") {
                    Some(key) => (key, true),
                    None => (name.strip_prefix("island_")?, false),
                };
                ISLAND.iter().find(|(known, _, for_visited)| *known == key && (*for_visited || !visited))?;
                let island = if visited { self.visited_island(viewer) } else { own() };
                island.map(|island| self.island_placeholder(viewer, &island, key)).unwrap_or_default()
            }
        })
    }

    /// True if the viewer stands in the protected area of an island whose team they are in.
    fn is_on_own(&self, viewer: &Viewer, island: &Island) -> bool {
        viewer.place.as_ref().is_some_and(|(_, pos)| island.on_island(pos.x, pos.z)) && island.is_team_member(&viewer.id)
    }

    /// One of the [`ISLAND`] values for an island.
    fn island_placeholder(&self, viewer: &Viewer, island: &Island, key: &str) -> String {
        let settings = self.game_mode.settings();
        let names = |wanted: &dyn Fn(i32) -> bool| -> Vec<String> {
            island.members.iter().filter(|(_, rank)| wanted(**rank)).map(|(player, _)| self.name_of(player)).collect()
        };
        let exactly = |wanted: i32| names(&move |rank| rank == wanted);
        let members = || names(&|rank| rank >= RanksManager::MEMBER_RANK);
        let owner = || island.owner.as_ref().map(|owner| self.name_of(owner)).unwrap_or_default();
        let center = island.center;
        let (date, time) = date_and_time(island.created_date);
        match key {
            "bans_count" => exactly(RanksManager::BANNED_RANK).len().to_string(),
            "center" | "location" => format!("{},{},{}", center.x, center.y, center.z),
            "center_x" | "location_x" => center.x.to_string(),
            "center_y" | "location_y" => center.y.to_string(),
            "center_z" | "location_z" => center.z.to_string(),
            "coop_list" => exactly(RanksManager::COOP_RANK).join(","),
            "coops_count" => exactly(RanksManager::COOP_RANK).len().to_string(),
            "creation_date" => date,
            "creation_time" => time,
            "max_homes" => island.max_homes.unwrap_or(settings.max_homes).to_string(),
            "members_count" => members().len().to_string(),
            "members_list" => members().join(","),
            "members_max" => island.max_team_size.unwrap_or(settings.max_team_size).to_string(),
            "coop_max" => island.max_coop_size.unwrap_or(settings.max_coop_size).to_string(),
            "trust_max" => island.max_trusted_size.unwrap_or(settings.max_trusted_size).to_string(),
            "name" => match &island.name {
                Some(name) => name.clone(),
                None => self.tr(&viewer.language, "protection.flags.ENTER_EXIT_MESSAGES.island", &[("name", &owner())]),
            },
            "owner" => owner(),
            "protection_range" => island.protection_range.to_string(),
            "protection_range_diameter" => (2 * island.protection_range).to_string(),
            "trusted_list" => exactly(RanksManager::TRUSTED_RANK).join(","),
            "trustees_count" => exactly(RanksManager::TRUSTED_RANK).len().to_string(),
            _ => String::new(),
        }
    }

    /// Fills in the placeholders in `text` for a player, where they are now. Text with no
    /// `%` in it comes back as it is, at no cost to speak of.
    pub fn replace_placeholders<U: PlayerHandle>(&self, user: &U, text: &str) -> String {
        if text.contains('%') { self.replace_placeholders_for(&Viewer::of(user), text) } else { text.to_string() }
    }

    /// Fills in the placeholders in `text` for a viewer. What is between two `%` and is
    /// not a placeholder anyone knows is left alone.
    pub fn replace_placeholders_for(&self, viewer: &Viewer, text: &str) -> String {
        if !text.contains('%') {
            return text.to_string();
        }
        let prefix = self.placeholder_prefix();
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(start) = rest.find('%') {
            out.push_str(&rest[..start]);
            let after = &rest[start + 1..];
            let found = after.find('%').and_then(|end| Some((self.placeholder(viewer, after[..end].strip_prefix(&prefix)?)?, end)));
            match found {
                Some((value, end)) => {
                    out.push_str(&value);
                    rest = &after[end + 1..];
                }
                // Not a placeholder: this `%` stays, and the next one may open one.
                None => {
                    out.push('%');
                    rest = after;
                }
            }
        }
        out.push_str(rest);
        out
    }

    /// Fills in the placeholders in a panel's title and in what its items say.
    pub(crate) fn fill_panel<U: PlayerHandle>(&self, user: &U, panel: &mut crate::panels::Panel) {
        let texts = std::iter::once(&mut panel.title).chain(panel.items.iter_mut().flat_map(|item| std::iter::once(&mut item.name).chain(&mut item.lore)));
        let mut viewer = None;
        for text in texts.filter(|text| text.contains('%')) {
            *text = self.replace_placeholders_for(viewer.get_or_insert_with(|| Viewer::of(user)), text);
        }
    }

    /// Fills in the placeholders in text shown at a spot in a world, such as a hologram:
    /// for the player who caused it, or else for the owner of the island there, as if
    /// they stood at the spot.
    pub(crate) fn fill_at<P: Platform>(&self, platform: &P, player: Option<&PlayerId>, world: &str, at: [f64; 3], text: String) -> String {
        if !text.contains('%') {
            return text;
        }
        let pos = BlockPos::new(at[0].floor() as i32, at[1].floor() as i32, at[2].floor() as i32);
        let Some(id) = player.cloned().or_else(|| self.island_at(world, pos).and_then(|island| island.owner)) else { return text };
        let language = platform.player(&id).map_or_else(|| crate::locale::DEFAULT_LANGUAGE.to_string(), |online| online.locale());
        self.replace_placeholders_for(&Viewer::at(&id, &language, world, pos), &text)
    }

    /// `placeholders [player]`: lists every placeholder with what it is now for the
    /// sender, or for another player.
    pub(crate) fn admin_placeholders<P: Platform, U: PlayerHandle>(&self, call: CommandCall<'_, P, U>) -> Result<(), Fail> {
        let viewer = match call.args {
            [] => Viewer::of(call.user),
            [name] => {
                let id = self.id_of(name)?;
                match call.platform.player(&id) {
                    Some(player) => Viewer::of(&player),
                    None => Viewer::away(&id, &call.user.locale()),
                }
            }
            _ => return Err(Fail::Usage),
        };
        let language = call.user.locale();
        let button = |key: &str, vars: &[(&str, &str)]| self.tr(&language, &format!("panels.placeholder-list.buttons.{key}"), vars);
        for (name, _) in self.placeholders() {
            let value = self.placeholder(&viewer, name.strip_prefix(&self.placeholder_prefix()).unwrap_or(&name)).unwrap_or_default();
            let shown = if value.is_empty() { button("value-empty", &[]) } else { button("value", &[("value", &value)]) };
            call.user.send_message(&format!("{} {shown}", button("leaf.name", &[("placeholder", &format!("%{name}%"))])));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::testing::*;
    use crate::*;

    struct Mode(WorldSettings);

    impl GameMode for Mode {
        type Addons = ();

        const NAME: &'static str = "Test";

        fn settings(&self) -> &WorldSettings {
            &self.0
        }
        fn load(_env: &Env) -> Result<Self, String> {
            Ok(Self(WorldSettings { world_name: "test_world".into(), friendly_name: "Testing".into(), reset_limit: 3, ..Default::default() }))
        }
        async fn create_island<W: WorldAccess>(&self, world: &W, island: &Island) -> Result<(), PlatformError> {
            world.set_block(island.center, "minecraft:bedrock").await
        }
    }

    /// Alice with an island, standing on it, and Bob with the next one.
    fn two_islands() -> (Arc<BentoBox<Mode>>, FakePlatform, FakePlayer, FakePlayer) {
        let env = Env { data_dir: "unused".into(), storage: Arc::new(MemoryStorage::default()), minecraft_version: "26.4".into(), blocks: Default::default() };
        let bentobox = Arc::new(BentoBox::<Mode>::load(&env).unwrap());
        let platform = FakePlatform::with_world(FakeWorld::default());
        let (alice, bob) = (platform.join("alice"), platform.join("bob"));
        for player in [&alice, &bob] {
            bentobox.player_joined(&platform, player);
            bentobox.island_command(&platform, player);
            platform.run_ticks();
        }
        (bentobox, platform, alice, bob)
    }

    fn value(bentobox: &BentoBox<Mode>, player: &FakePlayer, name: &str) -> String {
        bentobox.replace_placeholders(player, &format!("%test_{name}%"))
    }

    #[test]
    fn dates_are_written_in_utc() {
        assert_eq!(date_and_time(0), ("1970-01-01".to_string(), "00:00".to_string()));
        assert_eq!(date_and_time(951_827_696_000), ("2000-02-29".to_string(), "12:34".to_string()));
        assert_eq!(date_and_time(1_797_638_400_000), ("2026-12-19".to_string(), "00:00".to_string()));
    }

    #[test]
    fn the_list_names_each_placeholder_once_and_every_one_has_a_value() {
        let (bentobox, _platform, alice, _bob) = two_islands();
        let all = bentobox.placeholders();
        assert_eq!(all.len(), OTHERS.len() + ISLAND.len() + ISLAND.iter().filter(|(.., visited)| *visited).count());
        let mut names: Vec<&String> = all.iter().map(|(name, _)| name).collect();
        names.dedup();
        assert_eq!(names.len(), all.len());
        assert!(all.contains(&("test_visited_island_owner".to_string(), "Name of the owner of the island the player is standing on".to_string())));
        assert!(!names.iter().any(|name| *name == "test_visited_island_creation_time"), "Java has no such placeholder");
        let viewer = Viewer::of(&alice);
        for (name, _) in &all {
            let value = bentobox.placeholder(&viewer, name.strip_prefix("test_").unwrap());
            assert!(value.is_some_and(|value| !value.is_empty() || name.ends_with("_list")), "{name}");
        }
    }

    #[test]
    fn text_keeps_what_is_not_a_placeholder() {
        let (bentobox, _platform, alice, _bob) = two_islands();
        let replace = |text: &str| bentobox.replace_placeholders(&alice, text);
        assert_eq!(replace("no placeholders"), "no placeholders");
        assert_eq!(replace("100% of %test_island_owner%'s 50%"), "100% of alice's 50%");
        assert_eq!(replace("%test_nothing% %other_island_owner% %test_island_owner"), "%test_nothing% %other_island_owner% %test_island_owner");
        assert_eq!(replace("%%test_island_owner%%test_world_friendly_name%"), "%aliceTesting");
        assert_eq!(replace("%test_island_owner%é%test_deaths%"), "aliceé0");
    }

    #[test]
    fn player_and_world_placeholders() {
        let (bentobox, platform, alice, _bob) = two_islands();
        let carol = platform.join("carol");
        let get = |name: &str| value(&bentobox, &alice, name);
        assert_eq!((get("deaths"), get("resets"), get("resets_left")), ("0".into(), "0".into(), "3".into()));
        bentobox.count_death("test_world", &alice.id());
        bentobox.change_player(&alice.id(), |record| record.resets = 2);
        assert_eq!((get("deaths"), get("resets"), get("resets_left")), ("1".into(), "2".into(), "1".into()));
        assert_eq!((get("has_island"), get("owns_island"), get("on_island")), ("true".into(), "true".into(), "true".into()));
        assert_eq!((get("rank"), get("island_rank")), ("Owner".into(), "Owner".into()));
        assert_eq!((get("world_friendly_name"), get("world_islands")), ("Testing".into(), "2".into()));
        let distance = bentobox.game_mode.settings().distance_between_islands;
        assert_eq!((get("island_distance"), get("island_distance_diameter")), (distance.to_string(), (2 * distance).to_string()));
        // Someone with no island, standing nowhere in particular.
        let get = |name: &str| value(&bentobox, &carol, name);
        assert_eq!((get("has_island"), get("owns_island"), get("on_island")), ("false".into(), "false".into(), "false".into()));
        assert_eq!((get("rank"), get("island_name"), get("island_uuid")), (String::new(), String::new(), String::new()));
    }

    #[test]
    fn island_placeholders_are_about_the_players_own_island() {
        let (bentobox, platform, alice, bob) = two_islands();
        let (carol, dave, eve) = (platform.join("carol"), platform.join("dave"), platform.join("eve"));
        for player in [&carol, &dave, &eve] {
            bentobox.player_joined(&platform, player);
        }
        let mut island = bentobox.own_island(&alice.id()).ok().unwrap();
        island.members.insert(carol.id(), RanksManager::MEMBER_RANK);
        island.members.insert(dave.id(), RanksManager::TRUSTED_RANK);
        island.members.insert(eve.id(), RanksManager::COOP_RANK);
        island.members.insert(bob.id(), RanksManager::BANNED_RANK);
        island.created_date = 951_827_696_000;
        bentobox.islands.lock().unwrap().save(island.clone()).unwrap();
        let get = |name: &str| value(&bentobox, &alice, name);
        assert_eq!(get("island_name"), "alice's island");
        assert_eq!((get("island_owner"), get("island_uuid")), ("alice".into(), island.unique_id.clone()));
        assert_eq!((get("island_members_count"), get("island_members_list")), ("2".into(), "alice,carol".into()));
        assert_eq!((get("island_trustees_count"), get("island_trusted_list")), ("1".into(), "dave".into()));
        assert_eq!((get("island_coops_count"), get("island_coop_list"), get("island_bans_count")), ("1".into(), "eve".into(), "1".into()));
        assert_eq!((get("island_creation_date"), get("island_creation_time")), ("2000-02-29".into(), "12:34".into()));
        let c = island.center;
        assert_eq!(get("island_center"), format!("{},{},{}", c.x, c.y, c.z));
        assert_eq!((get("island_location_x"), get("island_center_y"), get("island_location_z")), (c.x.to_string(), c.y.to_string(), c.z.to_string()));
        assert_eq!(get("island_protection_range"), island.protection_range.to_string());
        assert_eq!(get("island_protection_range_diameter"), (2 * island.protection_range).to_string());
        let settings = bentobox.game_mode.settings();
        assert_eq!((get("island_max_homes"), get("island_members_max")), (settings.max_homes.to_string(), settings.max_team_size.to_string()));
        // What an admin set for this island counts, and so does its name.
        island.max_homes = Some(7);
        island.max_team_size = Some(9);
        island.name = Some("Home".into());
        bentobox.islands.lock().unwrap().save(island).unwrap();
        assert_eq!((get("island_max_homes"), get("island_members_max"), get("island_name")), ("7".into(), "9".into(), "Home".into()));
        // A member sees the same island, with their own rank.
        assert_eq!((value(&bentobox, &carol, "island_owner"), value(&bentobox, &carol, "rank")), ("alice".into(), "Member".into()));
        assert_eq!(value(&bentobox, &carol, "owns_island"), "false");
    }

    #[test]
    fn visited_placeholders_are_about_the_island_stood_on() {
        let (bentobox, _platform, alice, bob) = two_islands();
        let bobs = bentobox.own_island(&bob.id()).ok().unwrap();
        let get = |name: &str| value(&bentobox, &alice, name);
        assert_eq!((get("visited_island_owner"), get("visited_island_rank")), ("alice".into(), "Owner".into()));
        // Alice goes to Bob's island.
        let c = bobs.center;
        *alice.at.borrow_mut() = Some(("test_world".into(), [f64::from(c.x) + 0.5, f64::from(c.y) + 1.0, f64::from(c.z) + 0.5]));
        assert_eq!((get("visited_island_owner"), get("visited_island_name")), ("bob".into(), "bob's island".into()));
        assert_eq!((get("visited_island_uuid"), get("visited_island_rank")), (bobs.unique_id.clone(), "Visitor".into()));
        assert_eq!((get("visited_island_members_count"), get("visited_island_center_z")), ("1".into(), c.z.to_string()));
        assert_eq!((get("island_owner"), get("on_island")), ("alice".into(), "false".into()));
        // In a world that is not the game mode's there is no island to stand on.
        *alice.at.borrow_mut() = Some(("elsewhere".into(), [0.5, 100.0, 0.5]));
        assert_eq!((get("visited_island_owner"), get("visited_island_rank"), get("on_island")), (String::new(), String::new(), "false".into()));
        // Someone who is not online stands nowhere.
        let away = Viewer::away(&alice.id(), "en-US");
        assert_eq!(bentobox.replace_placeholders_for(&away, "%test_island_owner%/%test_visited_island_owner%"), "alice/");
    }

    #[test]
    fn locale_messages_panels_holograms_and_commands_have_their_placeholders_filled_in() {
        let (bentobox, platform, alice, _bob) = two_islands();
        // A message an admin has written a placeholder into.
        bentobox.locales.replace({
            let mut locales = BentoBox::<Mode>::read_locales(&bentobox.env, &bentobox.game_mode, &bentobox.addons).unwrap();
            locales.add("en-US", "general:\n  success: '<green>Done on %test_island_name%, [name]</green>'").unwrap();
            locales
        });
        bentobox.tell(&alice, "general.success", &[("name", "now")]);
        assert_eq!(crate::text::to_plain(&alice.last_message()), "Done on alice's island, now");

        // A panel: its title and what its items say.
        let mut panel = Panel { name: "test".into(), title: "%test_island_owner%'s panel".into(), rows: 1, ..Default::default() };
        panel.items.push(PanelItem::new(0, "minecraft:stone", "%test_world_friendly_name%").lore("%test_island_members_count% member\n50%"));
        block_on(bentobox.open_panel(&platform, &alice, panel));
        let shown = bentobox.panel_of(&alice.id()).unwrap();
        assert_eq!((shown.title.as_str(), shown.items[0].name.as_str()), ("alice's panel", "Testing"));
        assert_eq!(shown.items[0].lore, ["1 member", "50%"]);

        // A hologram, for the player who caused it or else for the island's owner.
        let world = platform.world.clone().unwrap();
        let effect = |text: &str| vec![Effect::Hologram { at: [0.5, 121.1, 0.5], text: text.into(), ticks: None }];
        let texts = || world.texts.borrow().iter().map(|(_, text)| text.clone()).collect::<Vec<String>>();
        block_on(bentobox.apply_for(&platform, "test_world", Some(&alice.id()), effect("%test_island_owner% has %test_resets_left% left")));
        assert_eq!(texts(), ["alice has 3 left"]);
        block_on(bentobox.apply(&platform, "test_world", effect("%test_visited_island_owner% 100%")));
        assert_eq!(texts(), ["alice 100%"]);

        // The welcome sign of an island, where the game mode's locale has lines for it.
        bentobox.locales.replace({
            let mut locales = BentoBox::<Mode>::read_locales(&bentobox.env, &bentobox.game_mode, &bentobox.addons).unwrap();
            locales.add("en-US", "test:\n  sign:\n    line0: '[name]'\n    line1: '%test_island_protection_range% blocks'").unwrap();
            locales
        });
        let island = bentobox.own_island(&alice.id()).ok().unwrap();
        let sign = bentobox.paste_for(&island, "en-US");
        assert_eq!(sign.welcome[..2], ["alice".to_string(), format!("{} blocks", island.protection_range)]);

        // Commands.
        let commands = vec!["say %test_island_name% of [player]".to_string()];
        block_on(bentobox.run_commands(&platform, Some(&alice.id()), None, &commands));
        assert!(platform.commands.borrow().iter().any(|line| line.contains("say alice's island of alice")), "{:?}", platform.commands.borrow());
    }

    #[test]
    fn admins_can_list_every_placeholder_with_its_value() {
        let (bentobox, platform, alice, bob) = two_islands();
        let admin = platform.join_admin("admin");
        let heard = |words: &[&str]| {
            admin.messages.borrow_mut().clear();
            block_on(bentobox.command(&platform, &admin, Root::Admin, words));
            crate::text::to_plain(&admin.heard())
        };
        let own = heard(&["placeholders"]);
        assert!(own.contains("%test_has_island% → false"), "{own}");
        assert!(own.contains("%test_island_owner% → (empty)"), "{own}");
        let alices = heard(&["placeholders", "alice"]);
        assert!(alices.contains("%test_island_owner% → alice") && alices.contains("%test_visited_island_owner% → alice"), "{alices}");
        assert_eq!(alices.lines().count(), bentobox.placeholders().len());
        assert!(heard(&["placeholders", "nobody"]).contains("nobody"));
        // Not for players.
        let _ = bob;
        block_on(bentobox.command(&platform, &alice, Root::Admin, &["placeholders"]));
        assert!(!alice.heard().contains("test_has_island"));
    }
}
