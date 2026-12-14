# Modules

A module is an app with the module mark. The daemon starts it, watches it and
restarts it like any other app. Two things differ: `fe list` hides a module, and
`fe install` puts its files under the Ferrite home directory.

Modules do background work. Examples: clean old logs, poll an API, send metrics
to a remote server, or keep a gateway process alive.

Ferrite gives a module no special API. A module is a plain process, so you can
write it in Node, Bun, Python or any other interpreter.

## Install a module

```sh
fe install <spec>
```

`<spec>` is one of these:

| Spec | Example | Needs npm |
| --- | --- | --- |
| npm package | `fe install pm2-logrotate` | yes |
| npm spec | `fe install my-module@1.2.3` | yes |
| git URL | `fe install github:org/module` | yes |
| local directory | `fe install ./my-module` | no |
| built-in name | `fe install ferrite-logrotate` | no |

`fe install` runs these steps:

1. It makes a work directory under `$FERRITE_HOME/modules/`, named after the
   spec. Every character that is not a letter, digit, `.`, `_` or `-` becomes
   `-`, so `./watchdog` gives `modules/.-watchdog/`.
2. For a local directory, it copies the directory to `.../module/`. It skips
   `node_modules` and `.git`.
3. For an npm spec, it writes a small `package.json` into the work directory and
   runs `npm install --no-audit --no-fund <spec>` there.
4. It reads `name` and `main` from the package's `package.json`. `main` defaults
   to `index.js`.
5. It starts the entry file as an app with the module mark. The app name is the
   package `name`, or the value of `--name`.

```sh
fe install ./my-module
fe install github:org/module --name watchdog
```

A local copy is a snapshot. After you change the source, run `fe install`
again, or restart the module with `fe restart <name>` if you edit the copied
files.

### Built-in names

- `ferrite-logrotate` turns on the built-in log rotation. No process starts.
  Settings: `ferrite-logrotate:max_size`, `retain`, `compress`,
  `workerInterval`.
- `ferrite-auto-pull` is not implemented. Use `fe start ... --watch`, or a cron
  job that runs `fe reload <app>`.

## See and manage modules

`fe list` hides modules. Add `--modules` to show them:

```sh
fe list --modules
```

`fe jlist`, `fe describe <name>`, `fe monit` and `fe ports` include modules. A
module has `module: true` in the JSON record.

Commands that take a process name work on a module:

```sh
fe restart watchdog
fe stop watchdog
fe delete watchdog
fe logs watchdog
```

- `fe save` writes modules to the dump file, and `fe resurrect` starts them
  again after a reboot.
- `fe uninstall <name>` stops the module, removes it from the process list and
  deletes its work directory. The command reads the working directory of the
  module first, so `fe install ./watchdog` also removes `modules/.-watchdog/`.
  For `ferrite-logrotate` it turns log rotation off and keeps the other apps.

## Give a module configuration

Ferrite has no module settings store. Use the environment:

- A module receives the daemon's environment, plus `FERRITE_HOME`, `FERRITE_ID`,
  `FERRITE_NAME`, `FERRITE_INSTANCE_ID`, `PM2_HOME`, `pm_id` and `name`.
- The template also reads `FERRITE_MODULE_CONFIG` as JSON. Ferrite does not set
  this variable; it is there for a value you pass yourself.

To set your own keys, start the module from an ecosystem file instead of
`fe install`:

```js
module.exports = {
  apps: [{
    name: 'watchdog',
    script: './index.js',
    cwd: '/srv/modules/watchdog',
    module: true,
    env: { WATCHDOG_URL: 'https://example.com/health', INTERVAL_MS: 30000 },
  }],
};
```

`fe start ecosystem.config.js` starts it with the module mark, so `fe list`
still hides it and the other behaviour is the same.

## Write a module

Make the files with the scaffold:

```sh
fe module:generate watchdog
cd watchdog
```

The command writes this `package.json` and an `index.js`:

```json
{
  "name": "watchdog",
  "version": "0.1.0",
  "private": true,
  "main": "index.js"
}
```

The entry file must do three things:

1. Read its configuration from the environment.
2. Keep running. A timer, an interval or a server keeps the process alive.
3. Write progress to `stdout` and errors to `stderr`. Ferrite captures both in
   the app logs, and log rotation applies.

A module that exits is restarted by the daemon, because `autorestart` defaults
to `true`. If you want a one-off task, set `autorestart: false` in an ecosystem
entry.

```js
// index.js
const url = process.env.WATCHDOG_URL || 'http://127.0.0.1:3000/health';
const every = Number(process.env.INTERVAL_MS || 30000);

async function check() {
  try {
    const response = await fetch(url);
    if (!response.ok) console.error(`watchdog: ${url} answered ${response.status}`);
  } catch (error) {
    console.error(`watchdog: ${url} failed: ${error.message}`);
  }
}

check();
setInterval(check, every);
```

There is no `pmx` or `axm` API. A PM2 module that imports `pmx` does not run
under Ferrite without a change. Rewrite it to use the environment and the
standard output streams.

### Test it before you install it

```sh
node index.js
```

Then install the directory and check the logs:

```sh
fe install ./watchdog
fe list --modules
fe logs watchdog
```

## Publish a module

`fe publish` runs `npm publish` in the current directory, and `fe package` runs
`npm pack`. Both use the `npm` on `PATH`. Keep `"private": true` until you
really want to publish; remove it first, or npm refuses the publish.

After a publish, users install the module with `fe install <package name>`.

## Files and limits

| Path | Content |
| --- | --- |
| `$FERRITE_HOME/modules/<spec>/` | Work directory of one install |
| `$FERRITE_HOME/modules/<spec>/module/` | Copy of a local directory |
| `$FERRITE_HOME/modules/<spec>/node_modules/<package>/` | npm install result |
| `$FERRITE_HOME/logs/<name>-out.log` | Module output |
| `$FERRITE_HOME/logs/<name>-error.log` | Module errors |

- `$FERRITE_HOME` defaults to `~/.ferrite`.
- `fe uninstall <name>` removes the work directory of the module, whatever its
  name. It removes nothing when the module runs from a `cwd` outside
  `$FERRITE_HOME/modules`, as an ecosystem entry can do.
- A module runs with your user and has no sandbox. Install modules you trust.
- `fe import` reports PM2 modules and skips them. Start them here with
  `fe install` after you check they work without `pmx`.

See [Commands](commands.md) for every flag, and [Ecosystem files](ecosystem.md)
for the app keys.
