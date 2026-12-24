# Roadmap

What is left to bring BentoBox-rs to parity with Java BentoBox and its addons, in the order
it will be done. Each item is done when it has native tests, works on the test server and
is described in the [server guide](docs/server-guide.md).

Two rules hold throughout:

- Anything a second game mode or addon could use goes in `core` as a framework service.
- Behaviour, commands, permissions, locale keys and file layouts match Java BentoBox unless
  something is clearly better, and then the difference is written down.

Every item also depends on what the Pumpkin plugin API offers. Where an event or call is
missing the item is done as far as it can be and the gap is written down in [known issues](docs/known-issues.md).

## Next up

1. Bot scenarios for the admin blueprint commands (copy, save, paste, an island made from
   the saved file), so they are checked on a real server on every change.
2. CaveBlock, then AcidIsland's leftovers (purified water and geyser offerings).
3. More flags, in the groups listed under item 5.
4. The `language` command and the team, invite and homes panels.

## Tier 1: the first addons and full settings

| # | Item | Notes |
|---|------|-------|
| 1 | **Addon API** | Done. Hooks for player events are added as addons need them. |
| 2 | **Level and Top Ten** | Done: level from `blockconfig.yml`, `level`, `top`, `value`, the admin commands (`setvalue` among them), OneBlock's level requirement, the console report, the `level-calc` formula, the death penalty (`deathpenalty`) with deaths kept for each island, the underwater multiplier (`underwater`; waits for a game mode with a sea height), the estimated wait, `admin stats`, the island's nether and end parts (`nether`, `end`), the `value` and `detail` panels, block values of their own for a world (`worlds:` in `blockconfig.yml`), and blocks the file misses. Left for Tier 2: top ten by day, week and month; donated blocks and their panel; spawners by mob; chest contents; `admin level setvalue`. |
| 3 | **Welcome Warp Signs** | Done: warp signs, `warp`, `warps` and its panel, `togglewarp`, level restriction, sign protection. Arriving in front of the sign and facing it, as in Java. Left: the `PLACE_WARP` flag (comes with full settings), reddening a replaced sign, warps in other worlds, player heads with skins. |
| 4 | **Challenges** | Done: Java's `default.json`, the challenges and how-many-times panels, all four challenge types, a file for each game mode that wants its own, the nether and end, files exported by Java, items matched by all their data or by kind, rewards, repeats, levels and waivers, cool downs, admin complete, reset (for one player or everyone), show and reload, and the admin menu to complete and reset a player's challenges. Left for Tier 2: the admin panels for editing challenges, team challenges, money, biome and advancement requirements, statistics about one item or mob, the web library, history. |
| 5 | **Full settings** | Done: the three kinds of flag (protection, island settings, world settings) on their own tabs; `LOCK` and `CHANGE_SETTINGS`; hiding flags by shift-click; the basic, advanced and expert modes; default flags, world flags and hidden flags in the config; the admin world settings panel (`settings` with no player) with world settings, world protections and island defaults. 44 of Java's 150 flags so far. Left: the flags below, `COMMAND_RANKS` and its panel, sub-flags (`CONTAINER` covers all containers at once), typing "confirm" before a reset. |

The world's settings changed in the panel are saved in the database (`WorldFlags`), not
written back to the config, and win over it. Islands keep only the flags they changed, so
a new island default reaches every island that has not chosen for itself; Java copies the
defaults into an island when it is made.

Flags still to add, as the server's events allow:

1. Blocks: ender chest, pressure plates, sculk, turtle eggs, crop trampling, harvesting and
   planting, item frames, the separate container flags (chest, barrel, hopper, ...).
2. Entities: tamed animals, breeding, shearing, milking, leash, name tag, riding, trading,
   armor stands, minecarts, boats, allay, scooping.
3. Items and movement: item pickup, experience pickup, eggs, potions, ender pearl, chorus
   fruit, elytra, fishing, spawn eggs, flint and steel, fire extinguish, dye.
4. Island settings: fire, leaf decay, TNT and creeper damage, enderman griefing, piston
   push, liquids leaving the island. Animal and monster spawning need the server to say
   why a mob spawned (see [known issues](docs/known-issues.md)).
5. World settings: invincible visitors, visitor keep inventory, offline redstone and
   growth, enter and exit messages, mob limits, remove mobs on teleport.

## Tier 2: the rest of the framework

| # | Item | Notes |
|---|------|-------|
| 6 | **Remaining player commands** | Done: `lock`, `near`, `renamehome` (the new name is asked for in chat, by a prompt service other commands can use), `team uninvite`, `spawn`. Left: `language` and its panel, the team and invite panels, the homes panel. |
| 7 | **Remaining admin commands** | Done: `register`, `unregister`, `switch`, `why`, `tpuser`, `setmaxhomes`, `resethome`, `deletehomes`, `range set`, `reset`, `add` and `remove`, `team maxsize`, `team disbandall`, `setspawn`, `setspawnpoint`, the `resets` and `deaths` groups (with the reset limit and the death count behind them), `reload`. Left: `setprotectionlocation`, `range display` and the bonus ranges, the `purge` group, `team fix`. |
| 8 | **Limits kept per island and player** | Done: reset limits and death counts; team, coop and trusted sizes (`team.maxsize.N`, `coop.maxsize.N`, `trust.maxsize.N`), homes (`island.maxhomes.N`) and the protection range (`island.range.N`) from the owner's permissions, kept on the island. The server cannot list a player's permissions, so numbers are looked for up to a cap. Command cool downs (invite, coop, trust, ban, reset) and the stand-still teleport delay, with `mod.bypasscooldowns` and `mod.bypassdelays`. Left: bonus ranges (with the Upgrades addon), unlimited sizes by a negative number, the settings-click cool down kept across restarts. |
| 9 | **Dialogs** | Done: a dialog service in core, used as Java BentoBox uses it for confirmations, team invitations and the go picker, each with its config switch and chat as the fallback. Left: typed input in a dialog (names, numbers), which the server's dialogs cannot return yet (see [known issues](docs/known-issues.md)), and the choose-your-game dialog, which needs a second game mode. |
| 10 | **Placeholders** | Done: Java BentoBox's game mode placeholders (`%<gamemode>_island_name%` and the rest), filled in in locale messages, panels, holograms, command text and welcome signs, with a hook for addons (Level's are in) and `placeholders [player]` for admins to see them. Left: the visitor lists and counts, the historical member count, Level's weighted, per-block and periodic placeholders, and those of Challenges and Warps. Other plugins cannot use them yet: there is no placeholder plugin for Pumpkin, though plugins can message each other, so BentoBox-rs could answer requests for them. |
| 11 | **Things lost at restart** | Team invitations, the look-ahead queue of blocks, pending confirmations. |

## Tier 3: worlds, islands made from files, more game modes and addons

| # | Item | Notes |
|---|------|-------|
| 12 | **Blueprints and bundles** | Done: reading Java BentoBox's `.blueprint`, `.blu` and bundle files, pasting islands from them (blocks, containers, signs, spawners, mobs), `create [bundle]`, `reset [bundle]`, the island creation panel, bundle permissions, the admin blueprint commands (`pos1`, `pos2`, `origin`, `copy`, `paste`, `save`, `load`, `list`, `rename`, `delete`) writing `.blueprint` files Java reads. Left: the bundle editor panel (bundles are edited as `.json` files), showing the marked box, `sink`, copying biomes, costs and use limits, banners' patterns, display entities, pasting over several ticks. What the server gives no way to copy: what item frames hold, paintings' pictures, horses' looks, villager types. |
| 13 | **Nether and End islands** | Done: the three linked void worlds, portals between them, islands built there from the bundle on first visit, one protection for all three, deletion in all three, respawn and rejoin in the world left. Homes in the nether and the end (`allow-set-home-in-nether` and the rest), `PVP_NETHER` and `PVP_END`, and the level of the nether and end parts. Left: a vanilla nether or end for game modes without islands there (the server only links portals to its own nether and end), with the nether roof and spawn radius; making and linking portals where a player arrives. |
| 14 | **Island spawn and world spawn** | Done: a spawn island (`setspawn`), `spawn`. Left: protection settings of its own for the spawn, removing the spawn again. |
| 15 | **More game modes** | Done: BSkyBlock, and several game modes in one plugin. AcidIsland: sea worlds with an ocean floor in all three dimensions, acid water and acid rain for players (delay, effects, armour, boats, potions, permissions, operators), acid for mobs and dropped items, Java's blueprints, bundles and locales, the default biomes (sulfur caves in the overworld) and sulfur vents. Level's underwater multiplier from the sea height. AcidIsland left: purified water, geyser offerings, the nether roof, rain and snow by biome, the bounce from under the world, mobs' armour. Next: CaveBlock, SkyGrid, Boxed. |
| 16 | **More addons** | Done: Inventory Switcher, without its economy and separate states for each island. Left: Border, Limits, Biomes, Magic Cobblestone Generator, Bank, Likes, Visit, Island Fly, Upgrades, Control Panel, Greenhouses, Check Me Out. In the order server owners ask for them. |
| 17 | **OneBlock leftovers** | `setchest`, the phase order editor, level, bank and economy requirements (after items 2 and the Bank addon). Done: finale bosses that cannot break blocks, mobs that leave the magic block in place, plants, buckets. |

## Tier 4: to discuss before doing

These either depend on things Pumpkin does not have, or cost more than they seem to return.

| Item | Why it is here |
|------|----------------|
| Database backends other than JSON files (MySQL, MariaDB, PostgreSQL, MongoDB, SQLite) | A WASM plugin has no network sockets or native drivers today. JSON files in Java BentoBox's table layout are kept, one set for each game mode (`database/<game mode>/`). |
| Hooks into Bukkit plugins (Vault, PlaceholderAPI, Multiverse, dynmap, MythicMobs, ItemsAdder, Slimefun, FAWE) | None exist for Pumpkin. Each needs a Pumpkin counterpart first; an economy is the one that matters most, for Bank, Challenges rewards and blueprint costs. |
| Loading addons as separate files | Java BentoBox loads addon jars at run time. Here game modes and addons are compiled into the one plugin, chosen by config. Pumpkin plugins can send each other messages, so separate WASM addons are possible in principle, but every hook an addon uses would have to cross that boundary as a message. |
| The web catalog, update checker and metrics | Depend on outbound HTTP from the plugin. |
| Converters from other skyblock plugins | No such plugins exist on Pumpkin. |
| Bedrock forms | Pumpkin has Bedrock form packets; panels and dialogs could be shown as forms to Bedrock players. Worth doing only once there are Bedrock players. |
