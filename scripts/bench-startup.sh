#!/usr/bin/env bash
# Startup bench: how long the owner waits from launch to Home's rows, web (phone, shaped network) and
# TUI (`wsx chat`), on an isolated release build with its own wsxd and 19 seeded projects under
# .work/bench. A bench, never a test (AGENTS.md "Test placement"); it calls no model.
#   scripts/bench-startup.sh [web|tui|all] [runs]     print one JSON line per client
#   scripts/bench-startup.sh start|stop|reset     start: seed, run wsxd and the site (bench-chat-reads.sh uses it)
# Needs `cargo build --release -p wsx -p wsx-daemon`, Chrome (CHROME_BIN) and Node 22. Shaping:
# BENCH_RTT_MS (70) and BENCH_KBPS (1250 = 10 Mbit/s).
set -euo pipefail
REPO="$(cd "$(dirname "$0")/.." && pwd)"
B="$REPO/.work/bench"
BIN="${WSX_BENCH_BIN:-$REPO/target/release}"
PORT="${WSX_BENCH_PORT:-4698}" # the page's address, where the bench puts its shaped link
SITE_PORT=$((PORT - 2))      # where the site listens
PROJECTS=19
export WSX_HOME="$B" WSX_SOCKET="$B/state/wsx.sock" WSX_DAEMON_BIN="$BIN/wsxd" PATH="$BIN:$PATH"
unset WSX_PANE_ID WSX_TASK_BROKER WSX_TASK_ACTOR WSX_AGENT_TREE

stop() {
  if [ -f "$B/web.pid" ]; then kill "$(cat "$B/web.pid")" 2>/dev/null || true; fi
  rm -f "$B/web.pid"
  [ -d "$B" ] && "$BIN/wsx" daemon stop --force >/dev/null 2>&1 || true
}

seed() {
  [ -f "$B/seeded" ] && return
  mkdir -p "$B"/{state,cache,projects} "$B/config/web"
  chmod 700 "$B" "$B/state" "$B/config/web"
  : >"$B/config/config-v2.toml"
  for n in $(seq -w 1 "$PROJECTS"); do
    dir="$B/projects/bench-$n"
    mkdir -p "$dir"
    git -C "$dir" init -q -b main
    printf '# %s\n' "$n" >"$dir/README.md"
    git -C "$dir" add README.md
    git -C "$dir" -c user.name=bench -c user.email=bench@example.invalid commit -q -m start
    printf '[[projects]]\nname = "bench-%s"\npath = "%s"\n' "$n" "$dir" >>"$B/config/config-v2.toml"
  done
  cat >"$B/config/web/bench.toml" <<TOML
id = "bench"
name = "wsx bench"
port = $SITE_PORT
public_origin = "https://127.0.0.1:$PORT"
panels = ["chat", "files", "terminal"]
theme = "default"

[access]
projects = "all"
capabilities = ["chat_send", "chat_answer", "files_read", "files_write", "terminal_view", "terminal_input","media_download", "media_upload", "task_view", "task_act"]
TOML
  chmod 600 "$B/config/web/bench.toml"
  # ^ The shaped link's own certificate; Chrome is told to trust its key (CHROME_ARGS).
  openssl req -x509 -newkey rsa:2048 -nodes -days 30 -subj /CN=127.0.0.1 -addext subjectAltName=IP:127.0.0.1 \
    -keyout "$B/link.key" -out "$B/link.crt" 2>/dev/null
  "$BIN/wsx" daemon recover >/dev/null
  # ^ Chats are made without a message: nothing starts an agent.
  for n in $(seq -w 1 "$PROJECTS"); do
    "$BIN/wsx" chat new "lead-$n" -p "bench-$n" >/dev/null
    "$BIN/wsx" chat new "side-$n" -p "bench-$n" >/dev/null
  done
  touch "$B/seeded"
}

start() {
  seed
  "$BIN/wsx" daemon status 2>/dev/null | grep -q "Runtime: running" || "$BIN/wsx" daemon recover >/dev/null
  "$BIN/wsx" status >/dev/null # registers the config's projects with wsxd, which the web site lists
}

serve() {
  if [ ! -f "$B/web.pid" ] || ! kill -0 "$(cat "$B/web.pid")" 2>/dev/null; then
    nohup "$BIN/wsx" web serve bench >"$B/web.log" 2>&1 &
    echo $! >"$B/web.pid"
  fi
  until [ "$(curl -s --noproxy 127.0.0.1 -o /dev/null -w '%{http_code}' -H "Host: 127.0.0.1:$PORT" "http://127.0.0.1:$SITE_PORT/manifest.webmanifest" || true)" = 200 ]; do
    kill -0 "$(cat "$B/web.pid")" 2>/dev/null || { cat "$B/web.log" >&2; exit 1; }
    sleep 0.2
  done
}

case "${1:-all}" in
  stop) stop ;;
  start) start; serve ;;
  reset) stop; rm -rf "$B" ;;
  web|tui|all)
    start
    runs="${2:-3}"
    if [ "$1" != tui ]; then
      serve
      code="$("$BIN/wsx" web pair bench | grep -Eo '[A-Z0-9]{5}-[A-Z0-9]{5}' | head -1)"
      echo -n "web "
      # ^ Trusted by its key (a certificate error would keep Chrome from caching anything, or running the worker).
      spki="$(openssl x509 -in "$B/link.crt" -pubkey -noout | openssl pkey -pubin -outform der | openssl dgst -sha256 -binary | base64)"
      CHROME_ARGS="--ignore-certificate-errors-spki-list=$spki" node "$REPO/scripts/bench-startup.mjs" "https://127.0.0.1:$PORT/" "$code" "$runs" "$SITE_PORT" "$B/link.key,$B/link.crt"
    fi
    if [ "$1" != web ]; then
      echo -n "tui "
      python3 -B "$REPO/scripts/bench-startup.py" "$BIN/wsx" "$B/projects/bench-01" "bench-19" "${2:-5}"
    fi
    ;;
  *) sed -n 2,10p "$0"; exit 2 ;;
esac
