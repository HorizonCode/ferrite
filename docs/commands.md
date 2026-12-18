# Ferrite CLI reference

Generated from `fe --help` and each subcommand help. Re-generate with:

```sh
for c in start stop restart reload gracefulReload delete scale reset kill list jlist prettylist describe monit pid id ping report logs flush reloadLogs install uninstall "module:generate" module publish package save resurrect import takeover setup import-containers startup unstartup sendSignal send trigger attach set get conf unset multiset env update ecosystem web serve deploy upgrade completion; do
  fe "$c" --help
  echo
done
```

## fe --help

```
F E R R I T E
══════════════════════════════════
a PM2-compatible process manager
fe 0.3.0 (dev 7712085)

Usage: fe [OPTIONS] <COMMAND>

Commands:
  start              Start an app, ecosystem file or shell command
  stop               Stop a process (keeps it in the list)
  restart            Restart a process
  reload             Zero-downtime reload (cluster apps), restart otherwise
  gracefulReload     Reload using the app's shutdown message protocol [alias: graceful-reload]
  delete             Stop a process and remove it from the list [alias: del]
  scale              Scale a cluster-mode app
  reset              Reset restart counters
  kill               Stop everything and shut the daemon down
  list               List managed processes [aliases: ls, l, status]
  jlist              Raw JSON process list
  prettylist         Pretty JSON process list
  describe           Show every detail of a process [alias: show]
  monit              Interactive dashboard (CPU/memory sparklines + logs) [alias: imonit]
  pid                Print pids
  id                 Print ids for a name
  ping               Check whether the daemon is alive
  report             Print a diagnostic bundle
  doctor             Check the local Ferrite setup
  ports              Show the ports of every app
  secret             Store and remove secrets outside the ecosystem file
  logs               Stream logs, or search the log files [alias: log]
  flush              Truncate log files [alias: flushLogs]
  reloadLogs         Reopen log files (for external logrotate) [alias: reload-logs]
  install            Install a module or a built-in module
  uninstall          Uninstall a module, or the Ferrite binaries with --self
  module:generate    Scaffold a new module [alias: module-generate]
  publish            Publish a module with npm
  package            Package a module with npm pack
  save               Persist the current process list
  resurrect          Restore processes from the dump file
  import             Import every process saved by `pm2 save` [alias: import-pm2]
  takeover           Take over a running PM2: import its apps, remove its autostart, start them here
  setup              Set up Ferrite and offer to migrate existing apps
  import-containers  Import existing Docker/Podman containers and Compose projects [aliases:
                     import-docker, import-podman]
  startup            Generate and install an init service
  unstartup          Remove the generated init service
  sendSignal         Send a signal to a process [alias: send-signal]
  send               Write a line to the app's stdin
  trigger            Invoke a custom action exposed by a Node app
  attach             Attach this terminal to a process (Ctrl-C detaches)
  set                Set a global config key; with no arguments, list the keys
  get                Read a global config key
  conf               Print the whole config
  unset              Remove a global config key
  multiset           Set several keys at once (`k1 v1 k2 v2` or `k1=v1`)
  env                Print a process environment
  update             Restart the daemon preserving the process list
  ecosystem          Generate a sample ecosystem file [alias: init]
  web                Show the daemon's web UI address and access token
  serve              Serve a directory as a managed process
  deploy             Deploy with SSH + git
  completion         Print shell completions
  help               Print this message or the help of the given subcommand(s)

Options:
      --no-color               Disable colored output
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
  -V, --version                Print version
```

## fe start

```
Start an app, ecosystem file or shell command

Usage: fe start [OPTIONS] [TARGET]... [-- <ARGS>...]

Arguments:
  [TARGET]...  Script, ecosystem file, shell command or already-managed target
  [ARGS]...    Arguments passed to the app (after `--`)

Options:
  -n, --name <NAME>
          
      --no-color
          Disable colored output
  -i, --instances <INSTANCES>
          
  -s, --silent
          Suppress informational output
      --exec-mode <EXEC_MODE>
          
      --no-daemon
          Run the daemon in the foreground for debugging
      --interpreter <INTERPRETER>
          
      --namespace <NAMESPACE>
          Namespace used when starting apps
      --interpreter-args <INTERPRETER_ARGS>
          
      --cwd <CWD>
          
      --shell
          
      --watch
          
      --ignore-watch <IGNORE_WATCH>
          
      --watch-delay <WATCH_DELAY>
          
      --max-memory-restart <MAX_MEMORY_RESTART>
          
      --max-restarts <MAX_RESTARTS>
          
      --min-uptime <MIN_UPTIME>
          
      --restart-delay <RESTART_DELAY>
          
      --exp-backoff-restart-delay <EXP_BACKOFF_RESTART_DELAY>
          
      --cron-restart <CRON_RESTART>
          
      --no-autorestart
          
      --stop-exit-codes <STOP_EXIT_CODES>
          
      --kill-timeout <KILL_TIMEOUT>
          
      --no-treekill
          
      --wait-ready
          
      --listen-timeout <LISTEN_TIMEOUT>
          
      --shutdown-with-message
          
      --pre-start-task <COMMAND>
          Run a shell task in the app directory before each start (repeatable)
          
      --post-task <COMMAND>
          Run a shell task in the app directory after each start (repeatable)
          
  -o, --out-file <OUT_FILE>
          
  -e, --error-file <ERROR_FILE>
          
  -l, --log-file <LOG_FILE>
          
      --merge-logs
          
      --log-date-format <LOG_DATE_FORMAT>
          
      --time
          
      --env <ENV>
          Select an `env_<name>` block from an ecosystem file
      --only <ONLY>
          Only start the named apps from an ecosystem file
      --force
          
      --user <USER>
          
      --uid <UID>
          
      --gid <GID>
          
      --no-automation
          
      --json
          Print the started records as JSON
  -h, --help
          Print help
```

Flags added after this block was generated, so the list is complete:

- Container: `--image`, `--engine`, `--port`, `--volume`, `--network`, `--pull`,
  `--container-name`, `--container-workdir`, `--container-healthcheck`,
  `--container-health-interval`, `--container-memory`, `--container-cpus`.
- Health: `--health-check SPEC`, `--health-interval MS`, `--health-timeout MS`,
  `--health-retries N`, `--no-health-restart`.
- Secrets: `--secret NAME` (repeatable, `all` for every secret).

See [Features](features.md) and [Containers](containers.md).

## fe stop

```
Stop a process (keeps it in the list)

Usage: fe stop [OPTIONS] <TARGET>...

Arguments:
  <TARGET>...  

Options:
      --no-color               Disable colored output
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

## fe restart

```
Restart a process

Usage: fe restart [OPTIONS] <TARGET>...

Arguments:
  <TARGET>...  

Options:
      --no-color               Disable colored output
      --reload-env             Refresh the environment from this shell
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

## fe reload

```
Zero-downtime reload (cluster apps), restart otherwise

Usage: fe reload [OPTIONS] <TARGET>...

Arguments:
  <TARGET>...  

Options:
      --no-color               Disable colored output
      --reload-env             Refresh the environment from this shell
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

With `--reload-env`, a cluster reload becomes a full restart so the refreshed
environment reaches every new worker.

## fe gracefulReload

```
Reload using the app's shutdown message protocol

Usage: fe gracefulReload [OPTIONS] <TARGET>...

Arguments:
  <TARGET>...  

Options:
      --no-color               Disable colored output
      --reload-env             Refresh the environment from this shell
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

## fe delete

```
Stop a process and remove it from the list

Usage: fe delete [OPTIONS] <TARGET>...

Arguments:
  <TARGET>...  

Options:
      --no-color               Disable colored output
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

## fe scale

```
Scale a cluster-mode app

Usage: fe scale [OPTIONS] <NAME> <N>

Arguments:
  <NAME>  
  <N>     

Options:
      --no-color               Disable colored output
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

## fe reset

```
Reset restart counters

Usage: fe reset [OPTIONS] <TARGET>...

Arguments:
  <TARGET>...  

Options:
      --no-color               Disable colored output
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

## fe kill

```
Stop everything and shut the daemon down

Usage: fe kill [OPTIONS]

Options:
      --no-color               Disable colored output
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

## fe list

```
List managed processes

Usage: fe list [OPTIONS]

Options:
      --modules                
      --no-color               Disable colored output
      --json                   
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

## fe jlist

```
Raw JSON process list

Usage: fe jlist [OPTIONS]

Options:
      --no-color               Disable colored output
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

## fe prettylist

```
Pretty JSON process list

Usage: fe prettylist [OPTIONS]

Options:
      --no-color               Disable colored output
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

## fe describe

```
Show every detail of a process

Usage: fe describe [OPTIONS] <TARGET>...

Arguments:
  <TARGET>...  

Options:
      --no-color               Disable colored output
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

## fe monit

```
Interactive dashboard (CPU/memory sparklines + logs)

Usage: fe monit [OPTIONS]

Alias: fe imonit

Options:
      --no-color               Disable colored output
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

## fe pid

```
Print pids

Usage: fe pid [OPTIONS] [NAME]

Arguments:
  [NAME]  

Options:
      --no-color               Disable colored output
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

## fe id

```
Print ids for a name

Usage: fe id [OPTIONS] <NAME>

Arguments:
  <NAME>  

Options:
      --no-color               Disable colored output
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

## fe ping

```
Check whether the daemon is alive

Usage: fe ping [OPTIONS]

Options:
      --no-color               Disable colored output
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

## fe report

```
Print a diagnostic bundle

Usage: fe report [OPTIONS]

Options:
      --no-color               Disable colored output
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

## fe doctor

```
Check the local Ferrite setup

Usage: fe doctor [OPTIONS]

Options:
      --no-color               Disable colored output
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

`fe doctor` checks the home and log directories, the daemon and its version,
the saved dump, the web token mode, `node`, `bun`, `python3`, the container
engine and the temp directory. A failed check exits 1; a warning keeps 0.

## fe ports

```
Show the ports of every app

Usage: fe ports [OPTIONS]

Options:
      --no-color               Disable colored output
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

`fe ports` prints one row per host port: the app, its id, the host port, the
container port when there is one, the source (`container` or `env`) and the
state (`listening`, `closed` or `stopped`). A running app is probed on
`127.0.0.1`; a stopped app is not. Compose apps are listed separately, because
their ports live in the Compose file.

## fe secret

```
Store and remove secrets outside the ecosystem file

Usage: fe secret [OPTIONS] <COMMAND>

Commands:
  set    Store a secret; without VALUE it is read from stdin
  list   List the names of the stored secrets [alias: ls]
  unset  Remove a secret [alias: rm]
  help   Print this message or the help of the given subcommand(s)

Options:
      --no-color               Disable colored output
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

Secrets are stored in `~/.ferrite/secrets.json` with mode 0600. An app gets one
only when it names it: `fe start ./api.js --secret DATABASE_URL`, or
`--secret all` for every secret. The ecosystem key is `secrets`. Values are
never printed by `fe secret list`, `fe describe` or the dashboard.

## fe logs

```
Stream logs, or search the log files

Usage: fe logs [OPTIONS] [TARGET]...

Arguments:
  [TARGET]...  

Options:
      --grep <TEXT>            Only lines that contain this text (case-insensitive)
      --no-color               Disable colored output
      --lines <N>              Print only the last N lines of each file
  -s, --silent                 Suppress informational output
      --errors                 Read the error log files only
      --out                    Read the stdout log files only
      --raw                    Print lines without the id and name prefix
      --json                   Print one JSON object per line
      --timestamp              Prefix every line with a timestamp
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

Without `--grep`, `--lines`, `--errors` or `--out` the command follows the live
stream. With one of them it searches the log files instead, so lines written
before the command started are included. A search reads at most the last 8 MiB
of a file. `--err` is an alias of `--errors`.

## PM2 aliases and extra commands

- `list` also takes `ps`; `describe` takes `desc` and `info`; `save` takes `dump`
  and `--force`; `update` takes `updatePM2`; `serve` takes `expose`.
- `startOrRestart`, `startOrReload` and `startOrGracefulReload` work on an
  ecosystem file and start apps that are not managed yet.
- `cleardump` empties the saved process list.
- `logrotate` enables the built-in log rotation defaults.
- `config <key> [value]` reads a key, or sets it when a value is given.
- `module:install`, `module:uninstall`, `module:publish` alias the module
  commands; `module:update <module>` runs `npm update` and restarts the module.
- `monit` also takes `dashboard` and `dash`, plus `--lines <n>`.

## fe flush

```
Truncate log files

Usage: fe flush [OPTIONS] [TARGET]...

Arguments:
  [TARGET]...  

Options:
      --no-color               Disable colored output
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

## fe reloadLogs

```
Reopen log files (for external logrotate)

Usage: fe reloadLogs [OPTIONS]

Options:
      --no-color               Disable colored output
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

## fe install

```
Install a module or a built-in module

Usage: fe install [OPTIONS] [SPEC]...

Arguments:
  [SPEC]...  

Options:
      --name <NAME>            
      --no-color               Disable colored output
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

## fe uninstall

```
Uninstall a module, or the Ferrite binaries with --self

Usage: fe uninstall [OPTIONS] [MODULE]

Arguments:
  [MODULE]

Options:
      --no-color               Disable colored output
      --self                   Remove the Ferrite binaries in this executable's directory
      --purge                  Also remove the Ferrite home directory (requires --self)
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

`fe uninstall <module>` removes a module and its saved directory. With
`--self`, it stops the running daemon and removes `fe`, `fe-daemon` and
`fe-runtime` from the directory containing the running executable. Add
`--purge` to delete `~/.ferrite` as well; without it, logs, tokens, modules and
saved processes are kept.

On Windows, `--self` deletes nothing: `install.ps1` copies `uninstall.ps1`
into the prefix, and this command prints the `powershell -File` command that
runs it. Prebuilt `.exe` installers also add a **Settings > Apps** entry.

## fe module:generate

```
Scaffold a new module

Usage: fe module:generate [OPTIONS] <NAME>

Arguments:
  <NAME>  

Options:
      --no-color               Disable colored output
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

## fe module

```
List or change the modules of one app

Usage: fe module [OPTIONS] <APP> [COMMAND]

Commands:
  add      Add a module to an app, or change the module with the same name
  enable   Switch a module on
  disable  Switch a module off and stop it
  remove   Remove a module from the app [alias: rm]
  help     Print this message or the help of the given subcommand(s)

Arguments:
  <APP>  App name or id

Options:
      --no-color               Disable colored output
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

## fe module add

```
Add a module to an app, or change the module with the same name

Usage: fe module <APP> add [OPTIONS] <NAME> <SCRIPT>

Arguments:
  <NAME>    
  <SCRIPT>  

Options:
      --env <KEY=VALUE>        Extra environment key for this module, as KEY=VALUE (repeatable)
      --arg <ARG>              Argument for the module script (repeatable)
      --disabled               Add the module switched off
      --no-color               Disable colored output
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

## fe publish

```
Publish a module with npm

Usage: fe publish [OPTIONS]

Options:
      --no-color               Disable colored output
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

## fe package

```
Package a module with npm pack

Usage: fe package [OPTIONS]

Options:
      --no-color               Disable colored output
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

## fe save

```
Persist the current process list

Usage: fe save [OPTIONS]

Options:
      --no-color               Disable colored output
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

## fe resurrect

```
Restore processes from the dump file

Usage: fe resurrect [OPTIONS]

Options:
      --force                  
      --no-color               Disable colored output
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

## fe import

```
Import every process saved by `pm2 save`

Usage: fe import [OPTIONS] [PATH]

Arguments:
  [PATH]  PM2 home directory or dump file (default: $PM2_HOME or ~/.pm2)

Options:
      --force                  Replace processes that are already managed
      --no-color               Disable colored output
      --no-logs                Do not copy historical log files from the PM2 directory
  -s, --silent                 Suppress informational output
      --dry-run                Parse the dump and report what would happen without starting anything
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
      --only <NAME>            Only import these app names (repeatable or comma-separated)
  -h, --help                   Print help
```

`fe import` reads one saved entry per PM2 process and merges the per-worker
entries of a cluster app back into one Ferrite app, using the worker count as
`instances`. PM2 modules (`pmx_module`, `axm_options.isModule`, or a
`pm2-logrotate` name/script) are reported and skipped rather than started; a
detected `pm2-logrotate` points at Ferrite's built-in rotation
(`fe install ferrite-logrotate`).

Historical logs from the dump's per-instance `pm_out_log_path` and
`pm_err_log_path` are appended to Ferrite's logs. A direct (non-Node) cluster
app keeps one log pair per instance (`<name>-<instance>-out.log` and
`<name>-<instance>-error.log`); Node and Bun cluster apps merge worker output into one
log pair, matching the wrapper's shared stdout.

`--dry-run` prints the apps that would be imported, existing-name conflicts,
module warnings and log destinations. It checks conflicts only when a daemon
is already running, and never copies logs or starts processes. `--only` keeps
only the named apps; repeat it or use a comma-separated list.

## fe takeover

```
Take over a running PM2: import its apps, remove its autostart, start them here

Usage: fe takeover [OPTIONS]

Options:
      --no-color               Disable colored output
      --only <NAME>            Only take over these app names (repeatable or comma-separated)
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

`fe takeover` moves a live PM2 install to Ferrite in one step. It asks PM2 for
its running list, saves that list to the dump, and checks the dump can be
parsed before it changes anything. It then runs `pm2 kill` to stop PM2 and its
apps and imports the dump with `fe import`, which starts every app under
Ferrite, so the names, ports and environment stay the same. The PM2 boot entry
is removed only after that import and a successful Ferrite autostart install.

If PM2 is not running, the command stops and points at `fe import`. Names that
Ferrite already manages are skipped: use `fe import --force` to replace them
later. `--only` takes over only the named apps. Takeover still stops all PM2
apps, so the others stay stopped in the saved dump until you import them. A failure to remove the PM2 boot entry is reported as a warning, but the
import still runs; remove it by hand with `pm2 unstartup`.

When PM2 had a boot entry, takeover keeps that behaviour: after the import it
saves the list and installs and enables Ferrite's own autostart on the same init
system, so the apps start again after a reboot. It enables the unit for boot
without starting a second daemon, because the current one keeps running. This
happens before `pm2 unstartup`. If that install needs root and fails, it warns,
leaves the apps running and keeps the PM2 entry, so the machine still has a
boot entry; run `fe startup` later. If PM2 was not in autostart, no
Ferrite boot entry is added and `pm2 unstartup` is not run, so a custom PM2
entry that detection missed is never removed.

## fe setup

```
Set up Ferrite and offer to migrate existing apps

Usage: fe setup [OPTIONS]

Options:
      --force                  Ask again even if setup was already done
      --no-color               Disable colored output
      --no-input               Print the migration commands instead of asking questions
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --status                 Print the setup marker and what was detected
      --namespace <NAMESPACE>  Namespace used when starting apps
      --reset                  Remove the setup marker so the next command asks again
      --dry-run                Print the migration commands without running them
      --pm2                    Migrate PM2 only, without questions
      --containers             Import containers only, without questions
      --only <NAME>            Only migrate these app names (repeatable or comma-separated)
      --undo                   Remove the marker and print rollback information
  -h, --help                   Print help
```

The first interactive command on a new install runs `fe setup`. It looks for a
PM2 dump or live PM2 install and for running Docker, Podman or nerdctl
containers. If the web UI is enabled, it first asks whether to continue in the
CLI or in the web UI. The web UI shows the same choices; choosing it prints the
dashboard URL and token and leaves setup open, so the browser takes over.

In the CLI, setup asks before each migration and reuses the normal commands:
`fe takeover` for a live PM2, `fe import` for a saved dump, and
`fe import-containers` for containers. It asks about the web UI at the end.
Errors are warnings: one failed migration does not stop the others.

Setup runs once. Finishing or skipping writes `$FERRITE_HOME/setup.done`;
`--force` asks again. `--no-input` never asks: it prints the commands and marks
setup done, for scripts and provisioning. `fe set setup:prompt false` turns the
first-run question off without writing the marker.

`--status` prints the marker, the PM2 home, the engine path and whether the
engine is running. `--reset` removes the marker. `--dry-run` prints the
commands that would run and changes nothing. `--pm2` and `--containers` run one
migration without questions, for scripts. `--only` limits either migration to
the named apps. `--undo` removes the marker and prints the PM2 dump, the newest
container backup and the commands to roll back; it does not delete apps.

After a successful migration, setup offers to install the boot entry. The web
wizard has the same option. The command may need root; if it fails, setup
reports it and the apps stay running.

## fe import-containers

```
Import existing Docker/Podman containers and Compose projects

Usage: fe import-containers [OPTIONS]

Options:
      --engine <ENGINE>        Container engine binary; detected when omitted
      --no-color               Disable colored output
      --all                    Also import containers that are not running
  -s, --silent                 Suppress informational output
      --force                  Replace apps that Ferrite already manages
      --no-daemon              Run the daemon in the foreground for debugging
      --dry-run                Show what would be imported without removing or starting anything
      --namespace <NAMESPACE>  Namespace used when starting apps
      --only <NAME>            Only import these app names (repeatable or comma-separated)
  -h, --help                   Print help
```

`fe import-containers` reads the running containers of an engine with `ps` and
`inspect`; `--all` adds the stopped ones. A Compose project (from its labels)
becomes one Compose app when its config file is readable, so `compose up`
adopts the running containers. Other containers become container apps, and a
Compose project without a readable file becomes a container group.

The new apps keep the image, command, published ports, mounts, network,
working directory, user and environment of the source. Source containers are
removed just before Ferrite starts its copies, so names and ports stay the
same. Their definitions are saved first in
`$FERRITE_HOME/import-containers-<timestamp>.json`, which is a normal
ecosystem file.

`--dry-run` lists the apps and existing-name conflicts without removing or
starting anything. A name that Ferrite already manages is skipped; `--force`
deletes the old app and its containers before the import. Ferrite-labelled
containers and Compose one-off containers are ignored. `--only` keeps only the
named apps; repeat it or use a comma-separated list.

## fe startup

```
Generate and install an init service

Usage: fe startup [OPTIONS] [SYSTEM]

Arguments:
  [SYSTEM]  

Options:
      --no-color                     Disable colored output
  -u, --user <USER>                  
      --hp <HOME>                    
  -s, --silent                       Suppress informational output
      --no-daemon                    Run the daemon in the foreground for debugging
      --service-name <SERVICE_NAME>  
      --namespace <NAMESPACE>        Namespace used when starting apps
      --print                        Only print the service file and the commands; change nothing
      --boot                         Windows: start at boot as LocalSystem instead of at logon
  -h, --help                         Print help
```

## fe unstartup

```
Remove the generated init service

Usage: fe unstartup [OPTIONS] [SYSTEM]

Arguments:
  [SYSTEM]  

Options:
      --no-color                     Disable colored output
      --service-name <SERVICE_NAME>  
      --install                      
  -s, --silent                       Suppress informational output
      --no-daemon                    Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>        Namespace used when starting apps
  -h, --help                         Print help
```

## fe sendSignal

```
Send a signal to a process

Usage: fe sendSignal [OPTIONS] <SIGNAL> <TARGET>...

Arguments:
  <SIGNAL>     
  <TARGET>...  

Options:
      --no-color               Disable colored output
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

## fe send

```
Write a line to the app's stdin

Usage: fe send [OPTIONS] <TARGET> <MESSAGE>...

Arguments:
  <TARGET>      
  <MESSAGE>...  

Options:
      --no-color               Disable colored output
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

## fe trigger

```
Invoke a custom action exposed by a Node app

Usage: fe trigger [OPTIONS] <TARGET> <ACTION> [-- <PARAMS>...]

Arguments:
  <TARGET>     
  <ACTION>     
  [PARAMS]...  

Options:
      --no-color               Disable colored output
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

## fe attach

```
Attach this terminal to a process (Ctrl-C detaches)

Usage: fe attach [OPTIONS] <TARGET>

Arguments:
  <TARGET>  

Options:
      --no-color               Disable colored output
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

Typed lines go to the app's stdin. For a Node app started with
`--exec-mode cluster`, each line is broadcast to every worker as an IPC message
(workers would otherwise race for a line on their shared stdin). Other cluster
apps receive the line on every instance's stdin. If the input cannot be
delivered, `fe` prints an explicit error instead of discarding it.

## fe set

```
Set a global config key; with no arguments, list the keys

Usage: fe set [OPTIONS] [KEY] [VALUE]

Arguments:
  [KEY]    
  [VALUE]  

Options:
      --no-color               Disable colored output
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

With no arguments, `fe set` lists the keys it accepts, the value in effect and
the default of each key. A changed value is highlighted. `fe unset <key>`
restores the default.

## fe get

```
Read a global config key

Usage: fe get [OPTIONS] <KEY>

Arguments:
  <KEY>  

Options:
      --no-color               Disable colored output
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

## fe conf

```
Print the whole config

Usage: fe conf [OPTIONS] [KEY]

Arguments:
  [KEY]  

Options:
      --no-color               Disable colored output
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

## fe unset

```
Remove a global config key

Usage: fe unset [OPTIONS] <KEY>

Arguments:
  <KEY>  

Options:
      --no-color               Disable colored output
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

## fe multiset

```
Set several keys at once (`k1 v1 k2 v2` or `k1=v1`)

Usage: fe multiset [OPTIONS] <PAIR>...

Arguments:
  <PAIR>...  

Options:
      --no-color               Disable colored output
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

## fe env

```
Print a process environment

Usage: fe env [OPTIONS] <TARGET>...

Arguments:
  <TARGET>...  

Options:
      --no-color               Disable colored output
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

## fe update

```
Restart the daemon preserving the process list

Usage: fe update [OPTIONS]

Options:
      --no-color               Disable colored output
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

## fe ecosystem

```
Generate a sample ecosystem file

Usage: fe ecosystem [OPTIONS]

Options:
      --format <FORMAT>        
      --no-color               Disable colored output
      --force                  
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

## fe web

```
Show the daemon's web UI address and access token

Usage: fe web

Options:
      --no-color               Disable colored output
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

The daemon starts the embedded dashboard and JSON API automatically on
`127.0.0.1:9615`. `fe web` ensures the daemon is running and prints the web UI
URL and the generated access token; paste that token into the dashboard's
**Token** panel. The token is stored at `~/.ferrite/web.token` (mode `0600`) and
is always required for `/api` and both SSE streams. The dashboard sends it as a
Bearer header and trades it at `POST /api/session` for an HttpOnly
`ferrite_web_token` cookie; the SSE streams send that cookie, so the token stays
out of URLs. Static UI files remain public. Change the bind address with `fe set web:host <host>` or
`fe set web:port <port>`, then restart the daemon with `fe update`.

Rotate the token with `fe web:rotate`; every open dashboard session is signed
out at once.

Disable the embedded dashboard and HTTP API with `fe set web:enabled false`,
then restart the daemon with `fe update`. The daemon then binds no web listener
and `fe web` reports that the UI is disabled. Unix-socket commands and managed
processes are unaffected. Re-enable it with `fe set web:enabled true` and
another `fe update`.

Routes: `GET /` (dashboard), `GET /api/processes`, `GET /api/processes/:id`,
`POST /api/processes/:id/{start,restart,restart-env,reload,reload-env,stop,reset,delete}`,
`POST /api/processes/:id/modules` (replace the module list),
`POST /api/processes/:id/modules/:name/{enable,disable}`,
`POST /api/processes/:id/input` (JSON line for stdin), `POST /api/session` (set
the stream cookie), `GET /api/logs/:id` (SSE: last `?lines=` lines, default
200, then live log lines) and `GET /api/events` (SSE process list and lifecycle
events). The legacy
`/processes…` and `/logs/:id` paths keep working. The UI is embedded in the daemon binary, so no Node.js is needed at
runtime.

## fe web:rotate

```
Replace the web token and sign out every dashboard session

Usage: fe web:rotate [OPTIONS]

Options:
      --no-color               Disable colored output
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

`fe web:rotate` writes a new random token to `~/.ferrite/web.token` and hands it
to the running daemon. Every open dashboard session is signed out: its next
request gets `401`, its event stream closes, and it shows the **Token** panel
again. Paste the new token to sign in. The alias `fe web-rotate` does the same.

## fe serve

```
Serve a directory as a managed process

Usage: fe serve [OPTIONS] [PATH] [PORT]

Arguments:
  [PATH]  
  [PORT]  

Options:
      --no-color                                   Disable colored output
      --spa                                        
      --name <NAME>                                
  -s, --silent                                     Suppress informational output
      --basic-auth-username <BASIC_AUTH_USERNAME>  
      --no-daemon                                  Run the daemon in the foreground for debugging
      --basic-auth-password <BASIC_AUTH_PASSWORD>  
      --namespace <NAMESPACE>                      Namespace used when starting apps
  -h, --help                                       Print help
```

## fe deploy

```
Deploy with SSH + git

Usage: fe deploy [OPTIONS] [FILE] [ENV_NAME] [-- <ARGS>...]

Arguments:
  [FILE]      
  [ENV_NAME]  
  [ARGS]...   

Options:
      --force                  
      --no-color               Disable colored output
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```

## fe upgrade

```
Update fe from the repository

Usage: fe upgrade [OPTIONS]

Options:
      --no-color               Disable colored output
      --prefix <PREFIX>        Install prefix (default: the prefix of the running fe)
      --ref <REF>              Git tag or branch to install from (default: the latest release tag)
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --repo <OWNER/NAME>      Repository to install from [default: HorizonCode/ferrite]
      --check                  Print the version and the source, then stop
      --namespace <NAMESPACE>  Namespace used when starting apps
      --dry-run                Print the installer command, then stop
  -h, --help                   Print help
```

`fe upgrade` downloads `install.sh` from the main branch and runs it with
`--yes --prefix <prefix> --no-path`, so shell profiles are left alone. Without
`--ref` it reads the latest release tag from GitHub and installs that tag with
`--tag <tag>`, because main is the development branch. A tag that is not newer
than the running build does nothing: the command prints that the version is
already the latest. `--ref <tag>` compares that tag in the same way and
installs it with `--tag <tag>` when it is newer. `--ref main` installs the main
branch with `--main`, after a warning that main is the development branch. The
prefix is the parent of the `bin` directory that holds the running `fe`; when
`fe` sits anywhere else, pass `--prefix`. It needs `sh`, `curl` or `wget`, and
network access.

`--check` prints the current version and the source page without a network
request, and `--dry-run` checks for a newer tag and prints the download URL and
the installer command. `--repo` installs from a fork.

After the install the command prints the new `fe --version`. A running daemon
keeps the old build until it restarts; `fe update` restarts it and keeps the
process list. On Windows, `fe upgrade` stops and prints the `install.ps1`
command to run instead.

## fe completion

```
Print shell completions

Usage: fe completion [OPTIONS] [SHELL]

Arguments:
  [SHELL]  

Options:
      --no-color               Disable colored output
  -s, --silent                 Suppress informational output
      --no-daemon              Run the daemon in the foreground for debugging
      --namespace <NAMESPACE>  Namespace used when starting apps
  -h, --help                   Print help
```
