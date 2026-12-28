import { commands, type AppInfo, type Settings_Serialize } from "./bindings";
import { createStore } from "./store";
import { applyTheme } from "./theme";
import { reportWindowReady, startEngineSync } from "./engine";
import { startFeatureSync } from "./features";
import { startFileSync } from "./files";

export type View = "overview" | "devices" | "notifications" | "clipboard" | "files" | "media" | "screen" | "gallery" | "webcam" | "settings";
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
  /** Sidebar shows icons only. */
  sidebarCollapsed: boolean;
}

const VIEWS: readonly View[] = ["overview", "devices", "notifications", "clipboard", "files", "media", "screen", "gallery", "webcam", "settings"];
const SESSION_KEY = "openlink.session";

/**
 * The page, settings section and selected device survive the window being closed to the tray
 * (which destroys the web view). Only these non-sensitive identifiers are stored.
 */
function loadSession(): Pick<AppState, "view" | "settingsSection" | "selectedDevice" | "sidebarCollapsed"> {
  const fallback = {
    view: "overview" as View,
    settingsSection: "general" as SettingsSection,
    selectedDevice: null,
    sidebarCollapsed: false,
  };
  try {
    const raw: unknown = JSON.parse(localStorage.getItem(SESSION_KEY) ?? "null");
    if (!raw || typeof raw !== "object") return fallback;
    const s = raw as Record<string, unknown>;
    return {
      view: VIEWS.includes(s.view as View) ? (s.view as View) : fallback.view,
      settingsSection: typeof s.settingsSection === "string" ? (s.settingsSection as SettingsSection) : fallback.settingsSection,
      selectedDevice: typeof s.selectedDevice === "string" && s.selectedDevice.length <= 128 ? s.selectedDevice : null,
      sidebarCollapsed: s.sidebarCollapsed === true,
    };
  } catch {
    return fallback;
  }
}

export const app = createStore<AppState>({
  info: null,
  settings: null,
  ...loadSession(),
  paletteOpen: false,
  loadError: null,
  focusNotification: null,
  composeOpen: false,
});

let saved = "";
app.subscribe(() => {
  const { view, settingsSection, selectedDevice, sidebarCollapsed } = app.get();
  const next = JSON.stringify({ view, settingsSection, selectedDevice, sidebarCollapsed });
  if (next === saved) return;
  saved = next;
  try {
    localStorage.setItem(SESSION_KEY, next);
  } catch {
    // Storage full or unavailable: the next window simply opens on Overview.
  }
});

export const useApp = app.useStore;

export function navigate(view: View, settingsSection?: SettingsSection) {
  app.set(settingsSection ? { view, settingsSection } : { view });
}

export function toggleSidebar() {
  app.set((s) => ({ sidebarCollapsed: !s.sidebarCollapsed }));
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
  // After React has committed the first view, the backend shows the window.
  window.setTimeout(() => void reportWindowReady().catch(() => undefined), 0);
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
