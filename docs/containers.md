# Containers

`fe` can manage containers as apps, and it can run a Compose file directly. In
both cases Ferrite starts the engine in the foreground, so logs, exit codes,
restart policy, metrics and stop ordering behave like any other app.

## Container apps

```sh
fe start --image redis:7-alpine --name cache --port 6379:6379
fe start --image ghcr.io/acme/api:1.4 -n api \
  --port 3000:3000 --volume api-data:/data --pull always
fe list
fe logs api
fe stop api
```

| Flag | Meaning |
| --- | --- |
| `--image IMAGE` | Image to run. Required. |
| `--engine NAME` | `docker`, `podman` or `nerdctl`. Detected when omitted. |
| `--port HOST:CONTAINER` | Publish a port. Repeatable. |
| `--volume SRC:DST` | Mount a volume or bind path. Repeatable. |
| `--network NAME` | Container network. |
| `--pull POLICY` | `always`, `missing` or `never`. |
| `--container-name NAME` | Container name. Defaults to `fe-<id>-<app>`. |
| `--container-workdir DIR` | Working directory inside the container. |
| `--container-healthcheck CMD` | Health command the engine runs inside the container. |
| `--container-health-interval DUR` | Interval for that check (`30s`, `1m`). |
| `--container-memory LIMIT` | Memory limit (`512m`, `1g`), passed as `--memory`. |
| `--container-cpus N` | CPU limit (`1.5`), passed as `--cpus`. |

The same keys work in the `containers` array of an ecosystem file
(`healthcheck`, `health_interval`, `memory`, `cpus`). The engine enforces them:
Docker, Podman and nerdctl accept all four flags. `fe import-containers` copies
the limits and the health check of the source container.

Arguments after `--` become the container command:

```sh
fe start --image alpine:3.20 --name tick -- sh -c 'while :; do date; sleep 5; done'
```

## Groups

One app can own several containers. Use an ecosystem file with a `containers`
array. `depends_on` sets the start order; Ferrite starts dependencies first and
stops dependents first.

```json
{
  "apps": [
    {
      "name": "immich",
      "containers": [
        {
          "name": "server",
          "image": "ghcr.io/immich-app/immich-server:v1.119.0",
          "depends_on": ["valkey"],
          "ports": ["2283:2283"],
          "volumes": ["immich-uploads:/usr/src/app/upload"],
          "env": { "DB_HOSTNAME": "database" }
        },
        {
          "name": "machine-learning",
          "image": "ghcr.io/immich-app/immich-machine-learning:v1.119.0",
          "volumes": ["immich-model-cache:/cache"]
        },
        {
          "name": "valkey",
          "image": "docker.io/valkey/valkey:9"
        }
      ],
      "env": { "TZ": "UTC" }
    }
  ]
}
```

```sh
fe start ecosystem.config.json   # one app named immich
fe list                          # one row, "group of 3"
fe describe immich               # lists every member
fe logs immich                   # lines are prefixed with the member name
fe stop immich                   # reverse order, then every container is removed
```

Behaviour:

- **One id, one status.** The group appears once in `fe list` and in the
  dashboard. Its status is online when all members run, and shows `pulling`,
  `building` or `launching` while the engine prepares them.
- **Start order.** Members start after the members named in `depends_on`.
  Unknown names and cycles fail `fe start`.
- **Stop order.** Members stop one at a time, in reverse start order. Each gets
  `SIGINT`, then `SIGKILL` after `kill_timeout`, then the container is removed.
- **Failure.** If one member exits on its own, the whole group is stopped and
  restarted, so the containers stay in step. The group counts as one restart.
- **Metrics and memory.** CPU and memory are summed over the members, and
  `max_memory_restart` compares the total.
- **Logs.** Each line gets the member name (`server | ...`) in the log files and
  in `fe logs`.
- **Input.** `fe send` writes to the first member. `fe sendSignal` signals all
  members.
- **Names.** A member with `name` uses that name for its container. Without a
  name, the container is `fe-<id>-<image name>`. Set `name` when two members use
  the same image.

## Compose files

Ferrite runs a Compose file as it is. There is nothing to convert:

```sh
fe start docker-compose.yml          # name comes from the project or directory
fe start ./immich/compose.yaml
fe start                             # in a directory that holds a compose file
fe list
fe stop immich
```

Ecosystem entry, when you want Ferrite's restart keys or a fixed name:

```json
{
  "apps": [
    {
      "name": "immich",
      "compose": {
        "file": "./docker-compose.yml",
        "project": "immich",
        "profiles": ["gpu"],
        "services": [],
        "down_args": ["--volumes"]
      },
      "autorestart": true,
      "restart_delay": 2000
    }
  ]
}
```

| Key | Meaning |
| --- | --- |
| `file` | Compose file. When empty, a known file name is searched in `cwd`. |
| `project` | `--project-name`. Compose picks the name when omitted. |
| `engine` | Engine binary. Auto-detected when omitted. |
| `profiles` | `--profile` values to enable. |
| `services` | Start only these services. Empty means all. |
| `down_args` | Extra `compose down` flags; `--volumes` also removes named volumes. |

Behaviour:

- Ferrite runs `<engine> compose -f <file> up --remove-orphans` in the
  foreground. Compose handles depends_on, healthchecks, networks and volumes.
- `fe stop` sends `SIGINT` to Compose, then runs `compose down --remove-orphans`.
  Named volumes are kept unless `down_args` has `--volumes`.
- Logs come from Compose, prefixed with service names, and go to the app log,
  `fe logs` and the dashboard.
- CPU and memory are summed over the project's containers via `compose ps -q`
  and `stats`.
- `fe restart` stops the project and starts it again.
- The Compose file is used from its own directory, so `env_file`, bind mounts
  and build contexts keep working.
- `fe save` stores the Compose spec, and `fe resurrect` starts the project
  again after a daemon restart.

## Status

Container and Compose apps show the engine's startup work in `fe list`,
`fe monit` and the dashboard:

| Status | Meaning |
| --- | --- |
| `pulling` | The engine downloads an image. |
| `building` | Compose builds an image for a service. |
| `launching` | The engine creates or starts the containers. |
| `online` | Every container of the app is running. |

Ferrite reads the engine output for these phases, and checks the containers
with `<engine> inspect` (or `compose ps -q`) until they run. The app becomes
`online` only when all its containers run, so a Compose build no longer looks
like a running app.

## Cleanup

`fe stop` removes the app's containers. If a container survives a crash or a
killed daemon, remove it from the engine with:

```sh
fe delete immich --containers
fe delete immich -v          # also remove the app's volumes
```

For a container app or group this removes every member container by name. For a
Compose app it runs `compose down --remove-orphans`. `-v` also removes the named
volumes of the app and runs `compose down --volumes`. Bind mounts are never
removed.

## Import existing containers

`fe import-containers` reads the running containers of one engine and registers
them as apps. `--all` also reads containers that are stopped. It uses the
engine's own metadata, so a single container needs no Compose file.

```sh
fe import-containers --dry-run          # show the plan
fe import-containers                    # docker, podman or nerdctl
fe import-containers --engine podman    # pick one engine
fe import-containers --all              # include stopped containers
```

- A Compose project becomes a Compose app when its config file can be read
  from the project labels. Then `<engine> compose up` adopts the running
  containers, with no stop in between.
- A project without a readable file becomes a container group. Other
  containers become container apps.
- Image, command, published ports, mounts, network, working directory, user
  and environment are copied. The source container is stopped and removed just
  before Ferrite starts its copy, so the name stays the same.
- Before it removes a container, Ferrite writes the new app definitions to
  `$FERRITE_HOME/import-containers-<timestamp>.json`. If a start fails, load
  that file with `fe start`.
- Containers labelled `ferrite.*` and Compose one-off containers are skipped.
  A name that Ferrite already manages is skipped unless `--force`, which
  deletes the old app and its containers first.
- Duplicate names get a suffix (`web`, `web-2`).

The first interactive command on a new install also offers this import in
`fe setup`, in the CLI or in the web UI.

See [migration.md](migration.md) for a full PM2 and container migration
checklist.

## Engine and requirements

- `containers[].engine` or `compose.engine` wins. Otherwise Ferrite uses the
  first of `docker`, `podman`, `nerdctl` found on `PATH`. A missing engine fails
  `fe start`.
- Containers carry the labels `ferrite.managed=true`, `ferrite.id`,
  `ferrite.name` and `ferrite.member`. Compose containers carry Compose's own
  project labels.
- The daemon user must reach the engine socket: the `docker` group for Docker,
  or a rootless Podman socket for the same user.
- On SELinux hosts, add `:z` or `:Z` to bind mounts in `volumes`.

## Limits

- One container per app unless you use `containers` or `compose`.
- Container and Compose apps run **one instance**. `instances` and `exec_mode`
  are ignored, with a warning.
- `watch` is not supported and is turned off with a warning.
- Ferrite does not build images. Compose `build:` sections run through
  `docker compose up`, which builds them with Compose's own rules.
- Container data must live in a named volume or a bind mount. Ferrite removes
  the container on stop, so files written elsewhere are lost.
- `fe send` does not reach Compose services, because Compose does not forward
  stdin to them.

## Running Ferrite in a container

`fe-runtime` is the foreground entry point for running Ferrite inside a
container. It streams all app logs to stdout/stderr, forwards `SIGTERM` and
`SIGINT`, reaps orphans when it is PID 1 and exits `0` once the apps stop:

```sh
fe-runtime ecosystem.config.json --auto-exit
```

A `Dockerfile` example is in the repository root.
