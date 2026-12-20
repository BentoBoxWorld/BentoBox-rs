# BentoBox-rs

The [BentoBox](https://github.com/BentoBoxWorld/BentoBox) island framework in Rust, built as
one [Pumpkin](https://github.com/Pumpkin-MC/Pumpkin) WASM plugin. The game modes are
OneBlock, BSkyBlock and AcidIsland, with the Level, Welcome Warp Signs, Challenges and InvSwitcher addons.

**Status: early development.** A player can run `/ob`, get an island with a magic block and
play through Java OneBlock's phase files, or run `/island`, pick one of Java BSkyBlock's
islands and go to its nether and end, or run `/ai` for an island in a sea of acid. See the
roadmap for what is still to come.

## What works

- `/ob` (alias `/oneblock`): creates a void world, gives the player an island on the grid,
  teleports them there, and takes them home on later uses.
- The magic block: replaced in the same tick it is broken, with drops lifted on top.
- Phases read from Java OneBlock's `phases_index.yml`, phase files and chest files: weighted
  blocks and mobs, fixed blocks, first blocks, chests by rarity (with enchantments, potions
  and names on their items), version gating, and the
  jump back at the end. Shipped phase files are written to the plugin's data folder on
  first run and can be edited there.
- Player commands: `/ob go [home]`, `sethome [home]`, `homes`, `deletehome`, `renamehome`, `lock`, `near`, `team uninvite`, `reset`, `settings`, `info`, `help`, and teams (`team`, `team invite`,
  `accept`, `reject`, `leave`, `kick`, `trust`, `untrust`, `coop`, `uncoop`, `promote`,
  `demote`, `setowner`), and `ban`, `unban`, `banlist`, `expel`, `setname` and `resetname`.
- Admin commands: `/oba info`, `delete`, `setrange`, `tp`, `getrank`, `setrank`, `settings`,
  `tpnether`, `tpend`, `resetflags`, `resetname`, `version`, `team add|kick|setowner|disband`, `help`. All but `tp` and
  `settings` also work from the console.
- OneBlock commands: `/ob count`, `/ob phases`, `/oba setcount`.
- Protection: 47 of Java BentoBox's protection flags by rank inside the island's
  protected area (breaking, placing, buckets, containers and work blocks, doors, redstone,
  hurting animals, monsters and villagers, dropping items), PVP as an island setting,
  and island locking; the magic block cannot fall, be pushed by pistons or be blown up.
- `/bentobox version` (alias `/bbox`) says which server, game worlds and addons are
  running.
- Players can lose their inventory, health, hunger, experience or ender chest when they
  join an island or leave one (`on-join-reset`, `on-leave-reset`), with Java's defaults
  for each game: in OneBlock leaving a team, being kicked and `/ob reset` empty the
  inventory. One who was kicked while away loses it when they are back in the game;
  `kicked-keep-inventory` spares the kicked. `on-join-commands`, `on-leave-commands` and
  `on-respawn-commands` run commands at those times.
- Invitations are saved, run out after `invite-expiry-hours` (24), and with
  `invite-confirmation` trust and coop are offered rather than given. `teams-disabled`
  turns teams off.
- Going home puts a player at the nearest safe spot if their home is not safe any more
  (`safe-spot-search-range`), and makes one if there is none. `/ob go` forgives case,
  underscores and half a name.
- `visitor-banned-commands` and `falling-banned-commands`.
- Arrows count as their shooter: a visitor's do not press buttons or light TNT. Buckets
  and bottles on cauldrons, planting, campfires, brushing and punching a dragon egg are
  guarded too.
- A new config file names every flag with its default.
- Enter and exit messages (`ENTER_EXIT_MESSAGES`). Banned and locked-out players are
  stopped at the island's edge, in the nether and the end too. Not done: turning back a
  boat or minecart they ride in; they are sent away within two seconds of arriving.
- Visitors are safe from the kinds of damage in `invincible-visitors`, which admins change
  in the panel the `INVINCIBLE_VISITORS` flag opens; monsters leave them alone, and the
  void brings them back to the island. `VISITOR_KEEP_INVENTORY` (off at first) lets them
  keep items and experience when they die: both are put away in the database at death and
  given back when they are in the game again.
- Monsters near a player who teleports to or respawns on their own island are thrown back
  (`REMOVE_MOBS`, `clear-radius`, `flingback`, `teleport-remove-mobs`,
  `remove-mobs-whitelist`).
- Players who die in the game world respawn on their island. Those without one go to the
  server's spawn.
- A player who arrives in a game world from a world with other weather is shown the
  right weather. The server does not tell them, so the world's weather is flipped for
  three ticks and put back; players already there see the rain thin for a moment.
- Obsidian scooping (the `OBSIDIAN_SCOOPING` world setting, on by default except in
  OneBlock, as in Java): a survival
  player who turned their lava into obsidian clicks it with an empty bucket, on their own
  island, and gets a bucket of lava back. Not if there is more obsidian within
  `obsidian-scooping-radius` blocks (2), and once every `obsidian-scooping-cooldown`
  minutes (1; operators and `mod.bypasscooldowns` do not wait). These two are under `[world]` for each game mode, where Java has them
  once in BentoBox's own config. The floating tip over new obsidian is not done yet.
- Locales: Java BentoBox's and AOneBlock's YAML locale files, in MiniMessage, for every
  language they ship. Each player gets their client's language, falling back to en-US.
- Islands are stored as JSON, one file per island.

- The magic block is marked by glyphs drifting into it and sparks when it is hit.
- The settings menu (`/ob settings`) shows the island the player is on, or else their own,
  or what the world allows outside islands if there is none. It is laid out by Java's `settings_panel.yml`: protection
  and settings tabs, basic, advanced and expert modes, the lock, and who may change
  settings. A click changes the lowest rank allowed or turns a setting on or off; an
  admin's shift-click hides a flag from players. `/oba settings` is the world's panel
  (`admin_settings_panel.yml`): world settings, what is allowed outside islands, and the
  defaults for islands. The config's `flags`, `default-island-flags`,
  `default-island-settings` and `hidden-flags` give the starting values. `/ob phases` is a menu too.
- Admin commands beyond the basics: `tpuser`, `setmaxhomes`, `resethome`, `deletehomes`,
  `range set|reset|add|remove`, `team maxsize`, `team disbandall`, `register` and
  `unregister`. `switch` turns an admin's bypass of protection off and on, and
  `why <player>` reports that player's protection checks to the console, with Java's
  reasons (`RANK_ALLOWED`, `NOT_ALLOWED_ON_ISLAND`, `BYPASS_ISLAND`, ...).
- Permissions to bypass protection, as in Java BentoBox: `<gamemode>.mod.bypassprotect`
  for everything (and for banned commands), or one flag at a time with
  `<gamemode>.mod.bypass.<FLAG>.island` (on islands) and
  `<gamemode>.mod.bypass.<FLAG>.everywhere` (between them too), such as
  `bentobox:oneblock.mod.bypass.BREAK_BLOCKS.island`. Operators of level 2 have them all.
  Settings such as PVP are never bypassed.
- Limits from permissions, as in Java BentoBox. A permission that ends in a number, held
  by an island's owner, sets that island's limit: `<gamemode>.team.maxsize.N` (team,
  owner included; default `max-team-size`), `<gamemode>.coop.maxsize.N` (`max-coop-size`),
  `<gamemode>.trust.maxsize.N` (`max-trusted-size`), `<gamemode>.island.maxhomes.N`
  (`max-homes`) and `<gamemode>.island.range.N` (the protection range, never more than
  the island distance). The highest number held wins, even below the default. They are
  read when the owner joins and when the limit is used while the owner is online, and
  the island keeps the number afterwards. Pumpkin cannot list a player's permissions, so
  each number is asked for in turn: sizes and homes are seen up to 100, ranges up to the
  island distance. A wildcard that covers the numbers (`...maxsize.*` or one above it)
  counts as no number.
- Resets and deaths are counted for each player. `reset-limit` under `[world]` is how
  many times a player may reset their island (-1 for no limit), and `leavers-lose-reset`
  makes leaving a team use one up. Deaths in the game world are counted up to
  `deaths-max`, and start again on a new island or on joining a team unless
  `deaths-reset-on-new-island` or `deaths-team-join-reset` is false. Admins change both
  with `resets set|reset|add|remove` and `deaths set|reset|add|remove`;
  `resets reset @a` clears everyone's.
- Cool downs and the teleport delay, as in Java BentoBox, are set under `[world]`:

  | Setting | Default | What waits |
  | --- | --- | --- |
  | `invite-cooldown` | 60 minutes | inviting a player back to a team they left or were kicked from |
  | `coop-cooldown` | 5 minutes | giving the coop rank back to a player it was taken from |
  | `trust-cooldown` | 5 minutes | the same for the trusted rank |
  | `ban-cooldown` | 10 minutes | banning a player again after unbanning them |
  | `reset-cooldown` | 300 seconds | resetting an island again; also started by making an island unless `reset-cooldown-on-create` is false |
  | `delay-time` | 0 seconds | how long a player stands still before `go`, the bare island command, `spawn` and `warp` take them away |

  A player who has to wait is told for how many seconds. Moving to another block during
  the delay calls the teleport off. Operators and holders of
  `<gamemode>.mod.bypasscooldowns` skip both, and `<gamemode>.mod.bypassdelays` skips the
  delay. Cool downs are kept in memory, as in Java, so a restart ends them. Addons use
  the same store (`set_cooldown`, `check_cooldown`, `delay_teleport`): Level's wait and
  OneBlock's `setcount` cool down are kept there.
- A spawn island: `/oba setspawn` makes the island the admin stands on the world's
  spawn, which nobody owns and which is protected to its edges. `/ob spawn` goes there,
  and so do players sent off an island who have none of their own.
  `/oba setspawnpoint` sets where players arrive on any island that has no home set.
- Dialogs, as in Java BentoBox: Confirm and Cancel buttons instead of typing a command
  again, Accept and Decline for a team invitation, and a button for each home when `go`
  has several to choose from. Each can be turned off under `[world.dialogs]`, and a
  player who cannot be shown one gets the chat messages instead.
- Progress through the phase in a bar across the top of the screen and above the hotbar
  (`/ob bossbar` and `/ob actionbar` turn them off for a player), and `/ob setcount` to go
  back to a count the island has reached, also by clicking a phase in `/ob phases`.
- `/ob respawnblock` puts the magic block back if it has gone, and `/oba sanity [phase]`
  reports the chance of each block and mob in a phase.
- Custom blocks in a given state, e.g. `minecraft:bee_nest[honey_level=5]` (their NBT is
  left out).
- Phase requirements: permission and cooldown.
- Phase finales: the boss that must be beaten before the next phase, with its health bar,
  minions, drops and commands, and the heartbeat and bell that warn of it. The boss and its
  minions do not change the island's blocks.
- Mobs come out on top of the magic block, which stays and is not counted. They get the
  room they need (`mobs-clear-blocks`), and water if they live in it
  (`water-mob-protection`). Glow lichen, vines and the like get a block to grow on, and
  filling a bucket from the magic block counts as breaking it.
- Phase start and end commands, with Java's placeholders and `[SUDO]`.
- Phase holograms and biomes, a welcome hologram on a new island, and warning sounds
  before hostile mobs appear.
- Reset and delete remove everything built on the old island.
- **Level** addon: `/ob level` counts the blocks on an island against Java Level's
  `blockconfig.yml` (values and limits) and `config.yml` (`levelcost`, `levelwait`,
  `zero-new-island-levels`, `shorthand`, `disabled-game-modes`, `log-report-to-console`);
  `/ob level <player>` shows a level; `/ob top` opens the top ten, laid out by Java's
  `top_panel.yml`; `/ob value [hand|<block>]`; admin `level <player>`,
  `level sethandicap`, `levelstatus`, `stats`, `top` and `top remove`. The level comes
  from the `level-calc` formula (`blocks`, `level_cost`, `island_members`; `+ - * / ^`,
  brackets, `sqrt`, `sin`, `cos`, `tan`, `log`). Each death takes `deathpenalty` points
  off. Deaths are kept for each island, as in Java: a death counts if a team member dies
  in the island's space, it stays with the island when the player leaves, and the admin
  `deaths` commands change it (`sumteamdeaths` is only read once, to carry over older counts). Blocks at or below
  sea level are worth `underwater` times their value in a world with a sea (AcidIsland's:
  the height is the game mode's `sea-height`). A level asked for from the console is followed by Java's report of what
  was counted. A phase's `level` requirement and the
  `[level]` placeholder in phase commands use it. Files are in
  `plugins/data/bentobox/level/`.
- **Welcome Warp Signs** addon: a sign whose first line is `[Welcome]`, placed on your
  island, makes your warp (the line turns green; red if it was refused). `/ob warp
  <player>` goes to one, `/ob warps` opens the panel laid out by Java's
  `warps_panel.yml`, `/ob togglewarp` hides or shows yours. One warp each; a new sign
  takes over from the old one, which turns red. Signs in the game's nether and end count
  too. The banned, the locked out and (if the world setting says so) the falling are not
  warped. Only the owner, or a player with `mod.removesign`, can
  break a warp sign. With Level, `warplevelrestriction` in `warps/config.yml` sets the
  island level needed, and the top ten's heads warp to their owners' signs.
- **Challenges** addon: reads Java Challenges' `default.json` (62 challenges in five
  levels; the five for teams are left out until team challenges are supported) from
  `plugins/data/bentobox/challenges/`, where it can be edited. All game
  modes share that file, unless one has a file of its own beside it, named after it:
  `oneblock.json`, `bskyblock.json`, `acidisland.json`. To give a game mode its own, copy
  `default.json` to that name, edit it and use the admin command `challenges reload`.
  Files exported by Java Challenges load too. Challenges can be done in a game mode's
  nether and end, where `environment` allows it. `/ob challenges` is for players who are
  on their island (`open-anywhere: true` in `challenges/config.yml` lifts that). It opens
  the panel laid out by Java's `main_panel.yml`: click a challenge to complete it,
  right-click to choose how many times (`multiple_panel.yml`), shift-click for as many as
  possible. `/ob challenges complete <id> [count]` does the same. Inventory, island
  (blocks and mobs near you, which a challenge can remove), other (experience, island
  level) and statistic challenges; first-time and repeat rewards of items, experience and
  commands; level rewards; waivers; cool downs; broadcasts and titles. Progress is kept
  for the island, or for each player with `store-island-data: false`. Admin `challenges
  complete|reset|show|reload`. Items must be just like those asked for, with the same
  potion, enchantments, name and wear, unless the challenge lists their kind in
  `ignoreMetaData`.
- **InvSwitcher** addon: each game has its own inventory, ender chest, experience, health,
  food, game mode, advancements and general statistics; its nether and end share them.
  Every world not listed in `invswitcher/config.yml` shares one more set. Each part can be
  switched off there. What a player carries is saved to the database before anything is
  taken from them, and if it cannot be saved exactly, nothing is switched.
- Players who log out in the game world come back to it.
- **Blueprints and bundles**: Java BentoBox's blueprint files (`.blueprint`, and the
  zipped `.blu` of before 3.14) and bundle `.json` files are read as they are. A game mode that ships any builds its islands from them:
  blocks in their states, chest and other container contents, sign text, mob spawners
  and mobs with their names. The `[spawn_here]` sign marks where players arrive and the
  `[start]` sign gets the game mode's welcome text. The files are written to
  `<game mode>/blueprints/` in the data folder on first run and are read from there, so
  blueprints made on a Java server can be dropped in.
- **Making blueprints**: the admin `blueprint` commands (alias `bp`), as in Java
  BentoBox, with its permissions (`admin.blueprint.*`). `pos1` and `pos2` mark the
  corners of a box where the admin stands; `copy [air] [nowater]` reads it into the
  admin's clipboard, a part each tick: blocks with their states, sign text on both
  sides with its colours and styles, container contents (each item with its
  enchantments, potion, name, description, wear and whether it is unbreakable), spawner
  mobs, and mobs and other entities. An entity keeps what Java BentoBox keeps and the
  server can tell: its name with colours, whether it is a baby, a sheep's or shulker's
  colour, whether a wolf or cat is tame, a villager's profession, level and experience,
  glowing, gravity, silence, invulnerability and fire, how high it stood in its block,
  and the way an item frame or painting faces. `origin` sets the place the copy is
  measured from to the block the admin is looking at, up to 20 blocks away, `paste` builds the clipboard where the admin stands
  with its `[spawn_here]` and `[start]` signs as they were copied, `save <name>` writes
  it to `<game mode>/blueprints/<name>.blueprint`, the plain JSON file Java BentoBox
  3.14 and later writes and reads, and `load <name>`, `list`, `rename <name> <new name>`
  and `delete <name>` work on the files there. A blueprint needs a bedrock block, which
  goes at the island's centre. Saving over, renaming and deleting are confirmed by
  repeating the command. A saved blueprint is offered to players once a bundle names it:
  bundles are edited in their `.json` files for now.
- `create [bundle]` and `reset [bundle]`; with more than one bundle and none named, the
  player picks from a panel laid out by Java's `island_creation_panel.yml`. A bundle
  with `requirePermission` needs `<gamemode>.island.create.<bundle>`.
- **BSkyBlock**: `/island` (aliases `is`, `skyblock`, `sb`) and `/bsbadmin` (`bsb`),
  with Java BSkyBlock's config defaults, locales, six blueprints and four bundles.
- **AcidIsland**: `/ai` and `/acid`, with Java AcidIsland's config defaults, locales,
  six blueprints and four bundles. Its config is `acidisland/config.toml`.
  - The worlds are seas: water from the bottom of the world up to `sea-height` (64; 54
    in the nether and end, `nether-sea-height` and `end-sea-height`), of `water-block`,
    over a rolling floor of sand and sandstone on bedrock (`ocean-floor`). Islands are
    built at `island-height` 60. Any game mode gets a sea by giving these under `[world]`.
  - The world has one biome: `default-biome` (SULFUR_CAVES, for its acid-green water
    and fog; a name the server does not know gives a warm ocean), `default-nether-biome`
    and `default-end-biome`.
  - Sulfur vents, as in Java: `sulfur-vent-chance` percent of the overworld's chunks (10)
    have a vent three blocks under the surface, a cap of potent sulfur over magma over
    sulfur in one of four shapes (chimney, mound, twin, crag with spikes). They bubble,
    gas and erupt as geysers. Which chunk has one follows from where the chunk is, where
    Java rolls dice. The server only makes a cap work when it is placed in a loaded
    world, so each vent is placed again once when a player first comes within three
    chunks of it after a restart. Chunks made before vents were added have none.
  - Water burns. A player with water at their feet or over their head takes
    `acid.damage.acid.player` health points (10) each second after `acid.damage.delay`
    seconds (2), gets the `acid.damage.effects` (nausea and blindness, for
    `acid-effect-duration` seconds) and hears the hiss. Armour takes 4% of the damage
    for each armour point and is worn by it. With `acid.damage.snow` a layer of snow
    burns as water does.
  - Lava running down into the sea makes no stone, so the sea cannot be paved over: the
    water stays and hisses. Cobblestone and obsidian are still made, and nothing changes
    in the nether or the end, as in Java.
  - Safe from acid: in a boat or on a raft, with water breathing or conduit power, in
    creative or spectator mode, with a full set of armour if
    `acid.damage.protection.full-armor` is on, with `acidisland.mod.noburn` (not for
    operators), and operators if `acid.damage-op` is off.
    `acidisland.protection.acid.<1-100>` takes that many percent off.
  - Rain burns in the overworld: `acid.damage.rain` health points (1) a second after the
    same delay, with `rain-effects`, unless there is a block anywhere over the player's
    head or they wear a helmet and `acid.damage.protection.helmet` is on.
    `acidisland.protection.rain.<1-100>` takes that many percent off.
  - Monsters and animals in the water take `acid.damage.acid.monster` and `animal` (5)
    a second; chickens only with `acid.damage-chickens`; mobs that live in water are
    left alone. Dropped items are gone after `acid.damage.acid.item` seconds in it (0,
    the default, leaves them).
- **Nether and end islands**: with `nether-generate`, `nether-islands`, `end-generate`
  and `end-islands` under `[world]`, the game mode has void worlds named
  `<world>_nether` and `<world>_the_end`. An island has the same place and the same
  protection in all three. A portal takes a player to the island's part of the other
  world, which is built from the bundle's blueprint the first time anyone goes, and
  back again. Deleting or resetting an island clears all three.
  - A home can be set in the island's part of the nether or the end, and `go` leads
    there. As in Java BentoBox, `allow-set-home-in-nether` and
    `require-confirmation-to-set-home-in-nether` under `[world]` (both true), and the
    same two ending in `-the-end`, say whether it may be done and whether it is asked
    about first.
  - Players hurting each other there is a setting of its own: `PVP_NETHER` and
    `PVP_END`, beside `PVP_OVERWORLD` in the settings panel of a game mode whose
    islands have a part in those worlds.
  - The Level addon counts those parts with `nether: true` and `end: true` in its
    config. What a part is made of when it is built does not count, as with a new island.
  - With `nether-islands` or `end-islands` off, that world is an ordinary one with the
    server's own terrain, which all players share. A portal there leads home.
  - A nether with islands has a roof of bedrock, netherrack and glowstone, unless
    `nether-roof` is false.
- Fire and explosions: an island's settings say whether fire spreads (`FIRE_SPREAD`) and
  burns blocks (`FIRE_BURNING`), and whether TNT (`TNT_DAMAGE`) and creepers
  (`CREEPER_BLOCK_DAMAGE`) break its blocks; `CREEPER_DAMAGE` is for the whole world. As in
  Java OneBlock and BSkyBlock, these are hidden from players (all but the last) until an
  admin shows them. Not offered, as the server does not tell plugins: `CROP_TRAMPLE`, and
  `FIRE_IGNITE` (lava and lightning).
- `reload` (admin) reads the game mode's config, the addons' configs, OneBlock's phase
  files, blueprints, panel templates and locale files again without a restart. A file
  with a mistake is reported and what was loaded stays in use. The world name, the
  command aliases and whether there is a nether or end are used only at start-up; a
  change to those is reported as needing a restart.
- Several game modes run in the one plugin, each with its own worlds, commands,
  permissions and saved data (`database/<game mode>/`).

## Not done yet

The [roadmap](ROADMAP.md) has the order things will be done in. In short:

- **Framework**
  - Most of Java's 150 flags (62 are in), command ranks, typing "confirm" before a reset.
  - The `language` command; the team, invite and homes panels.
  - Admin `purge`, `team fix`, `setprotectionlocation`, `range display` and bonus ranges.
  - Un-taming the animals of a player who leaves a team, and their money.
- **Blueprints**
  - The bundle editor panel (bundles are edited in their `.json` files), showing the
    marked box with particles, `blueprint sink`, copying biomes, costs and use limits.
  - Banners' patterns, display entities, the dye a sign was coloured with, and item
    details other than those listed above.
  - What the server gives a plugin no way to read or set: what item frames hold,
    paintings' pictures, horses' looks and saddles, villager types and trades.
- **Nether and End**
  - The spawn protection of a nether without islands; making a portal where a player arrives (`create-and-link-portals`,
    `make-nether-portals`, `make-end-portals`); block values of their own for a world
    in Level's `blockconfig.yml`.
- **AcidIsland**: purified water (`acid.purified-water`); geyser offerings (items thrown
  into a vent coming back as rewards); rain that does not burn in cold and dry biomes (it
  burns in every biome);
  throwing a player who fell under the world back up; armour taking some of a mob's
  burn. The sea floor's shape is not Java's Perlin noise, and has no sulfur or cinnabar.
- **Game modes**: CaveBlock, SkyGrid and Boxed.
- **OneBlock**: MythicMobs bosses in finales; fires lit by a finale's fireballs, which the
  server does not tell plugins about; the bank and economy phase requirements.
- **Level**: the top ten by day, week and month; the detail, donation and value panels;
  donated blocks; chest contents; `admin level setvalue`.
- **Warps**: the `PLACE_WARP` flag (team members may place signs).
- **Challenges**: the admin panels (challenges are edited in `default.json`), team
  challenges, money, biome and advancement requirements,
  statistics about one item or mob, the history log.
- **InvSwitcher**: an inventory for each island; statistics about single blocks, items and
  mobs, which stay the same in every world.
- **Placeholders**: other plugins cannot ask for them yet (there is no placeholder
  plugin for Pumpkin); the visitor lists and counts.

Known differences from Java BentoBox: an island's nether and end parts are built when a
player first goes there, not when the island is made. No island is made within 208
blocks of the middle of a world whose islands reach the end, because the server runs the
dragon fight there and a plugin cannot turn it off, so the first island is not at 0,0.
Each game mode has a database folder of its own.

## Commands

Commands follow Java BentoBox. Every command is one entry in a tree in
`core/src/commands.rs`, and the same code handles permissions, player-only checks, help,
wrong-argument messages and confirmation for all of them:

- Permissions are `bentobox:<gamemode>.<command path>`, for example
  `bentobox:oneblock.island.team.invite`. Player commands are allowed by default; admin
  commands need operator level 2. Each island setting has one too, such as
  `bentobox:oneblock.settings.BREAK_BLOCKS`: take it from a group and they cannot change
  that setting.
- Help text comes from the locale keys `commands.<command path>.description` and
  `.parameters`, the keys Java BentoBox uses.
- Arguments are named from the same `.parameters` text, so the client shows them, and
  each command says what tab completion offers per argument (`.completing(..)`: online
  players, team members, or the game mode's own list).
- Commands that need confirming are confirmed by entering the same command again within
  `confirmation-time` seconds (10). `kick-confirmation`, `leave-confirmation` and
  `reset-confirmation` turn it off for those commands.
- A game mode adds its own commands to the same tree (`GameMode::commands`) and its own
  locale text (`GameMode::locales`), so they behave like every other command.

## Addons

An addon is a feature that works with any game mode, such as Level. It implements `Addon`
(`core/src/addons.rs`) and gets what a game mode gets: commands in the game mode's command
trees, locale files (`locales/<Addon>/`), panel templates and config in its own data
folder (`<addon>/`), clicks on its panels, its own permissions, and hooks for islands
made and removed, signs written and blocks broken. A game
mode and other addons ask it questions with `bentobox.request("level", &island)` without
depending on its crate.

The plugin binary names the addons that run with a game mode as a tuple, so neither crate
depends on the other:

```rust
type Addons = (Level, Warps, Challenges, InvSwitcher);
bentobox_pumpkin::export_plugin!(bentobox_oneblock::OneBlockWith<Addons>, bentobox_bskyblock::BSkyBlockWith<Addons>);
```

Each game mode and addon is a cargo feature of the `plugin` crate, and the default build
has them all: `--no-default-features --features acidisland,level` builds AcidIsland with
Level alone.

## Writing a game mode

A game mode implements the `GameMode` trait in `core` and never talks to the server.
What it needs is offered by the framework, the same way for every game mode:

- **Commands**: return `CommandSpec`s from `commands()`; permissions, help, usage lines,
  tab completion and repeat-to-confirm come with them.
- **Text**: put messages in locale files returned from `locales()` and send them with
  `bentobox.tell(user, key, vars)`. MiniMessage, per-player language.
- **World effects**: hooks such as `on_block_break`, `on_block_damage`, `on_island_created`
  and `on_island_ambient` return
  `Effect`s (`Hologram`, `RemoveHologram`, `Sound`, `Particles`, `Biome`, `Commands`, `Drop`,
  `Lightning`) and the framework carries them out.
  The same services can be called directly: `bentobox.show_hologram(..)`,
  `set_biome_around(..)`.
- **Menus**: build a `Panel` of `PanelItem`s and show it with `bentobox.open_panel(..)`;
  clicks on items that have an `id` arrive in `on_panel_click`. Showing a panel with the
  same title and size again changes the items in place.
- **Panel templates**: panels are laid out by YAML files in Java BentoBox's format, in
  `panels/` (framework) and `<game mode>/panels/` (game mode) in the data folder, so
  admins can move, restyle or remove buttons. A game mode ships its templates from
  `panels()` and gives each button type its meaning in `bentobox.build_panel`.
- **Island status**: return an `IslandStatus` from `island_status` and the framework keeps
  a bar and an action bar line up to date for the players on each island.
- **Player settings**: `bentobox.player_meta` / `set_player_meta` keep small things per
  player.
- **Refusing a break**: `may_break` can stop a block being broken and say why, after asking
  the player's permissions or starting something.
- **Boss fights**: `bentobox.start_boss(..)` with a `BossSpec` runs a fight on an island: the
  boss and its minions, a health bar for the players there, only players able to hurt it,
  the boss brought back if it leaves, and gone when nobody is left. `on_boss_defeated` and
  `on_boss_retreated` say how it ended.
- **Islands from files**: return blueprint and bundle files from `blueprints()` and the
  framework pastes them; `create_island` is then only the fallback. Give the nether and
  end settings under `[world]` for islands in three worlds.
- **A sea**: `sea-height`, `water-block` and `ocean-floor` under `[world]` (and the same
  for the nether and end) fill the world with water; Level then counts what is under
  it with its `underwater` multiplier.
- **Every second**: `every_second` is called once a second with the platform, for what
  goes on all the time. Players say what they wear and ride, and can be hurt and given
  status effects; worlds say whether it rains, how high a column is and which mobs and
  dropped items are in them (`PlayerHandle`, `WorldAccess`).
- **Permissions of its own**: return them from `permissions()`.
- **Reloading**: keep config and other things read from files in a `Reloadable` and set
  them again in `reload`.
- **Tests**: `bentobox_core::testing` (feature `testing`) has a fake server, world and
  players that remember what was done to them, so a game mode can be tested natively.
- **Storage**: `storage::save/load` keep any serde type as JSON by table and id.
- **Config**: `load_config` reads a TOML file over the type's defaults.
  It writes the file back with a comment over each setting: the doc comments of the
  struct's fields, through `#[derive(ConfigComments)]`. An older file gains new settings and
  comments and keeps its values; comments an admin added are not kept.

New abilities belong in `core` behind the `Platform` and `WorldAccess` traits, with the
Pumpkin side in the `pumpkin` crate, so the next game mode gets them too.

## Locales

`core/locales/` and `gamemodes/oneblock/locales/` hold the locale files from Java BentoBox
and AOneBlock. Keep them identical to the Java files so that text and translations can
move between the projects; messages that only BentoBox-rs has go in `core/locales-rs/`.
Text is MiniMessage; legacy `&` colour codes still work. On first run the files are copied
to `plugins/data/bentobox/locales/`, where admins can edit them.

## Placeholders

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

An addon adds its own with `Addon::placeholders` and `Addon::placeholder`; any code can
call `BentoBox::replace_placeholders(player, text)`.

## Layout

| Path | What it is |
| --- | --- |
| `core/` | The framework: islands, grid, ranks, flags, storage, locales. Knows nothing about Pumpkin. |
| `gamemodes/oneblock/` | The OneBlock game mode and its phase files (`resources/`). |
| `gamemodes/bskyblock/` | The BSkyBlock game mode and its blueprints (`blueprints/`). |
| `gamemodes/acidisland/` | The AcidIsland game mode: its acid (`src/acid.rs`) and blueprints. |
| `addons/level/` | The Level addon: island levels and the top ten. |
| `addons/warps/` | The Welcome Warp Signs addon. |
| `addons/challenges/` | The Challenges addon. |
| `addons/invswitcher/` | The InvSwitcher addon. |
| `config-derive/` | `#[derive(ConfigComments)]`, for the comments in config files. |
| `pumpkin/` | The adapter: the only crate that uses Pumpkin's plugin API. |
| `plugin/` | Builds `bentobox.wasm`. Cargo features choose the game modes and addons. |
| `bot-tests/` | Scripted players that test the plugin on a real server. Not part of the workspace. |

## Build and test

```sh
rustup target add wasm32-wasip3
cargo test            # core and game modes, natively
./build.sh            # builds target/wasm32-wasip3/release/bentobox.wasm
./build.sh install    # also copies it to ../pumpkin-server/plugins/
```

The plugin writes to its data folder, so the server must grant it `fs.write.data`: answer
the console prompt, or add this to `pumpkin.toml`:

```toml
[plugins.overrides.bentobox]
allowed_permissions = ["fs.write.data"]
```

Spawn protection must be off. Pumpkin protects the middle of every overworld, the game
world included, so with the default `spawn_protection = 16` players who are not ops cannot
break the first island's block. Set `spawn_protection = 0` in `pumpkin.toml`; the plugin
warns at start-up if it is not.

### Bot tests

`cargo test` checks the logic against a stand-in for the server. The bot tests check the
real thing: scripted players join a Pumpkin server running the plugin, run commands, click
panels and dialog buttons, break blocks and hit each other, and the scenarios fail if what
they see is wrong.

```sh
cd bot-tests
./run.sh              # build the plugin, start a server with nothing saved, run every scenario
./run.sh team panel   # only the scenarios whose names contain "team" or "panel"
```

- The server is `../pumpkin-server/pumpkin` unless `PUMPKIN` names another. It runs in
  `bot-tests/target/server` on ports 25590 and 19190 in offline mode, so a server on the
  usual ports is left alone.
- Scenarios are in `bot-tests/src/scenarios.rs`; what a bot can do is in `bot-tests/src/bot.rs`.
- Besides commands, chat, panels and dialogs, a bot can be given items, place a block
  against a face, place a sign and write or rewrite it, read what the server sent for a
  sign (text and colours), break blocks, hit a mob or a player, say where it stands and
  which way it looks, turn to look at a point, open a chest and say what is in it, and
  say what mobs it sees (baby or grown, name, and the data the server sent, such as a
  sheep's colour). Scenarios can type into the server's console and read its log.
- What the scenarios cover: a new island and its magic block; the settings panel, its
  tabs, hiding a flag as an admin and the world's settings; teams by dialog; visitors
  kept from breaking blocks and from hurting mobs; PVP and locked islands; level, top ten
  and the level report in the console; the challenges panel and completing a challenge
  with items; a game mode with challenges of its own, done in its nether; warp signs (written, refused, warped to and broken); homes; reset; admin
  commands; player counts and the spawn island; a BSkyBlock island and its End; a reset
  refused by its cool down and a teleport that waits for the player to stand still; an
  AcidIsland island, its sea and the burn of its water; an inventory for each game; a challenge
  that takes blocks and a mob; a visitor who may not light fires, take an armour stand or
  an item, or arrive by ender pearl; a visitor who comes and goes, falls, dies and is locked out; players who leave a team or are kicked while away and lose
  their things, a banned command and a home that is not safe any more; TNT and a creeper beside a magic block; magic blocks of every kind (plant, water, mob); the nether
  roof and an ordinary nether; the
  admin blueprint commands: a box with a chest, a coloured sign, a torch, a nether portal
  and a named baby sheep copied and pasted, saved to a file, listed, loaded, made into an
  island through a bundle, and deleted.
- The bots' server reads `oneblock-config.toml` (no reset cool down, as a scenario resets
  an island it has just made) `bskyblock-config.toml` (a teleport delay of two seconds) and `acidisland-config.toml`
  (weaker acid, so that a bot lives to say it was burned).
- The bots use [Azalea](https://github.com/azalea-rs/azalea), which needs nightly Rust
  (pinned in `bot-tests/rust-toolchain.toml`) and speaks one Minecraft version at a time.
  When Pumpkin moves to a new Minecraft version, move the Azalea commit in
  `bot-tests/Cargo.toml` to the one for that version.
- GitHub Actions runs them on pull requests and every night, against Pumpkin's nightly
  build (`.github/workflows/bot-tests.yml`).

## Pumpkin version

| Thing | Version |
| --- | --- |
| `pumpkin-plugin-api` (crates.io) | `=0.3.0` (0.3.0+26.4-26.70) |
| WIT package | `pumpkin:plugin@0.2.0` |
| Rust target | `wasm32-wasip3` |
| Server | Pumpkin nightly from 2026-12-17 or later; tested with 2026-12-20 |
| Minecraft client | 26.4.1 on nightlies from 2026-12-20, 26.4 on older ones |

On the 0.3.0 release, clients draw blocks in void chunks dark; the nightly fixes that. The
plugin API is pre-release, so expect changes with each Pumpkin version.

## License

EPL-2.0, the same as BentoBox.
