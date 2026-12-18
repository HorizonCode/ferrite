# All features

Ferrite (the `fe` command) keeps long-running processes alive. It runs apps of
any language, restarts them when they fail, keeps their logs, shows CPU and
memory, and speaks the PM2 ecosystem format.

This page lists every feature in short form. The linked pages give the full
details.

## Apps of any language

- Start a script, a binary or a shell command. Ferrite picks the interpreter
  from the file extension or a `bun` shebang (`#!/usr/bin/env bun`), or you set
  it with `--interpreter`.
- `--interpreter none` runs the file directly, without Node.js or Python.
- `--shell` runs the command through `sh -c`.
- Give each app a name with `--name`. Ferrite derives one from the script when
  you do not.
- Ids stay the same across restarts. A deleted id is reused.
- Namespaces group apps: `--namespace production`, then `fe list --namespace`.
- A target can be an id (`3`), a name (`api`), a namespace, `all` or an
  ecosystem file.

```sh
fe start ./server.js --name api
fe start ./worker.py --max-memory-restart 300M
fe start "node server.js --port 3000" --shell
```

## Lifecycle commands

| Command | Effect |
| --- | --- |
| `fe start` | Start an app or an ecosystem file. |
| `fe stop` | Stop apps and keep them in the list. |
| `fe restart` | Stop and start again. |
| `fe reload` | Zero-downtime reload for Node and Bun cluster apps; restart otherwise. |
| `fe startOrRestart` | Restart apps in an ecosystem file, and start the ones that are not running yet. |
| `fe startOrReload` | Reload apps in an ecosystem file, and start the ones that are not running yet. |
| `fe startOrGracefulReload` | The same as `startOrReload`, with the graceful shutdown message. |
| `fe delete` | Stop an app and remove it from the list. |
| `fe scale` | Change the number of cluster workers. |
| `fe reset` | Reset the restart counters. |
| `fe kill` | Stop every app and shut down the daemon. |

See [Commands](commands.md) for every command and flag.

## Supervision and restart policy

- `autorestart` starts the app again when it exits.
- `max_restarts` and `min_uptime` stop a crash loop. An app that dies too often
  too fast is marked unstable.
- `restart_delay` waits before the next start. It defaults to 1000 ms, so a
  crash loop cannot flood the logs; set `0` to restart at once.
  `exp_backoff_restart_delay` doubles the delay up to 15 seconds. While a
  restart waits, `fe describe` shows the next restart time and the countdown.
- `stop_exit_codes` treats these exit codes as a clean stop.
- `max_memory_restart` restarts the app when its memory passes the limit
  (`300M`, `1G`).
- `cron_restart` restarts the app on a five-field cron schedule.
- `treekill` sends signals to the whole process tree. `kill_timeout` sets how
  long `SIGINT` may take before `SIGKILL`.
- `save` (alias `dump`) and `resurrect` keep the app list across a daemon restart.
  `fe save --force` overwrites the dump even when the list is empty, and
  `fe cleardump` empties the saved list. The dump stores the folder the app ran
  in and the full script path, so `fe resurrect` works from any folder,
  including the Windows logon task.
- `startup` and `unstartup` write a boot entry for systemd, launchd, upstart,
  openrc, rcd, systemv or the Windows Task Scheduler (logon task by default,
  `--boot` for a boot task that runs as LocalSystem). The entry starts the
  daemon and restores the dump written by `fe save`; the Windows task sets
  `FERRITE_RESURRECT=1` and the daemon restores the dump itself.
- `autostart` controls whether an app starts with the daemon.

## Tasks

Tasks are shell commands that run around the app. Each task has an optional
name, and a name shows in the app status while the task runs.

```json
{
  "apps": [{
    "name": "api",
    "script": "server.js",
    "pre_start_tasks": [
      { "name": "build", "commands": ["bun install", "bun run build"] }
    ],
    "post_tasks": [
      { "name": "health", "commands": ["curl -fsS localhost:3000/health"] }
    ],
    "cron_tasks": [
      { "name": "backup", "schedule": "0 3 * * *", "commands": ["bun run backup"] }
    ]
  }]
}
```

- `pre_start_tasks` runs before every start and restart. A failed task stops
  the start and leaves the app `errored`. The app does not run.
- `post_tasks` runs after each start. A failed task is logged and the app stays
  online.
- `cron_tasks` runs on a five-field cron schedule while the app is running. A
  stopped app runs none.
- One run of a task runs at a time. A run that is due while the previous one
  still runs is skipped, with a line in the error log.
- Each command must finish in 15 minutes. A task that takes longer is stopped.
- Tasks run in the app directory with the app environment. Output goes to the
  error log.
- `--pre-start-task` and `--post-task` add one unnamed task from the CLI.

See [Ecosystem files](ecosystem.md).

## Health checks

A health check probes a running app on a timer. When the app stops answering,
Ferrite marks it unhealthy and restarts it.

- `health_check` is `http`, `tcp` or `command`. A short string also works.
- `interval` (default 10 s), `timeout` (default 2 s) and `retries` (default 3).
- After `retries` failed checks the app is unhealthy. With `restart` (the
  default) Ferrite restarts it. A restart that does not fix the check counts
  against `max_restarts`; after that many, Ferrite gives up and marks the app
  `errored`, like a crash loop. `fe reset` and a manual `fe restart` clear that
  count.
- The first check runs about one second after the app is online.
- The check runs only while the app is online. Each start resets the counters.
- `fe describe` shows the state, the target, the number of checks and the last
  error.
- The first failure, the restart and the recovery go to the app's error log.
- HTTP checks use plain HTTP. Use `tcp` or `command` for other services.

```sh
fe start ./server.js --health-check http://127.0.0.1:3000/health
fe start ./worker.py --health-check tcp:6379 --health-interval 5000
fe start ./api --health-check "cmd:pg_isready -h 127.0.0.1" --health-retries 5
```

```json
{
  "apps": [{
    "name": "api",
    "script": "server.js",
    "health_check": {
      "type": "http",
      "url": "http://127.0.0.1:3000/health",
      "interval": "10s",
      "timeout": "2s",
      "retries": 3,
      "restart": true
    }
  }]
}
```

## Cluster mode

- `exec_mode: "cluster"` starts one Node.js primary that forks workers, so they
  share one port.
- `instances` takes a number, `max` or `0` for every CPU, or a negative number
  to leave CPUs free.
- `fe scale api 4` changes the worker count without a restart for Node apps.
- `fe reload` replaces workers one at a time, so the app keeps serving.
- Other languages run as independent processes. They need `SO_REUSEPORT` or
  their own load balancing.
- Ferrite shows one row per app. Worker pids are included in the app metrics.

## Watch mode

- `watch: true` or `watch: ["src", "config"]` restarts the app when a file
  changes.
- `ignore_watch` skips paths such as `node_modules` and `*.log`.
- `ext` (`--ext js,png`) watches only files with these extensions.
- `watch_delay` debounces a burst of changes into one restart.
- On Linux and the BSDs the kernel reports the changed directories (inotify,
  kqueue), so Ferrite scans only when something happens. macOS also scans file
  times once a second, because kqueue does not report an in-place write.
  Windows still scans on a timer.

## Logs

- Ferrite captures stdout and stderr for every app.
- `out_file`, `error_file` and `log_file` set the log paths.
- `merge_logs` writes one file for all instances of a cluster app.
- `log_date_format` and `time` add a timestamp to each line.
- `log_type: "json"` writes one JSON object per line.
- `disable_logs` turns file logging off; the live stream still works.
- Built-in rotation: `ferrite-logrotate:max_size`, `retain`, `compress`,
  `workerInterval` and `rotateInterval`. A due `rotateInterval` cron forces a
  rotation of every non-empty app log, at most once a minute, even below
  `max_size`. `fe install ferrite-logrotate` and `fe logrotate` add the module
  form.
- `fe logs` streams all apps or selected apps with prefixes. `--json` prints
  one JSON object per line, `--raw` prints lines without a prefix,
  `--timestamp` adds a time, `--err` reads only error logs and `--out` reads
  only stdout logs.
- `fe logs --grep <text> --lines <n> --errors` searches the log files instead
  of following them. `--grep` ignores case, `--lines` keeps the last n lines of
  each file, and `--errors` reads only the error logs. A search reads at most
  the last 8 MiB of a file.
- `fe flush` empties the log files. `fe reloadLogs` reopens them, for external
  log rotation.

## Metrics and monitoring

- Ferrite samples CPU and memory for every app, once per
  `ferrite:sample_interval` milliseconds (default 1000).
- Memory is the sum of the process tree.
- The last samples are kept as history and shown as a sparkline.
- `fe monit` (aliases `imonit`, `dashboard`, `dash`) is an interactive
  dashboard with a process table, CPU and memory sparklines and a live log
  pane. `--lines <n>` sets the log lines kept (default 200).
- `fe report` prints a summary for a bug report.

## Ecosystem files

- Ferrite reads `ecosystem.config.js`, `.json`, `.yaml`, `.toml`, `pm2.config.*`
  and `ferrite.config.*`.
- Every start option is also an ecosystem key, and every key is also a CLI flag.
- `env` and `env_<name>` blocks set environments. `--env production` selects
  one.
- Unknown keys are kept and reported as warnings, never dropped silently.
- `--only api,worker` starts a subset of the file.
- `fe init` and `fe ecosystem` write a starter file.
- A `.js` file needs Node.js to be evaluated. JSON, YAML and TOML do not.

See [Ecosystem files](ecosystem.md).

## Containers

- `fe start --image redis:7-alpine --name cache --port 6379:6379` manages a
  container as an app.
- Ferrite runs the container, streams its logs, applies the restart policy,
  samples its metrics and removes it on stop.
- A group of containers is one app, started in `depends_on` order and stopped in
  reverse.
- Keys: `image`, `name`, `command`, `ports`, `volumes`, `network`, `pull`,
  `workdir`, `user`, `healthcheck`, `health_interval`, `memory`, `cpus`,
  `extra_args`.
- A Compose file runs as it is: `fe start compose.yaml` or `fe start` in a
  directory with one.
- Ferrite finds `docker`, then `podman`, then `nerdctl`.
- `fe import-containers` moves existing containers under Ferrite.
- `--dry-run` shows the plan first.

See [Containers](containers.md).

## Web dashboard and HTTP API

- The daemon serves a browser dashboard at `http://127.0.0.1:9615/`.
- The UI lists every app and can start, restart, reload, stop, reset and delete.
  It streams logs and can send a line to stdin.
- A random token in `~/.ferrite/web.token` protects `/api` and the event
  streams. `fe web` prints the URL and the token. The dashboard sends it as a
  Bearer header and gets an HttpOnly cookie from `POST /api/session` for the
  streams, so the token stays out of URLs.
- `web:host`, `web:port` and `web:enabled` control the listener.
- Routes: `GET /api/processes`, `GET /api/processes/:id`,
  `POST /api/processes/:id/{start,restart,restart-env,reload,reload-env,stop,reset,delete}`,
  `POST /api/processes/:id/input`, `GET /api/logs/:id` and `GET /api/events`.
- The log and event routes are server-sent events. `GET /api/logs/:id` first
  sends the last lines of the app's out and err logs (`?lines=<n>`, default
  200, max 5000), then live log lines. The event route sends the process list
  once per second and on each lifecycle change.
- `fe serve` runs a static file server for a built site, with `--spa` and basic
  auth.

## Clients

- **Rust**: the `ferrite-api` crate connects, starts, stops, lists and
  subscribes to events.
- **TypeScript/JavaScript**: `packages/ferrite-js`, no dependencies, Node 18+.
- **Python**: `packages/ferrite-py`, standard library only, Python 3.9+.
- **`fe-runtime`** runs Ferrite in a container in the foreground, forwards
  signals and exits when the apps stop.

All clients start the daemon on demand and share `FERRITE_HOME`. See
[Clients](clients.md).

## Diagnostics

- `fe doctor` checks the install: the home directory, the log directory, the
  daemon and its version, the saved dump, the web token mode, `node`, `bun`,
  `python3`, the container engine and the temp directory. A failed check exits
  non-zero; a warning does not.
- `fe ports` lists the host ports each app publishes or declares, and shows
  whether each one answers while the app runs. Container ports come from
  `ports`; script apps contribute `PORT` and `*_PORT` environment keys.

## Setup and migration

- `fe setup` is the first-run wizard. It migrates PM2 apps and Docker or Podman
  containers, in the CLI or in the web UI.
- `fe import` reads a PM2 home or a `dump.pm2` file, including logs.
- `fe takeover` moves a live PM2 install in one step and swaps the boot entry.
- `fe import-containers` imports running containers.
- Every migration has `--dry-run`. `fe setup --status`, `--reset` and `--undo`
  help with a rerun or a rollback.

See [Migrating from PM2](migration.md).

## Deploy

- `fe deploy` runs SSH and git through the system binaries.
- Commands: `setup`, `update`, `revert`, `curr`, `prev`, `exec` and `list`.
- The `deploy` block in an ecosystem file holds the host, user, repo, ref and
  the pre/post commands.

See [Deploy](deploy.md).

## Updates

- `fe upgrade` downloads `install.sh` from the main branch and runs it with
  `--yes --prefix <prefix> --no-path` against the prefix of the running `fe`.
- Without `--ref` it installs the latest release tag, because main is the
  development branch. When no newer tag exists it prints that the version is
  already the latest and does nothing. `--ref` picks a tag, or `main` for the
  development branch.
- `--ref main` installs the development branch and warns that the build may be
  unstable.
- `fe upgrade --check` prints the version and the source, and `--dry-run`
  prints the installer command without running it.
- `--prefix` overrides the install prefix, and `--repo` another repository.
- On Windows, `fe upgrade` stops and prints the `install.ps1` command instead.

The running daemon keeps the old build until it restarts; `fe update` restarts
it and keeps the process list.

## Modules

- A module is an app with the module mark: the daemon starts and restarts it,
  and `fe list` hides it unless you pass `--modules`.
- `fe install` (alias `module:install`) takes an npm package, an npm spec, a
  git URL, a local directory or a built-in name.
- `fe install ferrite-logrotate` (or `fe logrotate`) adds log rotation as a module.
- `fe uninstall` (alias `module:uninstall`) removes a module.
  `fe module:update` updates an npm module and restarts it.
  `fe module:generate` starts a new module.
- `fe publish` (alias `module:publish`) and `fe package` shell out to npm.
- An app can own modules with the `modules` key. Each one starts and stops with
  the app and has an `enabled` flag. The dashboard shows a switch for each one.

See [Modules](modules.md).

## Settings

`fe set <key> <value>` changes a global setting. `fe get [key]` reads one key
(or all keys), `fe conf` prints them all, and `fe config <key> [value]` reads a
key or sets it when a value is given.

| Key | Default | Meaning |
| --- | --- | --- |
| `ferrite:sample_interval` | `1000` | Metrics sample interval, ms |
| `ferrite-logrotate:enabled` | `true` | Rotate app logs |
| `ferrite-logrotate:max_size` | `10M` | Rotate above this size |
| `ferrite-logrotate:retain` | `30` | Old files to keep |
| `ferrite-logrotate:compress` | `false` | Gzip rotated files |
| `ferrite-logrotate:dateFormat` | `off` | Date suffix format |
| `ferrite-logrotate:rotateInterval` | `off` | Cron that forces a rotation of non-empty logs |
| `ferrite-logrotate:workerInterval` | `30` | Rotation check, seconds |
| `web:host` | `127.0.0.1` | Dashboard bind address |
| `web:port` | `9615` | Dashboard port |
| `web:enabled` | `true` | Dashboard and HTTP API |
| `setup:prompt` | `true` | Ask to migrate on first run |
| `alert:command` | empty | Shell command to run on an event |
| `alert:events` | `error,restart,memory-restart,health-failed` | Events that alert |
| `alert:discord` | empty | Discord webhook URL that receives an embed |
| `alert:embed:author` | empty | Small line above the title |
| `alert:embed:author:icon` | empty | Icon URL of that line |
| `alert:embed:author:url` | empty | Link of that line |
| `alert:embed:title` | `{app} · {event}` | Embed title template |
| `alert:embed:url` | empty | Link the title opens |
| `alert:embed:description` | `{message}` | Embed description template |
| `alert:embed:fields` | `app,event,code,host` | Embed fields: names, or `Label=value` entries |
| `alert:embed:thumbnail` | empty | Embed thumbnail URL |
| `alert:embed:image` | `card` | `card`, `off`, or an image URL |
| `alert:embed:timestamp` | `true` | Show the time under the embed |
| `alert:embed:footer` | `Ferrite` | Embed footer text |
| `alert:embed:footer:icon` | empty | Icon URL of the footer |
| `alert:embed:color:error` | `E5484D` | Colour for `error` and `health-failed` |
| `alert:embed:color:restart` | `F5A524` | Colour for `restart` and `memory-restart` |
| `alert:embed:color:other` | `5B8DEF` | Colour for other events |
| `alert:embed:card:size` | `1200x400` | Size of the drawn card |
| `alert:embed:card:background` | `19191D` | Card background colour |
| `alert:embed:card:accent` | empty | Card accent; empty follows the event colour |

## Secrets

Secrets live in `~/.ferrite/secrets.json` (mode 0600) instead of the ecosystem
file. Ferrite injects them into an app at start.

```sh
fe secret set DATABASE_URL 'postgres://user:pw@db/app'
fe secret set TOKEN            # reads the value from stdin
fe secret list                 # names only, never values
fe secret unset TOKEN

fe start ./server.js --secret DATABASE_URL --secret TOKEN
fe start ./server.js --secret all
```

- `--secret` names one value; `--secret all` injects every secret. The
  ecosystem key is `secrets`.
- An app gets no secret unless it asks for one.
- The daemon reads the file at each start, so a new value is used by the next
  start or restart. Run `fe restart <name>` to apply it.
- Values are never printed by `fe secret list`, `fe describe` or the dashboard.

## Alerts

Alerts run a shell command and post to Discord when an app fails. No service
is needed.

```sh
fe set alert:command 'curl -fsS -X POST $WEBHOOK -d "$FERRITE_NAME $FERRITE_EVENT"'
fe set alert:discord 'https://discord.com/api/webhooks/1234/abcdef'
fe set alert:events error,restart,memory-restart,health-failed
```

- The command gets `FERRITE_EVENT`, `FERRITE_ID`, `FERRITE_NAME`,
  `FERRITE_CODE` and `FERRITE_MESSAGE` in its environment.
- `alert:discord` posts one embed for each event: a title with the app and the
  event, red for a failure and amber for a restart, and fields for the app, the
  event, the exit code and the host, plus the message. The request needs
  `curl` and stops after 10 seconds. The same settings dialog in the dashboard
  has a field for the webhook.
- The embed design is yours to change with the `alert:embed:*` settings. The
  dashboard shows an editor with a live preview in Settings → Alerts.
  `{app}`, `{event}`, `{code}`, `{message}`, `{host}`, `{id}` and `{time}` are
  replaced in the author line, the title, the description, the footer, your own
  fields and the link and picture URLs. An unknown placeholder stays as typed,
  and a value the event does not have becomes empty. An empty title,
  description, footer or author line is left out. The colours take `#e5484d`,
  `e5484d` or `0xe5484d`; anything else keeps the default. A link or a picture
  needs an `http://` or `https://` URL, or it is left out. The daemon reads the
  design for each alert, so a change applies at once. An empty value turns the
  part off, as `fe set alert:embed:title ''` stores an empty title. `fe unset`
  removes a key and brings back its default.
- `alert:embed:fields` takes the four names `app`, `event`, `code` and `host` in
  a comma list. Add fields of your own as `Label=value` entries, separated by
  `;`. A value over 60 characters gets its own line, as Discord wraps it: `fe set alert:embed:fields
  'app,event;Message={message};Exit={code}'`.
- With `alert:embed:image card` (the default), the daemon draws a PNG card for
  each alert on a small canvas (`tiny-skia`) and sends it with the message. The
  card follows the dashboard: a flat surface with an accent rail on the left, a
  small `alert / event` line, the app name with a status dot, the message, and
  a footer with the host, the time and the wordmark. It takes the event colour,
  or `alert:embed:card:accent` when that is set, and a light background takes
  dark text. Set
  `alert:embed:image off` to send no picture, or give it an `https://` URL to
  show a picture you host. The card holds ASCII text only: a character outside
  ASCII leaves a gap. The dashboard shows the same picture as the preview, from
  `GET /api/alert/card.png`.
- `error` means the app gave up after `max_restarts`. `restart` means Ferrite
  restarts it after a crash. `memory-restart` means `max_memory_restart` fired.
  `health-failed` means a health check failed `retries` times.
- The command runs once per event, one at a time, and is stopped after
  30 seconds. Its error output goes to `~/.ferrite/ferrite.log`.
- The same app and event alert at most once in 10 seconds, so a crash loop
  cannot flood a webhook.
- An empty `alert:events` turns alerts off. `fe set alert:command ''` removes
  the command and `fe set alert:discord ''` removes the webhook.

## Signals and messaging

- `fe sendSignal SIGUSR1 api` sends any signal to the process group.
- `fe send api "line"` writes one line to the app stdin.
- `fe attach api` streams logs and forwards typed lines.
- `fe trigger api action` sends an action to a Node app over IPC and prints the
  reply. Non-Node apps fail with a clear message.
- `shutdown_with_message` asks a Node app to shut down over IPC instead of
  sending a signal.

## Operating model and safety

- One daemon per Ferrite home. A lock file stops a second one.
- The CLI starts the daemon on demand and talks to it over a Unix socket.
- Every app runs in its own process group, so a stop reaches its children.
- Log and event buffers are bounded. A slow reader never blocks an app.
- The dashboard binds to loopback by default.
- `FERRITE_HOME` moves the home directory. `PM2_HOME` is still honoured.
- Ferrite injects `FERRITE_HOME`, `FERRITE_ID`, `FERRITE_NAME`,
  `FERRITE_INSTANCE_ID` and the PM2 aliases `PM2_HOME`, `pm_id`, `name`,
  `PM2_USAGE` and `NODE_APP_INSTANCE`.
- `increment_var` adds the instance number to a port. `filter_env` strips
  variables.

## Limits

- Windows uses loopback TCP with a token file instead of Unix sockets, and
  `startup` writes a Task Scheduler task that starts the daemon and restores
  the dump. The daemon, apps, tasks, logs,
  metrics, the web UI and save/resurrect work. Cluster mode, `wait_ready`,
  `shutdown_with_message`, `trigger` and `reload` start the Node wrapper on
  Windows too, but this has not been run on a real Windows machine yet; a stop
  ends the tree with `taskkill /T`. Log compression needs `gzip` on PATH.
- PM2 Plus and Keymetrics are not supported.
- The file watcher rescans the tree when the kernel reports a change. On
  macOS a write inside an existing file waits for the one-second scan. Windows
  scans on a timer. A tree above 20 000 files is cut off.
- Cluster apps show one row. Workers are reached through the Node or Bun wrapper.
- Triggers and `shutdown_with_message` need Node.
- Other cluster apps need `SO_REUSEPORT` or their own load balancing. Bun cluster `http` apps share one port through a bundled preload; `https` and `Bun.serve` apps still reach one worker off Linux.

The full PM2 comparison is in [PM2 compatibility](compatibility.md).
