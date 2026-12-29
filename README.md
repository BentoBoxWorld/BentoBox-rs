# BentoBox for Pumpkin

## Your players are going to have a great time.

BentoBox turns a
[Pumpkin](https://pumpkinmc.org) Minecraft server into a skyblock server: players type one
command, get an island, and build it up alone or with friends while the plugin keeps it
safe from everyone else. There are three games, each with four add-ons, and one plugin file
can run them all at once.

BentoBox is the world's leading island-game plugin with millions of downloads and thousands of servers. It is supported by contributors, open source, and maintained by tastybento.

## Games

| Game | Start with | What it is |
| --- | --- | --- |
| **OneBlock** | `/ob` | One magic block floating in the void. Break it and another appears, through phase after phase of blocks, chests, mobs and bosses. |
| **BSkyBlock** | `/island` | Classic skyblock: a small island, a tree, a chest and a lot of nothing. Choose from several islands, with a nether and an end to reach. |
| **AcidIsland** | `/ai` | An island in a sea of acid. The water burns, and so does the rain. |

## Features

- **Teams:** invite friends, trust or coop helpers, and pass on ownership.
- **Protection:** owners choose what visitors may do on their island, from a menu. They can
  also lock the island, or ban and expel players.
- **Homes, resets and names:** several homes per island, a fresh start when wanted, and a
  name for the island.
- **Levels and a top ten:** islands earn levels from the blocks on them.
- **Challenges:** over 50 tasks with rewards, and you can edit them or write your own.
- **Warps:** put up a `[Welcome]` sign and anyone can visit.
- **Separate inventories:** each game keeps its own items, health and experience.
- **Your own starter islands:** build one in the game, copy it and save it.
- **For admins:** commands to manage islands, teams and settings, permissions for
  everything, and commented config files.
- **Many languages:** players see messages in the language of their game.

## Install

You need Pumpkin's **nightly build of 24 December 2026** (commit `731287d`) and Minecraft
26.4.1. It is the last build that works for now, and is still available as the Docker image
`ghcr.io/pumpkin-mc/pumpkin:sha-731287d`.

**Do not use Pumpkin 0.3.1 or a later nightly yet.** The server freezes when a player is sent
to an island ([Pumpkin issue 5438](https://github.com/Pumpkin-MC/Pumpkin/issues/5438)). A
[fix](https://github.com/Pumpkin-MC/Pumpkin/pull/5450) is waiting to be merged.

1. [Install Pumpkin](https://pumpkinmc.org), start it once so that it writes
   `pumpkin.toml`, then stop it.
2. In `pumpkin.toml`, change these two settings. Without them, players may be unable to
   break blocks on the first island, or be kicked when they fall into the void.

   ```toml
   spawn_protection = 0
   allow_flight = true
   ```

3. From the [releases page](https://github.com/BentoBoxWorld/BentoBox-rs/releases), download
   one file and put it in the server's `plugins` folder:
   - `bentobox-oneblock.wasm`, `bentobox-bskyblock.wasm` or `bentobox-acidisland.wasm` for
     one game with all four add-ons. These are also on Pumpkin's plugin marketplace.
   - `bentobox.wasm` for all three games on one server.

   Use only one file. Pumpkin loads just one of them, and they keep their data in the same
   place, so you can change to another later and keep your islands.
4. Start the server. When it asks, allow the plugin to write to its data folder.
5. Join and type `/ob`, `/island` or `/ai`.

Settings are in `plugins/data/bentobox/`, with a `config.toml` for each game. Type
`/ob help` for a game's player commands and `/oba help` for its admin commands.

## More

- [Server guide](docs/server-guide.md): commands, settings, permissions, games and add-ons
- [Placeholders](docs/placeholders.md) for messages, menus and signs
- [Known issues](docs/known-issues.md) and what is not done yet
- [Roadmap](ROADMAP.md) and [history](docs/history.md)
- [Development](docs/development.md): building, testing, and writing games and add-ons

Found a bug? [Open an issue](https://github.com/BentoBoxWorld/BentoBox-rs/issues).
Licensed under [EPL-2.0](LICENSE).
