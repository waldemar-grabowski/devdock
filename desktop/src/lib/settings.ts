// User preferences, kept in the web view's local storage (they never leave this computer).
import { getCurrentWindow } from "@tauri-apps/api/window";

export type Theme = "system" | "dark" | "light";
export const settings = {
  get theme(): Theme { return (localStorage.getItem("theme") as Theme) ?? "system"; },
  set theme(t: Theme) { localStorage.setItem("theme", t); },
};

/// Sets the page's colors and the native window's appearance (title bar, vibrancy) together.
export function applyTheme(t: Theme) {
  if (t === "system") delete document.documentElement.dataset.theme;
  else document.documentElement.dataset.theme = t;
  getCurrentWindow().setTheme(t === "system" ? null : t).catch(() => {});
}
