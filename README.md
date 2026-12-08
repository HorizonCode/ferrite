<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/ferrite-logo-dark.svg">
    <img src="assets/ferrite-logo-light.svg" width="320" alt="Ferrite">
  </picture>
</p>

# Ferrite (`fe`)

A production process manager in Rust, built as a functional replacement for PM2.
Ferrite keeps long-running processes of any language alive, restarts them on
failure, captures and rotates logs, collects CPU/memory metrics, survives
reboots and speaks PM2's ecosystem-file format.

- Binary: `fe` (plus `fe-daemon`, the background supervisor)
- Container binary: `fe-runtime` (the `pm2-runtime` equivalent)
- Home directory: `~/.ferrite` (`FERRITE_HOME`, falls back to `PM2_HOME`)
- No Node.js required — Node is only needed when the managed app is a Node app.

## Install

From source (the web UI bundle is committed, so npm is not required):

```sh
./install.sh                         # build release and install to /usr/local
PREFIX=~/.local ./install.sh         # per-user install
./install.sh --from /path/to/bundle/bin
./install.sh --uninstall             # delegate to uninstall.sh
```

The Unix installer supports macOS, Linux and FreeBSD. It installs `fe`,
`fe-daemon`, `fe-runtime` and the logo/icon assets under
`share/ferrite/assets`, then prints the first-run commands. Run
`./uninstall.sh` to remove the binaries and assets; add `--service` to remove
the init service and `--purge` to delete `~/.ferrite` as well.

Windows uses PowerShell for the source install (the daemon still needs Unix
domain sockets, so only the CLI is usable there). It installs the binaries and
the logo/icon assets under the Ferrite prefix:

```powershell
.\install.ps1                         # %LOCALAPPDATA%\Ferrite
.\install.ps1 -System                 # Program Files, requires elevation
.\uninstall.ps1 -Purge
```

On Windows, `fe uninstall --self` is a no-op: the `.exe` installer owns the
binaries and app-management entry, so remove Ferrite from **Settings > Apps >
Installed apps** (or **Control Panel > Programs and Features**). Source
installs can still use `uninstall.ps1`.

Prebuilt bundles and installers are described in
[packaging/README.md](packaging/README.md): macOS `.pkg`, Windows Inno Setup
`.exe`, and Unix `.tar.gz` releases. The installed binaries can remove
themselves with:

```sh
fe uninstall --self
fe uninstall --self --purge           # also remove ~/.ferrite
```

## Quick start

```sh
fe start ./server.js                 # start and supervise
fe start ./app.py --max-memory-restart 300M
fe start ./worker.sh -i 4 --exec-mode cluster
fe list                              # status table
fe logs api                          # stream logs
fe describe api                      # everything about an app
fe monit                             # interactive dashboard
fe web                               # print the dashboard URL + token
fe restart api
fe stop api
fe delete api
fe kill                              # stop everything and exit the daemon
```

Any target that PM2 accepts works here: an id (`fe restart 3`), a name
(`fe restart api`), several at once (`fe restart 0 1 api`), a namespace, `all`,
or an ecosystem file (`fe restart ecosystem.config.json`).

## Web UI

By default the daemon serves the browser dashboard and JSON API on
`http://127.0.0.1:9615/`. The UI is built with Svelte 5, Tailwind CSS 4 and a
custom ferrite visual system, and is embedded in `fe-daemon` — nothing extra is
needed at runtime.

Authentication is on by default. On first start the daemon creates a random
access token in `~/.ferrite/web.token` (mode `0600`) and requires it for `/api`
and both SSE streams. Static UI files stay public.

```sh
fe web                               # print the URL and access token
fe set web:port 8080                 # change the bind port...
fe update                            # ...and restart the daemon to apply it
fe set web:host 0.0.0.0              # optional; binding beyond loopback still requires the token
fe set web:enabled false             # disable the dashboard and HTTP API...
fe update                            # ...then restart the daemon
fe set web:enabled true              # re-enable it
```

When disabled, the daemon does not bind a TCP listener and `fe web` reports
that the UI is off. The Unix-socket CLI and managed processes continue normally.

The dashboard lists every process with status, PID, uptime, restarts, CPU and
memory; it can start, restart, reload, stop, reset restart counters, and delete
apps, and streams stdout/stderr for the selected app in a dialog. The dialog can
also send a line to a running app's stdin. Process lifecycle events arrive over
`/api/events`,
with a polling fallback, while the selected log stream uses `/api/logs/:id`.
Restart and reload open a confirmation dialog with a **Reload env keys** switch;
turn it on to make the action use the daemon's environment. A cluster reload
with env reload enabled becomes a full restart so every new worker receives it.
Open the URL, choose **Token** in the header, and paste the value printed by
`fe web`. It is kept in `localStorage` and sent as a Bearer header (and as the
`token` query parameter for both SSE streams).

The default listener is loopback-only. If you bind `web:host` beyond loopback,
the token still protects the API, but HTTP traffic is not encrypted; put the UI
behind a TLS reverse proxy on untrusted networks.

| Route | Description |
| --- | --- |
| `GET /` | Dashboard (SPA) |
| `GET /api/processes` | Process list as JSON |
| `GET /api/processes/:id` | Describe one process |
| `POST /api/processes/:id/{restart,restart-env,reload,reload-env,stop,reset,delete}` | Lifecycle action |
| `POST /api/processes/:id/start` | Start a stopped process |
| `POST /api/processes/:id/input` | Write one line to stdin (`{"line":"…"}`) |
| `GET /api/logs/:id?token=…` | Live log stream (SSE) |
| `GET /api/events?token=…` | Process lifecycle events (SSE) |

The built UI is kept under `crates/ferrite-assets/web` so `cargo build` needs
no npm. Rebuild it after changing `web/`:

```sh
npm --prefix web install
npm --prefix web run build
cargo build
```

## Commands

Run `fe --help` or see [docs/commands.md](docs/commands.md) for the generated
reference. The groups are:

| Group | Commands |
| --- | --- |
| Lifecycle | `start`, `stop`, `restart`, `reload`, `gracefulReload`, `delete`, `scale`, `reset`, `kill` |
| Inspection | `list`, `jlist`, `prettylist`, `describe`, `monit`, `pid`, `id`, `ping`, `report` |
| Logs | `logs`, `flush`, `reloadLogs` |
| Persistence / boot | `save`, `resurrect`, `import`, `startup`, `unstartup` |
| Signals & messaging | `sendSignal`, `send`, `attach`, `trigger` |
| Config | `set`, `get`, `conf`, `unset`, `multiset`, `env` |
| Ecosystem | `ecosystem` / `init` |
| Modules / self | `install`, `uninstall` (module or `--self`), `module:generate`, `publish`, `package` |
| Extras | `web`, `serve`, `deploy`, `update`, `completion` |

## Migrating from PM2

| PM2 | Ferrite |
| --- | --- |
| `pm2 start app.js` | `fe start app.js` |
| `pm2 start ecosystem.config.js --env production` | `fe start ecosystem.config.js --env production` |
| `pm2 list` / `pm2 ls` | `fe list` / `fe ls` |
| `pm2 stop api` | `fe stop api` |
| `pm2 restart api --update-env` | `fe restart api --reload-env` |
| `pm2 reload api` | `fe reload api` |
| `pm2 delete all` | `fe delete all` |
| `pm2 scale api +2` | `fe scale api +2` |
| `pm2 logs` | `fe logs` |
| `pm2 flush` | `fe flush` |
| `pm2 monit` | `fe monit` |
| `pm2 describe api` | `fe describe api` |
| `pm2 jlist` | `fe jlist` |
| `pm2 save` | `fe save` |
| `pm2 resurrect` | `fe resurrect` |
| Importing a PM2 install (`~/.pm2`, processes and logs) | `fe import ~/.pm2` (or `fe import` for the default home; `--dry-run` previews) |
| `pm2 startup` / `pm2 unstartup` | `fe startup` / `fe unstartup` |
| `pm2 sendSignal SIGUSR1 api` | `fe sendSignal SIGUSR1 api` |
| `pm2 set pm2-logrotate:max_size 10M` | `fe set ferrite-logrotate:max_size 10M` |
| `pm2 install pm2-logrotate` | `fe install ferrite-logrotate` |
| `pm2 update` | `fe update` |
| `pm2 web` | `fe web` |
| `pm2 serve ./dist 8080 --spa` | `fe serve ./dist 8080 --spa` |
| `pm2-runtime start ecosystem.config.js` | `fe-runtime ecosystem.config.js` |
| `PM2_HOME` | `FERRITE_HOME` (`PM2_HOME` is still honoured) |

Existing `ecosystem.config.js` files work unchanged; `pm2.config.*` and
`ferrite.config.*` are also found. Note that a `.js` ecosystem file needs
Node.js to be evaluated — `.json`, `.yaml` and `.toml` files do not.

## Ecosystem files

See [docs/ecosystem.md](docs/ecosystem.md). Minimal example:

```js
module.exports = {
  apps: [{
    name: 'api',
    script: './server.js',
    instances: 'max',
    exec_mode: 'cluster',
    max_memory_restart: '300M',
    env: { NODE_ENV: 'development' },
    env_production: { NODE_ENV: 'production' },
  }],
};
```

```sh
fe start ecosystem.config.js --env production --only api
```

## Home directory

```
~/.ferrite/
  rpc.sock          request/response socket (CLI -> daemon)
  pub.sock          event pub/sub socket (logs, lifecycle)
  ferrite.pid       daemon pid
  ferrite.lock      daemon singleton lock
  ferrite.log       daemon log
  dump.ferrite      saved process list (fe save)
  dump.ferrite.bak  previous dump
  config            global settings (fe set)
  web.token         generated web API access token (0600)
  web.url           bound web UI address
  lib/node_wrapper.js  embedded Node cluster/IPC wrapper
  logs/             <name>-out.log, <name>-error.log
  pids/             <name>-<id>.pid
  modules/          installed modules
```

Environment variables injected into managed apps: `FERRITE_HOME`,
`FERRITE_ID`, `FERRITE_NAME`, `FERRITE_INSTANCE_ID`, plus the PM2 aliases
`PM2_HOME`, `pm_id`, `name`, `PM2_USAGE` and `NODE_APP_INSTANCE`.

Ferrite also sets `PORT` multiples via `increment_var`, and strips variables
listed in `filter_env`.

## Programmatic API

Three clients speak the same daemon protocol:

**Rust** — the `ferrite-api` crate exposes `connect()`, `start()`, `stop()`,
`restart()`, `reload()`, `delete()`, `list()`, `describe()`, `send_signal()`
and `subscribe()`:

```rust
let mut client = ferrite_api::connect().await?;
let apps = client.list().await?;
client.restart(vec!["api".into()]).await?;
```

**TypeScript / JavaScript** — `packages/ferrite-js`, zero dependencies, for
Node ≥ 18:

```ts
import { Ferrite } from "ferrite-client";

const fe = new Ferrite();
await fe.start({ name: "api", script: "./server.js", instances: 2 });
await fe.waitFor("api");
const logs = await fe.logs("api", (event) => console.log(event.line));
logs.close();
```

**Python** — `packages/ferrite-py`, standard library only, Python ≥ 3.9:

```python
from ferrite import Ferrite

fe = Ferrite()
fe.start({"name": "api", "script": "./server.py"})
fe.wait_for("api")
with fe.logs("api") as stream:
    print(stream.next_event()["line"])
```

Both SDKs start the daemon on demand, share `FERRITE_HOME` with the CLI and
cover the full command set plus event streams. See [docs/clients.md](docs/clients.md).

## Containers

`fe-runtime` runs in the foreground, streams logs to stdout/stderr, forwards
`SIGTERM`/`SIGINT` to the apps, reaps orphans when it is PID 1 and exits `0`
once the apps are stopped:

```sh
fe-runtime ecosystem.config.json --auto-exit
```

A `Dockerfile` example is in the repository root.

## Global settings

```sh
fe set ferrite:sample_interval 500          # metrics sampling, ms
fe set ferrite-logrotate:max_size 50M
fe set ferrite-logrotate:retain 14
fe set ferrite-logrotate:compress true
fe set web:port 9615                        # daemon web UI/API; restart with `fe update`
fe set web:host 127.0.0.1                   # keep loopback unless you need remote access
fe set web:enabled false                    # disable the embedded dashboard/API
fe conf                                     # dump all settings
```

## Limitations

Ferrite is a clean-room reimplementation. Behaviour that differs from PM2 is
listed in [COMPATIBILITY.md](COMPATIBILITY.md); the notable ones are: one row
per cluster app (workers are supervised through the Node wrapper), a polling
file watcher instead of inotify/FSEvents (changes are detected by polling every
few hundred milliseconds), and no Windows daemon support yet. Triggers and
`shutdown_with_message` need the bundled Node wrapper, so they apply to Node
apps; other languages get explicit errors or plain signals.

## Development

```sh
cargo build --workspace
cargo test --workspace        # unit + end-to-end acceptance tests
cargo clippy --workspace --all-targets -- -D warnings
```

Architecture notes live in [docs/architecture.md](docs/architecture.md), the
Node/daemon message protocol in [docs/ipc.md](docs/ipc.md), the JavaScript and
Python clients in [docs/clients.md](docs/clients.md) and the deploy workflow in
[docs/deploy.md](docs/deploy.md).

## License

MIT. This is an independent reimplementation: no PM2 source code was copied.
