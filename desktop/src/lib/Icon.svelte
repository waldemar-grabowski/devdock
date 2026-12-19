<script lang="ts">
  // A handful of line icons, drawn at 16px on a 16 grid (SF Symbols-like weight).
  let { name, size = 14 }: { name: string; size?: number } = $props();
  const paths: Record<string, string> = {
    play: "M5 3.5v9l7-4.5z",
    stop: "M4.5 4.5h7v7h-7z",
    restart: "M12.5 8a4.5 4.5 0 1 1-1.3-3.2M12.5 3v2.5H10",
    more: "M4 8h.01M8 8h.01M12 8h.01",
    box: "M8 1.8 13.5 5v6L8 14.2 2.5 11V5zM2.5 5 8 8.2 13.5 5M8 8.2v6",
    logs: "M3 4h10M3 8h10M3 12h6",
    branch: "M5 3v10M11 3v3a3 3 0 0 1-3 3H5M11 3a1.2 1.2 0 1 0 0 .01",
    file: "M4 2h5l3 3v9H4zM9 2v3h3",
    copy: "M5 5h8v8H5zM3 11V3h8",
    follow: "M8 3v9M4.5 8.5 8 12l3.5-3.5M4 14h8",
    refresh: "M12.5 8a4.5 4.5 0 1 1-1.3-3.2M12.5 3v2.5H10",
    search: "M7 12A5 5 0 1 0 7 2a5 5 0 0 0 0 10zM10.5 10.5 14 14",
  };
</script>
<svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5"
     stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
  <path d={paths[name] ?? ""} fill={name === "play" || name === "stop" ? "currentColor" : "none"} />
</svg>
