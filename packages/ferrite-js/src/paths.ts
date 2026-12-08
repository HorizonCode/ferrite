import { homedir } from "node:os";
import { join } from "node:path";
import process from "node:process";

import { FerritePathError } from "./errors.js";

export const DEFAULT_DIR = ".ferrite";
export const ENV_HOME = "FERRITE_HOME";
export const ENV_HOME_FALLBACK = "PM2_HOME";

/** Longest home path whose sockets still fit in `SUN_LEN`. */
export const MAX_HOME_LENGTH = 90;

function expandTilde(value: string): string {
  if (value === "~") return homedir();
  if (value.startsWith("~/")) return join(homedir(), value.slice(2));
  return value;
}

/**
 * Resolve the Ferrite home: explicit value, `FERRITE_HOME`, `PM2_HOME`,
 * then `~/.ferrite` (the same order as the `fe` CLI).
 */
export function resolveHome(home?: string): string {
  if (home) return expandTilde(home);
  for (const key of [ENV_HOME, ENV_HOME_FALLBACK]) {
    const value = process.env[key];
    if (value) return expandTilde(value);
  }
  return join(homedir(), DEFAULT_DIR);
}

export class Paths {
  static resolve(home?: string): Paths {
    return new Paths(resolveHome(home));
  }

  constructor(readonly home: string) {}

  private socket(name: string): string {
    if (this.home.length > MAX_HOME_LENGTH) {
      throw new FerritePathError(
        `the Ferrite home "${this.home}" is too long for Unix sockets; ` +
          "use a shorter FERRITE_HOME for SDK access",
      );
    }
    return join(this.home, name);
  }

  get rpcSocket(): string {
    return this.socket("rpc.sock");
  }

  get pubSocket(): string {
    return this.socket("pub.sock");
  }

  get daemonLog(): string {
    return join(this.home, "ferrite.log");
  }

  get pidFile(): string {
    return join(this.home, "ferrite.pid");
  }

  get dumpFile(): string {
    return join(this.home, "dump.ferrite");
  }

  get configFile(): string {
    return join(this.home, "config");
  }

  get logsDir(): string {
    return join(this.home, "logs");
  }
}
