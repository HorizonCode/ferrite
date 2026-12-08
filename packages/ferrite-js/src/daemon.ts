import { spawn } from "node:child_process";
import { closeSync, existsSync, mkdirSync, openSync } from "node:fs";
import { createConnection } from "node:net";
import { delimiter, dirname, join } from "node:path";
import process from "node:process";
import { setTimeout as sleep } from "node:timers/promises";

import { FerriteDaemonError } from "./errors.js";
import { Paths } from "./paths.js";

export const ENV_DAEMON = "FERRITE_DAEMON_BIN";
export const ENV_DAEMON_FALLBACK = "FERRITE_DAEMON";

function isExecutableFile(path: string): boolean {
  try {
    return existsSync(path);
  } catch {
    return false;
  }
}

function findOnPath(program: string): string | undefined {
  const pathValue = process.env.PATH;
  if (!pathValue) return undefined;
  for (const dir of pathValue.split(delimiter)) {
    if (!dir) continue;
    const candidate = join(dir, program);
    if (isExecutableFile(candidate)) return candidate;
  }
  return undefined;
}

/**
 * Locate the `fe-daemon` binary: explicit path, `FERRITE_DAEMON_BIN`,
 * `FERRITE_DAEMON`, a sibling of `fe` on `PATH`, then `fe-daemon` on `PATH`.
 */
export function findDaemon(explicit?: string): string {
  if (explicit) {
    if (isExecutableFile(explicit)) return explicit;
    throw new FerriteDaemonError(`daemon binary ${explicit} does not exist`);
  }
  for (const key of [ENV_DAEMON, ENV_DAEMON_FALLBACK]) {
    const value = process.env[key];
    if (value && isExecutableFile(value)) return value;
  }
  const fe = findOnPath("fe");
  if (fe) {
    const sibling = join(dirname(fe), "fe-daemon");
    if (isExecutableFile(sibling)) return sibling;
  }
  const daemon = findOnPath("fe-daemon");
  if (daemon) return daemon;
  throw new FerriteDaemonError(
    "cannot find the `fe-daemon` binary next to `fe` or on PATH; " +
      "reinstall Ferrite or set FERRITE_DAEMON_BIN",
  );
}

export function socketAnswers(paths: Paths, timeoutMs = 200): Promise<boolean> {
  return new Promise((resolve) => {
    const socket = createConnection(paths.rpcSocket);
    const done = (value: boolean) => {
      socket.removeAllListeners();
      socket.destroy();
      resolve(value);
    };
    socket.setTimeout(timeoutMs);
    socket.once("connect", () => done(true));
    socket.once("error", () => done(false));
    socket.once("timeout", () => done(false));
  });
}

/** Start the daemon detached, with its output appended to the daemon log. */
export function spawnDaemon(paths: Paths, daemonPath?: string): void {
  if (process.platform === "win32") {
    throw new FerriteDaemonError(
      "the Ferrite daemon uses Unix sockets and is not available on Windows",
    );
  }
  const binary = findDaemon(daemonPath);
  mkdirSync(paths.logsDir, { recursive: true });
  const log = openSync(paths.daemonLog, "a");
  try {
    const child = spawn(binary, [], {
      detached: true,
      stdio: ["ignore", log, log],
    });
    child.unref();
  } catch (error) {
    throw new FerriteDaemonError(
      `cannot start ${binary}: ${error instanceof Error ? error.message : error}`,
    );
  } finally {
    closeSync(log);
  }
}

export async function waitForDaemon(
  paths: Paths,
  timeoutMs = 10_000,
): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    if (await socketAnswers(paths)) return;
    await sleep(20);
  }
  throw new FerriteDaemonError(
    `the ferrite daemon did not start; see ${paths.daemonLog}`,
  );
}

/** Connect to a running daemon, starting one first when allowed. */
export async function ensureDaemon(
  paths: Paths,
  options: { autostart?: boolean; daemonPath?: string } = {},
): Promise<void> {
  if (await socketAnswers(paths)) return;
  if (options.autostart === false) {
    throw new FerriteDaemonError(
      "the ferrite daemon is not running (autostart is off)",
    );
  }
  spawnDaemon(paths, options.daemonPath);
  await waitForDaemon(paths);
}
