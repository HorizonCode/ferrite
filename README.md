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
cargo build --release
sudo install -m 755 target/release/fe target/release/fe-daemon target/release/fe-runtime /usr/local/bin/
```

or:

```sh
./install.sh          # builds and installs into /usr/local/bin
PREFIX=~/.local ./install.sh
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
fe web                               # browser dashboard + JSON API
fe restart api
fe stop api
fe delete api
fe kill                              # stop everything and exit the daemon
```

Any target that PM2 accepts works here: an id (`fe restart 3`), a name
(`fe restart api`), several at once (`fe restart 0 1 api`), a namespace, `all`,
or an ecosystem file (`fe restart ecosystem.config.json`).

## Web UI

`fe web` serves a browser dashboard and a JSON API on the same port. The UI is
built with Svelte 5, Tailwind CSS 4 and shadcn-svelte-style components, and is
embedded in the `fe` binary — nothing extra is needed at runtime.

```sh
fe web                               # http://127.0.0.1:9615
fe web 8080 --host 0.0.0.0 --token 'long-secret'
fe web --token 'long-secret'         # require a token for /api and logs
```

The dashboard lists every process with status, PID, uptime, restarts, CPU and
memory; it can restart, reload, stop and delete apps, and streams stdout/stderr
for the selected app. With `--token`, open **Token** in the header and save the
value; it is kept in `localStorage` and sent as a Bearer header (and as the
`token` query parameter for the SSE log stream).

| Route | Description |
| --- | --- |
| `GET /` | Dashboard (SPA) |
| `GET /api/processes` | Process list as JSON |
| `GET /api/processes/:id` | Describe one process |
| `POST /api/processes/:id/{restart,reload,stop,delete}` | Lifecycle action |
| `GET /api/logs/:id?token=…` | Live log stream (SSE) |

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
| Modules | `install`, `uninstall`, `module:generate`, `publish`, `package` |
| Extras | `web`, `serve`, `deploy`, `update`, `completion` |

## Migrating from PM2

| PM2 | Ferrite |
| --- | --- |
| `pm2 start app.js` | `fe start app.js` |
| `pm2 start ecosystem.config.js --env production` | `fe start ecosystem.config.js --env production` |
| `pm2 list` / `pm2 ls` | `fe list` / `fe ls` |
| `pm2 stop api` | `fe stop api` |
| `pm2 restart api --update-env` | `fe restart api --update-env` |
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
