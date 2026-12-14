<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/ferrite-logo-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="assets/ferrite-logo-light.svg">
    <img src="assets/ferrite-logo-light.svg" width="320" alt="Ferrite">
  </picture>
</p>

<p align="center">
  <strong>Production process management for any language.</strong><br>
  PM2-compatible · written in Rust · built-in dashboard
</p>

# Ferrite (`fe`)

Ferrite keeps long-running processes of any language alive, restarts them on
failure, captures and rotates logs, collects CPU/memory metrics, survives
reboots and speaks PM2's ecosystem-file format.

<p align="center">
  <a href="INSTALLATION.md">Install</a> ·
  <a href="#quick-start">Quick start</a> ·
  <a href="#documentation">Documentation</a>
</p>

| Area | Details |
| --- | --- |
| **CLI** | `fe`, plus the `fe-daemon` supervisor |
| **Containers** | `fe-runtime`; manage Docker/Podman containers, groups and Compose files as apps |
| **Home** | `~/.ferrite` (`FERRITE_HOME`, falls back to `PM2_HOME`) |
| **Runtime** | Rust 1.89+; no Node.js required for Ferrite itself |
| **Platforms** | macOS, Linux, FreeBSD and Windows 11 (no Node or Bun wrapper features) |

## Install

See [INSTALLATION.md](INSTALLATION.md) for the one-line installers, source
installs on Unix and Windows, prebuilt bundles, updates and uninstall.

## Quick start

```sh
fe setup                             # one-time: migrate PM2 or containers
fe start ./server.js                 # start and supervise
fe start ./app.py --max-memory-restart 300M
fe list                              # status table
fe logs api                          # stream logs
fe describe api                      # everything about an app
fe monit                             # interactive dashboard
fe web                               # print the dashboard URL + token
fe stop api
fe kill                              # stop everything and exit the daemon
```

Any target that PM2 accepts works here: an id (`fe restart 3`), a name
(`fe restart api`), several at once (`fe restart 0 1 api`), a namespace, `all`,
or an ecosystem file (`fe restart ecosystem.config.json`).

## Documentation

The same pages are published at <https://horizoncode.github.io/ferrite/>.

- [Installation](INSTALLATION.md)
- [All features](docs/features.md)
- [Command reference](docs/commands.md)
- [Ecosystem files](docs/ecosystem.md)
- [Containers](docs/containers.md)
- [Modules](docs/modules.md)
- [Migrating from PM2 and Docker](docs/migration.md)
- [JavaScript and Python clients](docs/clients.md)
- [Architecture](docs/architecture.md)
- [IPC protocol](docs/ipc.md)
- [Deploy workflow](docs/deploy.md)
- [PM2 compatibility](COMPATIBILITY.md)
- [Packaging and release bundles](packaging/README.md)

## Development

```sh
cargo build --workspace
cargo test --workspace        # unit + end-to-end acceptance tests
cargo clippy --workspace --all-targets -- -D warnings
```

The dashboard lives in `web/`; see [web/README.md](web/README.md).

## License

MIT. This is an independent reimplementation: no PM2 source code was copied.
