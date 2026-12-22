#!/bin/sh
# The live wsx: this checkout's release build as the owner's own wsx, run from
# <main checkout>/.work/web-live, with its web site as the launchd job dev.wsx.web, or pm2 app
# wsx-web before the owner ran scripts/launchd/install.sh (docs/web-deploy.md,
# docs/tasks.md "Deploy and release"). The running wsxd hands its sessions over to the new build.
#   scripts/live.sh           build this checkout now and make it the live wsx
#   scripts/live.sh deploy    tasks.deploy.command, run by `wsx project deploy` in a temporary copy
#   scripts/live.sh rollback  back to the wsx before the last install
#   WSX_LIVE_OLDER=1 scripts/live.sh [deploy]  install a commit that lacks the live one
#   scripts/live.sh status    what runs where
# The first run on a Mac makes .work/web-live, links wsx, wsxd and wsx-live in ~/.local/bin (so
# `wsx-live` runs this script from any folder), and starts wsx-web on the site file.
# A second wsx that never touches the live sessions is scripts/dev.sh.
set -eu
repo=$(cd "$(dirname "$(realpath "$0")")/.." && pwd)
main=$(git -C "$repo" worktree list --porcelain | sed -n '1s/^worktree //p')
live="$main/.work/web-live"
bin="$HOME/.local/bin"
site="${WSX_LIVE_SITE:-$HOME/.config/wsx/web/wsx.toml}"
# ^ The live wsx reads the owner's own folders and socket, never a dev or pane override.
clean_env() { env -u WSX_HOME -u WSX_SOCKET -u XDG_STATE_HOME -u WSX_PANE_ID "$@"; }

need() { command -v "$1" >/dev/null || { echo "$1 is not on PATH${2:+ ($2)}" >&2; exit 1; }; }

step=start
step() { step=$1; echo "== live step: $1 ($(date '+%H:%M:%S'))"; }

# $1 identifier, $2 binary. On a Mac, a fixed signature (scripts/codesign-local.sh) so the owner's
# privacy grants for the program survive the next build.
sign() {
  [ "$(uname)" = Darwin ] || return 0
  sh "$repo/scripts/codesign-local.sh" "$1" "$2"
}

# ^ $live/commit names the commit the live wsx was built from. A build whose commit does not contain
# it would take commits away from the live wsx (a deploy of the default branch while live runs
# another branch), so update and deploy refuse it before they build. Only rollback goes back.
# $1: the checkout, $2: the commit to install.
guard() {
  [ -f "$live/commit" ] && [ -z "${WSX_LIVE_OLDER:-}" ] || return 0
  was=$(cat "$live/commit")
  git -C "$1" merge-base --is-ancestor "$was" "$2" 2>/dev/null && return 0
  echo "refused: the live wsx is $(echo "$was" | cut -c1-10)$(git -C "$1" branch --format=' (%(refname:short))' --contains "$was" 2>/dev/null | head -1)," >&2
  echo "and $(echo "$2" | cut -c1-10) does not contain it: installing it would take those commits out of the live wsx." >&2
  echo "Move the default branch to contain it, or run with WSX_LIVE_OLDER=1. Nothing was built." >&2
  exit 1
}

# $1: the folder with the release wsx and wsxd, $2: the commit they were built from.
install_build() {
  mkdir -p "$live"
  # ^ wsxd sits next to wsx so the web build and the daemon it hands off to stay one revision.
  cp "$1/wsxd" "$live/wsxd.new"
  sign dev.wsx.wsxd "$live/wsxd.new"
  mv "$live/wsxd.new" "$live/wsxd"
  cp "$1/wsx" "$live/wsx.new"
  sign dev.wsx.wsx "$live/wsx.new"
  # ^ Replace, never overwrite in place: hosts exec the new file. The rename over wsx is atomic, so
  # the path never goes missing (a host or `wsx task new` that starts then finds a file to run).
  rm -f "$live/wsx.previous" "$live/commit.previous"
  if [ -e "$live/wsx" ]; then ln "$live/wsx" "$live/wsx.previous"; fi
  if [ -f "$live/commit" ]; then mv "$live/commit" "$live/commit.previous"; fi
  mv "$live/wsx.new" "$live/wsx"
  echo "$2" >"$live/commit"
}

# $1 target, $2 link. A file that is not a link is the owner's own: left as it is.
link() {
  if [ -e "$2" ] && [ ! -L "$2" ]; then
    echo "$2 is a file, not a link: left as it is" >&2
  elif [ "$(readlink "$2" 2>/dev/null || true)" != "$1" ]; then
    mkdir -p "$(dirname "$2")"
    ln -sfn "$1" "$2"
    echo "linked $2 -> $1"
  fi
}

links() {
  link "$live/wsx" "$bin/wsx"
  link "$live/wsxd" "$bin/wsxd"
  link "$main/scripts/live.sh" "$bin/wsx-live"
  found=$(command -v wsx || true)
  [ "$found" = "$bin/wsx" ] || echo "note: wsx on PATH is ${found:-none}; put $bin before it" >&2
}

wsxd_fds() {
  sock=$(clean_env "$live/wsx" daemon status | sed -n 's/^Socket: //p')
  pid=$(lsof -a -c wsxd -U -Fpn 2>/dev/null | awk -v s="$sock" '/^p/{p=substr($0,2)} index($0,"n" s)==1 {print p; exit}')
  echo "wsxd $1: pid ${pid:-unknown}, $([ -n "$pid" ] && lsof -p "$pid" 2>/dev/null | grep -c ptmx || echo unknown) ptmx fds"
}

# ^ wsx-web never replaces wsxd, and a client replaces it only for a newer daemon revision, so the
# install hands off itself and fails with the daemon's reason when the live wsxd stays on an older
# build (docs/daemon-live-upgrade.md "Restart and stop"). $@: extra `daemon restart` flags.
handoff() {
  step "wsxd handoff"
  wsxd_fds before
  clean_env "$live/wsx" daemon restart --if-needed "$@"
  wsxd_fds after
  clean_env "$live/wsx" daemon status | sed -n '3,5p'
}

start_web() {
  [ -f "$site" ] || { echo "no site file $site: see docs/web-deploy.md; the web site is not started" >&2; return; }
  need pm2 "or install the boot jobs: sudo $main/scripts/launchd/install.sh"
  clean_env pm2 start "$live/wsx" --name wsx-web --interpreter none -- web serve --site "$site"
  pm2 save
}

# ^ docs/web-deploy.md "2. At boot": once installed, launchd keeps the site alive, so ending the
# process starts the new binary.
web_job=/Library/LaunchDaemons/dev.wsx.web.plist
web_restart="pkill -TERM -U $(id -u) -f '^$live/wsx web serve'"
[ -f "$web_job" ] || web_restart="pm2 restart wsx-web"

restart_web() {
  if [ -f "$web_job" ] || pm2 describe wsx-web >/dev/null 2>&1; then sh -c "$web_restart"; else start_web; fi
}

# ^ docs/design/boot-without-login.md: at the desktop login, `wsx daemon adopt` moves wsxd into
# the login's session. Rendered on every install; loaded when the login is there to load it.
login_agent() {
  [ "$(uname)" = Darwin ] || return 0
  agent="$HOME/Library/LaunchAgents/dev.wsx.login.plist"
  mkdir -p "$(dirname "$agent")"
  sh "$repo/scripts/launchd/render.sh" "$repo/scripts/launchd/dev.wsx.login.plist" \
    "$(id -un)" "$HOME" "$live" "$site" "$PATH" >"$agent.new"
  if cmp -s "$agent.new" "$agent"; then rm "$agent.new"; return 0; fi
  mv "$agent.new" "$agent"
  launchctl bootout "gui/$(id -u)/dev.wsx.login" 2>/dev/null || true
  launchctl bootstrap "gui/$(id -u)" "$agent" 2>/dev/null \
    && echo "loaded dev.wsx.login" || echo "dev.wsx.login loads at the next desktop login"
}

update() {
  need cargo
  guard "$main" "$(git -C "$main" rev-parse HEAD)"
  step "release build of $(git -C "$main" rev-parse --short HEAD)$(git -C "$main" diff --quiet HEAD || echo ' with uncommitted changes')"
  (cd "$main" && cargo build --release --locked -p wsx -p wsx-daemon)
  step install
  install_build "$main/target/release" "$(git -C "$main" rev-parse HEAD)"
  echo "installed at $live/wsx"
  links
  login_agent || echo "dev.wsx.login was not installed" >&2
  handoff
  step "web site"
  restart_web
}

deploy() {
  test -x "$live/wsx" || { echo "no live site at $live: run scripts/live.sh once by hand" >&2; exit 1; }
  # ^ The whole output goes to $live/deploy.log (the run before stays as deploy.log.1) and to wsx,
  # which keeps only its tail. The script runs again under tee; its exit goes through a file
  # because sh has no pipefail.
  if [ -z "${WSX_DEPLOY_LOGGED:-}" ]; then
    [ -f "$live/deploy.log" ] && mv "$live/deploy.log" "$live/deploy.log.1"
    status="$live/deploy.status"
    { code=0; WSX_DEPLOY_LOGGED=1 sh "$0" deploy 2>&1 || code=$?; echo "$code" >"$status"; } | tee "$live/deploy.log"
    code=$(cat "$status"); rm -f "$status"
    exit "$code"
  fi
  trap 'code=$?; [ $code -eq 0 ] || echo "deploy failed at step: $step (exit $code); full output in $live/deploy.log"' EXIT

  # ^ No test gate: every land already passed `tasks.checks` (fmt, clippy, nextest), and
  # `scripts/live.sh rollback` takes a bad build back (AGENTS.md "Test placement").
  guard . "$(git rev-parse HEAD)"
  step "release build"
  cargo build --release --locked -p wsx -p wsx-daemon
  step install
  install_build target/release "$(git rev-parse HEAD)"
  echo "installed ${WSX_DEPLOY_COMMIT:-this commit} at $live/wsx"
  login_agent || echo "dev.wsx.login was not installed" >&2

  # ^ The deploy may run under the web server itself (an approval tapped in the web client), and pm2
  # and launchd end the app's process tree on restart. Restart once `wsx project deploy` has recorded the deploy
  # and removed this temporary copy (at most 120 s), from a process outside that tree.
  # ! In its own session: wsxd's run supervisor ends the deploy's process group when the deploy
  # exits (wsx-daemon routine.rs `supervise`), which would end this wait before the restart.
  copy=$(pwd)
  log="$live/restart.log"
  # ^ cd out first: pm2 (node) exits with ENOENT when its working directory, this copy, is gone.
  cd "$live"
  /usr/bin/perl -MPOSIX -e 'POSIX::setsid() or die "setsid: $!"; exec @ARGV or die "exec: $!"' \
    sh -c 'i=0; while [ -d "$1" ] && [ $i -lt 120 ]; do sleep 1; i=$((i+1)); done
    date; echo "copy gone after ${i}s"; sh -c "$2"; echo "restart exit $?"' \
    restart "$copy" "$web_restart" >"$log" 2>&1 </dev/null &
  echo "wsx-web restarts after the deploy is recorded; see $log"

  # ^ A wsxd from before the live-pane rule refuses for its exited panes: --close-exited closes those
  # sessions once and asks again. A run by hand leaves that choice to the owner.
  handoff --close-exited
}

rollback() {
  test -e "$live/wsx.previous" || { echo "no earlier build at $live/wsx.previous" >&2; exit 1; }
  mv "$live/wsx.previous" "$live/wsx"
  if [ -f "$live/commit.previous" ]; then mv "$live/commit.previous" "$live/commit"; else rm -f "$live/commit"; fi
  sh -c "$web_restart"
  echo "back to $("$live/wsx" --version); wsxd stays, an older client never downgrades it"
}

status() {
  echo "live: $live/wsx ($([ -x "$live/wsx" ] && "$live/wsx" --version || echo missing))"
  if [ -f "$live/commit" ]; then
    was=$(cat "$live/commit")
    tip=$(git -C "$main" rev-parse HEAD)
    if [ "$was" = "$tip" ]; then where="the default branch tip"
    elif git -C "$main" merge-base --is-ancestor "$was" "$tip"; then where="behind the default branch"
    else where="not on the default branch: a deploy refuses until it is"; fi
    echo "built from: $(echo "$was" | cut -c1-10), $where"
  else
    echo "built from: not recorded (an install before $live/commit)"
  fi
  for name in wsx wsxd wsx-live; do echo "$bin/$name -> $(readlink "$bin/$name" 2>/dev/null || echo none)"; done
  echo "wsx on PATH: $(command -v wsx || echo none)"
  [ -x "$live/wsx" ] && clean_env "$live/wsx" daemon status | sed -n '1,5p'
  if [ -f "$web_job" ]; then
    echo "web: launchd dev.wsx.web, pid $(pgrep -U "$(id -u)" -f "^$live/wsx web serve" || echo none)"
  else
    pm2 describe wsx-web 2>/dev/null | grep -E ' (status|script path|script args) ' || echo "wsx-web: not in pm2"
  fi
}

case "${1:-update}" in
  update) update ;;
  deploy) deploy ;;
  rollback) rollback ;;
  status) status ;;
  *) sed -n '2,11p' "$0" >&2; exit 2 ;;
esac
