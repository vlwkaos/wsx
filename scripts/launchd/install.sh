#!/bin/sh
# Install wsxd and the web client as system LaunchDaemons, so both start after a reboot with no
# desktop login (docs/design/boot-without-login.md). The owner runs it once, with sudo:
#   sudo ~/ws/wsx/scripts/launchd/install.sh
# It renders dev.wsx.wsxd and dev.wsx.web for the user who ran sudo, puts them in
# /Library/LaunchDaemons, ends the pm2 app wsx-web, loads both, and lets macOS mount external disks
# before a login. Run it again after it changes; `install.sh remove` takes the two jobs out again.
set -eu
[ "$(id -u)" = 0 ] && [ -n "${SUDO_USER:-}" ] && [ "$SUDO_USER" != root ] \
  || { echo "run it as: sudo $0" >&2; exit 1; }
here=$(cd "$(dirname "$0")" && pwd)
main=$(sudo -u "$SUDO_USER" git -C "$here/.." worktree list --porcelain | sed -n '1s/^worktree //p')
home=$(dscl . -read "/Users/$SUDO_USER" NFSHomeDirectory | sed 's/^NFSHomeDirectory: //')
live="$main/.work/web-live"
site="$home/.config/wsx/web/wsx.toml"
# ^ The owner's login-shell PATH, so agents a boot wsxd starts find claude, codex and pi.
path=$(sudo -u "$SUDO_USER" -i sh -c 'printf %s "$PATH"')
as_user() { sudo -u "$SUDO_USER" -i "$@"; }

remove() {
  for job in dev.wsx.web dev.wsx.wsxd; do
    launchctl bootout "system/$job" 2>/dev/null || true
    rm -f "/Library/LaunchDaemons/$job.plist"
  done
}

if [ "${1:-}" = remove ]; then remove; echo "removed; start the site with pm2 again (docs/web-deploy.md)"; exit 0; fi
[ -x "$live/wsx" ] || { echo "no live wsx at $live: run scripts/live.sh first" >&2; exit 1; }
[ -f "$site" ] || { echo "no site file $site (docs/web-deploy.md \"1. Site file\")" >&2; exit 1; }

# ^ pm2 would start a second web server on the same port at the next login.
if as_user sh -c 'command -v pm2 >/dev/null && pm2 describe wsx-web >/dev/null 2>&1'; then
  as_user pm2 delete wsx-web
  as_user pm2 save
fi
for job in dev.wsx.wsxd dev.wsx.web; do
  plist="/Library/LaunchDaemons/$job.plist"
  launchctl bootout "system/$job" 2>/dev/null || true
  sh "$here/render.sh" "$here/$job.plist" "$SUDO_USER" "$home" "$live" "$site" "$path" >"$plist.new"
  plutil -lint "$plist.new" >/dev/null
  chown root:wheel "$plist.new"
  chmod 644 "$plist.new"
  mv "$plist.new" "$plist"
  launchctl bootstrap system "$plist"
  echo "loaded $job"
done
# ^ An external disk (exFAT ~/ws volumes) mounts at boot only with this, not at the first login.
defaults write /Library/Preferences/SystemConfiguration/autodiskmount AutomountDisksWithoutUserLogin -bool true
echo "done: check with 'wsx daemon status' (Launch context) and 'sudo launchctl print system/dev.wsx.web'"
