#!/bin/sh
# Runs the bot tests: starts a Pumpkin server with the plugin and nothing saved, lets the
# bots loose on it and stops it again.
#
#   ./run.sh              every scenario
#   ./run.sh team panel   only scenarios whose names contain "team" or "panel"
#
# PUMPKIN  the server to run (default: ../../pumpkin-server/pumpkin)
# PLUGIN   the plugin to test (default: ../target/wasm32-wasip3/release/bentobox.wasm,
#          built first if PLUGIN is not set)
set -e
cd "$(dirname "$0")"
HERE=$(pwd)
PUMPKIN=${PUMPKIN:-$HERE/../../pumpkin-server/pumpkin}
if [ -z "$PLUGIN" ]; then
  (cd .. && ./build.sh)
  PLUGIN=$HERE/../target/wasm32-wasip3/release/bentobox.wasm
fi
[ -x "$PUMPKIN" ] || { echo "No Pumpkin server at $PUMPKIN. Set PUMPKIN."; exit 2; }

cargo build

SERVER=$HERE/target/server
rm -rf "$SERVER"
mkdir -p "$SERVER/plugins"
cp pumpkin.toml "$SERVER/"
cp "$PLUGIN" "$SERVER/plugins/bentobox.wasm"
mkdir -p "$SERVER/plugins/data/bentobox/oneblock"
cp oneblock-config.toml "$SERVER/plugins/data/bentobox/oneblock/config.toml"
mkdir -p "$SERVER/plugins/data/bentobox/bskyblock"
cp bskyblock-config.toml "$SERVER/plugins/data/bentobox/bskyblock/config.toml"
mkdir -p "$SERVER/plugins/data/bentobox/acidisland"
cp acidisland-config.toml "$SERVER/plugins/data/bentobox/acidisland/config.toml"

# The server's console is a pipe, so that scenarios can type commands into it.
mkfifo "$SERVER/console"
sleep 100000 > "$SERVER/console" &
HOLD=$!
(cd "$SERVER" && exec "$PUMPKIN" < console > server.log 2>&1) &
PID=$!
stop() {
  echo stop > "$SERVER/console" 2>/dev/null || true
  n=0
  while kill -0 "$PID" 2>/dev/null && [ "$n" -lt 15 ]; do n=$((n + 1)); sleep 1; done
  kill "$PID" "$HOLD" 2>/dev/null || true
}
trap stop EXIT

i=0
until grep -q "Server is now running" "$SERVER/server.log" 2>/dev/null; do
  i=$((i + 1))
  if [ "$i" -gt 60 ] || ! kill -0 "$PID" 2>/dev/null; then
    echo "The server did not start:"; tail -20 "$SERVER/server.log"; exit 2
  fi
  sleep 1
done

BOT_SERVER=127.0.0.1:25590 BOT_CONSOLE=$SERVER/console BOT_LOG=$SERVER/server.log "${CARGO_TARGET_DIR:-./target}/debug/bentobox-bot-tests" "$@"
