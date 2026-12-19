<script lang="ts">
  import { api, type Container, type LogEvent } from "./api";
  import Icon from "./Icon.svelte";
  import { onDestroy } from "svelte";

  let { container }: { container: Container | null } = $props();

  const LIMIT = 100_000;
  let lines = $state<string[]>([]);
  let ended = $state<string | null | undefined>(undefined);  // undefined: still following
  let search = $state("");
  let follow = $state(true);
  let well: HTMLDivElement;
  let pending: string[] = [];
  let frame = 0;

  // One render per animation frame however fast lines arrive.
  function onEvent(e: LogEvent) {
    if (e.type === "lines") {
      pending.push(...e.lines);
      if (!frame) frame = requestAnimationFrame(flush);
    } else if (e.type === "end") ended = e.error;
  }
  function flush() {
    frame = 0;
    const next = lines.concat(pending);
    pending = [];
    lines = next.length > LIMIT ? next.slice(-LIMIT) : next;
    if (follow) queueMicrotask(() => well?.scrollTo({ top: well.scrollHeight }));
  }

  $effect(() => {
    const id = container?.id ?? null;
    lines = []; ended = undefined; pending = [];
    // The backend replaces the previous follow, so calls must reach it in order.
    queue = queue.then(() => api.followLogs(id, onEvent)).catch((e) => (ended = String(e)));
  });
  onDestroy(() => { queue = queue.then(() => api.followLogs(null, () => {})); });
  let queue: Promise<unknown> = Promise.resolve();

  let visible = $derived(search ? lines.filter((l) => l.toLowerCase().includes(search.toLowerCase())) : lines);
  const shown = 2000;  // the DOM holds the newest lines only; search and copy see all of them

  type Level = "error" | "warn" | "info" | "debug";
  function level(s: string): Level | null {
    const h = s.slice(0, 48).toUpperCase();
    if (/ERROR|FATAL|PANIC/.test(h)) return "error";
    if (h.includes("WARN")) return "warn";
    if (/INFO|NOTICE/.test(h)) return "info";
    if (/DEBUG|TRACE/.test(h)) return "debug";
    return null;
  }
  function split(s: string): { ts: string | null; lvl: Level | null; text: string } {
    let ts: string | null = null, rest = s;
    const sp = s.indexOf(" ");
    const head = sp > 0 ? s.slice(0, sp) : "";
    if (head.length >= 8 && head.length <= 35 && head.includes(":") && /^\d/.test(head)) {
      ts = head.length > 12 ? (head.split("T").pop() ?? head).slice(0, 12) : head;
      rest = s.slice(sp + 1);
    }
    const lvl = level(rest);
    if (lvl) rest = rest.replace(/^[\s\[]*(ERROR|WARNING|WARN|INFO|NOTICE|DEBUG|TRACE|FATAL)[\s\]:|-]*/i, "");
    return { ts, lvl, text: rest };
  }
  function copy() { navigator.clipboard.writeText(visible.join("\n")); }
</script>

<section class="panel">
  <header>
    <Icon name="logs" />
    <h2>Logs{container ? ` · ${container.service}` : ""}</h2>
    <span class="spacer"></span>
    {#if container}
      <span class="count">{search ? `${visible.length} of ${lines.length}` : `${lines.length} lines`}</span>
      <input type="search" placeholder="Search logs" bind:value={search} aria-label="Search logs" />
      <button class="btn" class:on={follow} aria-pressed={follow} title="Keep scrolling to the newest line" onclick={() => (follow = !follow)}><Icon name="follow" size={12} /></button>
      <button class="btn" title={search ? "Copy matching lines" : "Copy all lines"} onclick={copy}><Icon name="copy" size={12} /></button>
    {/if}
  </header>
  <div class="well selectable" bind:this={well} role="log" aria-live="off">
    {#if !container}<p class="hint">Select a container above to follow its logs.</p>{/if}
    {#each visible.slice(-shown) as l}
      {@const p = split(l)}
      <div class="line">
        {#if p.ts}<span class="ts">{p.ts}</span>{/if}
        {#if p.lvl}<span class="lvl {p.lvl}">{p.lvl.toUpperCase()}</span>{/if}
        <span class="text">{p.text}</span>
      </div>
    {/each}
    {#if ended !== undefined}<p class="hint">{ended ? `Log stream stopped: ${ended}` : "Log stream ended"}</p>{/if}
  </div>
</section>

<style>
  .panel { display: flex; flex-direction: column; min-height: 180px; flex: 1;
           background: var(--panel); border: 1px solid var(--hairline); border-radius: var(--radius); }
  header { display: flex; align-items: center; gap: 8px; height: 40px; padding: 0 14px; color: var(--accent); }
  h2 { margin: 0; font-size: 13px; font-weight: 600; color: var(--ink); }
  .spacer { flex: 1; }
  .count { font-size: 11px; color: var(--ink-soft); font-variant-numeric: tabular-nums; white-space: nowrap; }
  input { width: 180px; height: 24px; padding: 0 8px; border-radius: 6px; font: inherit; font-size: 12px;
          border: 1px solid var(--hairline); background: var(--panel-raised); color: var(--ink); }
  .btn { padding: 0 8px; color: var(--ink-soft); }
  .btn.on { color: var(--accent); }
  .well { flex: 1; margin: 0 10px 10px; padding: 10px; overflow: auto; border-radius: 8px;
          background: var(--log-well); font: 11.5px/1.55 var(--mono); color: rgba(255,255,255,.88); color-scheme: dark; }
  .line { display: flex; gap: 8px; white-space: pre-wrap; word-break: break-all; }
  .ts { color: rgba(255,255,255,.38); flex: none; }
  .lvl { flex: none; width: 42px; text-align: center; border-radius: 3px; font-size: 9.5px; font-weight: 700; line-height: 17px; height: 17px; margin-top: 1px; }
  .lvl.info { color: #74a8ff; background: rgba(116,168,255,.16); }
  .lvl.warn { color: #f2b14a; background: rgba(242,177,74,.16); }
  .lvl.error { color: #ff6b78; background: rgba(255,107,120,.16); }
  .lvl.debug { color: #8f8aa8; background: rgba(143,138,168,.16); }
  .hint { margin: 4px 0; color: rgba(255,255,255,.45); font-family: var(--font); }
</style>
