# Server guide

For people who run a server. To install the plugin, see the [README](../README.md#install).

- [Files and settings](#files-and-settings)
- [Commands](#commands)
- [Permissions](#permissions)
- [Protection and island settings](#protection-and-island-settings)
- [Islands and players](#islands-and-players)
- [Nether and end](#nether-and-end)
- [Starter islands](#starter-islands)
- [Games](#games): OneBlock, BSkyBlock, AcidIsland
- [Add-ons](#add-ons): Level, Warps, Challenges, InvSwitcher

## Files and settings

Everything is in `plugins/data/bentobox/` and is written there on first run:

| Path | What it is |
| --- | --- |
| `<game>/config.toml` | A game's settings, with a comment over each. `<game>` is `oneblock`, `bskyblock` or `acidisland`. |
| `<game>/blueprints/` | Its starter islands |
| `oneblock/` | Also OneBlock's phase files |
| `level/`, `warps/`, `challenges/`, `invswitcher/` | The add-ons' settings |
| `panels/`, `<game>/panels/` | The layout of the menus, where buttons can be moved, restyled or removed |
| `locales/` | Every message, in each language |
| `database/` | Islands and players, as JSON |

After editing a file, use the admin command `reload`. A file with a mistake is reported and
the old settings stay in use. World names, command names and whether there is a nether or
end change only when the server restarts.

Phase files, blueprints, challenges, menus and translations use the same formats as
BentoBox for Paper, so you can copy yours over. Islands and players do not come with them.

To let the plugin write its files without being asked at the console, add this to
`pumpkin.toml`:

```toml
[plugins.overrides.bentobox]
allowed_permissions = ["fs.write.data"]
```

Each release has a file for each game with all four add-ons, such as
`bentobox-oneblock.wasm`, and `bentobox.wasm` with all three games. Install only one of the
files: Pumpkin loads just one, as they all have the same name, and they keep their data in
the same place.

Messages use [MiniMessage](https://docs.papermc.io/adventure/minimessage/format/), and the
older `&` colour codes work too. Players see the language their game is set to, or English.
Text can hold [placeholders](placeholders.md).

## Commands

| Game | Player command | Admin command |
| --- | --- | --- |
| OneBlock | `/ob`, `/oneblock` | `/oba` |
| BSkyBlock | `/island`, `/is`, `/skyblock`, `/sb` | `/bsbadmin`, `/bsb` |
| AcidIsland | `/ai`, `/acidisland` | `/acid` |

The player command alone makes an island, or goes to it. These work in every game; `help`
lists them with what they take.

| Players | |
| --- | --- |
| Island | `create [bundle]`, `go [home]`, `reset [bundle]`, `info`, `near`, `spawn`, `settings`, `lock`, `setname`, `resetname` |
| Homes | `sethome`, `homes`, `renamehome`, `deletehome` |
| Team | `team`, then `invite`, `uninvite`, `accept`, `reject`, `leave`, `kick`, `trust`, `untrust`, `coop`, `uncoop`, `promote`, `demote` or `setowner` |
| Visitors | `ban`, `unban`, `banlist`, `expel` |

| Admins | |
| --- | --- |
| Islands | `info`, `delete`, `register`, `unregister`, `setrange`, `range set\|reset\|add\|remove`, `resetname`, `resetflags` |
| Players | `getrank`, `setrank`, `setmaxhomes`, `resethome`, `deletehomes`, `resets` and `deaths` (each `set\|reset\|add\|remove`) |
| Teams | `team add\|kick\|setowner\|disband\|disbandall\|maxsize` |
| Travel | `tp`, `tpnether`, `tpend`, `tpuser`, `setspawn`, `setspawnpoint` |
| Settings | `settings`, `reload`, `version`, `placeholders` |
| Protection | `switch` turns your own bypass off and on; `why <player>` reports that player's protection checks to the console |
| Starter islands | `blueprint` (see [below](#making-your-own)) |

Most admin commands also work from the console. `/bentobox version` (or `/bbox`) shows the
server, worlds and add-ons that are running.

Commands that cannot be undone ask first: with buttons, or by entering the command again
within `confirmation-time` seconds (10) where buttons cannot be shown. Turn the buttons off
under `[world.dialogs]`.

## Permissions

Permissions are `bentobox:<game>.<name>`, for example `bentobox:oneblock.island.team.invite`.
Player commands are allowed by default, and admin commands need operator level 2.

| Permission | What it does |
| --- | --- |
| `<game>.settings.<SETTING>` | Change that island setting. Take it away to stop a group from changing it. |
| `<game>.mod.bypassprotect` | Skip all protection and banned commands |
| `<game>.mod.bypass.<SETTING>.island` | Skip one kind of protection on islands, such as `mod.bypass.BREAK_BLOCKS.island` |
| `<game>.mod.bypass.<SETTING>.everywhere` | The same, between islands too |
| `<game>.mod.bypasscooldowns` | Skip waits, and the delay before a teleport |
| `<game>.mod.bypassdelays` | Skip only the delay |
| `<game>.island.create.<bundle>` | Use a starter island that has `requirePermission` |

Operators of level 2 have all the bypasses. Settings such as PVP are never bypassed.

### Limits by permission

A permission that ends in a number, held by an island's owner, sets that island's limit:

| Permission | Limit | Default from |
| --- | --- | --- |
| `<game>.team.maxsize.N` | Team size, owner included | `max-team-size` |
| `<game>.coop.maxsize.N` | Coop players | `max-coop-size` |
| `<game>.trust.maxsize.N` | Trusted players | `max-trusted-size` |
| `<game>.island.maxhomes.N` | Homes | `max-homes` |
| `<game>.island.range.N` | Protected range | `protection-range` |

The highest number held wins, even if it is below the default. Numbers up to 100 are seen
(ranges, up to the distance between islands), and a wildcard such as `team.maxsize.*` does
not count. The island keeps the number after the owner leaves the game.

## Protection and island settings

`settings` opens the menu for the island a player is on, or else their own. A click changes
the lowest rank that may do something, or turns a setting on or off. Admins can shift-click
to hide a setting from players.

The admin `settings` command opens the world's menu: rules for the whole world, what is
allowed between islands, and the defaults for islands. The first values come from `flags`,
`default-island-flags`, `default-island-settings` and `hidden-flags` in the config. What you
change in the menu wins over the config afterwards.

Protection covers breaking and placing, buckets, containers, work blocks, doors, redstone,
animals, monsters, villagers, item frames, armour stands, trading, ender pearls, lighting
fires and TNT, and dropping or picking up items. Arrows and splash or lingering potions count
as the player who shot or threw them.

A few settings worth knowing:

| Setting | What it does |
| --- | --- |
| `PVP_OVERWORLD`, `PVP_NETHER`, `PVP_END` | Players can hurt each other |
| `LOCK` | Who may enter the island. The banned and locked out are stopped at its edge. |
| `FIRE_SPREAD`, `FIRE_BURNING`, `TNT_DAMAGE`, `CREEPER_BLOCK_DAMAGE` | What may destroy an island's blocks. Hidden from players until an admin shows them. |
| `CREEPER_DAMAGE` | Creepers, in the whole world |
| `ENTER_EXIT_MESSAGES` | A message on entering or leaving an island |
| `INVINCIBLE_VISITORS` | Opens the list of damage that visitors are safe from. Monsters leave them alone, and the void brings them back. |
| `VISITOR_KEEP_INVENTORY` | Visitors keep items and experience when they die (off at first) |
| `REMOVE_MOBS` | Throws back monsters near a player who goes home or respawns there. See also `clear-radius` and `remove-mobs-whitelist`. |
| `GEO_LIMIT_MOBS` | Opens the list of mobs that are removed if they leave the island they came to life on. The first list is `geo-limit-settings` in the config: ghasts, bats and blazes, and none in AcidIsland. |
| `OBSIDIAN_SCOOPING` | Lava that became obsidian by mistake can be picked up again with an empty bucket. Off in OneBlock. |

## Islands and players

These are set for each game, under `[world]`.

**Waits**

| Setting | Default | What waits |
| --- | --- | --- |
| `invite-cooldown` | 60 minutes | Inviting back a player who left or was kicked |
| `coop-cooldown`, `trust-cooldown` | 5 minutes | Giving the rank back to a player it was taken from |
| `ban-cooldown` | 10 minutes | Banning a player again after unbanning them |
| `reset-cooldown` | 300 seconds | Resetting an island again. Making one starts it too, unless `reset-cooldown-on-create` is false. |
| `obsidian-scooping-cooldown` | 1 minute | Scooping up obsidian again |
| `delay-time` | 0 seconds | How long a player stands still before a command teleports them. Moving calls it off. |

A restart ends all waits.

**Joining and leaving**

- `on-join-reset` and `on-leave-reset` say what players lose when they join an island or
  leave one: inventory, health, hunger, experience or ender chest. In OneBlock, leaving a
  team, being kicked and resetting all empty the inventory. `kicked-keep-inventory` spares
  the kicked.
- `on-join-commands`, `on-leave-commands` and `on-respawn-commands` run commands then.
- Invitations run out after `invite-expiry-hours` (24). With `invite-confirmation`, trust
  and coop are offered rather than given. `teams-disabled` turns teams off.
- `reset-limit` is how many times a player may reset (-1 for no limit). With
  `leavers-lose-reset`, leaving a team uses one up.
- Deaths are counted up to `deaths-max`, and start again on a new island or team unless
  `deaths-reset-on-new-island` or `deaths-team-join-reset` is false.

**Spawn and homes**

- `setspawn` makes the island you stand on the world's spawn. Nobody owns it, `spawn` goes
  there, and so do players sent off an island who have none of their own.
- `setspawnpoint` sets where players arrive on an island that has no home set.
- A player whose home is no longer safe arrives at the nearest safe spot
  (`safe-spot-search-range`), and one is made if there is none.
- Players who die respawn on their island, and those who log out in a game come back to it.

**Banned commands:** `visitor-banned-commands` and `falling-banned-commands`.

## Nether and end

Four settings under `[world]` control these, and need a restart:

| `nether-generate` | `nether-islands` | The nether is |
| --- | --- | --- |
| false | any | closed |
| true | true | a void where each island has a part of its own |
| true | false | an ordinary one that all players share |

`end-generate` and `end-islands` do the same for the end.

An island has the same place and the same protection in all three worlds. Its part is built
the first time someone goes through a portal, and is removed with the island. Homes can be
set there unless `allow-set-home-in-nether` or `allow-set-home-in-the-end` is false. A nether
with islands has a roof unless `nether-roof` is false.

## Starter islands

A starter island is a *blueprint*, a file in `<game>/blueprints/`. A *bundle* is a `.json`
file there that offers players a set of them: one for the island, and one each for the
nether and end. With more than one bundle, players choose from a menu. Blueprints made with
BentoBox for Paper work as they are (`.blueprint`, and the older `.blu`).

### Making your own

Use the admin `blueprint` command, or `bp`:

1. Build the island. It needs one bedrock block, which goes at the island's centre. A sign
   that says `[spawn_here]` marks where players arrive, and a `[start]` sign gets the
   game's welcome text.
2. Stand at one corner and use `bp pos1`, then at the opposite corner and use `bp pos2`.
3. `bp copy` copies the box. Add `air` to copy air too, or `nowater` to leave water out.
4. `bp paste` builds it where you stand, to check it. `bp origin` first makes the block you
   look at the point it is placed by.
5. `bp save <name>` saves it. `load`, `list`, `rename` and `delete` manage the files.
6. Name it in a bundle's `.json` file and use `reload`.

Copies hold blocks, sign text, the contents of containers, spawners, and mobs with their
names and colours. [Known issues](known-issues.md#starter-islands) lists what is missed.

## Games

Any of the settings above can differ between games.

### OneBlock

- The `MAGIC_BLOCK` setting says who may break the magic block: coop players and up, to
  begin with. It alone counts there, whoever may break the island's other blocks.
- The nether and end are ordinary ones that all players share, unless the config says
  otherwise.
- `/ob count` shows how many blocks you have broken. `/ob phases` is a menu of the phases.
- `/ob setcount` goes back to a count your island has already reached, also by clicking a
  phase in the menu.
- `/ob respawnblock` puts the magic block back if it has gone.
- `/ob bossbar` and `/ob actionbar` turn the progress displays on or off.
- `/oba setcount` sets an island's count, and `/oba sanity [phase]` reports the chance of
  each block and mob.

Edit the phase files to change the blocks, mobs, chests, biomes, floating text and commands
of each phase. A phase can ask for an island level, a permission or a wait before it starts,
and can end with a boss to beat. Blocks may have states, as in
`minecraft:bee_nest[honey_level=5]`.

`mobs-clear-blocks` gives mobs from the block the room they need, and
`water-mob-protection` gives water to those that live in it.

### BSkyBlock

Comes with four bundles to choose from, and nether and end islands.

### AcidIsland

The worlds are seas up to `sea-height` (64), and the water burns.

| Setting | Default | What it does |
| --- | --- | --- |
| `acid.damage.acid.player` | 10 | Damage each second in the water |
| `acid.damage.acid.monster`, `animal` | 5 | The same for mobs. Those that live in water are safe. |
| `acid.damage.acid.item` | 0 | Seconds before a dropped item dissolves. 0 is never. |
| `acid.damage.rain` | 1 | Damage each second in the rain, unless under a block |
| `acid.damage.delay` | 2 | Seconds before either starts |
| `acid.damage.effects`, `rain-effects` | | Effects given as well, such as nausea |
| `acid.damage.snow` | | Snow burns too |
| `acid.damage.protection.helmet`, `full-armor` | | A helmet keeps off rain; a full set of armour keeps off acid |
| `acid.damage-op`, `acid.damage-chickens` | | Whether operators and chickens burn |

Players are safe in a boat, with water breathing or conduit power, and in creative mode.
Armour softens the burn and wears out. `acidisland.mod.noburn` makes a player safe, and
`acidisland.protection.acid.N` or `acidisland.protection.rain.N` takes N percent off.

Lava running into the sea makes no stone, so it cannot be paved over. Vents under the sea
bubble and erupt in `sulfur-vent-chance` percent (10) of chunks. Any game can have a sea: set
`sea-height`, `water-block` and `ocean-floor` under `[world]`.

## Add-ons

Add-ons work with every game.

### Level

| Command | |
| --- | --- |
| `level [player]` | Count the blocks on your island, or show another player's level |
| `top` | The top ten, with a button for your own island that opens `detail` |
| `value` | A menu of what every block is worth, to sort and search |
| `value <hand\|block>` | What one block is worth, how many your island has and how many count |
| `detail` | A menu of the blocks found on your island at the last count |
| admin `level <player>`, `level sethandicap` | Count an island, or set where its level starts |
| admin `level setvalue <block> <value> [world]` | Change what a block is worth in `blockconfig.yml`, in all worlds or in one. Asks you to confirm. |
| admin `levelstatus`, `stats`, `top`, `top remove` | What is being counted, totals, and the top ten |

`level/blockconfig.yml` holds the value and limit of each block. A world can have values of
its own under `worlds:`; a game's nether and end go by its overworld's values unless they
have theirs. Blocks under `hidden-blocks` are left out of the menus. Blocks of your server
that the file does not list are added to it with a value of 1.

In `level/config.yml`:
`levelcost` is the points in a level, `level-calc` the formula, `levelwait` the wait
between counts, `deathpenalty` the points each death takes, `underwater` what blocks below
the sea are worth, and `nether` and `end` whether those parts count.

### Warps

Put a sign on your island with `[Welcome]` on its first line. It turns green, and your
island has a warp. `warp <player>` goes to one, `warps` lists them in a menu, and
`togglewarp` hides or shows yours. An island has one warp, and a new sign takes over from the
old. Only its owner, or a player with `mod.removesign`, can break the sign.
`warplevelrestriction` in `warps/config.yml` sets the island level needed.

### Challenges

`challenges` opens the menu while you are on your island. Click a challenge to complete it,
right-click to choose how many times, or shift-click for as many as possible. Progress
belongs to the island, or to each player with `store-island-data: false`.

Challenges are in `challenges/default.json`, which all games share. To give a game its own,
copy that file to `oneblock.json`, `bskyblock.json` or `acidisland.json`, edit it, and use
the admin command `challenges reload`. Files exported from BentoBox for Paper load too.

Admins have a menu, `/oba challenges` (or the same under another game's admin command), to
complete challenges for a player or reset them. Pick a player, pick challenges, then click
Accept Selected. Right-click the reset button first to reset all of a player's challenges at
once; the player then has to be clicked twice. Completing one this way gives no rewards. The
commands `challenges complete`, `reset` and `show` do the same from the console.

`/oba challenges reset * <challenge>` resets one challenge for everyone who has completed it,
online or not. It asks you to confirm first, except from the console.

### InvSwitcher

Each game keeps its own inventory, ender chest, experience, health, food, game mode,
advancements and statistics, shared with its nether and end. Other worlds named in
`invswitcher/config.yml` get a set of their own too, and all the rest share one. Each part,
such as health or advancements, can be switched off there.
