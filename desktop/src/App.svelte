<script lang="ts">
  import { onMount } from "svelte";
  import { store } from "./lib/store.svelte";
  import { api, formatBytes, formatCPU, type Project } from "./lib/api";
  import ProjectView from "./lib/ProjectView.svelte";
  import Icon from "./lib/Icon.svelte";

  let selection = $state<string | null>(null);
  onMount(async () => {
    await store.start();
    if (store.select) selection = store.select.split("/")[0];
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
    <div class="section">Projects</div>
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
    {#if current}
      <ProjectView project={current} home={store.home} pick={store.select?.split("/")[1] ?? null} />
    {:else if typeof conn === "object" && "Disconnected" in conn && store.projects.length === 0 && conn.Disconnected.kind === "NoRuntime"}
      <div class="empty">
        <h2>No container runtime found</h2>
        <p>DevDock needs Docker, OrbStack, Colima or Podman running on this computer. Start one and DevDock connects on its own.</p>
      </div>
    {:else}
      <div class="empty">
        <h2>{store.projects.length ? "Select a project" : "No compose projects"}</h2>
        <p>{store.projects.length ? "Pick one on the left to see its containers, usage and logs." : "Start a compose project and it shows up here."}</p>
      </div>
    {/if}
    {#if store.error}
      <div class="toast" role="alert">{store.error}<button class="btn" onclick={() => (store.error = null)}>Dismiss</button></div>
    {/if}
  </main>
</div>

<style>
  .window { display: grid; grid-template-columns: 250px 1fr; height: 100%; }
  .titlebar { height: 38px; flex: none; }
  .sidebar { display: flex; flex-direction: column; background: var(--sidebar); border-right: 1px solid var(--hairline); min-width: 0; }
  .section { padding: 6px 18px 4px; font-size: 11px; font-weight: 600; color: var(--ink-faint); }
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
