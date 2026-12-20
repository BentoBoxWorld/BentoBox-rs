# Placeholders

Text an admin writes can hold Java BentoBox's game mode placeholders, written
`%<gamemode>_<name>%`: `%oneblock_island_name%`, `%bskyblock_resets_left%`. They are
filled in for the player who reads the text, in locale messages, panel templates,
holograms, the commands a game mode runs (OneBlock's phase commands, after `[player]` and
the like) and the welcome sign of a new island. A placeholder nobody knows is left as it
is. There is no PlaceholderAPI on Pumpkin, so other plugins cannot use them.

`island_…` is about the island the player owns or is a member of; `visited_island_…` is
about the island they are standing on. Where there is no such island the value is empty.

- Player: `deaths`, `resets`, `resets_left` (-1 for no limit), `has_island`,
  `owns_island`, `on_island`, `rank`.
- World: `world_friendly_name`, `world_islands`, `island_distance`,
  `island_distance_diameter`.
- Island, each also as `visited_island_…`: `island_name`, `island_owner`, `island_uuid`,
  `island_rank`, `island_center` (and `_x`, `_y`, `_z`), `island_location` (and `_x`,
  `_y`, `_z`), `island_protection_range`, `island_protection_range_diameter`,
  `island_members_count`, `island_members_list`, `island_members_max`,
  `island_trustees_count`, `island_trusted_list`, `island_coops_count`,
  `island_coop_list`, `island_coop_max`, `island_trust_max`, `island_bans_count`,
  `island_max_homes`, `island_creation_date`.
  `island_creation_time` is for the player's own island only, as in Java.
- Level: `island_level`, `island_level_raw`, `island_level_owner`,
  `island_total_points`, `points_to_next_level`, `rank_value`, `visited_island_level`,
  and for each place 1 to 10 of the top ten `top_name_N`, `top_island_name_N`,
  `top_members_N`, `top_value_N`.

`/<admin command> placeholders [player]` (permission `<gamemode>.admin.placeholders`)
lists every placeholder with its value for you or for another player. Dates and times
are written `yyyy-mm-dd` and `hh:mm` in UTC. Not there yet: the visitor counts and lists
and `island_historical_members_count`.

Addons can add their own: see [development](development.md#addons).
