import { commands, type AppInfo, type Settings_Serialize } from "./bindings";
import { createStore } from "./store";
import { applyTheme } from "./theme";
import { startEngineSync } from "./engine";
import { startFeatureSync } from "./features";
import { startFileSync } from "./files";

export type View = "overview" | "devices" | "notifications" | "clipboard" | "files" | "settings";
export type SettingsSection =
  | "general"
  | "appearance"
  | "connection"
  | "devices"
  | "notifications"
  | "clipboard"
  | "files"
  | "privacy"
  | "about";

export interface AppState {
  info: AppInfo | null;
  settings: Settings_Serialize | null;
  view: View;
  settingsSection: SettingsSection;
  paletteOpen: boolean;
  loadError: string | null;
  /** Device shown on Overview and selected in Devices, Notifications and Clipboard. */
  selectedDevice: string | null;
  /** Notification opened from a toast or the palette. */
  focusNotification: string | null;
  /** Opens the clipboard compose dialog. */
  composeOpen: boolean;
}

export const app = createStore<AppState>({
  info: null,
  settings: null,
  view: "overview",
  settingsSection: "general",
  paletteOpen: false,
  loadError: null,
  selectedDevice: null,
  focusNotification: null,
  composeOpen: false,
});

export const useApp = app.useStore;

export function navigate(view: View, settingsSection?: SettingsSection) {
  app.set(settingsSection ? { view, settingsSection } : { view });
}

export function setPaletteOpen(open: boolean) {
  app.set({ paletteOpen: open });
}

export async function loadInitialState() {
  try {
    const [info, settings] = await Promise.all([commands.getAppInfo(), commands.getSettings(), startEngineSync(), startFeatureSync(), startFileSync()]);
    applyTheme(settings.theme);
    app.set({ info, settings });
  } catch (error) {
    app.set({ loadError: String(error) });
  }
}

/** Saves a settings change. The UI updates immediately and rolls back if saving fails. */
export async function updateSettings(patch: Partial<Settings_Serialize>): Promise<void> {
  const previous = app.get().settings;
  if (!previous) return;
  const next = { ...previous, ...patch };
  app.set({ settings: next });
  if (patch.theme) applyTheme(patch.theme);
  try {
    const stored = await commands.setSettings(next);
    app.set({ settings: stored });
  } catch (error) {
    app.set({ settings: previous });
    applyTheme(previous.theme);
    throw error;
  }
}
