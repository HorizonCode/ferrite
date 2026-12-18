# Ecosystem files

Ferrite reads PM2-style ecosystem files. Supported formats and search order in
the current directory:

1. `ecosystem.config.js`, `.cjs`, `.json`, `.yaml`, `.yml`, `.toml`
2. `ferrite.config.*`
3. `pm2.config.*`
4. `process.json`

`.js`/`.cjs` files are evaluated with Node (`require()`), so Node must be
installed for those; JSON, YAML and TOML files need no runtime. Any file path
can be passed explicitly.

## Schema

```js
module.exports = {
  apps: [{
    name: 'api',
    script: './server.js',
    args: '--port 3000',
    cwd: './services/api',
    interpreter: 'node',
    interpreter_args: '--max-old-space-size=512',
    exec_mode: 'cluster',        // fork | cluster
    instances: 'max',            // number | max | 0 | negative
    namespace: 'production',

    autorestart: true,
    max_restarts: 16,
    min_uptime: '2s',
    restart_delay: 1000,
    exp_backoff_restart_delay: 100,
    stop_exit_codes: [0],
    max_memory_restart: '300M',
    cron_restart: '0 0 * * *',
    kill_timeout: 1600,
    treekill: true,

    modules: [
      { name: 'watchdog', script: './modules/watchdog.js', enabled: true },
    ],

    wait_ready: true,
    listen_timeout: 5000,
    shutdown_with_message: false,
    pre_start_tasks: [
      { name: 'build', commands: ['bun install', 'bun run build'] },
    ],
    post_tasks: [{ name: 'health', commands: ['curl -fsS localhost:3000/health'] }],
    cron_tasks: [{ name: 'backup', schedule: '0 3 * * *', commands: ['bun run backup'] }],

    watch: ['src', 'config'],
    ignore_watch: ['node_modules', 'logs'],
    watch_delay: 1000,
    ext: ['js', 'json'],

    out_file: './logs/api.out',
    error_file: './logs/api.err',
    merge_logs: true,
    log_date_format: 'YYYY-MM-DD HH:mm:ss Z',
    time: false,
    log_type: 'json',

    env: { NODE_ENV: 'development', PORT: 3000 },
    env_production: { NODE_ENV: 'production', PORT: 8080 },
    instance_var: 'NODE_APP_INSTANCE',
    increment_var: 'PORT',
    filter_env: ['SECRET_*'],

    automation: true,
    vizion: true,
  }],

  deploy: {
    production: {
      user: 'deploy',
      host: ['1.2.3.4'],
      ref: 'origin/main',
      repo: 'git@github.com:org/repo.git',
      path: '/var/www/app',
      'pre-deploy-local': '',
      'post-deploy': 'npm ci && fe reload ecosystem.config.js --env production',
      'pre-setup': '',
    },
  },
};
```

Every key is also accepted as a CLI flag (`--max-memory-restart 300M`,
`--exec-mode cluster`, `--watch`, `--ext js,png`, `--filter-env SECRET_*`,
`--log-type json`, `--disable-logs`, `--no-autostart`, ...). Unknown keys are preserved in the dump
and reported as warnings instead of being ignored silently.

## Pre-start tasks

`pre_start_tasks` runs shell tasks in `cwd` before every start, restart and
automatic restart. Use it to build assets before the app opens:

```sh
fe start server.js --pre-start-task "bun install" --pre-start-task "bun run build"
```

Each task has an optional `name` and one or more commands:

```js
pre_start_tasks: [
  { name: 'build', commands: ['bun install', 'bun run build'] },
  'bun run lint',
],
```

- `name` shows in the process status while the task runs (`fe list`, `fe
  describe` and the web dashboard).
- `commands` run in order; `command` holds one command line.
- A plain string is one unnamed task with one command.
- Tasks run through `sh -c` (`cmd /C` on Windows) with the app environment.
  Output goes to the app's error log.
- A command that fails or takes longer than 15 minutes stops the start and
  leaves the app in `errored`; the app does not run.
- `pre_start` and `preStart` are accepted as older names of the key.

## Post-start tasks

`post_tasks` (also `post_start_tasks`) runs after the app starts, in the
background, so a slow task does not delay a stop or restart. A task that fails
does not stop the app; the error goes to the error log. Only one batch runs at
a time: a batch that starts while the previous one still runs is skipped, with
a line in the error log.

```js
post_tasks: [{ name: 'health', commands: ['curl -fsS localhost:3000/health'] }],
```

## Cron tasks

`cron_tasks` runs on a five-field cron schedule in local time while the app is
running. A stopped app runs none. Every cron task needs a `schedule`:

```js
cron_tasks: [{ name: 'backup', schedule: '0 3 * * *', commands: ['bun run backup'] }],
```

Cron tasks take the same `name` and `commands` shape as pre-start tasks. They
run in the background, so a long task does not delay a stop or restart. Only
one run of a task runs at a time: if the next run is due while the previous one
still runs, Ferrite skips it and writes a `cron task ... is still running; this
run is skipped` line to the error log.

`log_date_format` accepts the PM2 tokens (`YYYY`, `YY`, `MM`, `DD`, `HH`,
`mm`, `ss`, `SSS`, `Z`, `ZZ`) and `strftime` directives such as `%Y-%m-%d`.
The PM2 tokens are translated, so existing ecosystem files keep working.

## Selecting apps and environments

```sh
fe start ecosystem.config.js --only api,worker
fe start ecosystem.config.js --env production
fe restart ecosystem.config.js
fe stop ecosystem.config.js
fe delete ecosystem.config.js
```

- `--only` filters the `apps` array by name.
- `--env <name>` merges the matching `env_<name>` block over `env`. With no
  `--env`, `NODE_ENV` from `env` is used as-is.
- `restart` on an ecosystem file restarts the apps that are already managed and
  starts the ones that are not.
- `deploy` reads the `deploy` block; see [deploy.md](deploy.md).

## Environment injection

Managed apps receive the daemon's environment plus, in this order:

1. `env` from the ecosystem entry (or `--env` flags passed to `start`),
2. the selected `env_<name>` block,
3. Ferrite variables: `FERRITE_HOME`, `FERRITE_ID`, `FERRITE_NAME`,
   `FERRITE_INSTANCE_ID`,
4. PM2-compatible aliases: `PM2_HOME`, `pm_id`, `name`, `PM2_USAGE`,
   `NODE_APP_INSTANCE` (plus the name configured by `instance_var`),
5. `increment_var`: the variable's numeric base plus the instance index,
6. `filter_env` removals (`SECRET_*` strips matching prefixes).

## Container apps

An entry with a `containers` array runs containers instead of a script. The
`script` key is not needed. One element is a container app; several elements
form a group that starts, stops, restarts and reports as one app:

```json
{
  "apps": [{
    "name": "immich",
    "containers": [
      { "name": "server", "image": "ghcr.io/immich-app/immich-server:v1.119.0",
        "depends_on": ["valkey"], "ports": ["2283:2283"] },
      { "name": "machine-learning",
        "image": "ghcr.io/immich-app/immich-machine-learning:v1.119.0" },
      { "name": "valkey", "image": "docker.io/valkey/valkey:9" }
    ],
    "env": { "TZ": "UTC" },
    "max_memory_restart": "2G"
  }]
}
```

`containers[].engine` selects `docker`, `podman` or `nerdctl`; otherwise Ferrite
uses the first one on `PATH`. `command` replaces the image CMD, `extra_args`
passes raw `run` flags, and `depends_on` sets the start order. A single
`container` object is still accepted for one container.

## Compose files

An entry with a `compose` object runs a Compose project. The file is passed to
the engine unchanged:

```json
{
  "apps": [{
    "name": "immich",
    "compose": {
      "file": "./docker-compose.yml",
      "project": "immich",
      "profiles": ["gpu"],
      "down_args": ["--volumes"]
    }
  }]
}
```

Passing a Compose file to `fe start` works without an ecosystem entry:
`fe start docker-compose.yml`. Container and Compose apps run one instance and
do not support `watch`; both are reported as warnings and ignored. See
[containers.md](containers.md).

## Validation

`fe start` validates the file before starting anything and reports the file and
entry number for schema errors (missing `script`, unknown types, invalid
durations). Invalid cron expressions and memory sizes are rejected up front.
