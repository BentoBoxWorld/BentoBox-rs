# BentoBox-rs

The [BentoBox](https://github.com/BentoBoxWorld/BentoBox) island framework in Rust, built as
one [Pumpkin](https://github.com/Pumpkin-MC/Pumpkin) WASM plugin. The first game mode is
OneBlock.

**Status: early development.** A player can run `/ob`, get an island with a magic block and
play through Java OneBlock's phase files. Teams, settings, admin commands and most island
commands do not exist yet.

## What works

- `/ob` (alias `/oneblock`): creates a void world, gives the player an island on the grid,
  teleports them there, and takes them home on later uses.
- The magic block: replaced in the same tick it is broken, with drops lifted on top.
- Phases read from Java OneBlock's `phases_index.yml`, phase files and chest files: weighted
  blocks and mobs, fixed blocks, first blocks, chests by rarity, version gating, and the
  jump back at the end. Shipped phase files are written to the plugin's data folder on
  first run and can be edited there.
- `/ob go`, `/ob sethome`, `/ob reset` and teams: `/ob team`, `team invite <player>`,
  `team accept`, `team reject`, `team leave`, `team kick <player>`.
- Protection: break, place, bucket and block-use flags by rank inside the island's
  protected area; the magic block cannot fall, be pushed by pistons or be blown up.
- Players who die in the game world respawn on their island.
- Islands are stored as JSON, one file per island.

## Not done yet

Phase finales, requirements, holograms, biomes and start/end commands; item data in chests
(enchantments, potions, names); team ranks beyond member (trust, coop, promote); the
settings panel;
admin commands; locales other than en-US.

## Layout

| Path | What it is |
| --- | --- |
| `core/` | The framework: islands, grid, ranks, flags, storage, locales. Knows nothing about Pumpkin. |
| `gamemodes/oneblock/` | The OneBlock game mode and its phase files (`resources/`). |
| `pumpkin/` | The adapter: the only crate that uses Pumpkin's plugin API. |
| `plugin/` | Builds `bentobox.wasm`. Cargo features choose the game modes. |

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

## Pumpkin version

| Thing | Version |
| --- | --- |
| `pumpkin-plugin-api` (crates.io) | `=0.3.0` (0.3.0+26.4-26.70) |
| WIT package | `pumpkin:plugin@0.2.0` |
| Rust target | `wasm32-wasip3` |
| Server | Pumpkin nightly from 2026-12-17 or later |

On the 0.3.0 release, clients draw blocks in void chunks dark; the nightly fixes that. The
plugin API is pre-release, so expect changes with each Pumpkin version.

## License

EPL-2.0, the same as BentoBox.
