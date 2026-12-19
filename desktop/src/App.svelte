<script lang="ts">
  import { onMount } from "svelte";
  import { store } from "./lib/store.svelte";
  import { api, formatBytes, formatCPU, type Project } from "./lib/api";
  import ProjectView from "./lib/ProjectView.svelte";
  import PortsView from "./lib/PortsView.svelte";
  import DiskView from "./lib/DiskView.svelte";
  import ActivityView from "./lib/ActivityView.svelte";
  import SettingsView from "./lib/SettingsView.svelte";
  import CleanupSheet from "./lib/CleanupSheet.svelte";
  import { tools } from "./lib/api";
  import { settings, applyTheme } from "./lib/settings";
  import { getCurrentWebview } from "@tauri-apps/api/webview";
  import { open } from "@tauri-apps/plugin-dialog";
  import Icon from "./lib/Icon.svelte";

  let selection = $state<string | null>(null);
  // Selection is a project name or one of the tool pages.
  const pages = [
    { id: "@ports", label: "Ports", icon: "logs" },
    { id: "@disk", label: "Disk usage", icon: "box" },
    { id: "@activity", label: "Activity", icon: "file" },
    { id: "@settings", label: "Settings", icon: "more" },
  ];
  let cleanup = $state<{ project: string | null } | null>(null);
  let dropping = $state(false);

  async function up(path: string) {
    await store.run(path, async () => { const f = await tools.composeUp(path); selection = f.name; });
  }
  async function openCompose() {
    const picked = await open({ title: "Open a compose file or a folder with one", filters: [{ name: "Compose file", extensions: ["yaml", "yml"] }] });
    if (typeof picked === "string") up(picked);
  }

  onMount(async () => {
    applyTheme(settings.theme);
    await store.start();
    if (store.select) selection = store.select.split("/")[0];
    // Dropping a compose file or folder on the window starts it, like "Open With".
    await getCurrentWebview().onDragDropEvent((e) => {
      if (e.payload.type === "over" || e.payload.type === "enter") dropping = true;
      else if (e.payload.type === "leave") dropping = false;
      else if (e.payload.type === "drop") { dropping = false; if (e.payload.paths[0]) up(e.payload.paths[0]); }
    });
  });

  let current = $derived(store.projects.find((p) => p.name === selection) ?? null);
  function dot(p: Project) {
    if (store.busy.has(p.name)) return "busy";
    if (p.broken) return "broken";
    return p.running === 0 ? "stopped" : p.running === p.containers.length ? "running" : "partial";
  }
  function move(e: KeyboardEvent) {
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
    e.preventDefault();
    const i = store.projects.findIndex((p) => p.name === selection);
    const n = store.projects[Math.max(0, Math.min(store.projects.length - 1, i + (e.key === "ArrowDown" ? 1 : -1)))];
    if (n) selection = n.name;
  }
  let conn = $derived(store.connection);
</script>

<div class="window">
  <aside class="sidebar">
    <div class="titlebar" data-tauri-drag-region></div>
    <nav class="tools" aria-label="Tools">
      {#each pages as pg}
        <button class="item" class:sel={selection === pg.id} onclick={() => (selection = pg.id)}>{pg.label}</button>
      {/each}
    </nav>
    <div class="section"><span>Projects</span><button class="add" title="Open a compose file" aria-label="Open a compose file" onclick={openCompose}>+</button></div>
    <div class="list" role="listbox" aria-label="Projects" tabindex="0" onkeydown={move}>
      {#each store.projects as p (p.name)}
        <div class="item" class:sel={selection === p.name} role="option" aria-selected={selection === p.name}
             onclick={() => (selection = p.name)} onkeydown={() => {}} tabindex="-1">
          <span class="dot {dot(p)}"></span>
          <div class="names">
            <div class="name">{p.name}</div>
            <div class="sub" class:bad={p.broken}>{p.broken ? "Compose file missing" : `${p.running} of ${p.containers.length} running`}</div>
          </div>
        </div>
      {/each}
    </div>
    <div class="machine">
      {#if store.composeIssue}<div class="warn">{store.composeIssue}</div>{/if}
      <div class="mrow">
        <div>
          {#if conn === "Connecting"}
            <div class="state"><span class="dot busy"></span>Connecting…</div>
          {:else if "Connected" in conn}
            <div class="state" title="{conn.Connected.socket}, API {conn.Connected.api_version}"><span class="dot running"></span>Runtime connected</div>
          {:else}
            <div class="state" title={conn.Disconnected.reason}><span class="dot partial"></span>{({ NoRuntime: "No runtime", PermissionDenied: "Permission denied", Unreachable: "Runtime disconnected" } as Record<string, string>)[conn.Disconnected.kind] ?? "Disconnected"}</div>
          {/if}
          <div class="sum">{store.runningContainers} running{store.total ? `, CPU ${formatCPU(store.total.cpu)}, ${formatBytes(store.total.mem)}` : ""}</div>
        </div>
        <button class="icon" title="Refresh now" aria-label="Refresh now" onclick={() => api.resyncNow()}><Icon name="refresh" /></button>
      </div>
    </div>
  </aside>

  <main>
    <div class="titlebar" data-tauri-drag-region></div>
    {#if selection === "@ports"}<PortsView />
    {:else if selection === "@disk"}<DiskView onCleanup={(p) => (cleanup = { project: p })} />
    {:else if selection === "@activity"}<ActivityView />
    {:else if selection === "@settings"}<SettingsView />
    {:else if current}
      <ProjectView project={current} home={store.home} pick={store.select?.split("/")[1] ?? null} onCleanup={(p) => (cleanup = { project: p })} />
    {:else if typeof conn === "object" && "Disconnected" in conn && store.projects.length === 0 && conn.Disconnected.kind === "NoRuntime"}
      <div class="empty">
        <h2>No container runtime found</h2>
        <p>DevDock needs Docker, OrbStack, Colima or Podman running on this computer. Start one and DevDock connects on its own.</p>
      </div>
    {:else}
      <div class="empty">
        <h2>{store.projects.length ? "Select a project" : "No compose projects"}</h2>
        <p>{store.projects.length ? "Pick one on the left to see its containers, usage and logs." : "Open a compose file with + or drop one here to start it."}</p>
      </div>
    {/if}
    {#if dropping}<div class="drop">Drop a compose file or folder to start it</div>{/if}
    {#if cleanup}<CleanupSheet project={cleanup.project} onClose={() => (cleanup = null)} />{/if}
    {#if store.error}
      <div class="toast" role="alert">{store.error}<button class="btn" onclick={() => (store.error = null)}>Dismiss</button></div>
    {/if}
  </main>
</div>

<style>
  .window { display: grid; grid-template-columns: 250px 1fr; height: 100%; }
  .titlebar { height: 38px; flex: none; }
  .sidebar { display: flex; flex-direction: column; background: var(--sidebar); border-right: 1px solid var(--hairline); min-width: 0; }
  .section { display: flex; align-items: center; justify-content: space-between; padding: 10px 14px 4px 18px; font-size: 11px; font-weight: 600; color: var(--ink-faint); }
  .add { border: 0; background: none; color: var(--ink-soft); font-size: 16px; line-height: 1; padding: 0 4px; border-radius: 4px; }
  .add:hover { color: var(--accent); }
  .tools { display: flex; flex-direction: column; padding: 0 10px; }
  .tools .item { border: 0; background: none; text-align: left; font-weight: 500; padding: 5px 10px; }
  .drop { position: absolute; inset: 12px; display: grid; place-items: center; border: 2px dashed var(--accent); border-radius: 14px;
          background: color-mix(in srgb, var(--accent-wash) 80%, transparent); color: var(--accent); font-weight: 600; z-index: 10; pointer-events: none; }
  .list { flex: 1; overflow: auto; padding: 0 10px; outline: none; }
  .item { display: flex; align-items: center; gap: 10px; padding: 6px 10px; border-radius: 7px; }
  .item.sel { background: color-mix(in srgb, var(--accent) 22%, transparent); }
  .list:focus-visible .item.sel { outline: 2px solid var(--accent); }
  .names { min-width: 0; }
  .name { font-weight: 500; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .sub { font-size: 11px; color: var(--ink-soft); } .sub.bad { color: var(--danger); }
  .dot { width: 7px; height: 7px; border-radius: 50%; flex: none; background: var(--idle); display: inline-block; }
  .dot.running { background: var(--running); } .dot.partial, .dot.busy { background: var(--partial); } .dot.broken { background: var(--danger); }
  .machine { margin: 10px; padding: 10px; border-radius: 10px; background: var(--panel); border: 1px solid var(--hairline); }
  .mrow { display: flex; align-items: flex-start; justify-content: space-between; gap: 8px; }
  .state { display: flex; align-items: center; gap: 6px; font-weight: 500; font-size: 12px; }
  .sum { margin-top: 3px; font-size: 11px; color: var(--ink-soft); font-variant-numeric: tabular-nums; }
  .warn { font-size: 11px; color: var(--partial); margin-bottom: 6px; }
  .icon { border: 0; background: none; color: var(--accent); padding: 2px; }
  main { position: relative; display: flex; flex-direction: column; background: var(--canvas); min-width: 0; overflow: hidden; }
  main .titlebar { position: absolute; inset: 0 0 auto 0; height: 18px; z-index: 1; }
  .empty { margin: auto; text-align: center; max-width: 380px; color: var(--ink-soft); }
  .empty h2 { color: var(--ink); font-size: 17px; margin: 0 0 6px; }
  .toast { position: absolute; bottom: 16px; left: 50%; transform: translateX(-50%); display: flex; gap: 12px; align-items: center;
           padding: 8px 8px 8px 14px; border-radius: 10px; background: var(--danger-wash); color: var(--danger); border: 1px solid var(--hairline); }
</style>
