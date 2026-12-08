import process from "node:process";
import { setTimeout as sleep } from "node:timers/promises";

import { ensureDaemon } from "./daemon.js";
import { FerriteError } from "./errors.js";
import { EventStream } from "./events.js";
import { Paths } from "./paths.js";
import { Connection } from "./protocol.js";
import type {
  Command,
  JsonReply,
  LogEvent,
  PongReply,
  ProcessRecord,
  ProcStatus,
  RecordsReply,
  Reply,
  StartCallOptions,
  StartOptions,
  SubscriptionOptions,
  Target,
  TextReply,
  WaitForOptions,
} from "./types.js";

export interface FerriteOptions {
  /** Ferrite home directory (default: `FERRITE_HOME`, `PM2_HOME`, `~/.ferrite`). */
  home?: string;
  /** Explicit `fe-daemon` binary. */
  daemonPath?: string;
  /** Per-request socket timeout in milliseconds (default 30000). */
  timeout?: number;
  /** Start the daemon when no socket answers (default true). */
  autostart?: boolean;
}

function toTargets(target: Target): string[] {
  return Array.isArray(target) ? target.map(String) : [String(target)];
}

function currentEnv(): Record<string, string> {
  const env: Record<string, string> = {};
  for (const [key, value] of Object.entries(process.env)) {
    if (typeof value === "string") env[key] = value;
  }
  return env;
}

function delay(ms: number): Promise<void> {
  return sleep(ms);
}

/**
 * Client for one Ferrite daemon.
 *
 * ```ts
 * import { Ferrite } from "ferrite-client";
 *
 * const fe = new Ferrite();
 * await fe.start({ name: "api", script: "./server.js", instances: 2, exec_mode: "cluster" });
 * await fe.waitFor("api");
 * const stream = await fe.logs("api", (event) => console.log(event.line));
 * stream.close();
 * fe.close();
 * ```
 */
export class Ferrite {
  readonly paths: Paths;
  private connection: Connection | undefined;
  private nextId = 0;
  private readonly streams = new Set<EventStream>();
  private readonly timeoutMs: number;
  private readonly daemonPath: string | undefined;
  private readonly autostart: boolean;

  constructor(options: FerriteOptions = {}) {
    this.paths = Paths.resolve(options.home);
    this.timeoutMs = options.timeout ?? 30_000;
    this.daemonPath = options.daemonPath;
    this.autostart = options.autostart ?? true;
  }

  get home(): string {
    return this.paths.home;
  }

  get connected(): boolean {
    return this.connection !== undefined && !this.connection.isClosed;
  }

  /** Connect to the daemon, starting it when needed. */
  async connect(): Promise<this> {
    if (this.connected) return this;
    await ensureDaemon(this.paths, {
      autostart: this.autostart,
      daemonPath: this.daemonPath,
    });
    this.connection = await Connection.connect(
      this.paths.rpcSocket,
      this.timeoutMs,
    );
    return this;
  }

  /** Close the connection and every event stream opened through it. */
  close(): void {
    for (const stream of [...this.streams]) stream.close();
    this.streams.clear();
    this.connection?.close();
    this.connection = undefined;
  }

  /** Send a raw protocol command. */
  async request<T = Reply>(
    command: Command,
  ): Promise<{ reply: T; warnings: string[] }> {
    const connection = await this.connectionOrConnect();
    this.nextId += 1;
    try {
      return await connection.request<T>(this.nextId, command);
    } catch (error) {
      if (connection.isClosed) this.connection = undefined;
      throw error;
    }
  }

  // -- inspection ------------------------------------------------------
  async ping(): Promise<PongReply> {
    const { reply } = await this.request<PongReply>({ type: "ping" });
    return reply;
  }

  async info(): Promise<Record<string, unknown>> {
    const { reply } = await this.request<JsonReply>({ type: "info" });
    return reply.type === "json" ? reply.value : {};
  }

  /** Return every managed process. */
  async list(options: { includeModules?: boolean } = {}): Promise<ProcessRecord[]> {
    return this.records({
      type: "list",
      include_modules: options.includeModules ?? false,
    });
  }

  /** Return the full record for the selected processes. */
  async describe(targets: Target): Promise<ProcessRecord[]> {
    return this.records({ type: "describe", targets: toTargets(targets) });
  }

  /** Environment of one app, or a map of name -> environment for several. */
  async env(targets: Target): Promise<Record<string, unknown>> {
    const { reply } = await this.request<JsonReply>({
      type: "env",
      targets: toTargets(targets),
    });
    const value = reply.type === "json" ? reply.value : {};
    // One app prints its environment directly, like `fe env`.
    const keys = Object.keys(value);
    if (keys.length === 1) {
      const key = keys[0];
      const inner = key === undefined ? undefined : value[key];
      if (inner && typeof inner === "object" && !Array.isArray(inner)) {
        return inner as Record<string, unknown>;
      }
    }
    return value;
  }

  /** Poll until `name` reaches `status` and return its record. */
  async waitFor(
    name: string,
    status: ProcStatus | ProcStatus[] = "online",
    options: WaitForOptions = {},
  ): Promise<ProcessRecord> {
    const wanted = Array.isArray(status) ? status : [status];
    const timeout = options.timeout ?? 15_000;
    const interval = options.interval ?? 100;
    const deadline = Date.now() + timeout;
    let last: ProcessRecord | undefined;
    while (Date.now() < deadline) {
      for (const record of await this.list({ includeModules: true })) {
        if (record.name !== name) continue;
        last = record;
        if (wanted.includes(record.status)) return record;
      }
      await delay(interval);
    }
    throw new FerriteError(
      `timed out waiting for \`${name}\` to reach ${wanted.join("/")} ` +
        `(last status: ${last?.status ?? "missing"})`,
    );
  }

  // -- lifecycle -------------------------------------------------------
  /** Start one or more apps and return their records. */
  async start(
    apps: StartOptions | StartOptions[],
    options: StartCallOptions = {},
  ): Promise<ProcessRecord[]> {
    const list = Array.isArray(apps) ? apps : [apps];
    if (list.length === 0) {
      throw new FerriteError("start() needs at least one app definition");
    }
    return this.records({
      type: "start",
      apps: list,
      env: options.env ?? null,
      only: options.only ?? [],
      force: options.force ?? false,
    });
  }

  async stop(targets: Target): Promise<string[]> {
    return (await this.request({ type: "stop", targets: toTargets(targets) }))
      .warnings;
  }

  async restart(
    targets: Target,
    options: { updateEnv?: boolean } = {},
  ): Promise<string[]> {
    const env = options.updateEnv ? currentEnv() : null;
    return (
      await this.request({
        type: "restart",
        targets: toTargets(targets),
        env,
      })
    ).warnings;
  }

  async reload(
    targets: Target,
    options: { graceful?: boolean } = {},
  ): Promise<string[]> {
    return (
      await this.request({
        type: "reload",
        targets: toTargets(targets),
        graceful: options.graceful ?? false,
      })
    ).warnings;
  }

  async delete(targets: Target): Promise<string[]> {
    return (await this.request({ type: "delete", targets: toTargets(targets) }))
      .warnings;
  }

  /** Scale a cluster app, e.g. `scale("api", "+2")`. */
  async scale(name: string, instances: number | string): Promise<string> {
    const { reply } = await this.request<TextReply>({
      type: "scale",
      name,
      spec: String(instances),
    });
    return reply.type === "text" ? reply.text : "";
  }

  async reset(targets: Target): Promise<void> {
    await this.request({ type: "reset", targets: toTargets(targets) });
  }

  /** Persist the process list to `dump.ferrite`. */
  async save(): Promise<string> {
    const { reply } = await this.request<TextReply>({ type: "save" });
    return reply.type === "text" ? reply.text : "";
  }

  /** Restore the saved process list. */
  async resurrect(options: { force?: boolean } = {}): Promise<string> {
    const { reply } = await this.request<TextReply>({
      type: "resurrect",
      force: options.force ?? false,
    });
    return reply.type === "text" ? reply.text : "";
  }

  /** Truncate log files (every app when no target is given). */
  async flush(targets?: Target): Promise<void> {
    await this.request({
      type: "flush",
      targets: targets === undefined ? [] : toTargets(targets),
    });
  }

  /** Reopen log files, e.g. after external rotation. */
  async reloadLogs(): Promise<void> {
    await this.request({ type: "reload_logs" });
  }

  /** Stop every app and shut the daemon down. */
  async kill(): Promise<void> {
    try {
      await this.request({ type: "kill" });
    } finally {
      this.close();
    }
  }

  // -- signals and messaging ------------------------------------------
  async sendSignal(signal: string, targets: Target): Promise<void> {
    await this.request({
      type: "send_signal",
      signal,
      targets: toTargets(targets),
    });
  }

  /** Write one line to an app's stdin. */
  async send(target: Target, message: string): Promise<void> {
    await this.request({
      type: "send",
      targets: toTargets(target),
      message,
    });
  }

  /** Invoke a custom action on a Node app and return its reply. */
  async trigger<T = unknown>(
    target: Target,
    action: string,
    params: unknown = null,
  ): Promise<T | string> {
    const { reply } = await this.request<TextReply>({
      type: "trigger",
      targets: toTargets(target),
      action,
      params,
    });
    const text = reply.type === "text" ? reply.text : "";
    try {
      return JSON.parse(text) as T;
    } catch {
      return text;
    }
  }

  // -- events ----------------------------------------------------------
  /** Open an event stream filtered by names and/or ids. */
  async subscribe(
    options: SubscriptionOptions = {},
    handler?: (event: import("./types.js").Event) => void,
  ): Promise<EventStream> {
    await this.connect();
    const stream = await EventStream.open(this.paths.pubSocket, options);
    this.streams.add(stream);
    stream.once("close", () => this.streams.delete(stream));
    if (handler) stream.on("event", handler);
    return stream;
  }

  /** Open a stream of log lines for the given targets. */
  async logs(
    targets?: Target,
    handler?: (event: LogEvent) => void,
  ): Promise<EventStream> {
    const names: string[] = [];
    const ids: number[] = [];
    if (targets !== undefined) {
      for (const token of toTargets(targets)) {
        if (/^\d+$/.test(token)) ids.push(Number(token));
        else names.push(token);
      }
    }
    const stream = await this.subscribe({ names, ids, process: false, msg: false });
    if (handler) stream.on("log", handler);
    return stream;
  }

  // -- internals -------------------------------------------------------
  private async connectionOrConnect(): Promise<Connection> {
    if (!this.connection || this.connection.isClosed) await this.connect();
    if (!this.connection) throw new FerriteError("not connected");
    return this.connection;
  }

  private async records(command: Command): Promise<ProcessRecord[]> {
    const { reply } = await this.request<RecordsReply>(command);
    if (reply.type !== "records") {
      throw new FerriteError(`unexpected daemon reply: ${reply.type}`);
    }
    return reply.records;
  }
}
