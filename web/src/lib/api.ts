export type ProcStatus =
  | "launching"
  | "building"
  | "pulling"
  | "online"
  | "stopping"
  | "stopped"
  | "errored"
  | "one-launch-status";

export interface HistorySample {
  cpu: number;
  memory: number;
}

export interface VcsInfo {
  branch: string | null;
  revision: string | null;
  remote: string | null;
  dirty: boolean;
  last_commit: string | null;
}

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
  exec_mode: "fork" | "cluster";
  script: string;
  args: string[];
  cwd: string;
  interpreter: string | null;
  interpreter_args: string[];
  env: Record<string, string>;
  instances: number;
  out_log_path: string;
  err_log_path: string;
  pid_path: string;
  version: string | null;
  vcs: VcsInfo | null;
  watching: boolean;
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
  pre_start_tasks: ProcessTask[];
  post_tasks: ProcessTask[];
  cron_tasks: ProcessTask[];
  current_task: string | null;
  user: string | null;
  exit_code: number | null;
  exit_signal: string | null;
  history?: HistorySample[];
}

export interface ProcessTask {
  name?: string | null;
  schedule?: string | null;
  commands: string[];
}

export interface LogEvent {
  channel: "log_out" | "log_err" | "process" | "msg" | "daemon";
  id?: number;
  name?: string;
  line?: string;
  event?: string;
  message?: string;
}

export interface FsEntry {
  name: string;
  path: string;
  is_dir: boolean;
}

export interface FsListing {
  path: string;
  parent: string | null;
  home: string;
  entries: FsEntry[];
  truncated: boolean;
}

export interface SetupStatus {
  first_run: boolean;
  pm2: boolean;
  pm2_home: string | null;
  containers: boolean;
  engine: string | null;
  engine_path: string | null;
  engine_running: boolean;
  warnings: string[];
}

export interface SetupStart {
  started: boolean;
  done?: boolean;
}

export interface SetupProgress {
  action: string;
  running: boolean;
  done: boolean;
  ok: boolean;
  error: string | null;
  started_at: number;
  last_line_at: number;
  lines: string[];
  warnings: string[];
  apps_started: number;
  preview: boolean;
}

export type SetupAction =
  | "pm2"
  | "containers"
  | "pm2-preview"
  | "containers-preview"
  | "boot"
  | "skip";

export type CreateProcessRequest =
  | {
      mode: "custom";
      app: Record<string, unknown>;
      env?: string;
      force?: boolean;
    }
  | {
      mode: "ecosystem";
      path: string;
      env?: string;
      only?: string[];
      force?: boolean;
    };

export type Action =
  | "start"
  | "restart"
  | "restart-env"
  | "stop"
  | "reload"
  | "reload-env"
  | "reset"
  | "delete";

const TOKEN_KEY = "ferrite.web.token";

export function getToken(): string {
  try {
    return localStorage.getItem(TOKEN_KEY) ?? "";
  } catch {
    return "";
  }
}

export function saveToken(token: string) {
  try {
    if (token) localStorage.setItem(TOKEN_KEY, token);
    else localStorage.removeItem(TOKEN_KEY);
  } catch {
    /* storage unavailable */
  }
}

export class ApiError extends Error {
  readonly status: number;

  constructor(status: number, message: string) {
    super(message);
    this.name = "ApiError";
    this.status = status;
  }
}

function authHeaders(): Record<string, string> {
  const token = getToken();
  return token ? { Authorization: `Bearer ${token}` } : {};
}

function withToken(path: string): string {
  const token = getToken();
  return token ? `${path}?token=${encodeURIComponent(token)}` : path;
}

async function request<T>(path: string, init: RequestInit = {}): Promise<T> {
  const response = await fetch(path, {
    ...init,
    headers: {
      ...authHeaders(),
      ...(init.body ? { "Content-Type": "application/json" } : {}),
      ...(init.headers ?? {}),
    },
  });
  if (!response.ok) {
    let message = response.statusText;
    try {
      const body = (await response.json()) as { error?: string };
      if (body.error) message = body.error;
    } catch {
      /* not JSON */
    }
    throw new ApiError(response.status, message || `HTTP ${response.status}`);
  }
  return (await response.json()) as T;
}

export const api = {
  list: () => request<ProcessRecord[]>("/api/processes"),
  setup: () => request<SetupStatus>("/api/setup"),
  setupAction: (action: SetupAction, only: string[] = []) =>
    request<SetupStart>("/api/setup", {
      method: "POST",
      body: JSON.stringify({ action, only }),
    }),
  cancelSetup: () =>
    request<{ cancelling: boolean }>("/api/setup/cancel", { method: "POST" }),
  setupProgress: () => request<SetupProgress | null>("/api/setup/progress"),
  create: (payload: CreateProcessRequest) =>
    request<ProcessRecord[]>("/api/processes", {
      method: "POST",
      body: JSON.stringify(payload),
    }),
  browse: (path?: string) => {
    const query = path ? `?path=${encodeURIComponent(path)}` : "";
    return request<FsListing>(`/api/fs${query}`);
  },
  action: (id: number, action: Action) =>
    request<{ ok: boolean }>(`/api/processes/${id}/${action}`, { method: "POST" }),
  input: (id: number, line: string) =>
    request<{ ok: boolean }>(`/api/processes/${id}/input`, {
      method: "POST",
      body: JSON.stringify({ line }),
    }),
  logUrl(id: number): string {
    return withToken(`/api/logs/${id}`);
  },
  eventsUrl(): string {
    return withToken("/api/events");
  },
};
