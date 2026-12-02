import { getCurrentWindow } from "@tauri-apps/api/window";

export type ThemePreference = "system" | "light" | "dark" | "christmas";

const STORAGE_KEY = "gokapi.theme";

type TauriInternals = { invoke?: unknown };

export function isThemePreference(value: string | null): value is ThemePreference {
  return value === "system" || value === "light" || value === "dark" || value === "christmas";
}

export function loadTheme(): ThemePreference {
  try {
    const stored = window.localStorage.getItem(STORAGE_KEY);
    return isThemePreference(stored) ? stored : "system";
  } catch {
    return "system";
  }
}

export function applyTheme(preference: ThemePreference): void {
  const root = document.documentElement;
  if (preference === "system") {
    delete root.dataset.theme;
  } else {
    root.dataset.theme = preference;
  }
  void syncWindowTheme(preference === "christmas" ? "light" : preference);
}

export function changeTheme(preference: ThemePreference): void {
  applyTheme(preference);
  try {
    window.localStorage.setItem(STORAGE_KEY, preference);
  } catch {
    // A blocked storage backend only loses the preference.
  }
}

async function syncWindowTheme(preference: "light" | "dark" | "system"): Promise<void> {
  const internals = (window as Window & { __TAURI_INTERNALS__?: TauriInternals })
    .__TAURI_INTERNALS__;
  if (typeof internals?.invoke !== "function") return;
  try {
    await getCurrentWindow().setTheme(preference === "system" ? null : preference);
  } catch {
    // The web content still follows the chosen theme; only the native frame keeps
    // the system appearance.
  }
}
