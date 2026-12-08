# Client SDKs

Ferrite ships two zero-dependency clients for the daemon's Unix-socket
protocol:

| Language | Package | Source | Tests |
| --- | --- | --- | --- |
| TypeScript / JavaScript (Node ≥ 18) | `ferrite-client` | [`packages/ferrite-js`](../packages/ferrite-js) | `npm test` |
| Python ≥ 3.9 | `ferrite` | [`packages/ferrite-py`](../packages/ferrite-py) | `python3 -m unittest discover -s tests` |

Both speak exactly what `fe` speaks (`rpc.sock` + `pub.sock`, see
[ipc.md](ipc.md)), so they can drive a daemon that is already running under the
CLI, and the CLI can see processes they started.

## Shared behaviour

- **Home resolution** matches the Rust crates: explicit argument →
  `FERRITE_HOME` → `PM2_HOME` → `~/.ferrite`.
- **Daemon bootstrap** is automatic: if `rpc.sock` does not answer, the client
  spawns `fe-daemon` (explicit path, `FERRITE_DAEMON_BIN`, `FERRITE_DAEMON`,
  a sibling of `fe` on `PATH`, then `PATH`) and waits for the socket. Both
  clients expose an option to disable this and fail instead.
- **Targets** are ids, names, namespaces or `"all"`, or a list of those.
- **Errors** carry the daemon's message; warnings returned with a reply are
  surfaced by the typed helpers (restart/stop/reload/delete return them).
- **Unix only**, like the daemon. Homes longer than 90 characters are rejected
  up front instead of relying on the CLI's hashed-socket fallback.

## JavaScript / TypeScript

```sh
cd packages/ferrite-js
npm install
npm run build
```

```ts
import { Ferrite } from "ferrite-client";

const fe = new Ferrite({ home: "/srv/ferrite" });
const [api] = await fe.start({
  name: "api",
  script: "./server.js",
  instances: 4,
  exec_mode: "cluster",
});

await fe.waitFor("api");
const logs = await fe.logs("api", (e) => console.log(e.line));
await fe.scale("api", "+2");
logs.close();
fe.close();
```

`EventStream` supports `for await`, `"event"`, per-channel events and `"log"`.
Every method is listed in the package README.

## Python

```sh
cd packages/ferrite-py
python3 -m pip install -e .
```

```python
from ferrite import Ferrite

with Ferrite() as fe:
    fe.start({"name": "api", "script": "./server.py"})
    fe.wait_for("api")
    print(fe.describe("api")[0]["pid"])
    with fe.logs("api") as stream:
        for event in stream:
            print(event["line"])
            break
```

`EventStream` is iterable and also offers `next_event(timeout)`. The client is
thread-safe (`RLock` around one socket), and `Ferrite` is a context manager.

## Raw protocol

Both clients also expose the underlying connection for anything the typed
helpers do not cover:

- JS: `client.request({ type: "..." })` → `{ reply, warnings }`.
- Python: `client.request({...})` → `(reply, warnings)`.

Commands, replies and events are documented in [ipc.md](ipc.md); the field
names are the protocol's `snake_case` names.

## Running the client tests

The tests start a real daemon from `target/debug/fe-daemon` and use a temporary
`FERRITE_HOME`, so build the workspace first:

```sh
cargo build --workspace
(cd packages/ferrite-js && npm install && npm test)
(cd packages/ferrite-py && python3 -m unittest discover -s tests -v)
```

Each test suite covers lifecycle, multiple targets, error paths, log
streaming, process events, triggers, save/resurrect/kill and the
no-autostart mode.
