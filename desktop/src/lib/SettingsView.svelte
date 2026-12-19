<script lang="ts">
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { settings, applyTheme, type Theme } from "./settings";
  import { tools } from "./api";
  import { store } from "./store.svelte";
  import { save } from "@tauri-apps/plugin-dialog";
  import { writeText } from "@tauri-apps/plugin-clipboard-manager";

  let report = $state<string | null>(null);
  let note = $state<string | null>(null);
  async function build() {
    note = null; report = "Collecting…";
    try { report = await tools.diagnostics(store.error ? [store.error] : []); } catch (e) { report = null; note = String(e); }
  }
  async function saveReport() {
    const path = await save({ title: "Save diagnostics", defaultPath: "devdock-diagnostics.txt" });
    if (path && report) { await tools.saveText(path, report); note = "Saved."; }
  }
  async function copyReport() { if (report) { await writeText(report); note = "Copied."; } }

  let theme = $state<Theme>(settings.theme);
  $effect(() => { settings.theme = theme; applyTheme(theme); });
  const choices: { value: Theme; label: string }[] = [{ value: "system", label: "Match system" }, { value: "dark", label: "Dark" }, { value: "light", label: "Light" }];
</script>

<div class="page">
  <h1>Settings</h1>
  <section class="panel">
    <div class="row">
      <div><strong>Appearance</strong><p>DevDock follows your system's light or dark setting unless you pick one here.</p></div>
      <div class="seg" role="radiogroup" aria-label="Appearance">
        {#each choices as c}
          <button role="radio" aria-checked={theme === c.value} class:on={theme === c.value} onclick={() => (theme = c.value)}>{c.label}</button>
        {/each}
      </div>
    </div>
    <div class="row">
      <div><strong>Closing the window</strong><p>DevDock keeps running in the menu bar (macOS) or the system tray (Linux). Quit it from there.</p></div>
      <button class="btn" onclick={() => getCurrentWindow().hide()}>Hide window</button>
    </div>
    <div class="row">
      <div><strong>Diagnostics</strong><p>A text report of your runtime, projects, port conflicts and disk use for a bug report. Home folder, user name, e-mail addresses, passwords and tokens are removed. Read it first; nothing is sent anywhere.</p></div>
      <button class="btn" onclick={build}>Create report</button>
    </div>
    {#if report}
      <div class="report">
        <pre class="selectable">{report}</pre>
        <div class="acts">{#if note}<span>{note}</span>{/if}<button class="btn" onclick={copyReport}>Copy</button><button class="btn primary" onclick={saveReport}>Save…</button></div>
      </div>
    {:else if note}<p class="err">{note}</p>{/if}
  </section>
</div>

<style>
  .page { padding: 18px; display: flex; flex-direction: column; gap: var(--gap); max-width: 820px; overflow: auto; height: 100%; }
  h1 { margin: 0; font-size: 22px; font-weight: 700; }
  .panel { background: var(--panel); border: 1px solid var(--hairline); border-radius: var(--radius); }
  .row { display: flex; align-items: center; justify-content: space-between; gap: 20px; padding: 14px; }
  .row + .row { border-top: 1px solid var(--hairline); }
  p { margin: 3px 0 0; color: var(--ink-soft); max-width: 52ch; }
  .seg { display: inline-flex; padding: 2px; border-radius: 8px; background: var(--panel-raised); border: 1px solid var(--hairline); flex: none; }
  .seg button { border: 0; background: none; padding: 4px 12px; border-radius: 6px; font-size: 12px; }
  .seg button.on { background: var(--panel); box-shadow: 0 1px 2px rgba(0,0,0,.2); font-weight: 600; }
  .report { padding: 0 14px 14px; }
  pre { max-height: 320px; overflow: auto; margin: 0; padding: 10px; border-radius: 8px; background: var(--panel-raised); font: 11.5px/1.5 var(--mono); white-space: pre-wrap; }
  .acts { display: flex; justify-content: flex-end; align-items: center; gap: 8px; margin-top: 8px; color: var(--ink-soft); }
  .err { color: var(--danger); padding: 0 14px 14px; }
</style>
