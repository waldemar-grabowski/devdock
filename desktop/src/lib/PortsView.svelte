<script lang="ts">
  import { onMount, onDestroy } from "svelte";
  import { tools, type PortEntry } from "./api";
  import Pill from "./Pill.svelte";

  let ports = $state<PortEntry[]>([]);
  let error = $state<string | null>(null);
  let filter = $state("");
  let refreshed = $state<Date | null>(null);
  let timer: ReturnType<typeof setInterval>;

  async function refresh() {
    try { ports = await tools.ports(); error = null; refreshed = new Date(); } catch (e) { error = String(e); }
  }
  onMount(() => { refresh(); timer = setInterval(refresh, 3000); });
  onDestroy(() => clearInterval(timer));

  let shown = $derived(ports.filter((p) => !filter || `${p.port} ${p.process ?? ""} ${p.project ?? ""} ${p.service ?? ""}`.toLowerCase().includes(filter.toLowerCase())));
  let conflicts = $derived(ports.filter((p) => p.conflict).length);
</script>

<div class="page">
  <header>
    <div>
      <h1>Ports</h1>
      <p>Which process and which project holds each listening port on this computer. Refreshes every 3 seconds.</p>
    </div>
    <input type="search" placeholder="Filter by port, process or project" bind:value={filter} aria-label="Filter ports" />
  </header>
  {#if conflicts}<div class="note">{conflicts === 1 ? "1 port a project publishes is" : `${conflicts} ports projects publish are`} held by another process or not listening.</div>{/if}
  {#if error}<div class="note bad">Could not list ports: {error}</div>{/if}
  <section class="panel">
    <table>
      <thead><tr><th>Port</th><th>Held by</th><th>Address</th><th>Project</th><th>Service</th><th></th></tr></thead>
      <tbody>
        {#each shown as p (p.port)}
          <tr class:conflict={p.conflict}>
            <td class="num"><a href="http://localhost:{p.port}" target="_blank" rel="noreferrer">{p.port}</a></td>
            <td>{p.process ?? "–"}{#if p.pid}<small> pid {p.pid}</small>{/if}{#if p.held_by_runtime}<small> container runtime</small>{/if}</td>
            <td class="mono">{p.addresses.join(", ") || "–"}</td>
            <td>{p.project ?? "–"}</td>
            <td>{p.service ?? "–"}{#if p.container_port}<small> → {p.container_port}</small>{/if}</td>
            <td>{#if p.conflict}<Pill state="broken" text="Conflict" />{/if}</td>
          </tr>
        {:else}
          <tr><td colspan="6" class="empty">{ports.length ? "No port matches the filter." : "Nothing is listening."}</td></tr>
        {/each}
      </tbody>
    </table>
  </section>
  {#if refreshed}<p class="foot">Updated {refreshed.toLocaleTimeString()}</p>{/if}
</div>

<style>
  .page { padding: 18px; display: flex; flex-direction: column; gap: var(--gap); height: 100%; overflow: auto; }
  header { display: flex; align-items: flex-end; justify-content: space-between; gap: 16px; }
  h1 { margin: 0; font-size: 22px; font-weight: 700; }
  header p { margin: 4px 0 0; color: var(--ink-soft); max-width: 60ch; }
  input { width: 260px; height: 26px; padding: 0 8px; border-radius: 7px; border: 1px solid var(--hairline); background: var(--panel); color: var(--ink); font: inherit; }
  .panel { background: var(--panel); border: 1px solid var(--hairline); border-radius: var(--radius); overflow: hidden; }
  table { width: 100%; border-collapse: collapse; }
  th { text-align: left; font-size: 11px; font-weight: 500; color: var(--ink-faint); padding: 10px 14px; }
  td { padding: 8px 14px; border-top: 1px solid var(--hairline); }
  tr.conflict td { background: var(--danger-wash); }
  .num { font-variant-numeric: tabular-nums; font-weight: 600; }
  a { color: var(--info); text-decoration: none; cursor: pointer; }
  .mono { font-family: var(--mono); font-size: 12px; color: var(--ink-soft); }
  small { color: var(--ink-faint); margin-left: 6px; }
  .empty { text-align: center; color: var(--ink-soft); padding: 24px; }
  .note { padding: 10px 14px; border-radius: 10px; background: var(--partial-wash); color: var(--partial); }
  .note.bad { background: var(--danger-wash); color: var(--danger); }
  .foot { margin: 0; font-size: 11px; color: var(--ink-faint); }
</style>
