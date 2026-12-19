// App state: projects and connection from the engine's watcher, stats while visible, and the
// last three minutes of CPU and memory per project for the sparklines.
import { listen } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";
import { api, type Connection, type Project, type Usage, type Action } from "./api";

const CAPACITY = 90; // 3 minutes at 2 s

class Store {
  projects = $state<Project[]>([]);
  connection = $state<Connection>("Connecting");
  usage = $state<Record<string, Usage>>({});
  cpu = $state<Record<string, number[]>>({});
  mem = $state<Record<string, number[]>>({});
  busy = $state<Set<string>>(new Set());
  error = $state<string | null>(null);
  composeIssue = $state<string | null>(null);
  select = $state<string | null>(null);
  home = $state<string | null>(null);

  get connected() { return typeof this.connection === "object" && "Connected" in this.connection; }
  get runningContainers() { return this.projects.reduce((n, p) => n + p.running, 0); }

  projectUsage(p: Project) {
    const us = p.containers.map((c) => this.usage[c.id]).filter(Boolean);
    if (!us.length) return null;
    return { cpu: us.reduce((a, u) => a + u.cpu_percent, 0), mem: us.reduce((a, u) => a + u.memory_bytes, 0),
             limit: Math.max(...us.map((u) => u.memory_limit_bytes)) };
  }
  get total() {
    const us = Object.values(this.usage);
    return us.length ? { cpu: us.reduce((a, u) => a + u.cpu_percent, 0), mem: us.reduce((a, u) => a + u.memory_bytes, 0) } : null;
  }

  async start() {
    await listen<Project[]>("projects", (e) => (this.projects = e.payload));
    await listen<Connection>("connection", (e) => (this.connection = e.payload));
    await listen<Usage[]>("stats", (e) => this.record(e.payload));
    const snap = await invoke<{ connection: Connection | null; projects: Project[]; select: string | null; home: string | null; theme: string | null }>("snapshot");
    if (snap.connection) this.connection = snap.connection;
    if (snap.projects.length) this.projects = snap.projects;
    this.select = snap.select; this.home = snap.home;
    if (snap.theme) document.documentElement.dataset.theme = snap.theme;
    api.composeSupport().then(() => (this.composeIssue = null), (e) => (this.composeIssue = String(e)));
    // Stats only while the window is visible.
    const sync = () => api.setStats(document.visibilityState === "visible");
    document.addEventListener("visibilitychange", sync);
    sync();
  }

  private record(list: Usage[]) {
    this.usage = Object.fromEntries(list.map((u) => [u.id, u]));
    const push = (key: string, c: number, m: number) => {
      this.cpu[key] = [...(this.cpu[key] ?? []), c].slice(-CAPACITY);
      this.mem[key] = [...(this.mem[key] ?? []), m].slice(-CAPACITY);
    };
    for (const p of this.projects) { const u = this.projectUsage(p); if (u) push(p.name, u.cpu, u.mem); }
  }

  async run(key: string, f: () => Promise<void>) {
    this.busy = new Set(this.busy).add(key);
    try { await f(); } catch (e) { this.error = String(e); }
    finally { const b = new Set(this.busy); b.delete(key); this.busy = b; }
  }
  projectAction = (name: string, a: Action) => this.run(name, () => api.projectAction(name, a));
  containerAction = (id: string, a: Action) => this.run(id, () => api.containerAction(id, a));
  down = (name: string) => this.run(name, () => api.composeDown(name));
}

export const store = new Store();
