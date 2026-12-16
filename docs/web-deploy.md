# Deploying the web client on a tailnet

Each site is one `wsx web serve` process on a loopback port. `wsx` never runs `tailscale` or a process manager for you; run the commands below yourself. The contract is in [web-client.md](web-client.md), themes in [web-themes.md](web-themes.md).

| Shape | Public URL | Site file | Use |
|---|---|---|---|
| **Tailscale Service (default)** | `https://<service>.<tailnet>.ts.net/` | `base_path` omitted | One hostname per site. Each site is its own browser origin. |
| Alt-port root | `https://<machine>.<tailnet>.ts.net:8443/` | `base_path` omitted | The host cannot be a tagged device, or the tailnet policy cannot change. |
| Sub-path (secondary) | `https://<machine>.<tailnet>.ts.net/app/<name>/` | `base_path = "/app/<name>"` | Still works. Every app on that hostname shares one browser origin, so a script in a sibling app can use this site's device cookie. |

## 1. Site file

A ready example for the service `wsx` is [examples/wsx.site.toml](examples/wsx.site.toml).

```sh
mkdir -p ~/.config/wsx/web && chmod 700 ~/.config/wsx/web
cp docs/examples/wsx.site.toml ~/.config/wsx/web/wsx.toml
chmod 600 ~/.config/wsx/web/wsx.toml        # the server refuses any other mode
```

The `public_origin` must be the exact origin the browser uses, and `port` must be free (`lsof -iTCP:4690 -sTCP:LISTEN`). For Web Push, run `wsx web vapid`, paste the printed `[push]` block into your copy, and add `"push"` to `capabilities`. The project must already be a wsx project.

A second site is a second file with its own `id`, `port`, service name and, usually, fewer panels and capability bits:

```toml
id = "family"
name = "Home helper"
port = 4691
public_origin = "https://family.<tailnet>.ts.net"
panels = ["chat"]
theme = "default"

[access]
projects = { profile = "family" }        # or a list of paths ("Site file" in web-client.md)
capabilities = ["chat_send", "agent_write", "media_upload", "media_download"]
```

## 2. At boot (launchd)

On a Mac that must serve with nobody logged in at the desktop, the site is the system LaunchDaemon `dev.wsx.web`, with `dev.wsx.wsxd` beside it (docs/design/boot-without-login.md). The owner installs both once; it also deletes the pm2 app below:

```sh
sudo <main checkout>/scripts/launchd/install.sh      # `install.sh remove` takes them out again
```

launchd restarts the site when it ends, so after an upgrade end only this process: `pkill -TERM -U "$(id -u)" -f "^<main checkout>/.work/web-live/wsx web serve"` (`scripts/live.sh` does it). Its log is `<main checkout>/.work/web-live/web.log`.

Without the boot jobs, pm2 runs the site; it starts from a per-user LaunchAgent, so only after a login:

```sh
pm2 start "$(command -v wsx)" --name wsx-web --interpreter none -- web serve --site ~/.config/wsx/web/wsx.toml
pm2 save
pm2 logs wsx-web --lines 5      # expect: wsx web: site 'wsx' on http://127.0.0.1:4690/ ...
```

After a wsx upgrade, restart only this process: `pm2 restart wsx-web`. Never use `pm2 kill`, `pm2 stop all` or `pm2 delete all`. The web server does not start `wsxd`; open `wsx` once on the host, or the page says that wsx is not running.

Loopback check before exposing anything (the `Host` header must be the public host):

```sh
curl -fsS -H 'Host: wsx.<tailnet>.ts.net' http://127.0.0.1:4690/manifest.webmanifest   # "scope":"/"
curl -s -o /dev/null -w '%{http_code}\n' http://127.0.0.1:4690/                             # 421: wrong Host
```

## 3. Tailscale Service

Requirements, each one yours to decide and apply:

| Requirement | Where |
|---|---|
| Tailscale 1.86.0 or later on the host | `tailscale version` |
| The host is a tagged device | Tailnet admin. A tagged device loses its user identity and its key expiry; removing all tags needs re-authentication. |
| Service `svc:wsx` defined with `tcp:443` | Admin console, Services |
| The host approved for the service | Admin console, or an `autoApprovers` rule |
| A grant that lets your devices reach `svc:wsx` on 443 | Tailnet policy |

Policy entries (replace the tag and owner with your own):

```jsonc
"tagOwners":     { "tag:server": ["<owner>"] },
"autoApprovers": { "services": { "svc:wsx": ["tag:server"] } },
"grants": [ { "src": ["autogroup:member"], "dst": ["svc:wsx"], "ip": ["443"] } ]
```

Serve configuration is shared by every app on the node. Use service-scoped commands only and never `tailscale serve reset`. Flags differ between releases; confirm them with `tailscale serve --help`.

```sh
tailscale serve status --json                                          # record the state before
tailscale serve --service=svc:wsx --https=443 127.0.0.1:4690
tailscale serve status --json                                          # the service is listed, others unchanged
```

Remove the site (the service definition and grant stay in the tailnet until you remove them):

```sh
tailscale serve drain svc:wsx     # stop new connections, let open ones finish
tailscale serve clear svc:wsx     # remove this service from this host
pm2 delete wsx-web                # or: sudo <main checkout>/scripts/launchd/install.sh remove
```

The service name appears in public Certificate Transparency logs when its certificate is issued; do not put a sensitive word in it.

## 4. Pair a device

```sh
wsx web pair                 # the only site in ~/.config/wsx/web/; prints XXXXX-XXXXX, valid 10 minutes, one use
wsx web pair wsx             # with several sites: a site id or file name
wsx web devices
wsx web devices --revoke <id>
```

Open the public URL on the device, enter the code, then use the browser's "Add to Home Screen" or "Install". On iPhone, notifications work only from the installed app.

## 5. Check on the tailnet

1. From a second tailnet device, `https://wsx.<tailnet>.ts.net/` shows the pairing form, or the chat on a paired device.
2. If every request answers `421`, the proxy did not pass the public `Host`; compare it with `public_origin`.
3. A device without the grant cannot connect.

## 6. Privacy grants for wsxd (macOS)

macOS decides a file grant (Removable Volumes such as `/Volumes/<disk>`, Full Disk Access, Desktop and Documents) by the *responsible process* of the one that asks. Every agent and pane runs under `wsxd`, so `wsxd` must be its own responsible process and keep one identity across deploys:

- `wsxd` is started by `wsx_core::process::spawn_detached` (`posix_spawn` with `responsibility_spawnattrs_setdisclaim`), by `wsx` and by a live handoff alike. A `wsxd` that an SSH login once started is no longer charged to `sshd-keygen-wrapper`.
- `scripts/live.sh` signs the installed `wsxd` as `dev.wsx.wsxd` and `wsx` as `dev.wsx.wsx` (`scripts/codesign-local.sh`). Their designated requirement is `identifier "dev.wsx.wsxd"` for every build, where an unsigned build's is its `cdhash`, so a grant does not drop at the next deploy. Check: `codesign -d -r- ~/.local/bin/wsxd`.

The owner's one-time step:

1. System Settings > Privacy & Security > Full Disk Access (or Files & Folders > Removable Volumes), `+`, and add the file `wsxd` that `~/.local/bin/wsxd` links to: `<main checkout>/.work/web-live/wsxd` (`readlink ~/.local/bin/wsxd`). Switch it on.
2. After the **first** deploy that carries this, run `wsx daemon restart` once. The old `wsxd` that does that deploy's handoff starts the new one without the change, so the new `wsxd` is still charged to the old process; the restart's handoff is the first one started by a `wsxd` that has it. Panes and agents started before it keep the old charge until they are started again.
3. No restart and no new grant after a later deploy: the path and the designated requirement stay the same.

Check with `ls /Volumes/<disk>` from an agent pane. If it is still `Operation not permitted`, read the charge in the log: `log show --last 3m --predicate 'subsystem == "com.apple.TCC"' | grep AUTHREQ_ATTRIBUTION`, where `responsible=` must name `wsxd`.

## Other shapes

Alt-port root: keep `base_path` omitted, set `public_origin = "https://<machine>.<tailnet>.ts.net:8443"`, then `tailscale serve --bg --https=8443 http://127.0.0.1:4690`. Remove it with `tailscale serve --bg --https=8443 off`.

Sub-path (secondary): set `base_path = "/app/wsx"` and `public_origin = "https://<machine>.<tailnet>.ts.net"`, then `tailscale serve --bg --set-path /app/wsx http://127.0.0.1:4690`. Remove only that path with `tailscale serve --bg --set-path /app/wsx off`. The server answers with and without the prefix, because Serve may strip it. Prefer a service for any site whose sibling apps on the same hostname you do not fully trust.

Moving a site between shapes changes its origin: paired devices, the installed app and push subscriptions do not carry over. Pair again and reinstall.
