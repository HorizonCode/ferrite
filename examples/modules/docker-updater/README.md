# Docker updater module

An example [Ferrite module](../../../docs/modules.md). It checks Docker Compose
stacks on a timer. When `compose pull` downloads a newer image for a watched
service, the module:

1. pulls the images of the watched services (`<engine> compose pull --quiet`),
2. compares the local image ID of every service before and after the pull,
3. recreates the stack when an ID changed: `fe restart <app>` for an app that
   Ferrite manages, or `<engine> compose up -d --remove-orphans` for a stack
   that Ferrite does not manage.

Nothing runs when the registry has the same image as the local one.

## Files

| File | Use |
| --- | --- |
| `index.js` | The module |
| `package.json` | Name, version and entry point |
| `docker-updater.example.json` | A sample configuration |

## Immich example

Immich ships a `docker-compose.yml` with the services `immich-server`,
`immich-machine-learning`, `database`, `redis` and others. Start it with
Ferrite, and note the app name from `fe list`:

```sh
fe start /srv/immich/docker-compose.yml
fe list
```

A Compose app takes no modules, so the updater runs as its own module app. It
calls `fe restart immich`, and Ferrite recreates the containers from the new
image.

```json
{
  "interval": 3600,
  "engine": "docker",
  "fe": "fe",
  "stacks": [
    {
      "name": "immich",
      "app": "immich",
      "dir": "/srv/immich",
      "file": "docker-compose.yml",
      "services": ["immich-server", "immich-machine-learning"]
    }
  ]
}
```

Every hour the module pulls those two services. When Immich publishes a new
`:release` image, the next pull changes the local image ID, and the module runs
`fe restart immich`. Ferrite stops the project, starts it again, and
`docker compose up` uses the image that is now on the disk.

The database and `redis` stay as they are, because they are not in `services`.

## Configure

Copy the sample to `docker-updater.json`, then edit the stacks:

```sh
cp docker-updater.example.json docker-updater.json
```

| Key | Default | Meaning |
| --- | --- | --- |
| `interval` | `3600` | Seconds between checks |
| `engine` | `docker` | Engine command: `docker`, `podman`, `nerdctl` or a full path |
| `fe` | `fe` | The Ferrite command used for the restart |
| `stacks[].name` | project or directory name | Name in the log |
| `stacks[].dir` | — | Directory of the compose file. Required |
| `stacks[].file` | detected | Compose file, relative to `dir` or absolute |
| `stacks[].project` | detected | `--project-name` |
| `stacks[].app` | — | Ferrite app to restart. Empty means `compose up -d` |
| `stacks[].services` | every service | Services to watch and pull |

`dir` is read relative to the configuration file, so the module works whatever
its working directory is. The module finds the configuration in this order:
`DOCKER_UPDATER_CONFIG`, then `docker-updater.json` next to `index.js`, then
`docker-updater.json` in the working directory.

## Install the module

Keep the configuration outside the module directory, so a new install does not
lose it:

```sh
export DOCKER_UPDATER_CONFIG=/etc/ferrite/docker-updater.json
fe install ./examples/modules/docker-updater
```

A module gets its environment from the daemon, so start the daemon with the same
variable, or start the module from an ecosystem file that sets `env`:

```js
module.exports = {
  apps: [{
    name: 'docker-updater',
    script: '/opt/ferrite/examples/modules/docker-updater/index.js',
    module: true,
    env: { DOCKER_UPDATER_CONFIG: '/etc/ferrite/docker-updater.json' },
  }],
};
```

Check the work of the module with `fe logs docker-updater`.

## Test it

One pass, then exit:

```sh
DOCKER_UPDATER_CONFIG=./docker-updater.json node index.js --once
```

The log shows `up to date`, or the services with a new image and what the module
did after that.

## Limits

- The module reads the image reference from the compose file. A changed tag in
  the file is a first pull of that reference, not an update, so the module does
  not recreate the stack by itself. Restart the app once after such an edit.
- A stack that is not running is not started. The new image is used with the
  next start.
- A Ferrite app that is not `online` is not restarted. This keeps a stopped app
  stopped.
- There is no rollback. When a new image is broken, start the old one with the
  previous tag, or restore a backup.
- The module runs `docker compose pull` only. It never builds an image. A
  service with a `build:` section stays as it is.
- It needs Compose v2.24 or newer, because it reads the stack with
  `compose config --format json`.
- The daemon user must reach the engine socket: the `docker` group for Docker,
  or a rootless Podman socket for the same user.
- The pull checks the registry every `interval` seconds. A short interval costs
  little bandwidth, because only a changed layer is downloaded.
