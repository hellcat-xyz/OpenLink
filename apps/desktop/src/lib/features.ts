import { listen } from "@tauri-apps/api/event";
import {
  commands,
  type ClipItemView_Serialize,
  type DeviceFeaturesView_Serialize,
  type FeaturesView_Serialize,
  type NotificationView_Serialize,
  type PermissionsView,
} from "./bindings";
import { createStore } from "./store";
import type { DeviceView } from "./engine";

export type FeaturesView = FeaturesView_Serialize;
export type DeviceFeatures = DeviceFeaturesView_Serialize;
export type MirroredNotification = NotificationView_Serialize;
export type ClipItem = ClipItemView_Serialize;
export type Permissions = PermissionsView;

/**
 * Notifications and clipboard transfers as published by the Rust backend. The frontend never
 * decides authorization; it renders this state and calls narrow commands.
 */
export const features = createStore<{ view: FeaturesView | null }>({ view: null });
export const useFeatures = features.useStore;

let started = false;

/** Loads the current state and subscribes to changes; older revisions are ignored. */
export async function startFeatureSync() {
  if (started) return;
  started = true;
  await listen<FeaturesView>("features", (event) => {
    const current = features.get().view;
    if (current && event.payload.revision < current.revision) return;
    features.set({ view: event.payload });
  });
  const view = await commands.getFeatures();
  const current = features.get().view;
  if (!current || view.revision >= current.revision) features.set({ view });
}

export function deviceFeatures(view: FeaturesView | null, id: string | undefined): DeviceFeatures | undefined {
  return id ? view?.devices.find((d) => d.id === id) : undefined;
}

export async function setPermissions(device: DeviceView, patch: Partial<Permissions>) {
  const next: Permissions = { ...device.permissions, ...patch };
  // Dependent permissions follow their base, as the engine enforces too.
  if (!next.notifications) {
    next.notification_dismiss = false;
    next.notification_reply = false;
  }
  if (!next.clipboard_send) next.clipboard_auto_send = false;
  await commands.setDevicePermissions(device.id, next);
}

// ---------- App icons ----------

const icons = new Map<string, string>();
const pending = new Map<string, Promise<string | null>>();

/**
 * The icon as a data URL, cached per device and icon id. Misses are not cached, so an icon that
 * arrives later is picked up when `iconRevision` changes.
 */
export function loadIcon(device: string, icon: string): Promise<string | null> {
  const key = `${device}/${icon}`;
  const hit = icons.get(key);
  if (hit) return Promise.resolve(hit);
  const inflight = pending.get(key);
  if (inflight) return inflight;
  const request = commands
    .getNotificationIcon(device, icon)
    .then((url) => {
      if (url && url.startsWith("data:image/png;base64,")) icons.set(key, url);
      return url ?? null;
    })
    .catch(() => null)
    .finally(() => pending.delete(key));
  pending.set(key, request);
  return request;
}

export function cachedIcon(device: string, icon: string | null): string | undefined {
  return icon ? icons.get(`${device}/${icon}`) : undefined;
}

// ---------- Labels ----------

export const CLIP_STATE: Record<string, string> = {
  sending: "Sending",
  delivered: "Delivered",
  applied: "Copied on the phone",
  rejected: "Refused",
  no_answer: "No answer",
  cancelled: "Cancelled",
  waiting: "Waiting to be copied",
  copied: "Copied",
};

export const CLIP_REASON: Record<string, string> = {
  not_permitted: "the phone does not accept text from this PC",
  too_large: "larger than the phone accepts",
  sensitive: "marked sensitive",
  duplicate: "already received",
  busy: "the phone is busy",
  other: "the phone refused it",
};

export function clipStatus(item: ClipItem) {
  const base = CLIP_STATE[item.state] ?? item.state;
  return item.reason ? `${base}: ${CLIP_REASON[item.reason] ?? item.reason}` : base;
}

const DISMISS_REASON: Record<string, string> = {
  not_found: "It was already removed on the phone.",
  not_dismissible: "The app does not allow dismissing it.",
  not_permitted: "Dismissing from the PC is off on the phone.",
  failed: "The phone did not answer.",
};

export function dismissProblem(n: MirroredNotification) {
  return n.dismiss.state === "failed" ? (DISMISS_REASON[n.dismiss.reason] ?? DISMISS_REASON.failed) : null;
}

/** Why notifications are not mirrored for a device, or null when they are. */
export function notificationBlocker(device: DeviceView | undefined, f: DeviceFeatures | undefined) {
  if (!device) return "no_device" as const;
  if (!device.permissions.notifications) return "disabled_here" as const;
  if (device.connection !== "connected") return "disconnected" as const;
  if (!f?.supports_notifications) return "unsupported" as const;
  if (!f.peer) return "waiting" as const;
  if (f.peer.notification_access === "not_granted") return "no_access" as const;
  if (f.peer.notification_access === "disconnected") return "listener_off" as const;
  if (!f.peer.notifications_send) return "disabled_phone" as const;
  if (!f.synced) return "syncing" as const;
  return null;
}
