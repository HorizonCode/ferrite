# Migrating to Ferrite

Ferrite can take over a PM2 install and, if you use them, Docker or Podman
containers. You can run either migration alone. If you use both, do the PM2
steps first. Both can run on the same machine.

On a new install, the first interactive command runs `fe setup`. It finds PM2
and containers, asks whether to continue in the CLI or in the web UI, and then
offers the same migration steps below. The commands on this page are what that
wizard runs, so you can also do each step by hand.

Read the whole page before you change a production host.

## Preview and select apps

The web wizard and the CLI can show a plan before they change anything. In the
web UI, click **Preview**; the console shows the apps, conflicts and warnings,
then click **Start migration**. The **Only these apps** field limits the run to
the names you type. In the CLI, use `--dry-run` and `--only`:

```sh
fe import --dry-run --only api,worker
fe import-containers --dry-run --only web
fe takeover --only api,worker
```

`--only` accepts repeated flags or a comma-separated list. A name that does not
match is ignored; if no name matches, the command stops before it changes
anything. For PM2 apps and standalone containers, the preview also warns when a
port the app will use is already bound; during a preview the source app may
still hold it.

## Before you start

- Install Ferrite and check it starts: `fe --version` and `fe ping`.
- Run Ferrite as the same user that owns the PM2 apps or the Docker socket.
- Keep a copy of the PM2 home directory (`~/.pm2`) and of every Compose file.
- Do not let PM2 and Ferrite manage the same apps. Stop one before the other
  starts, or the second copy fails on the same port.

## Migrate from PM2

### 1. Look at the import plan

```sh
fe import --dry-run
```

This reads `$PM2_HOME` (or `~/.pm2`), or a dump file you pass:

```sh
fe import ~/.pm2/dump.pm2 --dry-run
```

The plan lists the apps, the historical logs, module warnings and names that
Ferrite already manages. It copies and starts nothing.

### 2. Take over the running install

```sh
fe takeover
```

`fe takeover` is the one-step migration for a live PM2:

1. It reads the live list with `pm2 jlist` and saves it with `pm2 save`.
2. It checks that the dump can be parsed before it stops anything.
3. It runs `pm2 kill`, then imports the dump with `fe import`, which starts
   every app under Ferrite with the same names, ports and environment.
4. If PM2 had a boot entry, it saves the imported list and installs and
   enables Ferrite's autostart on the same init system. Only after that does it
   run `pm2 unstartup`.

If the autostart install fails, the PM2 boot entry stays, so the machine still
boots something. If PM2 had no boot entry, no Ferrite entry is added and
`pm2 unstartup` is not run.

Names that Ferrite already manages are skipped. `fe takeover` does not replace
them. Run `fe import --force` later for a name you want to replace. Use
`--only` to move a few apps first. Takeover stops all PM2 apps, so the rest
stay stopped in PM2's dump until you import them.

### Other ways to import

If PM2 is already stopped, run `fe import` on its dump. To do every step by
hand from a live PM2:

```sh
pm2 save
pm2 kill
fe import --no-logs          # skip historical log files
fe list
fe save
fe startup --install         # add the boot entry yourself
pm2 unstartup                # remove PM2's entry
```

Run `fe save`, `fe startup --install` and `pm2 unstartup` only after `fe list`
shows the apps running.

### What is imported

- Script, arguments, cwd, interpreter, instances, environment and restart
  settings.
- Cluster workers saved as separate PM2 entries are merged into one app.
- Historical `pm_out_log_path` and `pm_err_log_path` files are copied into
  Ferrite's logs, unless you pass `--no-logs`.
- PM2 modules are reported and skipped. For `pm2-logrotate`, use Ferrite's
  built-in rotation:

  ```sh
  fe install ferrite-logrotate
  fe set ferrite-logrotate:max_size 10M
  ```

PM2 sockets, pids, its agent and `pm2.log` are not imported.

### Ecosystem files

Existing `ecosystem.config.js` files work unchanged:

```sh
fe start ecosystem.config.js --env production
```

Ferrite also finds `pm2.config.*` and `ferrite.config.*`. A `.js` or `.cjs`
file needs Node.js on the host. Use `.json`, `.yaml` or `.toml` to avoid that
dependency.

### Verify the move

```sh
fe list
fe describe <app>
fe logs <app>
fe save
```

`fe save` stores the current list, so `fe resurrect` and the boot unit can
start the same apps later.

## Optional: migrate Docker or Podman

`fe import-containers` registers existing containers as Ferrite apps. It reads
the engine with `ps` and `inspect`, so a single container needs no Compose
file.

### 1. Look at the plan

```sh
fe import-containers --dry-run
fe import-containers --engine podman --dry-run
```

Ferrite tries `docker`, then `podman`, then `nerdctl`. Use `--engine` to pick
one. Only running containers are read; add `--all` to include stopped ones.

### 2. Run the import

```sh
fe import-containers
```

- A Compose project becomes one Compose app when its config file can be read
  from the project labels. Ferrite runs `<engine> compose up`, which adopts the
  running containers, so there is no stop for that project.
- A Compose project without a readable file becomes a container group.
- Every other container becomes one container app.
- Image, command, ports, mounts, network, working directory, user and
  environment are copied.

For a standalone container, Ferrite stops and removes the source just before
it starts its copy, so the name and ports stay the same. This causes a short
downtime. Do it in a maintenance window.

Before it removes anything, Ferrite writes the new definitions to
`$FERRITE_HOME/import-containers-<timestamp>.json`. That file is a normal
ecosystem file; if a start fails, load it with `fe start <file>`.

Containers labelled `ferrite.*` and Compose one-off containers are skipped.
Duplicate names get a suffix. A name that Ferrite already manages is skipped
unless you pass `--force`; that option deletes the old Ferrite app and its
containers first. `--only` imports just the named apps.

### Limits

Check the result with `fe describe <app>`. Ferrite copies the common container
settings, but not every engine-specific flag. A changed entrypoint, health
check or restart policy set outside Compose can be lost. Add it to the app's
`extra_args` or ecosystem entry.

Named volumes are kept because their names are reused. Anonymous volumes are
also referenced by name, so they survive the container change.

### Save the new state

```sh
fe list
fe save
fe startup --install
```

`fe import-containers` does not add a boot entry by itself. Install one if the
containers must start after a reboot.

## Rollback

### Back to PM2

`fe takeover` stops PM2 but does not delete its dump. If you need PM2 again:

```sh
fe kill                    # stops Ferrite apps and the daemon
pm2 resurrect              # starts the apps from PM2's dump
pm2 startup                # restore the boot entry if takeover removed it
```

Check the dump path first if you use a custom `PM2_HOME`.

`fe setup --undo` removes the setup marker and prints the PM2 dump, the newest
container backup and the commands above. It does not delete apps; review
`fe list` first.

### Back to Docker or Podman

For a Compose app, the project containers were adopted, not removed. Stop the
Ferrite app with `fe stop <app>`, then start the project with your usual Compose
command again.

For a standalone container, the source container was removed. Recreate it from
your saved engine configuration or your deployment tooling. Ferrite's
`import-containers-<timestamp>.json` describes the app for Ferrite, not a
`docker run` command, so keep the original definition before you migrate.

## Troubleshooting

### Setup stays on the loading state

The web wizard polls the daemon every 500 ms and shows the last output line. If
there is no output for 15 seconds, it says the command may be waiting. After 5
minutes it stops the command and shows an error. Click **Cancel** to stop it
sooner. The console log has **Copy** and **Download** buttons.

If the daemon restarts during a migration, the wizard reports that the job was
lost. Run the migration again; apps that already started are skipped.

### The web UI is not listening

```sh
fe web
fe set web:enabled true
fe set web:port 9615
```

`fe web` starts the daemon and prints the URL and token. If the port is in use,
change `web:port` and restart the daemon. The CLI wizard falls back to the CLI
when the web UI does not answer.

### PM2 is still running

If takeover fails before `pm2 kill`, setup does not import the dump, because
that would start a second copy on the same ports. Stop PM2 first:

```sh
pm2 kill
fe import
```

### Docker is installed but not running

Start Docker or Podman, then rescan:

```sh
fe setup --status
```

The wizard shows the engine path and whether it answers `info`. A stopped
engine is not offered for import.

### Docker socket permission denied

Run Ferrite as the user that owns `/var/run/docker.sock`, or add that user to
the `docker` group and start a new login session. `fe setup --status` prints a
warning when the socket belongs to another user.

### Setup asks again

`fe setup --reset` removes the marker. To keep the marker but stop the first-run
question, run `fe set setup:prompt false`. `fe setup --force` runs the wizard
again by hand.

### Find the last setup log

The dashboard footer has a **Setup log** button after a run. The CLI prints the
same state with `fe setup --status`.

## Checklist

- [ ] `fe import --dry-run` or `fe import-containers --dry-run` reviewed.
- [ ] Backups of `~/.pm2` and Compose files made.
- [ ] `fe list` shows every app.
- [ ] Logs look correct with `fe logs <app>`.
- [ ] `fe save` run.
- [ ] Boot entry installed (`fe startup --install`) and the old one removed.
- [ ] PM2 and Ferrite do not both manage the same apps.
