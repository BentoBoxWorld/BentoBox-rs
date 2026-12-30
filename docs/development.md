# Development

BentoBox-rs is a Rust rewrite of [BentoBox](https://github.com/BentoBoxWorld/BentoBox),
built as one [Pumpkin](https://github.com/Pumpkin-MC/Pumpkin) WASM plugin. Work happens on
`develop`; `main` holds releases and changes only by pull request.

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

The server also needs the settings in the [README](../README.md#install).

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
- The bots' server reads `oneblock-config.toml` (no reset cool down, as a scenario resets
  an island it has just made) `bskyblock-config.toml` (a teleport delay of two seconds) and `acidisland-config.toml`
  (weaker acid, so that a bot lives to say it was burned).
- The bots use [Azalea](https://github.com/azalea-rs/azalea), which needs nightly Rust
  (pinned in `bot-tests/rust-toolchain.toml`) and speaks one Minecraft version at a time.
  When Pumpkin moves to a new Minecraft version, move the Azalea commit in
  `bot-tests/Cargo.toml` to the one for that version.
- GitHub Actions runs them on pull requests against the Pumpkin build named below, and every
  night against Pumpkin's nightly build (`.github/workflows/bot-tests.yml`).

## Pumpkin version

| Thing | Version |
| --- | --- |
| `pumpkin-plugin-api` (crates.io) | `=0.3.0` (0.3.0+26.4-26.70) |
| WIT package | `pumpkin:plugin@0.2.0` |
| Rust target | `wasm32-wasip3` |
| Server | Pumpkin nightly of 2026-12-30 (commit `b2e8a21`, Docker image `ghcr.io/pumpkin-mc/pumpkin:sha-b2e8a21`) |
| Minecraft client | 26.4.1 on nightlies from 2026-12-20, 26.4 on older ones |

On the 0.3.0 release, clients draw blocks in void chunks dark; the nightly fixes that. The
0.3.1 release and nightlies from 26 to 29 December freeze when a player is teleported to another world
([Pumpkin issue 5438](https://github.com/Pumpkin-MC/Pumpkin/issues/5438)). The
plugin API is pre-release, so expect changes with each Pumpkin version.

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
- **A flag of its own for a block**: `break_flag` names the protection flag that guards a
  block in place of `BREAK_BLOCKS`, as OneBlock's `MAGIC_BLOCK` does.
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

The list is in [placeholders](placeholders.md). An addon adds its own with
`Addon::placeholders` and `Addon::placeholder`; any code can call
`BentoBox::replace_placeholders(player, text)`.

## Releases

`main` holds releases only. To make one:

1. Set the version in `Cargo.toml`.
2. Open a pull request from `develop` to `main`, titled `Release x.y.z`.
3. Draft the release on GitHub with the tag `x.y.z`, targeting `main`.
4. Merge the pull request, then publish the draft. That makes the tag, which starts the
   build that attaches the plugin files to the release.
