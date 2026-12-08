/**
 * JavaScript/TypeScript client for the Ferrite process manager.
 *
 * ```ts
 * import { Ferrite } from "ferrite-client";
 *
 * const fe = new Ferrite();
 * const apps = await fe.start({ name: "api", script: "./server.js" });
 * console.log(apps[0]?.pid);
 * ```
 */

export { Ferrite } from "./client.js";
export type { FerriteOptions } from "./client.js";
export { EventStream } from "./events.js";
export { Paths, resolveHome } from "./paths.js";
export { findDaemon } from "./daemon.js";
export {
  FerriteError,
  FerriteConnectionError,
  FerriteDaemonError,
  FerritePathError,
  FerriteProtocolError,
} from "./errors.js";
export type {
  Command,
  Event,
  ExecMode,
  HistorySample,
  JsonReply,
  LogEvent,
  OkReply,
  PongReply,
  ProcessEvent,
  ProcessRecord,
  ProcStatus,
  RecordsReply,
  Reply,
  StartCallOptions,
  StartOptions,
  SubscriptionOptions,
  Target,
  TextReply,
  VcsInfo,
  WaitForOptions,
} from "./types.js";

export const VERSION = "0.1.0";
