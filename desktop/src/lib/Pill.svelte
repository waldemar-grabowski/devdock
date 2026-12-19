<script lang="ts">
  export type RunState = "running" | "partial" | "stopped" | "broken" | "busy";
  let { state, text = null }: { state: RunState; text?: string | null } = $props();
  const labels: Record<RunState, string> = { running: "Running", partial: "Partly running", stopped: "Stopped", broken: "Broken", busy: "Working…" };
</script>
<span class="pill {state}"><i></i>{text ?? labels[state]}</span>
<style>
  .pill { display: inline-flex; align-items: center; gap: 5px; padding: 2px 8px; border-radius: 99px;
          font-size: 11px; font-weight: 500; white-space: nowrap; }
  i { width: 6px; height: 6px; border-radius: 50%; background: currentColor; }
  .running { color: var(--running); background: var(--running-wash); }
  .partial, .busy { color: var(--partial); background: var(--partial-wash); }
  .stopped { color: var(--idle); background: var(--idle-wash); }
  .broken { color: var(--danger); background: var(--danger-wash); }
</style>
