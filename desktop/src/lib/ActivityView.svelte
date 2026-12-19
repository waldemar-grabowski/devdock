<script lang="ts">
  // The audit log: every destructive action DevDock took, newest first. Append-only in the store.
  import { onMount } from "svelte";
  import { tools, type AuditEntry } from "./api";
  import Pill from "./Pill.svelte";

  let entries = $state<AuditEntry[] | null>(null);
  let error = $state<string | null>(null);
  onMount(async () => { try { entries = await tools.audit(); } catch (e) { error = String(e); } });
  const outcomeState = (o: string) => (o === "succeeded" ? "running" : o === "partial" ? "partial" : o === "refused" ? "stopped" : "broken") as "running";
</script>

<div class="page">
  <header>
    <h1>Activity</h1>
    <p>Every clean-up DevDock ran or refused, with what it removed. This log can't be edited.</p>
  </header>
  {#if error}<div class="note">Could not read the activity log: {error}</div>{/if}
  <section class="panel">
    {#each entries ?? [] as e (e.id)}
      <div class="row">
        <time>{new Date(e.ts_ms).toLocaleString()}</time>
        <div class="what"><strong>{e.action.replaceAll("_", " ")}</strong> <span>{e.target}</span></div>
        <Pill state={outcomeState(e.outcome)} text={e.outcome[0].toUpperCase() + e.outcome.slice(1)} />
      </div>
    {:else}
      <p class="empty">{entries ? "Nothing yet. Clean-ups you run show up here." : "Loading…"}</p>
    {/each}
  </section>
</div>

<style>
  .page { padding: 18px; display: flex; flex-direction: column; gap: var(--gap); height: 100%; overflow: auto; }
  h1 { margin: 0; font-size: 22px; font-weight: 700; }
  header p { margin: 4px 0 0; color: var(--ink-soft); }
  .panel { background: var(--panel); border: 1px solid var(--hairline); border-radius: var(--radius); }
  .row { display: grid; grid-template-columns: 180px 1fr auto; gap: 14px; align-items: center; padding: 10px 14px; }
  .row + .row { border-top: 1px solid var(--hairline); }
  time { color: var(--ink-soft); font-variant-numeric: tabular-nums; font-size: 12px; }
  .what { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .what strong { text-transform: capitalize; font-weight: 600; }
  .what span { color: var(--ink-soft); }
  .empty { text-align: center; color: var(--ink-soft); padding: 24px; }
  .note { padding: 10px 14px; border-radius: 10px; background: var(--danger-wash); color: var(--danger); }
</style>
