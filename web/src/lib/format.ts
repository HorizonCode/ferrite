import type { ProcessRecord } from "$lib/api";

export function formatUptime(ms: number): string {
  if (!ms) return "—";
  const seconds = Math.floor(ms / 1000);
  if (seconds < 60) return `${seconds}s`;
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return `${minutes}m ${seconds % 60}s`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours}h ${minutes % 60}m`;
  return `${Math.floor(hours / 24)}d ${hours % 24}h`;
}

export function formatDuration(ms: number): string {
  if (ms < 1000) return `${Math.max(0, Math.round(ms))}ms`;
  return formatUptime(ms);
}

export function formatTimestamp(ms: number): string {
  if (!ms) return "—";
  return new Date(ms).toLocaleString([], { dateStyle: "medium", timeStyle: "short" });
}

export function formatMemory(bytes: number): string {
  if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
  return `${(bytes / 1024 / 1024 / 1024).toFixed(2)} GB`;
}

export function formatCpu(value: number): string {
  return value < 10 ? `${value.toFixed(1)}%` : `${value.toFixed(0)}%`;
}

export function formatClock(date: Date): string {
  return date.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" });
}

export function statusLabel(status: string): string {
  return status.replaceAll("-", " ");
}

export function isRunning(record: ProcessRecord): boolean {
  return (
    record.status === "online" ||
    record.status === "launching" ||
    record.status === "building" ||
    record.status === "pulling"
  );
}

export function sparkHeights(record: ProcessRecord): number[] {
  const samples = (record.history ?? []).slice(-18);
  if (samples.length === 0) return [];
  const max = Math.max(...samples.map((sample) => sample.cpu), 0.1);
  return samples.map((sample) => Math.max(8, Math.round((sample.cpu / max) * 100)));
}
