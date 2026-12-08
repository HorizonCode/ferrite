# ferrite-client (JavaScript / TypeScript)

Node.js client for the Ferrite process manager. Zero runtime dependencies,
against the same Unix socket as the `fe` CLI. `fe-daemon` must be installed
next to `fe` on `PATH`, or pointed at with `FERRITE_DAEMON_BIN`.

## Install

```sh
cd packages/ferrite-js
npm install
npm run build
```

`npm install` runs the `prepare` script, which compiles the TypeScript sources
into `dist/`. The package ships `dist/` plus `dist/index.d.ts`.

## Quick start

```ts
import { Ferrite } from "ferrite-client";

const fe = new Ferrite(); // FERRITE_HOME, PM2_HOME or ~/.ferrite
await fe.start({
  name: "api",
  script: "./server.js",
  instances: 2,
  exec_mode: "cluster",
  max_memory_restart: "300M",
});

const record = await fe.waitFor("api");
console.log(record.pid, record.out_log_path);

await fe.restart("api");
await fe.scale("api", "+2");
await fe.stop("api");
fe.close();
```

The daemon starts automatically the first time a request is made. Pass
`new Ferrite({ home, daemonPath, timeout, autostart })` to override the home,
the binary, the request timeout (ms) or auto-starting.

## Logs and events

```ts
const stream = await fe.logs("api", (event) => {
  console.log(event.channel, event.line);
});
// later
stream.close();
```

Or subscribe to everything and use the async iterator:

```ts
const stream = await fe.subscribe({ names: ["api"] });
for await (const event of stream) {
  if (event.channel === "process" && event.event === "online") break;
}
stream.close();
```

`EventStream` is an `EventEmitter` too: `"event"`, `"process"`, `"log_out"`,
`"log_err"`, `"msg"`, `"daemon"`, `"log"` and `"close"`.

## API

| Method | RPC |
| --- | --- |
| `ping()`, `info()` | `ping`, `info` |
| `list({ includeModules })` | `list` |
| `describe(targets)` | `describe` |
| `start(app, { env, only, force })` | `start` |
| `start([a, b])` | `start` with several apps |
| `stop`, `restart(targets, { updateEnv })`, `reload(targets, { graceful })`, `delete`, `reset` | matching command |
| `scale(name, n)` | `scale` |
| `save()`, `resurrect({ force })` | `save`, `resurrect` |
| `flush(targets?)`, `reloadLogs()` | `flush`, `reload_logs` |
| `sendSignal(sig, targets)` | `send_signal` |
| `send(target, line)` | `send` |
| `trigger(target, action, params)` | `trigger` (Node apps) |
| `env(targets)` | `env` |
| `waitFor(name, status, { timeout, interval })` | polls `list` |
| `subscribe(options)`, `logs(targets)` | `pub.sock` |
| `kill()` | `kill` (stops apps and the daemon) |
| `request(command)` | raw protocol access |

Targets accept an id, a name, a namespace, `"all"`, or an array of those.

Start options use the protocol/ecosystem names (`script`, `exec_mode`,
`max_memory_restart`, `env`, ...). Unknown keys are returned in `warnings` by
`request()`; the typed helpers return records directly.

## Errors

Every failure throws `FerriteError` (or a subclass: `FerriteConnectionError`,
`FerriteDaemonError`, `FerritePathError`, `FerriteProtocolError`). The message
is the daemon's error text; `error.warnings` carries daemon warnings.

## Notes

- Unix only, like the daemon. Windows throws `FerriteDaemonError` on connect.
- The home path must stay under ~90 characters so the Unix socket fits.
- `test/` covers lifecycle, logs, events, triggers and failure paths against a
  real daemon: `npm test` (builds first, then runs `node --test`).
