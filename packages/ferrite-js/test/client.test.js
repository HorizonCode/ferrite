import assert from "node:assert/strict";
import {
  chmodSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";

import { Ferrite, FerriteError } from "../dist/index.js";

const REPO = fileURLToPath(new URL("../../..", import.meta.url));
const DAEMON = join(REPO, "target", "debug", "fe-daemon");
const skip = existsSync(DAEMON)
  ? false
  : "build the workspace first: cargo build --workspace";

function withClient() {
  const root = mkdtempSync(join(tmpdir(), "ferrite-js-"));
  const home = join(root, "home");
  const app = join(root, "app");
  mkdirSync(home, { recursive: true });
  mkdirSync(app, { recursive: true });
  process.env.FERRITE_HOME = home;
  process.env.FERRITE_DAEMON_BIN = DAEMON;
  return { root, home, app, fe: new Ferrite({ timeout: 20_000 }) };
}

function cleanup(ctx) {
  try {
    ctx.fe.close();
  } catch {
    /* ignore */
  }
  rmSync(ctx.root, { recursive: true, force: true });
}

function script(dir, name, body) {
  const path = join(dir, name);
  writeFileSync(path, `#!/bin/bash\n${body}\n`);
  chmodSync(path, 0o755);
  return path;
}

async function waitUntil(predicate, timeoutMs = 5000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    if (predicate()) return true;
    await new Promise((resolve) => setTimeout(resolve, 50));
  }
  return predicate();
}

function waitForLogs(stream, count, timeoutMs = 8000) {
  return new Promise((resolve, reject) => {
    const lines = [];
    const timer = setTimeout(() => {
      reject(new Error(`expected ${count} log lines, got ${lines.length}`));
    }, timeoutMs);
    stream.on("log", (event) => {
      lines.push(event.line);
      if (lines.length >= count) {
        clearTimeout(timer);
        resolve(lines);
      }
    });
  });
}

test("autostart, ping and info", { skip }, async () => {
  const ctx = withClient();
  try {
    assert.equal(existsSync(join(ctx.home, "rpc.sock")), false);
    const pong = await ctx.fe.ping();
    assert.equal(pong.type, "pong");
    assert.equal(pong.version, "0.1.0");
    assert.ok(existsSync(join(ctx.home, "rpc.sock")));
    const info = await ctx.fe.info();
    assert.equal(info.home, ctx.home);
  } finally {
    cleanup(ctx);
  }
});

test("lifecycle", { skip }, async () => {
  const ctx = withClient();
  try {
    const worker = script(ctx.app, "sleeper.sh", "while true; do sleep 1; done");
    const records = await ctx.fe.start({ name: "worker", script: worker });
    assert.deepEqual(records.map((r) => r.name), ["worker"]);
    const record = await ctx.fe.waitFor("worker");
    assert.equal(record.status, "online");
    assert.equal(typeof record.pid, "number");
    assert.ok(record.out_log_path.endsWith("worker-out.log"));

    const described = await ctx.fe.describe("worker");
    assert.equal(described[0].script, worker);
    assert.equal(described[0].exec_mode, "fork");

    const env = await ctx.fe.env("worker");
    assert.equal(env.FERRITE_HOME, ctx.home);
    assert.equal(env.pm_id, "0");

    await ctx.fe.restart("worker");
    const restarted = await ctx.fe.waitFor("worker");
    assert.ok(restarted.restart_count >= 1, "restart counter");

    await ctx.fe.stop("worker");
    await ctx.fe.waitFor("worker", "stopped");
    await ctx.fe.delete("worker");
    assert.deepEqual(await ctx.fe.list(), []);
  } finally {
    cleanup(ctx);
  }
});

test("multiple targets and errors", { skip }, async () => {
  const ctx = withClient();
  try {
    const one = script(ctx.app, "one.sh", "while true; do sleep 1; done");
    await ctx.fe.start([
      { name: "one", script: one },
      { name: "two", script: one },
    ]);
    await ctx.fe.waitFor("one");
    await ctx.fe.waitFor("two");
    assert.deepEqual(
      (await ctx.fe.list()).map((r) => r.id),
      [0, 1],
    );
    await ctx.fe.stop("all");
    await ctx.fe.waitFor("one", "stopped");

    await assert.rejects(
      () => ctx.fe.stop("missing"),
      (error) => {
        assert.ok(error instanceof FerriteError);
        assert.match(error.message, /missing/);
        return true;
      },
    );
  } finally {
    cleanup(ctx);
  }
});

test("log stream", { skip }, async () => {
  const ctx = withClient();
  try {
    const talker = script(
      ctx.app,
      "talker.sh",
      'while true; do echo "line-$RANDOM"; sleep 0.1; done',
    );
    await ctx.fe.start({ name: "talker", script: talker });
    await ctx.fe.waitFor("talker");
    const stream = await ctx.fe.logs("talker");
    try {
      const lines = await waitForLogs(stream, 2);
      assert.ok(lines.every((line) => line.startsWith("line-")), lines.join(","));
    } finally {
      stream.close();
    }
  } finally {
    cleanup(ctx);
  }
});

test("process events", { skip }, async () => {
  const ctx = withClient();
  try {
    const evented = script(ctx.app, "evented.sh", "while true; do sleep 1; done");
    const stream = await ctx.fe.subscribe();
    try {
      const online = new Promise((resolve, reject) => {
        const timer = setTimeout(() => reject(new Error("no online event")), 8000);
        stream.on("process", (event) => {
          if (event.event === "online") {
            clearTimeout(timer);
            resolve(event);
          }
        });
      });
      await ctx.fe.start({ name: "evented", script: evented });
      const event = await online;
      assert.equal(event.name, "evented");
    } finally {
      stream.close();
    }
  } finally {
    cleanup(ctx);
  }
});

test("trigger over the node wrapper", { skip }, async () => {
  const ctx = withClient();
  try {
    const trig = join(ctx.app, "trig.js");
    writeFileSync(
      trig,
      `const http = require("http");
http.createServer((req, res) => res.end("ok")).listen(0, () => {
  if (process.send) process.send({ type: "ready" });
});
process.on("message", (msg) => {
  if (msg && msg.type === "trigger") {
    process.send({ type: "trigger:reply", replyId: msg.replyId, data: { ok: true, action: msg.action } });
  }
});
setInterval(() => {}, 1000);
`,
    );
    const trigScript = join(ctx.app, "trig.js");
    await ctx.fe.start({ name: "trig", script: trigScript, wait_ready: true });
    await ctx.fe.waitFor("trig");
    const reply = await ctx.fe.trigger("trig", "ping");
    assert.deepEqual(reply, { ok: true, action: "ping" });
  } finally {
    cleanup(ctx);
  }
});

test("save, resurrect and kill", { skip }, async () => {
  const ctx = withClient();
  try {
    const keep = script(ctx.app, "keep.sh", "while true; do sleep 1; done");
    await ctx.fe.start({ name: "keeper", script: keep });
    await ctx.fe.waitFor("keeper");
    assert.match(await ctx.fe.save(), /saved/);
    assert.match(await ctx.fe.resurrect(), /resurrected/);
    assert.ok((await ctx.fe.list()).length >= 1);

    await ctx.fe.kill();
    assert.ok(
      await waitUntil(() => !existsSync(join(ctx.home, "rpc.sock"))),
      "the daemon socket was not removed",
    );
  } finally {
    cleanup(ctx);
  }
});

test("autostart can be disabled", { skip }, async () => {
  const ctx = withClient();
  const client = new Ferrite({ autostart: false, timeout: 2000 });
  try {
    await assert.rejects(() => client.ping(), FerriteError);
  } finally {
    client.close();
    cleanup(ctx);
  }
});
