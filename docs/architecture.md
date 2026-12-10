# Architecture

```
fe (CLI)  ──RPC (rpc.sock)──▶  fe-daemon  ──spawns──▶  app processes
   │                              │
   └──events (pub.sock)◀──────────┤
                                  └──web UI + JSON API (127.0.0.1:9615)
```

## Crates

| Crate | Role |
| --- | --- |
| `ferrite-proto` | Shared types: start options, process records, RPC command/reply, events, framing, paths, cron, globbing, ecosystem loading, config store. |
| `ferrite-daemon` | The background supervisor: registry, state machine, spawn/stop, log pumps, metrics sampler, watcher, rotation, dump, socket server and the optional web UI/API. Also builds the `fe-daemon` binary. |
| `ferrite-api` | Programmatic client: connect/auto-start, typed helpers, event subscription, and the HTTP API served by the daemon. |
| `ferrite-cli` | The `fe` binary: clap definitions, table rendering, monit TUI, static server, module/init/config commands. |
| `ferrite-runtime` | `fe-runtime`, the foreground container entry point. |
| `ferrite-deploy` | SSH/git deployment engine. |
| `ferrite-startup` | Init-system unit/plist/script generators. |
| `ferrite-assets` | Embedded Node and Bun wrappers and file templates (`include_str!`). |

## Daemon lifecycle

1. The CLI tries `UnixStream::connect(~/.ferrite/rpc.sock)`.
2. On failure it spawns `fe-daemon` (found next to `fe` or on `PATH`) detached
   with `setsid()`, stdout/stderr appended to `~/.ferrite/ferrite.log`, then
   polls the socket until it answers.
3. The daemon takes an exclusive `flock` on `ferrite.lock` (a second daemon
   exits cleanly), removes stale sockets, writes `ferrite.pid`, binds both
   sockets, binds the web listener on `127.0.0.1:9615` (or `web:host` /
   `web:port`) unless `web:enabled=false`, and starts the metrics and rotation
   loops.
4. When the web listener is enabled, the daemon creates a private random web
   token at `web.token` if needed and writes the bound address to `web.url`; the
   token is required for every API request and SSE connection, while only the
   static SPA files are public.
5. On `SIGTERM`/`SIGINT` or a `kill` RPC it stops every app, removes the
   sockets, `web.url` and the pid file, and exits.

## Protocol

Request/response frames are length-prefixed JSON (u32 big-endian length,
maximum 64 MiB):

```text
[ 4-byte length ][ JSON: {"id": 7, "cmd": {"type": "start", ...}} ]
[ 4-byte length ][ JSON: {"id": 7, "ok": true, "reply": {...}} ]
```

The daemon accepts one request per connection at a time and keeps the
connection open for further requests. Connections are accepted concurrently,
so a long `stop` never blocks `list`. The socket is checked with
`SO_PEERCRED` — only the owning user may connect.

Events use a separate socket: the client sends one `Subscription` frame, then
receives newline-delimited JSON events (`process`, `log_out`, `log_err`, `msg`,
`daemon`). Slow subscribers lag and drop events rather than blocking a child.

## Process supervision

Each app owns a `Supervisor` task and a command channel. The task owns the
`Running` children (pid, stdin, start time) and a wait task per child reports
`Exit { pid, code, signal }`.

State machine: `launching → online → stopping → stopped`, with `errored` when
the restart budget is exhausted and `one-launch-status` reserved for one-shot
apps. Every transition is published as a `process` event and reflected in the
snapshot the CLI renders.

Spawn: interpreter detection, merged environment (system + `env` + `env_<name>`
+ injected variables), `setsid()` so the app gets its own session/process
group, piped stdio and a stdin pipe for `send`/`attach`.

Stop: optional shutdown message, otherwise `SIGINT` to the process group; after
`kill_timeout` `SIGKILL` to the group; each exit is recorded before the app is
marked stopped.

Crash: an exit that Ferrite did not initiate schedules a restart after
`restart_delay` (or exponential backoff). Exits shorter than `min_uptime` count
as unstable; more than `max_restarts` unstable exits leave the app `errored`.

Metrics: one `ps -A -o pid=,ppid=,pcpu=,rss=` per sample interval; RSS/CPU are
summed over the process tree and kept as a 60-sample ring for `monit`.
`max_memory_restart` compares the summed RSS against the configured limit.

## Concurrency and locking

- The app registry is a `tokio::Mutex<Vec<App>>`; each app has an immutable
  `StartOptions` and an `Arc<RwLock<Snapshot>>` for runtime state.
- Mutations go through the app's command channel, so a slow app operation never
  holds the registry lock.
- Id allocation always picks the lowest free slot, matching PM2.
- The dump is written to a temporary file and renamed, with the previous file
  kept as `dump.ferrite.bak`.

## Cluster wrapper

`ferrite-assets/assets/wrapper.js` is embedded in the daemon and written to
`~/.ferrite/lib/wrapper.js`. It is one file for both JavaScript runtimes:
Ferrite starts it with the app's interpreter, so the same code runs under
`node` and `bun`. For cluster apps the wrapper is the cluster primary: it forks
`instances` workers (shared listen handles), forwards worker messages to stdout
as control lines and accepts control commands on stdin (rolling reload, scale,
shutdown). See [ipc.md](ipc.md).

Fork mode uses `child_process.fork` under Node and `Bun.spawn` with IPC under
Bun, so TypeScript apps run without a loader. In cluster mode Bun shares `net`
and `dgram` servers as in Node.js, but `node:http` workers bind their own
socket. For Bun cluster apps Ferrite therefore preloads `http_share.js` into
the workers, which routes `http.Server.listen()` through a shared `net` server.
`https` and `Bun.serve` apps keep their own socket and stay on one worker
off Linux; see [ipc.md](ipc.md).

Other cluster apps are launched as N independent processes; the app must
handle port sharing itself.

## Files

See the home-directory layout in the [README](../README.md).
