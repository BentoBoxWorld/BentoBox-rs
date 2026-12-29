# Known issues

What to watch out for, and what is not done yet. The [roadmap](../ROADMAP.md) has the order
things will be done in.

## Problems that come from the server

Pumpkin is young and changes quickly. These are not faults in the plugin, but you will
meet them.

- **Players cannot break blocks on the first island.** Pumpkin protects the middle of every
  overworld, the game worlds included. Set `spawn_protection = 0` in `pumpkin.toml`. The
  plugin warns at start-up if it is not.
- **Players are kicked for flying when they fall into the void.** Set `allow_flight = true`
  in `pumpkin.toml`.
- **The server freezes when a player is sent to an island** on Pumpkin 0.3.1 and later
  nightlies ([Pumpkin issue 5438](https://github.com/Pumpkin-MC/Pumpkin/issues/5438)). Use the
  nightly of 24 December 2026, `ghcr.io/pumpkin-mc/pumpkin:sha-731287d`, until it is fixed.
- **Islands look dark** on the 0.3.0 release. Use the build above.
- **"A new update is available" may name an older version.** The 26.4.1 nightly offers the
  0.3.0 release for 26.4, which is older. Do not go back to it.
- **Advancements can be lost when Minecraft's version changes.** The server refuses
  advancement files written for an older version. Back up the world before updating.
- **Water placed on the side of an island only falls.** In the ordinary game it also
  spreads one block to each side, so some cobblestone generators need another shape.
- **Rain may thin for a moment** when a player arrives from a world with other weather.
  The plugin has to flip the weather to show the new player the right one.
- **No island is made within 208 blocks of the middle** of a world whose islands reach the
  end, because the server runs the dragon fight there.

## Not done yet

### Islands and settings

- Some of BentoBox's protection settings, and choosing which rank may use a command. The
  server does not tell plugins about trampled crops, or about fires lit by lava and
  lightning, so there are no settings for those.
- Turning back a boat or minecart that carries a banned or locked-out player. The player is
  sent away within two seconds of arriving instead.
- Keeping arrows and other things shot or thrown on their island: `GEO_LIMIT_MOBS` is for
  mobs only, and only those that came to life since the server started.
- The `language` command, and menus for teams, invitations and homes.
- Admin commands `purge`, `team fix`, `setprotectionlocation` and `range display`, and bonus
  ranges.
- When a player leaves a team, their animals stay tame and their money is not touched.
- The floating tip over obsidian that can be scooped up.

### Starter islands

- A menu for editing bundles (edit their `.json` files), showing the marked box, `blueprint
  sink`, copying biomes, costs and use limits.
- Banner patterns, display entities, and the dye a sign was coloured with.
- Things the server does not let a plugin read or set: what item frames hold, the pictures
  of paintings, the looks and saddles of horses, and the types and trades of villagers.

### Nether and end

- Making a portal where a player arrives (`create-and-link-portals`, `make-nether-portals`,
  `make-end-portals`), and spawn protection in a nether without islands.

### Games

- **OneBlock:** bosses from MythicMobs, and phases that need a bank balance or money. The
  server does not tell plugins about fires lit by a boss's fireballs.
- **AcidIsland:** purified water, rewards for items thrown into a vent, rain that spares
  cold and dry biomes, throwing back up a player who fell under the world, and armour that
  protects mobs.
- **CaveBlock, SkyGrid and Boxed** are not here yet.

### Add-ons

- **Level:** top tens by day, week and month; donated blocks; chest contents; a value for
  each kind of spawner (all count as a plain spawner); `level setvalue`.
- **Warps:** letting team members place the sign.
- **Challenges:** team challenges (the five that ship are left out), menus for editing
  challenges and levels (edit the `.json` file), rewards of money, challenges that need
  money, a biome or an advancement, statistics about one item or mob, and the history log.
- **InvSwitcher:** an inventory for each island. Statistics about single blocks, items and
  mobs are the same in every world.
- **Placeholders:** other plugins cannot use them, and visitor lists and counts are missing.

## Differences from BentoBox for Paper

- An island's nether and end parts are built when a player first goes there, not when the
  island is made.
- Each game has a database folder of its own.
- Settings changed in the admin menu are kept in the database and win over the config file.
- An island keeps only the settings its owner changed, so a new default reaches every
  island that has not chosen for itself.
- Comments you add to a `config.toml` are not kept when the plugin updates the file.
