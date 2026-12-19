// Types mirror devdock-ffi's records (serde, snake_case). Commands are thin wrappers.
import { invoke, Channel } from "@tauri-apps/api/core";

export type PortBinding = { host_ip: string; host_port: number; container_port: number; protocol: string };
export type Container = { id: string; name: string; service: string; state: string; status: string; ports: PortBinding[] };
export type Project = { name: string; working_dir: string | null; config_files: string[]; broken: string | null; containers: Container[]; running: number };
export type FailureKind = "NoRuntime" | "PermissionDenied" | "Unreachable" | "ComposeUnavailable" | "ProjectBroken" | "Other";
export type Connection =
  | "Connecting"
  | { Connected: { socket: string; api_version: string } }
  | { Disconnected: { reason: string; retry_in_ms: number; kind: FailureKind } };
export type Usage = { id: string; cpu_percent: number; memory_bytes: number; memory_limit_bytes: number };
export type GitStatus = { branch: string | null; upstream: string | null; ahead: number; behind: number; changed: number; untracked: number; conflicts: number };
export type Workspace = { git: GitStatus | null; manifests: { file: string; kind: string }[] };
export type LogEvent =
  | { type: "lines"; lines: string[] }
  | { type: "position"; ts: string; count: number }
  | { type: "end"; error: string | null };
export type Action = "start" | "stop" | "restart";

export const api = {
  setStats: (on: boolean) => invoke<void>("set_stats", { on }),
  resyncNow: () => invoke<void>("resync_now"),
  composeSupport: () => invoke<string>("compose_support"),
  inspectWorkspace: (dir: string) => invoke<Workspace>("inspect_workspace", { dir }),
  projectAction: (name: string, action: Action) => invoke<void>("project_action", { name, action }),
  containerAction: (id: string, action: Action) => invoke<void>("container_action", { id, action }),
  composeDown: (name: string) => invoke<void>("compose_down", { name }),
  followLogs(container: string | null, onEvent: (e: LogEvent) => void, tail = 500, resumeTs: string | null = null, resumeCount = 0) {
    const ch = new Channel<LogEvent>();
    ch.onmessage = onEvent;
    return invoke<void>("follow_logs", { container, tail, resumeTs, resumeCount, onEvent: ch });
  },
};

export function formatBytes(b: number): string {
  const u = ["B", "KB", "MB", "GB", "TB"];
  let i = 0;
  while (b >= 1024 && i < u.length - 1) { b /= 1024; i++; }
  return `${b < 10 && i > 0 ? b.toFixed(1) : Math.round(b)} ${u[i]}`;
}
export const formatCPU = (p: number) => (p < 10 ? `${p.toFixed(1)}%` : `${Math.round(p)}%`);
export function abbreviate(path: string, home: string | null): string {
  return home && path.startsWith(home) ? "~" + path.slice(home.length) : path;
}
