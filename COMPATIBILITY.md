# PM2 compatibility

Ferrite is a clean-room reimplementation of PM2's observable behaviour. This
file records what is supported, what is partial and why.

Legend: **supported** — implemented and covered by tests or manual checks;
**partial** — works with documented caveats; **unsupported** — explicitly
rejected with an error.

## Core

| Feature | Status | Notes |
| --- | --- | --- |
| `start` (script, binary, shell command, ecosystem file) | supported | Interpreter inferred from the extension or a `bun` shebang; `--interpreter none` forces direct execution. |
| `stop` / `restart` / `delete` / `reset` | supported | Ids are stable across restarts and reused after deletion (lowest free slot). |
| `list`, `jlist`, `prettylist`, `describe` | supported | The record contains every field from the specification, plus metrics history. |
| Graceful stop (`SIGINT`, `kill_timeout`, then `SIGKILL`) | supported | Whole process group is signalled (`setsid` per app). |
| `treekill` | supported | `--no-treekill` signals only the direct child. |
| Restart policy (`autorestart`, `max_restarts`, `min_uptime`, `restart_delay`) | supported | Unstable restarts are counted; `max_restarts` is applied to them like PM2. `restart_delay` defaults to 1000 ms (PM2 uses 0) so a crash loop cannot flood the logs; pass `0` for PM2's immediate restart. `fe describe` shows the pending restart time. |
| `exp_backoff_restart_delay` | supported | Delay doubles, capped at 15 s, reset after 30 s of uptime. |
| `stop_exit_codes` | supported | An exit code in the list means "stopped", not "crashed". |
| `cron_restart` | supported | Five-field cron, local time. |
| `health_check` | supported (extension) | Not part of PM2. An `http`, `tcp` or `command` probe runs every `interval` (default 10 s) with a `timeout` (default 2 s). After `retries` (default 3) failures the app is `unhealthy` and, with `restart` (the default), Ferrite restarts it; health restarts count against `max_restarts`, then the app is `errored` with the report kept for `fe describe`. Probes run only while the app is online; every start resets the counters. The result is in the process record and in `fe describe`. Plain HTTP only, no TLS. |
| `max_memory_restart` | supported (1 s sampling) | RSS is summed over the process tree once per sample interval. |
| `watch` / `ignore_watch` / `watch_delay` | supported | Changes are debounced and coalesced into one restart. Linux and the BSDs wake on kernel events (inotify, kqueue); macOS adds a one-second mtime scan for in-place writes, and Windows polls on a timer. |
| `wait_ready` | supported for Node apps | Works through the embedded wrapper. Like PM2, other languages have no `process.send('ready')` and use `listen_timeout`. |
| `shutdown_with_message` | supported for Node apps | The wrapper forwards `{type:'shutdown'}`. Like PM2, other apps get `SIGINT`. |
| `pre_start_tasks` | supported (extension) | Not part of PM2. Each task has an optional `name`, shown in the process status while it runs, and one or more `commands` run in order in `cwd` before every start and restart. A command that fails or takes longer than 15 minutes stops the start and leaves the app `errored`; output goes to the error log. `pre_start` is accepted as an older name. |
| `post_tasks` | supported (extension) | Not part of PM2. Each task has an optional `name`, shown in the process status, and one or more `commands` run in order in `cwd` after the app starts. Tasks run in the background, so a slow task does not delay a stop or restart; one batch at a time, a batch that is due while the previous one still runs is skipped with a line in the error log. A failed task is logged but does not stop the app. `--post-task` adds one unnamed task. |
| `cron_tasks` | supported (extension) | Not part of PM2. Each task needs a five-field `schedule` (local time) plus the same `name` and `commands` as `pre_start_tasks`; tasks run only while the app is running. A due task runs in the background, so it does not delay a stop or restart. One run of a task at a time: a run that is due while the previous one still runs is skipped, with a line in the error log. |
| `trigger` | supported for Node apps | The action is delivered over the wrapper's IPC channel and the app's `trigger:reply` is printed by the CLI. Like PM2, non-Node apps fail with an explicit message. |
| `send` (write to stdin) | supported | Writes a line to the app's stdin pipe. Node and Bun cluster apps reject it explicitly because their workers share one stdin pipe; use `trigger` for actions or `attach` for broadcast input. |
| `attach` | supported | Streams the app's logs and forwards typed lines, like PM2. Fork apps get stdin; Node and Bun cluster apps broadcast each line to every worker over IPC; other cluster apps write to every instance's stdin. Delivery failures are printed, never dropped. It is not a PTY (PM2's attach is not one either). |
| `sendSignal` | supported | Arbitrary signals, sent to the process group. |
| Container apps (`containers: [...]`) | supported (extension) | Not part of PM2. Runs images through `docker`, `podman` or `nerdctl`, streams logs, applies the restart policy and removes the containers on stop. `healthcheck`, `health_interval`, `memory` and `cpus` become the engine's `--health-cmd`, `--health-interval`, `--memory` and `--cpus` flags. Several entries form a group with `depends_on` start order, one status, summed metrics and reverse-order stop. One instance per app; `watch` is not supported. |
| Compose apps (`compose: { file }`) | supported (extension) | Not part of PM2. Runs a Compose file through `<engine> compose up`, so depends_on, healthchecks, networks and volumes stay Compose's job. `fe stop` runs `compose down`. |
| Importing existing containers (`import-containers`) | supported (extension) | Reads Docker/Podman containers with `inspect`; `--only` limits the import to the named apps. A Compose project with a readable file becomes a Compose app; other containers are recreated with their image, command, ports, mounts, network, working directory, user and environment. Names that Ferrite already manages are skipped unless `--force`. |
| `env` / `env_<name>` / `--env` | supported | `env_<name>` blocks live in the ecosystem entry and survive `save`/`resurrect`. |
| `increment_var`, `instance_var`, `filter_env` | supported | `NODE_APP_INSTANCE` and `FERRITE_INSTANCE_ID` are both injected. |
| Unknown start options | supported | Reported as warnings, never silently dropped. |
| `--reload-env` (alias `--update-env`) | supported | The CLI sends its own environment, which is merged into the app's `env`; restart, reload and gracefulReload accept it. |

## Cluster mode

| Feature | Status | Notes |
| --- | --- | --- |
| Node cluster (shared port) | supported | The embedded wrapper is the cluster primary; it forks `instances` workers that share `server.listen()` handles. Verified: two workers answered on one port. |
| Bun cluster (shared port) | partial | The same wrapper runs under Bun and uses Bun's `node:cluster`. `net` and `dgram` servers are shared through the primary. For Bun cluster apps Ferrite preloads `http_share.js`, which routes `http.Server.listen()` through a shared `net` server, so `node:http` workers share one port on macOS and Windows too. Limits: `https` servers and `Bun.serve()` keep their own socket, so they reach one worker off Linux. Verified: two Bun HTTP workers answered 60 requests 30/30 on macOS. |
| `instances: max` / `0` / negative | supported | Resolves against available CPUs. |
| `scale` at runtime | supported | Delegated to the primary for Node and Bun apps (no restart); other cluster apps are restarted with the new count. |
| `reload` (zero-downtime) | supported for Node and Bun | The primary forks a replacement worker, waits for `listening`, then stops the old one, one at a time. |
| Other cluster apps | partial | Falls back to N independent processes with `instance_var`/`increment_var`; the app must opt in to port reuse (`SO_REUSEPORT` or its own load balancing). |
| One row per instance | not implemented | Ferrite shows one row per app; worker pids are supervised through the wrapper and included in the app's metrics. |
| `merge_logs` / per-instance logs | supported | Node and Bun cluster apps log through the primary to the app's log files; other cluster apps use `<name>-out-<instance>.log`. |

## Logs

| Feature | Status | Notes |
| --- | --- | --- |
| `logs` (merged stream, prefixes) | supported | Also available over the event socket and the HTTP SSE endpoint. `--grep`, `--lines` and `--errors` search the files instead of streaming them (extension). |
| `flush`, `reloadLogs` | supported | `reloadLogs` reopens handles for external logrotate and reloads the config. |
| Built-in rotation (`ferrite-logrotate`) | supported | `max_size`, `retain`, `compress`, `workerInterval` and `rotateInterval` work. A due `rotateInterval` cron forces a rotation of every non-empty app log, at most once per minute, even below `max_size`. `fe logrotate` enables the defaults. The daemon's own `ferrite.log` is not rotated. |
| `log_date_format`, `time` | supported | PM2 token subset: `YYYY`, `YY`, `MM`, `DD`, `HH`, `mm`, `ss`, `SSS`, `Z`, `ZZ`. |
| `log_type: "json"` | supported | Lines become `{timestamp,type,process_id,app_name,message}` objects; the live `fe logs` stream stays plain text. |
| `disable_logs` | supported | Log files are not written; the live event stream still works. |

## Persistence and boot

| Feature | Status | Notes |
| --- | --- | --- |
| `save`, `resurrect`, `.bak` | supported | The dump is JSON, written atomically with a backup, and stores the working folder and the full script path, so `resurrect` works from any folder. `resurrect` skips apps that are already managed (with a warning); `--force` replaces them. |
| `import` | supported | Reads a PM2 home directory (`$PM2_HOME`, default `~/.pm2`) or a `dump.pm2` file and starts every saved process with its script, cwd, interpreter, instances, environment and restart settings. Cluster workers saved as separate entries are merged into one app, and their per-instance `pm_out_log_path`/`pm_err_log_path` files are mapped to per-instance Ferrite logs (Node cluster apps use one merged log pair). PM2 modules are reported and skipped, with a `ferrite-logrotate` hint for `pm2-logrotate`. `--dry-run` prints the plan without copying logs or starting anything; `--no-logs` skips historical logs. Names that are already managed are skipped unless `--force`. PM2's sockets, pids, agent and `pm2.log` are not imported. |
| `takeover` | supported (extension) | Moves a live PM2 install in one step: reads `pm2 jlist`, saves that list to the dump, validates it, runs `pm2 kill`, then imports and starts every app with Ferrite. `--only` limits the move to the named apps. If PM2 had a boot entry (checked from its known unit files), it also saves the imported list and installs and enables Ferrite's autostart on the same init system before running `pm2 unstartup`; the unit is enabled for boot without starting a second daemon. A failed install keeps the PM2 entry, so the machine still boots something; when no entry is detected, `pm2 unstartup` is not run. Names already managed are skipped; a failure to remove the PM2 boot entry is a warning, not a stop. |
| `startup` / `unstartup` | supported | Generators for systemd, launchd, upstart, openrc, rcd, systemv and a Windows Task Scheduler task. The Windows task starts at logon by default; `--boot` writes a boot trigger that runs as LocalSystem and needs an elevated prompt to create. `--install` writes the unit and runs the install command (`schtasks` on Windows). |
| Daemon version check | supported | The CLI refuses to talk to a daemon with a different major/minor and suggests `fe update`. |

## Extras

| Feature | Status | Notes |
| --- | --- | --- |
| `monit` | partial | Interactive dashboard with a process table, CPU/memory sparklines and a live log pane; `r`/`s`/`d` act on the selection and `q` quits; `--lines <n>` sets the log lines kept (default 200). Aliases `dashboard` and `dash` work. Requires a TTY, and shows one row per app (no worker rows). |
| `setup` | supported (extension) | First-run wizard. It finds a PM2 dump or live PM2 install and running Docker, Podman or nerdctl containers, then offers the same migration in the CLI or in the web UI. Choosing the web UI prints the dashboard URL and token and leaves setup open. Finishing or skipping writes `$FERRITE_HOME/setup.done`, so it runs once; `--force` asks again and `--no-input` prints the commands. `--status` prints the marker and detection, `--reset` removes the marker, `--dry-run` prints the commands, `--pm2`/`--containers` run one migration without questions, `--only` selects apps, and `--undo` prints rollback information. A lock file stops two setup runs at once. `fe set setup:prompt false` turns off the first-run question. |
| `web` | supported (superset of PM2's subset) | The daemon serves the embedded Svelte dashboard at `GET /` plus `GET /api/setup`, `POST /api/setup` (preview, migrate, boot entry or skip), `POST /api/setup/cancel` and `GET /api/setup/progress` (first-run wizard with warnings, app count and a cancel), `GET /api/processes`, `GET /api/processes/:id`, `POST /api/processes/:id/{start,restart,restart-env,stop,reload,reload-env,reset,delete}`, `POST /api/processes/:id/input` (stdin line), `GET /api/logs/:id` (SSE: last `?lines=` lines, default 200, then live) and `GET /api/events` (SSE process list and lifecycle). The old `/processes…` and `/logs/:id` paths remain as aliases. A random token is generated at `~/.ferrite/web.token` and protects `/api` and both SSE streams (Bearer header, or an HttpOnly `ferrite_web_token` cookie that the dashboard gets from `POST /api/session`; no route accepts `?token=`); `fe web` prints the URL and token. Static UI files stay public. Bind with `web:host`/`web:port`, or disable the listener with `web:enabled=false`, and restart the daemon. PM2's Keymetrics export is not emulated. |
| Alerts (`alert:command`, `alert:events`, `alert:discord`) | supported (extension) | Not part of PM2. The daemon runs a shell command on `error`, `restart`, `memory-restart` and `health-failed`, with `FERRITE_EVENT`, `FERRITE_NAME`, `FERRITE_ID`, `FERRITE_CODE` and `FERRITE_MESSAGE` in the environment. `alert:discord` also posts one embed per event to a Discord webhook, with the app, the event, the exit code, the host and the message; `curl` makes the request. The embed design is set with `alert:embed:author[:icon|:url]`, `alert:embed:title`, `alert:embed:url`, `alert:embed:description`, `alert:embed:fields` (built-in names or `Label=value` entries), `alert:embed:thumbnail`, `alert:embed:image`, `alert:embed:timestamp`, `alert:embed:footer[:icon]`, the three `alert:embed:color:*` keys and the `alert:embed:card:*` keys, with a live preview in Settings → Alerts. The default `alert:embed:image card` draws a PNG card with `tiny-skia` and sends it as a form upload that the embed points at with `attachment://alert.png`; the dashboard shows the same picture from `GET /api/alert/card.png`. One run at a time, 30 s limit, a 10 s webhook limit, and at most one alert per app and event in 10 s. |
| Secrets (`fe secret`, `secrets`) | supported (extension) | Not part of PM2. Values are stored in `~/.ferrite/secrets.json` with mode 0600 and injected into an app only when it names them (`--secret NAME`) or asks for all (`--secret all`). The daemon reads the file at every start. |
| `doctor` | supported (extension) | Not part of PM2. Checks the home directory, logs, the daemon and its version, the saved dump, the web token mode, interpreters, the container engine and the temp directory. A failed check exits non-zero. |
| `ports` | supported (extension) | Not part of PM2. Lists the host ports of every app, from container `ports` and from `PORT`/`*_PORT` environment keys, and probes each one while the app runs. |
| `serve` | supported | Managed static server with `--spa`, index fallback, path traversal protection and optional basic auth. |
| `deploy` | supported | SSH + git via the system binaries; `setup`, `update`, `revert`, `curr`, `prev`, `exec`, `list`. |
| Module system | partial | `install` (alias `module:install`) supports npm specs, git URLs and local paths (npm required). `module:update` runs `npm update` and restarts the module. `uninstall` (alias `module:uninstall`), `module:generate`, `publish` (alias `module:publish`) and `package` shell out to npm. |
| `completion` | supported | bash, zsh, fish. |
| PM2 Plus / Keymetrics | unsupported (non-goal) | No SaaS integration: `plus`, `register`, `link`, `unlink`, `login`, `monitor`, `open`, `install-otel` and tracing are left out. |
| PM2 CLI commands and aliases | supported | `list` also takes `ps`; `describe` takes `desc` and `info`; `save` takes `dump` and `--force`; `update` takes `updatePM2`; `serve` takes `expose`. `startOrRestart`, `startOrReload` and `startOrGracefulReload` work on ecosystem files. `cleardump`, `config` (read or set a key) and `logrotate` (enables the built-in rotation defaults) are present. `logs` takes `--json`, `--raw`, `--timestamp`, `--err` and `--out`. Start flags include `--ext`, `--filter-env`, `--log-type`, `--disable-logs`, `--pid`, `--no-autostart`, `--no-vizion`, `--source-map-support`, `--disable-source-map-support`, `-x`/`--execute-command`, `-c`/`--cron` and `-k`/`--kill-timeout`. |
| Windows | partial | Builds for `x86_64-pc-windows-msvc` and runs on Windows 11: daemon, `start` (script and `--shell`), `ls` with CPU/memory, `describe`, `logs`, `stop`, `delete`, `save`, `resurrect`, `kill`, `ping` and the web UI. The daemon uses two loopback TCP ports and a token file in `daemon.json` instead of Unix sockets; apps stop through `taskkill /T` (then `/F` after `kill_timeout`); tasks and `--shell` apps run through `cmd /d /s /c`; `startup` writes a Task Scheduler task that starts the daemon at logon (`--boot` for a boot trigger, both need an elevated prompt to create) and restores the dump saved with `fe save`. Caveats: cluster mode, `wait_ready`, `shutdown_with_message`, `trigger` and `reload` now start the embedded Node wrapper on Windows as well, but this path has not been run on a real Windows machine yet, and a stop ends the tree with `taskkill /T`; `attach` has no PTY; `fe-runtime` is Unix-only; log `compress` needs `gzip` on PATH; `fe upgrade` and `fe uninstall --self` point to the Windows installer instead of the Unix scripts. |
| Redis/process-file `pm2 install` of arbitrary PM2 modules | unsupported | Only Ferrite modules are installed; PM2's own module format is not emulated. |

## Deliberate decisions

- **Process group per app.** Each app is spawned with `setsid()`, so `treekill`
  and signal delivery cover the whole tree. Children die with the daemon
  unless they are resurrected (`fe resurrect`).
- **One daemon per home directory.** A `flock`-based singleton lock prevents a
  second daemon; the CLI detects a dead socket and respawns.
- **Bounded event buffers.** The log broadcast channel drops events for slow
  subscribers instead of blocking a child process.
- **Loopback TCP on Windows.** The daemon writes its ports and token to
  `daemon.json`; the client reads that file and sends the token first. Unix
  hosts keep the two socket files.
