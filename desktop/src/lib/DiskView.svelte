<script lang="ts">
  import { onMount } from "svelte";
  import { tools, formatBytes, type DiskReport } from "./api";
  import Metric from "./Metric.svelte";

  let { onCleanup }: { onCleanup: (project: string | null) => void } = $props();
  let report = $state<DiskReport | null>(null);
  let scanning = $state(false);
  let error = $state<string | null>(null);

  async function scan() {
    scanning = true; error = null;
    try { report = await tools.disk(); } catch (e) { error = String(e); } finally { scanning = false; }
  }
  onMount(scan);
  let max = $derived(Math.max(1, ...(report?.projects.map((p) => p.total_bytes) ?? [1])));
</script>

<div class="page">
  <header>
    <div>
      <h1>Disk usage</h1>
      <p>Space used by each project's containers, images and volumes. Shared images count toward every project that uses them.</p>
    </div>
    <div class="acts">
      <button class="btn" onclick={scan} disabled={scanning}>{scanning ? "Scanning…" : "Scan again"}</button>
      <button class="btn" onclick={() => onCleanup(null)}>Clean up everything…</button>
    </div>
  </header>
  {#if error}<div class="note">Could not read disk usage: {error}</div>{/if}
  {#if report}
    <div class="metrics">
      <Metric label="Images" value={formatBytes(report.images_total_bytes)} />
      <Metric label="Volumes" value={formatBytes(report.volumes_total_bytes)} />
      <Metric label="Containers" value={formatBytes(report.containers_total_bytes)} />
      <Metric label="Build cache" value={formatBytes(report.build_cache_bytes)} foot="{formatBytes(report.build_cache_reclaimable_bytes)} can be freed" />
    </div>
    <section class="panel">
      {#each [...report.projects].sort((a, b) => b.total_bytes - a.total_bytes) as p (p.project)}
        <div class="row">
          <div class="name">{p.project}</div>
          <div class="bar" role="img" aria-label="{formatBytes(p.total_bytes)} of the largest project's {formatBytes(max)}">
            <span class="img" style:width="{(p.images_exclusive_bytes / max) * 100}%"></span>
            <span class="vol" style:width="{(p.volumes_bytes / max) * 100}%"></span>
            <span class="ctr" style:width="{(p.containers_bytes / max) * 100}%"></span>
          </div>
          <div class="total">{formatBytes(p.total_bytes)}</div>
          <button class="btn" onclick={() => onCleanup(p.project)}>Clean up…</button>
        </div>
      {:else}
        <p class="empty">No compose projects use disk space.</p>
      {/each}
      <div class="legend"><span class="img"></span>Images only this project uses <span class="vol"></span>Volumes <span class="ctr"></span>Container layers</div>
    </section>
  {:else if scanning}
    <p class="empty">Scanning… this can take a few seconds with many images.</p>
  {/if}
</div>

<style>
  .page { padding: 18px; display: flex; flex-direction: column; gap: var(--gap); height: 100%; overflow: auto; }
  header { display: flex; align-items: flex-end; justify-content: space-between; gap: 16px; }
  h1 { margin: 0; font-size: 22px; font-weight: 700; }
  header p { margin: 4px 0 0; color: var(--ink-soft); max-width: 62ch; }
  .acts { display: flex; gap: 6px; flex: none; }
  .metrics { display: grid; grid-template-columns: repeat(4, minmax(0, 1fr)); gap: var(--gap); }
  .panel { background: var(--panel); border: 1px solid var(--hairline); border-radius: var(--radius); padding: 6px 0; }
  .row { display: grid; grid-template-columns: minmax(140px, 220px) 1fr 80px auto; gap: 14px; align-items: center; padding: 8px 14px; }
  .row + .row { border-top: 1px solid var(--hairline); }
  .name { font-weight: 500; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .bar { display: flex; height: 8px; border-radius: 4px; background: var(--panel-raised); overflow: hidden; }
  .img { background: var(--accent); } .vol { background: var(--running); } .ctr { background: var(--partial); }
  .total { text-align: right; font-variant-numeric: tabular-nums; font-weight: 600; }
  .legend { display: flex; align-items: center; gap: 6px; padding: 10px 14px 4px; font-size: 11px; color: var(--ink-soft); }
  .legend span { width: 8px; height: 8px; border-radius: 2px; margin-left: 8px; }
  .empty { text-align: center; color: var(--ink-soft); padding: 24px; }
  .note { padding: 10px 14px; border-radius: 10px; background: var(--danger-wash); color: var(--danger); }
</style>
