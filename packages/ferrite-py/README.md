# ferrite-client (Python)

Python client for the Ferrite process manager. Standard library only, Python 3.9+.

```sh
pip install ./packages/ferrite-py
```

The client talks to the same Unix socket as the `fe` CLI and starts
`fe-daemon` automatically when nothing is listening. `fe-daemon` must be
installed (next to `fe` on `PATH`, or pointed to by `FERRITE_DAEMON_BIN`).

## Quick start

```python
from ferrite import Ferrite

with Ferrite() as fe:
    fe.start({"name": "api", "script": "./server.js", "instances": 2,
              "exec_mode": "cluster"})
    record = fe.wait_for("api", "online")
    print(record["pid"], record["out_log_path"])

    fe.restart("api")
    fe.scale("api", "+2")
    fe.stop("api")
```

The home directory is taken from `FERRITE_HOME`, then `PM2_HOME`, then
`~/.ferrite`; pass `Ferrite(home="/srv/.ferrite")` to override it.

## Logs and events

`subscribe()` opens `pub.sock` and yields events in a background thread:

```python
stream = fe.subscribe(names=["api"])
try:
    for event in stream:
        if event["channel"] == "log_out":
            print(event["name"], event["line"])
        elif event["channel"] == "process" and event["event"] == "error":
            break
finally:
    stream.close()
```

`fe.logs("api")` is the log-only shortcut. Subscription filters map to the
protocol flags: `process`, `out`, `err`, `msg` (all default to true).

| Method | RPC |
| --- | --- |
| `ping()`, `info()` | `ping`, `info` |
| `list(include_modules=False)` | `list` |
| `describe(targets)` | `describe` |
| `start(app, env=None, only=None, force=False)` | `start` |
| `start([a, b])` | `start` with several apps |
| `stop`, `restart`, `reload`, `delete`, `reset` | matching command |
| `scale(name, n)` | `scale` |
| `save()`, `resurrect(force=False)` | `save`, `resurrect` |
| `flush(targets=None)`, `reload_logs()` | `flush`, `reload_logs` |
| `send_signal(sig, targets)` | `send_signal` |
| `send(target, line)` | `send` |
| `trigger(target, action, params=None)` | `trigger` (Node apps) |
| `env(targets)` | `env` |
| `kill()` | `kill` (stops apps and the daemon) |

Targets accept an id, a name, a namespace, `"all"`, or a sequence of those.

## Errors

All failures raise `FerriteError` (subclass of `RuntimeError`) with the
daemon's message and a `warnings` list. Connection problems raise
`FerriteConnectionError`; a missing `fe-daemon` raises `FerriteDaemonError`.

## Notes

- Unix only: the daemon does not expose its RPC socket on Windows.
- The SDK needs a Ferrite home shorter than ~90 characters so the Unix socket
  path stays within the platform limit.
- `start()` takes the wire-format keys used by the CLI and ecosystem files
  (`script`, `exec_mode`, `max_memory_restart`, `env`, ...); see
  [docs/ecosystem.md](../../docs/ecosystem.md).
- `trigger()` returns the app's parsed JSON reply when it sends one.

## Tests

```sh
cd packages/ferrite-py
python3 -m unittest discover -s tests -v
```

The tests spawn the real daemon from `target/debug/` (build it first with
`cargo build --workspace`), use a temporary home, and clean up after
themselves.
