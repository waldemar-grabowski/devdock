<script lang="ts">
  import { api, formatBytes, formatCPU, abbreviate, type Project, type Workspace, type Container } from "./api";
  import { store } from "./store.svelte";
  import Icon from "./Icon.svelte";
  import Pill, { type RunState } from "./Pill.svelte";
  import Metric from "./Metric.svelte";
  import LogPanel from "./LogPanel.svelte";

  let { project, home, pick = null, onCleanup }: { project: Project; home: string | null; pick?: string | null; onCleanup: (p: string) => void } = $props();
  import { tools } from "./api";
  import { writeText } from "@tauri-apps/plugin-clipboard-manager";
  let copied = $state<string | null>(null);
  async function copyShell(id: string) {
    try { await writeText(await tools.shellCommand(id)); copied = id; setTimeout(() => (copied = null), 1500); }
    catch (e) { store.error = String(e); }
  }

  let selected = $state<string | null>(null);
  let workspace = $state<Workspace | null>(null);
  let menuOpen = $state(false);
  let confirmDown = $state(false);

  $effect(() => { project.name; selected = project.containers.find((c) => c.service === pick)?.id ?? null; });
  $effect(() => {
    const dir = project.working_dir;
    workspace = null;
    if (dir) api.inspectWorkspace(dir).then((w) => (workspace = w), () => {});
  });

  function runState(p: Project): RunState {
    if (store.busy.has(p.name)) return "busy";
    if (p.broken) return "broken";
    if (p.running === 0) return "stopped";
    return p.running === p.containers.length ? "running" : "partial";
  }
  function containerState(c: Container): RunState {
    if (store.busy.has(c.id)) return "busy";
    return ({ running: "running", restarting: "partial", paused: "partial", created: "partial", dead: "broken" } as Record<string, RunState>)[c.state] ?? "stopped";
  }
  const ports = (c: Container) => c.ports.filter((b) => b.host_port > 0);
  let published = $derived([...new Set(project.containers.flatMap((c) => ports(c).map((b) => b.host_port)))].sort((a, b) => a - b));
  let usage = $derived(store.projectUsage(project));
  let busy = $derived(store.busy.has(project.name));
  let selectedContainer = $derived(project.containers.find((c) => c.id === selected) ?? null);
  let kinds = $derived([...new Set(workspace?.manifests.map((m) => m.kind) ?? [])].join(", "));
</script>

<div class="page">
  <header class="head">
    <div class="glyph"><Icon name="box" size={22} /></div>
    <div class="titles">
      <div class="row">
        <h1>{project.name}</h1>
        <Pill state={runState(project)} />
      </div>
      <div class="meta">
        {#if project.working_dir}<span class="selectable" title={project.working_dir}>{abbreviate(project.working_dir, home)}</span>{/if}
        {#if project.config_files.length}
          <span title={project.config_files.join("\n")}><Icon name="file" size={12} /> {project.config_files.map((f) => f.split("/").pop()).join(" + ")}</span>
        {/if}
        {#if workspace?.git}
          {@const g = workspace.git}
          <span><Icon name="branch" size={12} /> {g.branch ?? "detached"}</span>
          {#if g.upstream && g.ahead + g.behind > 0}<span>↑{g.ahead} ↓{g.behind}</span>{/if}
          {#if g.conflicts}<span class="danger">{g.conflicts} conflicts</span>{/if}
          {#if g.changed}<span class="warn">{g.changed} changed</span>{/if}
          {#if g.untracked}<span>{g.untracked} untracked</span>{/if}
        {/if}
        {#if kinds}<span class="chip">{kinds}</span>{/if}
      </div>
    </div>
    <div class="actions">
      <button class="btn" disabled={busy || project.running === project.containers.length} onclick={() => store.projectAction(project.name, "start")}><Icon name="play" size={11} />Start</button>
      <button class="btn" disabled={busy || project.running === 0} onclick={() => store.projectAction(project.name, "stop")}><Icon name="stop" size={11} />Stop</button>
      <button class="btn" disabled={busy} onclick={() => store.projectAction(project.name, "restart")}><Icon name="restart" size={12} />Restart</button>
      <div class="menu-anchor">
        <button class="btn" disabled={busy} aria-haspopup="menu" aria-expanded={menuOpen} aria-label="More actions" onclick={() => (menuOpen = !menuOpen)}><Icon name="more" /></button>
        {#if menuOpen}
          <div class="menu" role="menu">
            <button role="menuitem" onclick={() => { menuOpen = false; onCleanup(project.name); }}>Clean up…</button>
            <button role="menuitem" class="danger" onclick={() => { menuOpen = false; confirmDown = true; }}>Down…</button>
          </div>
        {/if}
      </div>
    </div>
  </header>

  {#if confirmDown}
    <div class="confirm" role="alertdialog" aria-label="Confirm compose down">
      <div>
        <strong>Run docker compose down for {project.name}?</strong>
        <p>Removes its containers and networks. Volumes are kept.</p>
      </div>
      <button class="btn" onclick={() => (confirmDown = false)}>Cancel</button>
      <button class="btn primary" onclick={() => { confirmDown = false; store.down(project.name); }}>Down</button>
    </div>
  {/if}

  <div class="metrics">
    <Metric label="Containers" value="{project.running} / {project.containers.length}"
            foot={project.running ? `${project.running} running` : "None running"}
            footColor={project.running ? "var(--running)" : "var(--ink-soft)"} />
    <Metric label="CPU" value={usage ? formatCPU(usage.cpu) : "–"} foot="Sum of all containers"
            series={store.cpu[project.name] ?? []} color="var(--running)" />
    <Metric label="Memory" value={usage ? formatBytes(usage.mem) : "–"} foot={usage ? `Limit ${formatBytes(usage.limit)}` : null}
            series={store.mem[project.name] ?? []} />
    <Metric label="Published ports" value={String(published.length)}
            foot={published.length ? published.slice(0, 4).join(", ") + (published.length > 4 ? "…" : "") : "None"} />
  </div>

  <section class="panel">
    <header class="panel-head"><Icon name="box" /><h2>Containers</h2><span class="badge">{project.containers.length}</span></header>
    <div role="listbox" aria-label="Containers">
      {#each project.containers as c (c.id)}
        {@const st = containerState(c)}
        {@const u = store.usage[c.id]}
        <div class="crow" class:sel={selected === c.id} role="option" aria-selected={selected === c.id} tabindex="0"
             onclick={() => (selected = selected === c.id ? null : c.id)}
             onkeydown={(e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); selected = selected === c.id ? null : c.id; } }}>
          <span class="dot {st}"></span>
          <div class="cname"><div>{c.service}</div><small>{c.name}</small></div>
          <div class="cpill"><Pill state={st} text={st === "busy" ? null : c.state[0].toUpperCase() + c.state.slice(1)} /></div>
          <div class="fig"><small>CPU</small>{u ? formatCPU(u.cpu_percent) : "–"}</div>
          <div class="fig"><small>Memory</small>{u ? formatBytes(u.memory_bytes) : "–"}</div>
          <div class="fig ports"><small>Ports</small>
            {#each ports(c) as b}<a href="http://localhost:{b.host_port}" target="_blank" rel="noreferrer" onclick={(e) => e.stopPropagation()}>{b.host_port}→{b.container_port}</a>{:else}–{/each}
          </div>
          <div class="cact">
            {#if c.state === "running"}
              <button class="btn" disabled={store.busy.has(c.id)} onclick={(e) => { e.stopPropagation(); store.containerAction(c.id, "stop"); }}>Stop</button>
              <button class="btn" disabled={store.busy.has(c.id)} onclick={(e) => { e.stopPropagation(); store.containerAction(c.id, "restart"); }}>Restart</button>
              <button class="btn" title="Copies the docker exec command for a shell in this container" onclick={(e) => { e.stopPropagation(); copyShell(c.id); }}>{copied === c.id ? "Copied" : "Copy shell command"}</button>
            {:else}
              <button class="btn" disabled={store.busy.has(c.id)} onclick={(e) => { e.stopPropagation(); store.containerAction(c.id, "start"); }}>Start</button>
            {/if}
          </div>
        </div>
      {/each}
    </div>
  </section>

  <LogPanel container={selectedContainer} />
</div>

<style>
  .page { display: flex; flex-direction: column; gap: var(--gap); padding: 18px; height: 100%; min-width: 0; overflow: auto; }
  .head { display: flex; align-items: flex-start; gap: 14px; }
  .glyph { width: 44px; height: 44px; border-radius: 11px; display: grid; place-items: center; flex: none;
           background: var(--accent-wash); color: var(--accent); }
  .titles { flex: 1; min-width: 0; }
  .row { display: flex; align-items: center; gap: 10px; }
  h1 { margin: 0; font-size: 22px; font-weight: 700; letter-spacing: -.01em; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .meta { display: flex; flex-wrap: wrap; gap: 4px 12px; margin-top: 4px; font-size: 12px; color: var(--ink-soft); }
  .meta span { display: inline-flex; align-items: center; gap: 4px; white-space: nowrap; }
  .meta .warn { color: var(--partial); } .meta .danger { color: var(--danger); }
  .chip { padding: 0 6px; border-radius: 99px; background: var(--panel-raised); }
  .actions { display: flex; gap: 6px; flex: none; }
  .menu-anchor { position: relative; }
  .menu { position: absolute; right: 0; top: 30px; z-index: 5; min-width: 150px; padding: 4px; border-radius: 8px;
          background: var(--panel); border: 1px solid var(--hairline); box-shadow: 0 8px 24px rgba(0,0,0,.25); }
  .menu button { display: block; width: 100%; text-align: left; padding: 4px 10px; border: 0; border-radius: 5px; background: none; }
  .menu button:hover { background: var(--accent); color: #fff; }
  .danger { color: var(--danger); }
  .confirm { display: flex; align-items: center; gap: 8px; padding: 12px 14px; border-radius: var(--radius);
             background: var(--danger-wash); border: 1px solid var(--hairline); }
  .confirm div { flex: 1; } .confirm p { margin: 2px 0 0; color: var(--ink-soft); }
  .metrics { display: grid; grid-template-columns: repeat(4, minmax(0, 1fr)); gap: var(--gap); }
  .panel { background: var(--panel); border: 1px solid var(--hairline); border-radius: var(--radius); padding-bottom: 6px; flex: none; }
  .panel-head { display: flex; align-items: center; gap: 8px; height: 40px; padding: 0 14px; color: var(--accent); }
  h2 { margin: 0; font-size: 13px; font-weight: 600; color: var(--ink); }
  .badge { font-size: 11px; font-weight: 600; padding: 1px 6px; border-radius: 99px; background: var(--panel-raised); color: var(--ink-soft); }
  .crow { display: grid; grid-template-columns: 7px minmax(120px, 1fr) 110px 66px 74px 110px auto; align-items: center; gap: 12px;
          padding: 8px 14px; border-top: 1px solid var(--hairline); position: relative; }
  .crow:hover { background: var(--panel-raised); }
  .crow.sel { background: var(--accent-wash); box-shadow: inset 2px 0 var(--accent); }
  .dot { width: 7px; height: 7px; border-radius: 50%; background: var(--idle); }
  .dot.running { background: var(--running); box-shadow: 0 0 0 3px color-mix(in srgb, var(--running) 25%, transparent); }
  .dot.partial, .dot.busy { background: var(--partial); } .dot.broken { background: var(--danger); }
  .cname { min-width: 0; } .cname div { font-weight: 500; }
  small { display: block; font-size: 10.5px; color: var(--ink-faint); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .fig { font-size: 12px; font-weight: 500; font-variant-numeric: tabular-nums; }
  .ports a { color: var(--info); text-decoration: none; margin-right: 6px; cursor: pointer; }
  .cact { display: flex; gap: 4px; justify-content: flex-end; opacity: 0; }
  .crow:hover .cact, .crow.sel .cact, .crow:focus-within .cact { opacity: 1; }
  @media (max-width: 1100px) { .metrics { grid-template-columns: repeat(2, minmax(0, 1fr)); } }
</style>
