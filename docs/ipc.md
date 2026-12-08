# IPC and messaging

Ferrite has two independent channels: the daemon protocol (CLI ↔ daemon) and
the app protocol (managed app ↔ daemon).

## Daemon protocol

Length-prefixed JSON over `~/.ferrite/rpc.sock`:

```text
u32 big-endian length | UTF-8 JSON payload
```

Request:

```json
{"id": 1, "cmd": {"type": "stop", "targets": ["api"]}}
```

Reply:

```json
{"id": 1, "ok": true, "reply": {"type": "ok"}, "warnings": []}
```

Errors set `ok: false` and put a human-readable message in `error`. The
protocol version is reported by `{"type":"info"}`; the CLI compares major/minor
with its own build and suggests `fe update` on a mismatch.

Events are newline-delimited JSON over `~/.ferrite/pub.sock`. The client sends
one framing-length `Subscription` frame:

```json
{"ids": [], "names": ["api"], "process": true, "out": true, "err": true, "msg": true}
```

then reads:

```json
{"channel":"log_out","id":0,"name":"api","line":"listening on 3000"}
{"channel":"process","id":0,"name":"api","event":"online","pid":4242}
{"channel":"log_err","id":0,"name":"api","line":"boom"}
{"channel":"msg","id":0,"name":"api","data":{"type":"ready"}}
```

Lifecycle events are `start`, `launching`, `online`, `stopping`, `stop`,
`restart`, `exit`, `error`.

## App protocol (Node)

For Node apps Ferrite runs an embedded wrapper
(`~/.ferrite/lib/node_wrapper.js`). It has two roles:

- **fork + IPC** — when `wait_ready`, `shutdown_with_message` or a trigger is
  needed: the wrapper forks the app with a Node IPC channel.
- **cluster primary** — for `exec_mode: "cluster"`: it forks `instances`
  workers with `cluster.fork()`, so `server.listen(port)` is shared.

### App → Ferrite

Apps use the standard `process.send` API:

```js
process.send({ type: 'ready' });          // marks the app online with wait_ready
process.send({ type: 'progress', done: 3 }); // forwarded as a `msg` event
```

The wrapper forwards these to the daemon as control lines on stdout:

```text
\u001eFE:{"t":"msg","pid":4242,"data":{"type":"ready"}}
```

Lines starting with that sentinel are consumed by the daemon and never written
to the log files. Other wrapper messages: `wrapper`, `worker-exit`, `scaled`,
`reloaded`, `error`, `trigger-reply`.

### Ferrite → app

The daemon writes one JSON command per line to the wrapper's stdin:

```json
{"cmd":"shutdown"}
{"cmd":"shutdown","graceful":true}
{"cmd":"reload","graceful":false}
{"cmd":"scale","instances":4}
{"cmd":"trigger","action":"flush-cache","params":{"scope":"all"}}
{"cmd":"send","message":"hello"}
{"cmd":"broadcast","message":"hello"}
```

The `graceful` field is optional and defaults to `false`. `fe reload` sends
`graceful: false`; `fe gracefulReload` sends `graceful: true`.

- In cluster mode `shutdown` sends `{type:'shutdown'}` to every worker when
  `shutdown_with_message` is set or `graceful` is true (otherwise `SIGINT`),
  then disconnects. In fork mode the same rule applies to the single child.
- `reload` is a rolling restart: fork a replacement, wait for `listening` (or
  `listen_timeout`), stop the old worker, move to the next. With
  `graceful: false` the old worker is stopped with `SIGINT` immediately. With
  `graceful: true` it first receives `{type:'shutdown'}`; the wrapper waits for
  it to exit before moving to the next worker, and falls back to `SIGINT` if it
  has not exited within `kill_timeout` (capped at 10 seconds). The
  `shutdown_with_message` option is not required for this graceful path.
- `scale` forks or stops workers to reach the requested count.
- `trigger` sends `{type:'trigger', action, replyId, ...params}` to the app.
  The app may answer with `{type:'trigger:reply', replyId, data}`; Ferrite waits
  up to 5 s and prints the reply, failing with an explicit error otherwise. In
  cluster mode the action is delivered to every worker and the first reply is
  returned.
- `broadcast` is used by `fe attach` for cluster apps: every worker receives
  `message` as an IPC `message` event. `send` stays rejected in cluster mode
  because the workers share one stdin pipe.

### Custom actions

```js
process.on('message', (msg) => {
  if (msg && msg.type === 'trigger' && msg.action === 'flush-cache') {
    cache.clear();
    process.send({ type: 'trigger:reply', replyId: msg.replyId, data: { ok: true } });
  }
});
```

## Rust client

`ferrite-api` wraps the protocol:

```rust
let mut client = ferrite_api::connect().await?;   // starts the daemon if needed
let mut bus = client.subscribe(Default::default()).await?;
while let Some(event) = bus.next_event().await {
    println!("{event:?}");
}
```

`connect()` tries the socket first and starts `fe-daemon` when nothing answers,
so embedders do not need to manage the daemon themselves.
