# Git updater module

An example [Ferrite module](../../../docs/modules.md). It checks git checkouts
on a timer. When the upstream branch has a new commit, the module:

1. pulls the commit (`git pull --ff-only`),
2. installs dependencies when a manifest or lock file changed,
3. runs the build when the app has one,
4. restarts the app with `fe restart <app>`.

The module skips a checkout that has local changes, and a failed install or
build stops the update before the restart.

## Files

| File | Use |
| --- | --- |
| `index.js` | The module |
| `package.json` | Name, version and entry point |
| `git-updater.example.json` | A sample configuration |

## Configure

Copy the sample to `git-updater.json`, then edit the apps:

```sh
cp git-updater.example.json git-updater.json
```

```json
{
  "interval": 300,
  "fe": "fe",
  "apps": [
    { "app": "api", "path": "/srv/api", "install": "", "build": "" }
  ]
}
```

| Key | Default | Meaning |
| --- | --- | --- |
| `interval` | `300` | Seconds between checks |
| `fe` | `fe` | The Ferrite command used for the restart |
| `apps[].app` | directory name | The Ferrite app name to restart |
| `apps[].path` | — | The git checkout to check. Required |
| `apps[].install` | detected | Install command. `""` detects it, `"off"` skips it |
| `apps[].build` | detected | Build command. `""` detects it, `"off"` skips it |

`install` runs only when a manifest or lock file changed. A value in the
configuration replaces the detected command; it does not make an install run
on a change that needs none. `build` runs on every update, because any code
change can need a rebuild.

The module finds the configuration in this order: `GIT_UPDATER_CONFIG`, then
`git-updater.json` next to `index.js`, then `git-updater.json` in the working
directory.

**Dependency install.** The module runs no install when no manifest or lock file
changed. When `package.json`, a lock file or another manifest in the list
changed, it picks the command from the files in the checkout: `bun install`,
`pnpm install`, `yarn install`, or `npm ci` when `package-lock.json` exists. Set
`install` to use another command, for example `"cargo fetch"`.

**Build.** The module detects a `build` script in `package.json` and runs it
with the package manager of the checkout. Set `build` to use another command,
or to `"off"`. A build runs on every update.

## Install the module

Keep the configuration outside the module directory, so a new install does not
lose it:

```sh
export GIT_UPDATER_CONFIG=/etc/ferrite/git-updater.json
fe install ./examples/modules/git-updater
```

A module gets its environment from the daemon, so start the daemon with the same
variable, or start the module from an ecosystem file that sets `env`:

```js
module.exports = {
  apps: [{
    name: 'git-updater',
    script: '/opt/ferrite/examples/modules/git-updater/index.js',
    module: true,
    env: { GIT_UPDATER_CONFIG: '/etc/ferrite/git-updater.json' },
  }],
};
```

Check the work of the module with `fe logs git-updater`.

## Test it

One pass, then exit:

```sh
GIT_UPDATER_CONFIG=./git-updater.json node index.js --once
```

The module runs `fe restart` only. It never stops the app for long.

## Limits

- The module does not merge or rebase. A checkout that cannot fast-forward
  stays as it is, with a line in the log.
- Local changes in the checkout stop the pull. Commit or remove them.
- Private repositories need a deploy key or a credential helper for the user
  that runs the daemon. Git runs with `GIT_TERMINAL_PROMPT=0`, so it never waits
  for a password.
- The restart uses the `fe` on `PATH` of the daemon. Set the `fe` key to an
  absolute path when the daemon has a short `PATH`.
