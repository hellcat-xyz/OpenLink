import { listen } from "@tauri-apps/api/event";
import { commands, type DroppedFiles, type FilesView_Serialize, type TransferItemView_Serialize } from "./bindings";
import { createStore } from "./store";

export type FilesView = FilesView_Serialize;
export type Transfer = TransferItemView_Serialize;

/**
 * File transfers as the backend publishes them (at most four times a second while bytes flow).
 * Bytes never pass through here: only names, sizes, counters and states.
 */
export const files = createStore<{ view: FilesView | null; dragging: boolean; dropped: DroppedFiles | null }>({
  view: null,
  dragging: false,
  dropped: null,
});
export const useFiles = files.useStore;

let started = false;

export async function startFileSync() {
  if (started) return;
  started = true;
  await listen<FilesView>("files", (event) => {
    const current = files.get().view;
    if (current && event.payload.revision < current.revision) return;
    files.set({ view: event.payload });
  });
  await listen<boolean>("files-drag", (event) => files.set({ dragging: event.payload }));
  await listen<DroppedFiles>("files-dropped", (event) => files.set({ dropped: event.payload, dragging: false }));
  const view = await commands.getFiles();
  const current = files.get().view;
  if (!current || view.revision >= current.revision) files.set({ view });
}

export function isActive(t: Transfer) {
  return t.status === "awaiting_decision" || t.status === "waiting_for_peer" || t.status === "connecting" || t.status === "running";
}

const REJECT: Record<string, string> = {
  declined: "Declined",
  not_permitted: "Receiving files is off on the other side",
  busy: "Too many transfers are waiting",
  too_large: "Too large",
  no_space: "Not enough free space",
  timeout: "Nobody accepted in time",
  other: "Refused",
};

const STOP: Record<string, string> = {
  cancelled: "Cancelled",
  failed: "The connection failed",
  integrity: "Failed the integrity check; the file was discarded",
  timeout: "The transfer stalled or the phone did not connect",
  revoked: "File sharing was turned off",
  source_changed: "A file changed while it was being sent",
  no_space: "Not enough free space",
};

export function transferStatus(t: Transfer, peer: string): string {
  const incoming = t.direction === "incoming";
  switch (t.status) {
    case "awaiting_decision":
      return "Waiting for you to accept";
    case "waiting_for_peer":
      return `Waiting for ${peer} to accept`;
    case "connecting":
      return "Connecting";
    case "running":
      return incoming ? "Receiving" : "Sending";
    case "completed":
      return incoming ? "Received and verified" : `Sent and verified on ${peer}`;
    case "rejected": {
      const reason = REJECT[t.reason ?? "other"] ?? "Refused";
      return t.by_peer && t.reason === "declined" ? `Declined on ${peer}` : reason;
    }
    case "stopped": {
      const reason = STOP[t.reason ?? "failed"] ?? "The connection failed";
      return t.by_peer ? `Stopped on ${peer}: ${reason.toLowerCase()}` : reason;
    }
    default:
      return t.status;
  }
}

const UNITS = ["B", "KB", "MB", "GB", "TB"];

export function formatBytes(bytes: number): string {
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < UNITS.length - 1) {
    value /= 1024;
    unit++;
  }
  if (unit === 0) return `${bytes} B`;
  return `${value >= 100 ? value.toFixed(0) : value.toFixed(1)} ${UNITS[unit]}`;
}

export function formatEta(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds < 0) return "";
  const s = Math.ceil(seconds);
  if (s < 60) return `${s}s left`;
  if (s < 3600) return `${Math.floor(s / 60)}m ${s % 60}s left`;
  return `${Math.floor(s / 3600)}h ${Math.floor((s % 3600) / 60)}m left`;
}
