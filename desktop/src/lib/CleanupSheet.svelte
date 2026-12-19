<script lang="ts">
  // Clean-up: options, the exact objects that would go, typed volume names, then the result.
  // Nothing is removed until the confirm button; the engine re-plans and refuses if anything changed.
  import { onMount } from "svelte";
  import { tools, formatBytes, type CleanupPreview, type CleanupReport, type CleanupScope } from "./api";

  let { project, onClose }: { project: string | null; onClose: () => void } = $props();

  let images = $state(false), volumes = $state(false), buildCache = $state(false);
  let phase = $state<"previewing" | "ready" | "running" | "done">("previewing");
  let preview = $state<CleanupPreview | null>(null);
  let report = $state<CleanupReport | null>(null);
  let typed = $state<Record<string, string>>({});
  let error = $state<string | null>(null);
  let dialog: HTMLDialogElement;
  let seq = 0;

  const scope = (): CleanupScope => ({ project, images, volumes, build_cache: project === null && buildCache });

  async function load() {
    const mine = ++seq;
    phase = "previewing"; error = null;
    try {
      const p = await tools.previewCleanup(scope());
      if (mine === seq) { preview = p; phase = "ready"; }
    } catch (e) { if (mine === seq) { error = String(e); phase = "ready"; } }
  }
  onMount(() => { dialog.showModal(); load(); });
  $effect(() => { images; volumes; buildCache; if (dialog) load(); });

  let vols = $derived(preview?.items.filter((i) => i.kind === "Volume") ?? []);
  let volumesConfirmed = $derived(vols.every((v) => (typed[v.id] ?? "") === v.id));
  let canConfirm = $derived(phase === "ready" && !!preview && preview.items.length > 0 && volumesConfirmed);

  async function confirm() {
    if (!preview) return;
    phase = "running"; error = null;
    try {
      const token = await tools.approveCleanup(preview.plan_id);
      report = await tools.executeCleanup(scope(), preview.plan_id, token, vols.map((v) => typed[v.id] ?? ""));
      phase = "done";
    } catch (e) { error = String(e); phase = "ready"; }
  }
  const icon: Record<string, string> = { Container: "▢", Image: "◫", Volume: "◉", BuildCache: "⚒" };
  let failed = $derived(report?.results.filter((r) => r.error) ?? []);
</script>

<dialog bind:this={dialog} onclose={onClose} aria-labelledby="cleanup-title">
  <h2 id="cleanup-title">{project ? `Clean up ${project}` : "Clean up the container runtime"}</h2>
  {#if phase !== "done"}
    <div class="opts" role="group" aria-label="What to include">
      <label><input type="checkbox" bind:checked={images} disabled={phase === "running"} /> Images</label>
      <label><input type="checkbox" bind:checked={volumes} disabled={phase === "running"} /> Volumes <span class="danger">(deletes data)</span></label>
      {#if project === null}<label><input type="checkbox" bind:checked={buildCache} disabled={phase === "running"} /> Build cache</label>{/if}
    </div>
  {/if}

  <div class="body">
    {#if phase === "previewing"}
      <p class="hint">Working out what can be removed…</p>
    {:else if phase === "done" && report}
      {#if report.refused}
        <p class="warn">Nothing was removed: {report.refused}</p>
        <button class="btn" onclick={load}>Preview again</button>
      {:else}
        <p class={failed.length ? "warn" : "ok"}>Freed {formatBytes(report.freed_bytes)}{failed.length ? `; ${failed.length} of ${report.results.length} could not be removed` : ""}</p>
        <ul>
          {#each report.results as r (r.item.id)}
            <li><span class={r.error ? "danger" : "ok"}>{r.error ? "✕" : "✓"}</span> {r.item.name}{#if r.error}<small class="selectable">{r.error}</small>{/if}</li>
          {/each}
        </ul>
      {/if}
    {:else if preview}
      {#if preview.items.length === 0}
        <p class="hint">Nothing to remove. Stopped containers, unused images and, if selected, unused volumes would show here.</p>
      {:else}
        <p class="section">Will be removed. Nothing is removed until you confirm.</p>
        <ul>
          {#each preview.items as i (i.id)}
            <li>
              <div class="item"><span class:danger={i.kind === "Volume"} aria-hidden="true">{icon[i.kind]}</span>
                <span class="selectable">{i.name}</span><span class="spacer"></span><span class="num">{formatBytes(i.bytes)}</span></div>
              <small>{i.reason}</small>
              {#if i.kind === "Volume"}
                <input class="typed" placeholder="Type {i.id} to delete its data" aria-label="Type {i.id} to confirm deleting it"
                       value={typed[i.id] ?? ""} oninput={(e) => (typed[i.id] = e.currentTarget.value)} disabled={phase === "running"} />
              {/if}
            </li>
          {/each}
        </ul>
      {/if}
      {#if preview.kept.length}<p class="section">Kept</p><ul>{#each preview.kept as k}<li class="kept">{k}</li>{/each}</ul>{/if}
    {/if}
  </div>
  {#if error}<p class="warn selectable">{error}</p>{/if}

  <footer>
    {#if phase === "done"}
      <button class="btn primary" onclick={() => dialog.close()}>Done</button>
    {:else}
      <button class="btn" onclick={() => dialog.close()} disabled={phase === "running"}>Cancel</button>
      <button class="btn primary destructive" disabled={!canConfirm} onclick={confirm}
              title={volumesConfirmed ? "" : "Type each volume's name to confirm deleting it"}>
        {phase === "running" ? "Removing…" : preview?.items.length ? `Remove ${preview.items.length} item${preview.items.length === 1 ? "" : "s"} (${formatBytes(preview.total_bytes)})` : "Remove"}
      </button>
    {/if}
  </footer>
</dialog>

<style>
  dialog { width: 600px; max-height: 80vh; padding: 20px; border: 1px solid var(--hairline); border-radius: 14px;
           background: var(--panel); color: var(--ink); box-shadow: 0 20px 60px rgba(0,0,0,.35); display: flex; flex-direction: column; gap: 12px; }
  dialog::backdrop { background: rgba(0,0,0,.3); }
  h2 { margin: 0; font-size: 17px; }
  .opts { display: flex; gap: 16px; }
  label { display: inline-flex; align-items: center; gap: 6px; }
  .body { min-height: 200px; overflow: auto; border-top: 1px solid var(--hairline); padding-top: 10px; }
  ul { list-style: none; margin: 0; padding: 0; }
  li { padding: 6px 0; border-bottom: 1px solid var(--hairline); }
  .item { display: flex; gap: 8px; align-items: center; }
  .spacer { flex: 1; } .num { font-variant-numeric: tabular-nums; }
  small { display: block; color: var(--ink-soft); font-size: 11px; margin-top: 2px; }
  .typed { margin-top: 6px; width: 100%; height: 26px; padding: 0 8px; border-radius: 6px; font: 12px var(--mono);
           border: 1px solid var(--hairline); background: var(--panel-raised); color: var(--ink); }
  .section { font-size: 11px; font-weight: 600; color: var(--ink-soft); margin: 0 0 4px; }
  .kept { color: var(--ink-soft); }
  .hint { color: var(--ink-soft); }
  .warn { color: var(--partial); } .ok { color: var(--running); } .danger { color: var(--danger); }
  footer { display: flex; justify-content: flex-end; gap: 8px; }
  .destructive:not(:disabled) { background: var(--danger); }
</style>
