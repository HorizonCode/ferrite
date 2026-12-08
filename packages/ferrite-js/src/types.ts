/**
 * Wire types shared with the Rust daemon. Field names are the protocol's
 * (snake_case) names, the same ones ecosystem files and `fe jlist` use.
 */

export type ProcStatus =
  | "launching"
  | "online"
  | "stopping"
  | "stopped"
  | "errored"
  | "one-launch-status";

export type ExecMode = "fork" | "cluster";

export interface VcsInfo {
  branch?: string | null;
  revision?: string | null;
  remote?: string | null;
  dirty?: boolean;
  last_commit?: string | null;
}

export interface HistorySample {
  cpu: number;
  memory: number;
}

/** One managed process, as returned by `list`/`describe`/`start`. */
export interface ProcessRecord {
  id: number;
  name: string;
  namespace: string;
  pid: number | null;
  pids: number[];
  status: ProcStatus;
  restart_count: number;
  unstable_restarts: number;
  created_at: number;
  uptime: number;
  cpu: number;
  memory: number;
  exec_mode: ExecMode;
  script: string;
  args: string[];
  cwd: string;
  interpreter: string | null;
  interpreter_args: string[];
  env: Record<string, string>;
  out_log_path: string;
  err_log_path: string;
  pid_path: string;
  version: string | null;
  vcs: VcsInfo | null;
  watching: boolean;
  instances: number;
  module: boolean;
  autostart: boolean;
  autorestart: boolean;
  max_restarts: number;
  min_uptime: number;
  restart_delay: number;
  exp_backoff_restart_delay: number | null;
  max_memory_restart: string | null;
  cron_restart: string | null;
  kill_timeout: number;
  treekill: boolean;
  watch: boolean;
  ignore_watch: string[];
  listen_timeout: number;
  wait_ready: boolean;
  shutdown_with_message: boolean;
  user: string | null;
  exit_code: number | null;
  exit_signal: string | null;
  history: HistorySample[];
}

/**
 * Start options accepted by `start()`. Every CLI flag / ecosystem key works;
 * unrecognised keys are reported back in `warnings`.
 */
export interface StartOptions {
  name?: string;
  script: string;
  args?: string[] | string;
  cwd?: string;
  interpreter?: string;
  interpreter_args?: string[] | string;
  exec_mode?: ExecMode;
  instances?: number | "max" | string;
  namespace?: string;
  shell?: boolean;
  uid?: string | number;
  gid?: string | number;
  user?: string;
  automation?: boolean;
  autorestart?: boolean;
  max_restarts?: number;
  min_uptime?: number | string;
  restart_delay?: number | string;
  exp_backoff_restart_delay?: number | string;
  stop_exit_codes?: number[] | number | string;
  max_memory_restart?: string;
  cron_restart?: string;
  autostart?: boolean;
  kill_timeout?: number | string;
  treekill?: boolean;
  force?: boolean;
  wait_ready?: boolean;
  listen_timeout?: number | string;
  shutdown_with_message?: boolean;
  watch?: boolean | string | string[];
  ignore_watch?: string[] | string;
  watch_delay?: number | string;
  watch_options?: unknown;
  out_file?: string;
  error_file?: string;
  log_file?: string;
  pid_file?: string;
  merge_logs?: boolean;
  log_date_format?: string;
  time?: boolean;
  log_type?: "json" | string;
  disable_logs?: boolean;
  combine_logs?: boolean;
  env?: Record<string, string | number | boolean>;
  filter_env?: string[] | string;
  instance_var?: string;
  increment_var?: string;
  source_map_support?: boolean;
  post_update?: string[] | string;
  vizion?: boolean;
  module?: boolean;
  [key: string]: unknown;
}

export type Target = string | number | Array<string | number>;

export type Command =
  | { type: "ping" }
  | { type: "info" }
  | { type: "list"; include_modules?: boolean }
  | { type: "describe"; targets: string[] }
  | { type: "env"; targets: string[] }
  | {
      type: "start";
      apps: StartOptions[];
      env?: string | null;
      only?: string[];
      force?: boolean;
    }
  | { type: "stop"; targets: string[] }
  | { type: "restart"; targets: string[]; env?: Record<string, string> | null }
  | { type: "reload"; targets: string[]; graceful?: boolean }
  | { type: "delete"; targets: string[] }
  | { type: "scale"; name: string; spec: string }
  | { type: "reset"; targets: string[] }
  | { type: "kill" }
  | { type: "save" }
  | { type: "resurrect"; force?: boolean }
  | { type: "flush"; targets: string[] }
  | { type: "reload_logs" }
  | { type: "send_signal"; signal: string; targets: string[] }
  | { type: "send"; targets: string[]; message: string }
  | { type: "trigger"; targets: string[]; action: string; params: unknown };

export interface PongReply {
  type: "pong";
  pid: number;
  version: string;
}

export interface OkReply {
  type: "ok";
}

export interface RecordsReply {
  type: "records";
  records: ProcessRecord[];
}

export interface TextReply {
  type: "text";
  text: string;
}

export interface JsonReply {
  type: "json";
  value: Record<string, unknown>;
}

export type Reply = PongReply | OkReply | RecordsReply | TextReply | JsonReply;

/** Events published on `pub.sock`. */
export type Event =
  | {
      channel: "process";
      id: number;
      name: string;
      event: string;
      pid?: number;
      code?: number;
      signal?: string;
      message?: string;
    }
  | { channel: "log_out"; id: number; name: string; line: string }
  | { channel: "log_err"; id: number; name: string; line: string }
  | { channel: "msg"; id: number; name: string; data: unknown }
  | { channel: "daemon"; event: string; message: string };

export type LogEvent = Extract<Event, { channel: "log_out" | "log_err" }>;
export type ProcessEvent = Extract<Event, { channel: "process" }>;

/** Filters for {@link Ferrite.subscribe}. Everything defaults to `true`. */
export interface SubscriptionOptions {
  ids?: number[];
  names?: string[];
  process?: boolean;
  out?: boolean;
  err?: boolean;
  msg?: boolean;
}

export interface StartCallOptions {
  /** Select an `env_<name>` block from an ecosystem file. */
  env?: string;
  /** Restrict an ecosystem start to the named apps. */
  only?: string[];
  /** Allow two apps with the same name. */
  force?: boolean;
}

export interface WaitForOptions {
  timeout?: number;
  interval?: number;
}
