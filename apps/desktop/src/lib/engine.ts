import { listen } from "@tauri-apps/api/event";
import {
  commands,
  type DeviceView_Serialize,
  type EngineView_Serialize,
  type PairingView_Serialize,
} from "./bindings";
import { createStore } from "./store";
import { app, navigate } from "./app";

export type EngineView = EngineView_Serialize;
export type DeviceView = DeviceView_Serialize;
export type PairingView = PairingView_Serialize;

/**
 * The engine state as published by the Rust backend. The frontend never decides trust or
 * connection state itself; it renders this and sends commands.
 */
export const engine = createStore<{ view: EngineView | null; pairingOpen: boolean }>({
  view: null,
  pairingOpen: false,
});

export const useEngine = engine.useStore;

let started = false;

/** Loads the current state and subscribes to changes. Older revisions are ignored. */
export async function startEngineSync() {
  if (started) return;
  started = true;
  await listen<EngineView>("engine", (event) => {
    const current = engine.get().view;
    if (current && event.payload.revision < current.revision && event.payload.status.state === "running") return;
    engine.set({ view: event.payload });
  });
  await listen<string>("ui-request", (event) => handleUiRequest(event.payload));
  const view = await commands.getEngine();
  const current = engine.get().view;
  if (!current || view.revision >= current.revision) engine.set({ view });
}

/**
 * Tells the backend the page has rendered: it shows the (re)created window and hands over a
 * view requested while the page loaded, e.g. from a clicked toast.
 */
export async function reportWindowReady() {
  const pending = await commands.windowReady();
  if (pending) handleUiRequest(pending);
}

/** Views the backend asks to open: from the tray, a clicked toast or a notification. */
function handleUiRequest(request: string) {
  if (request === "pair") {
    void openPairing();
  } else if (request === "clipboard") {
    navigate("clipboard");
  } else if (request === "files") {
    navigate("files");
  } else if (request === "notifications" || request.startsWith("notifications:")) {
    const [, device, key] = request.split(":");
    app.set(device ? { selectedDevice: device, focusNotification: key ?? null } : {});
    navigate("notifications");
  }
}

/** Opens the pairing dialog with a fresh code from the engine. */
export async function openPairing() {
  engine.set({ pairingOpen: true });
  await commands.openPairing();
}

/** Closes the dialog and the engine's window; the secret is discarded. */
export async function closePairing() {
  engine.set({ pairingOpen: false });
  await commands.closePairing();
}

export function connectedDevices(view: EngineView | null): DeviceView[] {
  return view?.devices.filter((d) => d.connection === "connected") ?? [];
}

const PLATFORM_NAMES: Record<string, string> = { android: "Android", windows: "Windows" };

export function platformName(platform: string) {
  return PLATFORM_NAMES[platform] ?? platform;
}

/** "Android 17" when known, otherwise the platform. */
export function osLabel(device: DeviceView) {
  const os = device.info?.os_version;
  return os ? `${platformName(device.platform)} ${os}` : platformName(device.platform);
}

/** "Samsung SM-A266B" style label from live or stored info. */
export function modelLabel(device: DeviceView) {
  if (!device.info) return null;
  const maker = device.info.manufacturer;
  const model = device.info.model;
  if (!maker) return model;
  const cap = maker.charAt(0).toUpperCase() + maker.slice(1);
  return model.toLowerCase().startsWith(maker.toLowerCase()) ? model : `${cap} ${model}`;
}

const relative = new Intl.RelativeTimeFormat(undefined, { numeric: "auto" });

/** "2 minutes ago", "yesterday". */
export function timeAgo(ms: number, now = Date.now()) {
  const seconds = Math.round((ms - now) / 1000);
  const abs = Math.abs(seconds);
  if (abs < 45) return "just now";
  if (abs < 3600) return relative.format(Math.round(seconds / 60), "minute");
  if (abs < 86400) return relative.format(Math.round(seconds / 3600), "hour");
  return relative.format(Math.round(seconds / 86400), "day");
}

export const CONNECTION_LABEL: Record<DeviceView["connection"], string> = {
  connected: "Connected",
  connecting: "Connecting",
  disconnected: "Not connected",
  disconnected_by_user: "Disconnected",
};
