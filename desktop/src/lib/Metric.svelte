<script lang="ts">
  import Sparkline from "./Sparkline.svelte";
  let { label, value, foot = null, footColor = "var(--ink-soft)", series = [], ceiling = null, color = "var(--accent)" }:
    { label: string; value: string; foot?: string | null; footColor?: string; series?: number[]; ceiling?: number | null; color?: string } = $props();
</script>
<div class="metric">
  <div class="text">
    <div class="label">{label}</div>
    <div class="value">{value}</div>
    {#if foot}<div class="foot" style:color={footColor}>{foot}</div>{/if}
  </div>
  <Sparkline values={series} {ceiling} {color} />
</div>
<style>
  .metric { display: flex; align-items: flex-end; gap: 10px; padding: 14px; min-width: 0;
            background: var(--panel); border: 1px solid var(--hairline); border-radius: var(--radius); }
  .text { flex: 1 0 auto; }
  .label { font-size: 11px; font-weight: 500; color: var(--ink-soft); }
  .value { font: 600 22px/1.2 ui-rounded, var(--font); font-variant-numeric: tabular-nums; margin: 3px 0; }
  .foot { font-size: 11px; }
</style>
