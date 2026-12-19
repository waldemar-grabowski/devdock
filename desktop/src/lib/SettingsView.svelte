<script lang="ts">
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { settings, applyTheme, type Theme } from "./settings";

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
  </section>
</div>

<style>
  .page { padding: 18px; display: flex; flex-direction: column; gap: var(--gap); max-width: 760px; }
  h1 { margin: 0; font-size: 22px; font-weight: 700; }
  .panel { background: var(--panel); border: 1px solid var(--hairline); border-radius: var(--radius); }
  .row { display: flex; align-items: center; justify-content: space-between; gap: 20px; padding: 14px; }
  .row + .row { border-top: 1px solid var(--hairline); }
  p { margin: 3px 0 0; color: var(--ink-soft); max-width: 52ch; }
  .seg { display: inline-flex; padding: 2px; border-radius: 8px; background: var(--panel-raised); border: 1px solid var(--hairline); flex: none; }
  .seg button { border: 0; background: none; padding: 4px 12px; border-radius: 6px; font-size: 12px; }
  .seg button.on { background: var(--panel); box-shadow: 0 1px 2px rgba(0,0,0,.2); font-weight: 600; }
</style>
