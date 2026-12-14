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

export type HealthStatus = "unknown" | "healthy" | "unhealthy";
export type HealthKind = "http" | "tcp" | "command";

export interface HealthReport {
  status: HealthStatus;
  kind: HealthKind;
  target: string;
  checks: number;
  failures: number;
  restarts: number;
  last_check_at: number;
  last_ok_at: number | null;
  detail: string | null;
}

export interface SettingInfo {
  key: string;
  default: string;
  description: string;
}

export interface ConfigSnapshot {
  values: Record<string, string>;
  settings: SettingInfo[];
}

export interface ConfigWrite {
  ok: boolean;
  restart_required: boolean;
}

export interface DoctorCheck {
  level: "ok" | "warn" | "fail";
  name: string;
  text: string;
}

export interface DoctorReport {
  checks: DoctorCheck[];
}

export interface PortEntry {
  id: number;
  name: string;
  host: number;
  container: number | null;
  source: "container" | "env";
  state: "listening" | "closed" | "stopped";
}

export interface PortReport {
  ports: PortEntry[];
}

export interface LogLine {
  err: boolean;
  line: string;
}

export interface LogSearch {
  lines: LogLine[];
  total: number;
}

export interface ContainerSpec {
  image: string;
  engine: string | null;
  name: string | null;
  command: string[];
  ports: string[];
  volumes: string[];
  network: string | null;
  pull: string | null;
  workdir: string | null;
  user: string | null;
  healthcheck: string | null;
  health_interval: string | null;
  memory: string | null;
  cpus: string | null;
  depends_on: string[];
  extra_args: string[];
}

export interface ProcessModule {
  name: string;
  script: string;
  args: string[];
  env: Record<string, string>;
  enabled: boolean;
  status: ProcStatus;
  pid: number | null;
  restarts: number;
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
  modules: ProcessModule[];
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
  containers?: ContainerSpec[];
  health?: HealthReport | null;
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
  /** Replace the module list of one app. */
  setModules: (
    id: number,
    modules: Array<{
      name: string;
      script: string;
      enabled: boolean;
      args: string[];
      env: Record<string, string>;
    }>,
  ) =>
    request<{ ok: boolean }>(`/api/processes/${id}/modules`, {
      method: "POST",
      body: JSON.stringify({ modules }),
    }),
  setModule: (id: number, name: string, enabled: boolean) =>
    request<{ ok: boolean }>(
      `/api/processes/${id}/modules/${encodeURIComponent(name)}/${enabled ? "enable" : "disable"}`,
      { method: "POST" },
    ),
  input: (id: number, line: string) =>
    request<{ ok: boolean }>(`/api/processes/${id}/input`, {
      method: "POST",
      body: JSON.stringify({ line }),
    }),
  logUrl(id: number): string {
    return withToken(`/api/logs/${id}`);
  },
  searchLogs: (id: number, query: { grep: string; lines: number; errors: boolean }) => {
    const params = new URLSearchParams();
    if (query.grep.trim()) params.set("grep", query.grep.trim());
    params.set("lines", String(query.lines));
    if (query.errors) params.set("errors", "1");
    return request<LogSearch>(`/api/logs/${id}/search?${params.toString()}`);
  },
  secrets: () => request<{ names: string[] }>("/api/secrets"),
  setSecret: (name: string, value: string) =>
    request<{ ok: boolean }>("/api/secrets", {
      method: "POST",
      body: JSON.stringify({ name, value }),
    }),
  deleteSecret: (name: string) =>
    request<{ ok: boolean }>("/api/secrets/delete", {
      method: "POST",
      body: JSON.stringify({ name }),
    }),
  /**
   * The card picture Discord receives, drawn from the alert design.
   *
   * The token goes in a header and the picture comes back as a blob URL, so
   * no token ever lands in a URL, the browser history or a server log.
   */
  async cardImage(query: {
    event: string;
    name?: string;
    message?: string;
    size?: string;
    bg?: string;
    accent?: string;
    revision?: number;
  }): Promise<string> {
    const params = new URLSearchParams();
    params.set("event", query.event);
    if (query.name) params.set("name", query.name);
    if (query.message) params.set("message", query.message);
    if (query.size) params.set("size", query.size);
    if (query.bg) params.set("bg", query.bg);
    // An empty accent means the colour of the event, which the daemon decides.
    if (query.accent !== undefined) params.set("accent", query.accent);
    if (query.revision !== undefined) params.set("v", String(query.revision));
    const response = await fetch(`/api/alert/card.png?${params.toString()}`, {
      headers: authHeaders(),
      cache: "no-store",
    });
    if (!response.ok) {
      throw new ApiError(response.status, "cannot draw the alert card");
    }
    return URL.createObjectURL(await response.blob());
  },
  config: () => request<ConfigSnapshot>("/api/config"),
  setConfig: (key: string, value: string) =>
    request<ConfigWrite>("/api/config", {
      method: "POST",
      body: JSON.stringify({ key, value }),
    }),
  doctor: () => request<DoctorReport>("/api/doctor"),
  ports: () => request<PortReport>("/api/ports"),
  eventsUrl(): string {
    return withToken("/api/events");
  },
};
