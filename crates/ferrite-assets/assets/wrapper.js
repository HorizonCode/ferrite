#!/usr/bin/env node
/*
 * Ferrite wrapper.
 *
 * One file that runs under Node or Bun. Ferrite starts it with the app's own
 * interpreter, so `node` apps and `bun` apps share this code. The wrapper has
 * two roles:
 *
 *   mode=cluster  the wrapper is the cluster primary: `cluster.fork()` workers
 *                 share one listening port, rolling reloads and runtime
 *                 scaling are driven over stdin.
 *   mode=fork     the wrapper supervises a single child with an IPC channel so
 *                 `process.send({type:'ready'})`, custom triggers and
 *                 shutdown-with-message work. Node children are forked;
 *                 Bun children are spawned with `Bun.spawn`, so TypeScript apps
 *                 run without a loader.
 *
 * Control messages for the app are written to stdout prefixed with the FE:
 * sentinel; the daemon strips those lines from the log.
 *
 * Bun differences that matter here:
 *   - `net` and `dgram` servers in workers are shared through the primary, as
 *     in Node.js.
 *   - `node:http`/`node:https` servers in workers each bind their own socket,
 *     so a multi-worker HTTP app shares its port only where the operating
 *     system supports port reuse (Linux).
 */
'use strict';

const path = require('path');

const isBun = typeof Bun !== 'undefined' && typeof Bun.spawn === 'function';
const runtime = isBun ? 'bun' : 'node';
const SENTINEL = '\u001eFE:';
const cfg = (() => {
  try {
    return JSON.parse(process.env.FE_WRAPPER_CONFIG || '{}');
  } catch (_) {
    return {};
  }
})();
const scriptArg = process.argv[2];
const scriptArgs = process.argv.slice(3);
const killTimeout = Number(cfg.killTimeout) > 0 ? Number(cfg.killTimeout) : 1600;
const listenTimeout = Number(cfg.listenTimeout) > 0 ? Number(cfg.listenTimeout) : 3000;

function emit(obj) {
  try {
    process.stdout.write(SENTINEL + JSON.stringify(obj) + '\n');
  } catch (_) {
    /* stdout closed; nothing useful to do */
  }
}

if (!scriptArg) {
  process.stderr.write('ferrite wrapper: missing script argument\n');
  process.exit(1);
}

const script = path.resolve(scriptArg);

let stdinBuffer = '';
function onCommand(handler) {
  process.stdin.on('data', (chunk) => {
    stdinBuffer += chunk.toString();
    let idx;
    while ((idx = stdinBuffer.indexOf('\n')) >= 0) {
      const line = stdinBuffer.slice(0, idx);
      stdinBuffer = stdinBuffer.slice(idx + 1);
      if (!line.trim()) continue;
      let cmd;
      try {
        cmd = JSON.parse(line);
      } catch (_) {
        continue;
      }
      try {
        handler(cmd);
      } catch (err) {
        emit({ t: 'error', message: String((err && err.message) || err) });
      }
    }
  });
  process.stdin.on('error', () => {});
}

if (cfg.mode === 'cluster') {
  const cluster = require('cluster');
  let shuttingDown = false;
  let wanted = Math.max(1, Number(cfg.instances) || 1);

  const settings = {
    exec: script,
    args: scriptArgs,
    silent: false,
  };
  // Bun can share one HTTP port between workers through a shared net server.
  // The preload is a Bun-only flag; Ferrite only sets it for Bun cluster apps.
  if (isBun && typeof cfg.preload === 'string' && cfg.preload) {
    settings.execArgv = ['--preload', cfg.preload];
  }
  cluster.setupPrimary(settings);

  let replySeq = 0;

  function forkWorker() {
    const worker = cluster.fork();
    worker.on('message', (msg) => {
      if (msg && msg.type === 'trigger:reply' && msg.replyId != null) {
        // Every worker runs the action; the first reply answers the CLI.
        emit({
          t: 'trigger-reply',
          replyId: msg.replyId,
          data: msg.data === undefined ? null : msg.data,
        });
        return;
      }
      emit({ t: 'msg', pid: worker.process.pid, data: msg });
    });
    return worker;
  }

  for (let i = 0; i < wanted; i++) forkWorker();

  cluster.on('exit', (worker, code, signal) => {
    emit({ t: 'worker-exit', pid: worker.process.pid, code: code, signal: signal });
    if (shuttingDown) return;
    setTimeout(() => {
      if (shuttingDown) return;
      // Only replace workers that were lost, never the ones `scale` removed.
      if (Object.keys(cluster.workers || {}).length < wanted) forkWorker();
    }, 250);
  });

  function shutdown(graceful) {
    if (shuttingDown) return;
    shuttingDown = true;
    const ids = Object.keys(cluster.workers || {});
    if (!ids.length) {
      process.exit(0);
      return;
    }
    for (const id of ids) {
      const worker = cluster.workers[id];
      if (!worker) continue;
      try {
        if (cfg.shutdownWithMessage || graceful) {
          worker.send({ type: 'shutdown' });
        } else {
          worker.process.kill('SIGINT');
        }
      } catch (_) {
        /* already gone */
      }
    }
    setTimeout(() => {
      try {
        cluster.disconnect(() => process.exit(0));
      } catch (_) {
        process.exit(0);
      }
      setTimeout(() => process.exit(0), 250);
    }, Math.min(killTimeout, 10_000));
  }

  function rollingReload(graceful) {
    const ids = Object.keys(cluster.workers || {});
    if (!ids.length) {
      for (let i = 0; i < wanted; i++) forkWorker();
      return;
    }
    let index = 0;
    const step = () => {
      if (index >= ids.length) {
        emit({ t: 'reloaded' });
        return;
      }
      const old = cluster.workers[ids[index++]];
      if (!old) {
        step();
        return;
      }
      const fresh = forkWorker();
      let settled = false;
      const finish = () => {
        if (settled) return;
        settled = true;
        if (graceful) {
          let advanced = false;
          let timer = null;
          const advance = () => {
            if (advanced) return;
            advanced = true;
            if (timer) clearTimeout(timer);
            setTimeout(step, 100);
          };
          old.once('exit', advance);
          try {
            old.send({ type: 'shutdown' });
          } catch (_) {
            try {
              old.process.kill('SIGINT');
            } catch (_) {
              /* already gone */
            }
          }
          timer = setTimeout(() => {
            try {
              old.process.kill('SIGINT');
            } catch (_) {
              /* already gone */
            }
            advance();
          }, Math.min(killTimeout, 10_000));
          return;
        }
        try {
          old.process.kill('SIGINT');
        } catch (_) {
          /* already gone */
        }
        setTimeout(step, 100);
      };
      fresh.once('listening', finish);
      setTimeout(finish, listenTimeout);
    };
    step();
  }

  function scale(target) {
    wanted = Math.max(1, target);
    const ids = Object.keys(cluster.workers || {});
    if (wanted > ids.length) {
      for (let i = ids.length; i < wanted; i++) forkWorker();
    } else if (wanted < ids.length) {
      const extra = ids.slice(wanted);
      for (const id of extra) {
        const worker = cluster.workers[id];
        if (!worker) continue;
        try {
          worker.process.kill('SIGINT');
        } catch (_) {
          /* already gone */
        }
      }
    }
    emit({ t: 'scaled', instances: wanted });
  }

  process.on('SIGINT', () => shutdown(false));
  process.on('SIGTERM', () => shutdown(false));
  process.on('SIGHUP', () => rollingReload(false));

  onCommand((cmd) => {
    if (cmd.cmd === 'shutdown') return shutdown(Boolean(cmd.graceful));
    if (cmd.cmd === 'reload') return rollingReload(Boolean(cmd.graceful));
    if (cmd.cmd === 'scale') return scale(Number(cmd.instances) || 1);
    if (cmd.cmd === 'trigger') {
      const replyId = ++replySeq;
      const ids = Object.keys(cluster.workers || {});
      if (!ids.length) {
        emit({ t: 'trigger-reply', replyId: replyId, data: null, error: 'no workers are running' });
        return;
      }
      const payload = Object.assign(
        { type: 'trigger', action: cmd.action, replyId: replyId },
        cmd.params || {}
      );
      for (const id of ids) {
        const worker = cluster.workers[id];
        if (!worker) continue;
        try {
          worker.send(payload);
        } catch (_) {
          /* worker went away */
        }
      }
      return;
    }
    if (cmd.cmd === 'broadcast') {
      for (const id of Object.keys(cluster.workers || {})) {
        const worker = cluster.workers[id];
        if (worker) {
          try {
            worker.send(cmd.message);
          } catch (_) {
            /* ignore */
          }
        }
      }
    }
  });

  emit({ t: 'wrapper', mode: 'cluster', runtime: runtime, instances: wanted });
} else {
  let closing = false;
  let replySeq = 0;

  // The app gets its own stdin pipe: the wrapper's stdin carries the daemon's
  // JSON control lines and must never leak into the application.
  const child = isBun ? bunChild() : forkedChild();

  function bunChild() {
    const proc = Bun.spawn({
      cmd: [process.execPath, script, ...scriptArgs],
      cwd: process.cwd(),
      stdin: 'pipe',
      stdout: 'inherit',
      stderr: 'inherit',
      ipc(message, subprocess) {
        onMessage(message, subprocess.pid);
      },
    });
    proc.exited.then((code) => {
      const signal = proc.signalCode == null ? null : proc.signalCode;
      onExit(code, signal);
    });
    return {
      pid: proc.pid,
      send: (msg) => proc.send(msg),
      kill: (sig) => proc.kill(sig),
      write: (line) => {
        if (!proc.stdin) return;
        proc.stdin.write(line + '\n');
        proc.stdin.flush();
      },
    };
  }

  function forkedChild() {
    const { fork } = require('child_process');
    const proc = fork(script, scriptArgs, {
      cwd: process.cwd(),
      env: process.env,
      stdio: ['pipe', 'inherit', 'inherit', 'ipc'],
    });
    proc.on('message', (msg) => onMessage(msg, proc.pid));
    proc.on('error', (err) => emit({ t: 'error', message: String((err && err.message) || err) }));
    proc.on('exit', (code, signal) => onExit(code, signal));
    return {
      pid: proc.pid,
      send: (msg) => proc.send(msg),
      kill: (sig) => proc.kill(sig),
      write: (line) => {
        if (proc.stdin) proc.stdin.write(line + '\n');
      },
    };
  }

  function onMessage(msg, pid) {
    if (msg && msg.type === 'trigger:reply' && msg.replyId != null) {
      emit({
        t: 'trigger-reply',
        replyId: msg.replyId,
        data: msg.data === undefined ? null : msg.data,
      });
      return;
    }
    emit({ t: 'msg', pid: pid, data: msg });
  }

  function onExit(code, signal) {
    emit({ t: 'exit', code: code, signal: signal });
    if (signal) process.exit(1);
    process.exit(code == null ? 0 : code);
  }

  emit({ t: 'wrapper', mode: 'fork', runtime: runtime, childPid: child.pid });

  const forwardSignal = (sig) => {
    closing = true;
    try {
      child.kill(sig);
    } catch (_) {
      /* already gone */
    }
  };

  process.on('SIGINT', () => forwardSignal('SIGINT'));
  process.on('SIGTERM', () => forwardSignal('SIGTERM'));

  function shutdown(graceful) {
    if (closing) return;
    closing = true;
    try {
      if (cfg.shutdownWithMessage || graceful) child.send({ type: 'shutdown' });
      else child.kill('SIGINT');
    } catch (_) {
      /* already gone */
    }
    const timer = setTimeout(() => {
      try {
        child.kill('SIGKILL');
      } catch (_) {
        /* already gone */
      }
    }, killTimeout);
    if (timer && typeof timer.unref === 'function') timer.unref();
  }

  onCommand((cmd) => {
    if (cmd.cmd === 'shutdown') return shutdown(Boolean(cmd.graceful));
    if (cmd.cmd === 'trigger') {
      const replyId = ++replySeq;
      const payload = Object.assign(
        { type: 'trigger', action: cmd.action, replyId: replyId },
        cmd.params || {}
      );
      try {
        child.send(payload);
      } catch (err) {
        emit({ t: 'trigger-reply', replyId: replyId, data: null, error: String(err) });
        return;
      }
      return;
    }
    if (cmd.cmd === 'send') {
      try {
        child.write(String(cmd.message));
      } catch (_) {
        /* ignore */
      }
    }
  });
}
