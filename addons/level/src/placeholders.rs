//! The placeholders Level answers, named as Java Level names them:
//! `%<game mode>_island_level%` and the rest. See `bentobox_core::placeholders`.

use bentobox_core::{BentoBox, GameMode, RanksManager, Viewer};

use crate::Level;

/// How many places of the top ten have placeholders.
const TEN: usize = 10;

/// The placeholders about a player or the island they stand on.
const SINGLE: [(&str, &str); 7] = [
    ("island_level", "Level of the player's island, formatted"),
    ("island_level_owner", "Level of the island the player owns"),
    ("island_level_raw", "Level of the player's island as a plain number"),
    ("island_total_points", "Points counted on the player's island before they become a level"),
    ("points_to_next_level", "Points the player's island needs for its next level"),
    ("rank_value", "Place of the player's island among all islands"),
    ("visited_island_level", "Level of the island the player is standing on, formatted"),
];

/// The placeholders about a place in the top ten: a number from 1 to 10 follows the name.
const TOP: [(&str, &str); 4] = [
    ("top_name_", "Name of the owner of the island in this place of the top ten"),
    ("top_island_name_", "Name of the island in this place of the top ten"),
    ("top_members_", "Comma-separated members of the island in this place of the top ten"),
    ("top_value_", "Level of the island in this place of the top ten"),
];

impl Level {
    pub(crate) fn placeholder_list(&self) -> Vec<(String, String)> {
        if !self.enabled {
            return Vec::new();
        }
        let single = SINGLE.iter().map(|(name, what)| ((*name).to_string(), (*what).to_string()));
        let top = TOP.iter().flat_map(|(name, what)| (1..=TEN).map(move |place| (format!("{name}{place}"), (*what).to_string())));
        single.chain(top).collect()
    }

    pub(crate) fn placeholder_value<G: GameMode>(&self, bentobox: &BentoBox<G>, name: &str, viewer: &Viewer) -> Option<String> {
        if !self.enabled {
            return None;
        }
        if let Some((kind, place)) = TOP.iter().find_map(|(kind, _)| Some((*kind, name.strip_prefix(kind)?.parse::<usize>().ok()?))) {
            if !(1..=TEN).contains(&place) {
                return None;
            }
            let Some((island, level)) = self.top(bentobox, TEN).into_iter().nth(place - 1) else { return Some(String::new()) };
            return Some(match kind {
                "top_name_" => island.owner.as_ref().map(|owner| bentobox.name_of(owner)).unwrap_or_default(),
                "top_island_name_" => island.name.clone().unwrap_or_default(),
                "top_value_" => self.format(level),
                // The highest rank first, as in Java.
                _ => {
                    let mut team: Vec<_> = island.members.iter().filter(|(_, rank)| **rank >= RanksManager::MEMBER_RANK).collect();
                    team.sort_by(|a, b| b.1.cmp(a.1));
                    team.iter().map(|(player, _)| bentobox.name_of(player)).collect::<Vec<_>>().join(",")
                }
            });
        }
        SINGLE.iter().find(|(known, _)| *known == name)?;
        let own = bentobox.viewers_island(viewer);
        let record = || own.as_ref().and_then(|island| self.record(&island.unique_id)).unwrap_or_default();
        let level = || own.as_ref().map_or(0, |island| self.level_of(&island.unique_id));
        Some(match name {
            "island_level" => self.format(level()),
            "island_level_raw" => level().to_string(),
            "island_level_owner" => {
                own.as_ref().filter(|island| island.owner.as_ref() == Some(&viewer.id)).map_or(0, |island| self.level_of(&island.unique_id)).to_string()
            }
            "island_total_points" => record().total_points.to_string(),
            "points_to_next_level" => own.as_ref().map(|_| record().points_to_next_level.to_string()).unwrap_or_default(),
            "rank_value" => (self.top(bentobox, usize::MAX).iter().filter(|(_, other)| *other > level()).count() + 1).to_string(),
            // Empty away from the game mode's worlds, 0 where there is no island.
            _ => match &viewer.place {
                Some((world, _)) if bentobox.game_mode.settings().has_world(world) => {
                    self.format(bentobox.visited_island(viewer).map_or(0, |island| self.level_of(&island.unique_id)))
                }
                _ => String::new(),
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use bentobox_core::storage::MemoryStorage;
    use bentobox_core::testing::{FakePlatform, FakeWorld, block_on};
    use bentobox_core::{BentoBox, BlockPos, Env, PlayerHandle, Root};
    use bentobox_oneblock::OneBlockWith;

    use crate::Level;

    type Mode = OneBlockWith<(Level,)>;

    #[test]
    fn level_adds_its_placeholders_to_the_frameworks() {
        let data_dir = std::env::temp_dir().join(format!("bentobox-level-test-{}-placeholders", std::process::id()));
        let env = Env { data_dir: data_dir.clone(), storage: Arc::new(MemoryStorage::default()), minecraft_version: "26.4".into(), blocks: Default::default() };
        let bentobox = Arc::new(BentoBox::<Mode>::load(&env).unwrap());
        let _ = std::fs::remove_dir_all(&data_dir);
        let platform = FakePlatform::with_world(FakeWorld::default());
        let (alice, bob, carol) = (platform.join("alice"), platform.join("bob"), platform.join("carol"));
        for (player, diamonds) in [(&alice, 2), (&bob, 5)] {
            bentobox.player_joined(&platform, player);
            bentobox.island_command(&platform, player);
            platform.run_ticks();
            let center = bentobox.own_island(&player.id()).ok().unwrap().center;
            let world = platform.world.as_ref().unwrap();
            for i in 0..diamonds {
                world.blocks.borrow_mut().insert(BlockPos::new(center.x + i, center.y + 5, center.z + 3), "minecraft:diamond_block".into());
            }
            block_on(bentobox.command(&platform, player, Root::Player, &["level"]));
            platform.run_ticks();
        }
        let level = bentobox.addon::<Level>().unwrap();
        let alices = bentobox.own_island(&alice.id()).ok().unwrap();
        let (points, to_next) = level.record(&alices.unique_id).map(|record| (record.total_points, record.points_to_next_level)).unwrap();

        // The list holds the framework's and Level's, under the game mode's name.
        let names: Vec<String> = bentobox.placeholders().into_iter().map(|(name, _)| name).collect();
        for name in ["oneblock_island_name", "oneblock_island_level", "oneblock_visited_island_level", "oneblock_top_name_1", "oneblock_top_value_10"] {
            assert!(names.iter().any(|known| known == name), "{name}");
        }
        assert!(!names.iter().any(|known| known == "oneblock_top_value_11"));

        let fill = |player, text: &str| bentobox.replace_placeholders(player, text);
        assert_eq!(fill(&alice, "%oneblock_island_level%/%oneblock_island_level_raw%/%oneblock_island_level_owner%"), "6/6/6");
        assert_eq!(fill(&alice, "%oneblock_island_total_points% %oneblock_points_to_next_level%"), format!("{points} {to_next}"));
        assert_eq!(fill(&alice, "%oneblock_rank_value% %oneblock_visited_island_level%"), "2 6");
        assert_eq!(fill(&bob, "%oneblock_rank_value% %oneblock_island_level%"), "1 15");
        assert_eq!(fill(&alice, "%oneblock_top_name_1%: %oneblock_top_value_1%, %oneblock_top_name_2%: %oneblock_top_value_2%"), "bob: 15, alice: 6");
        assert_eq!(fill(&alice, "[%oneblock_top_members_1%][%oneblock_top_island_name_1%][%oneblock_top_name_3%]"), "[bob][][]");
        // Places that do not exist are not placeholders, and the framework's still work.
        assert_eq!(fill(&alice, "%oneblock_top_name_11% %oneblock_top_name_0% %oneblock_island_owner%"), "%oneblock_top_name_11% %oneblock_top_name_0% alice");
        // On someone else's island, and with no island at all.
        *alice.at.borrow_mut() = bob.at.borrow().clone();
        assert_eq!(fill(&alice, "%oneblock_visited_island_level% %oneblock_island_level%"), "15 6");
        assert_eq!(fill(&carol, "%oneblock_island_level%|%oneblock_points_to_next_level%|%oneblock_island_level_owner%"), "0||0");
    }
}
