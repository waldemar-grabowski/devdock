<script lang="ts">
  // The last samples as a line over a soft fill. A ceiling fixes the scale (percentages).
  let { values, ceiling = null, color = "var(--accent)" }: { values: number[]; ceiling?: number | null; color?: string } = $props();
  const W = 120, H = 32;
  let pts = $derived.by(() => {
    if (values.length < 2) return "";
    const top = Math.max(ceiling ?? Math.max(...values), 0.0001);
    return values.map((v, i) => `${(i / (values.length - 1)) * W},${H - 1 - Math.min(v / top, 1) * (H - 2)}`).join(" ");
  });
  const id = `g${Math.random().toString(36).slice(2)}`;
</script>
{#if pts}
  <svg viewBox="0 0 {W} {H}" preserveAspectRatio="none" aria-hidden="true" style:color>
    <defs><linearGradient {id} x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="currentColor" stop-opacity=".28" /><stop offset="1" stop-color="currentColor" stop-opacity="0" />
    </linearGradient></defs>
    <polygon points="0,{H} {pts} {W},{H}" fill="url(#{id})" />
    <polyline points={pts} fill="none" stroke="currentColor" stroke-width="1.5" vector-effect="non-scaling-stroke" stroke-linejoin="round" />
  </svg>
{/if}
<style> svg { width: 110px; height: 30px; flex: 0 1 110px; } </style>
