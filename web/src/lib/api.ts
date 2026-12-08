export type ProcStatus =
  | "launching"
  | "online"
  | "stopping"
  | "stopped"
  | "errored"
  | "one-launch-status";

export interface ProcessRecord {
  id: number;
  name: string;
  namespace: string;
  pid: number | null;
  pids: number[];
  status: ProcStatus;
  restart_count: number;
  unstable_restarts: number;
  uptime: number;
  cpu: number;
  memory: number;
  exec_mode: "fork" | "cluster";
  script: string;
  cwd: string;
  instances: number;
  out_log_path: string;
  err_log_path: string;
}

export interface LogEvent {
  channel: "log_out" | "log_err" | "process" | "msg" | "daemon";
  id?: number;
  name?: string;
  line?: string;
  event?: string;
  message?: string;
}

export type Action = "restart" | "stop" | "reload" | "delete";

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
  action: (id: number, action: Action) =>
    request<{ ok: boolean }>(`/api/processes/${id}/${action}`, { method: "POST" }),
  logUrl(id: number): string {
    const token = getToken();
    const query = token ? `?token=${encodeURIComponent(token)}` : "";
    return `/api/logs/${id}${query}`;
  },
};
