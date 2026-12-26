import { useEffect, useState } from "react";
import { commands, type MediaSessionView_Serialize, type RingStateView_Serialize } from "./bindings";
import type { DeviceFeatures, MirroredNotification } from "./features";

export type MediaSession = MediaSessionView_Serialize;
export type RingState = RingStateView_Serialize;

/**
 * Current time, re-rendered every `intervalMs` while `active`. Used for the ring countdown and
 * the locally extrapolated media position, so neither needs network updates every second.
 * No timer runs while nothing is ringing or playing.
 */
export function useNow(active: boolean, intervalMs = 1000) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!active) return;
    setNow(Date.now());
    const timer = window.setInterval(() => setNow(Date.now()), intervalMs);
    return () => window.clearInterval(timer);
  }, [active, intervalMs]);
  return now;
}

// ---------- Replies ----------

/** Conservative maximum reply size, the protocol limit (UTF-8 bytes). */
export const MAX_REPLY_BYTES = 1024;

const REPLY_RESULT: Record<string, string> = {
  submitted: "Reply submitted to the app. Delivery is not confirmed.",
  stale: "The notification changed before the reply was sent. Check it and send again.",
  not_found: "The notification is no longer on the phone.",
  not_permitted: "Replying is off on the phone.",
  unavailable: "This notification no longer offers a reply.",
  failed: "The app did not accept the reply.",
  uncertain: "No answer from the phone. The reply may or may not have been submitted, so it was not retried.",
};

export function replyMessage(result: string) {
  return REPLY_RESULT[result] ?? REPLY_RESULT.failed;
}

/** Whether a reply can be sent for this notification now. */
export function canReply(n: MirroredNotification, f: DeviceFeatures | undefined) {
  return Boolean(f?.connected && f.effective.reply && n.current && n.reply && !n.redacted);
}

// ---------- Media ----------

/** Position now, extrapolated from the last authoritative position while playing. */
export function mediaPosition(s: MediaSession, now: number) {
  if (s.position_ms == null) return null;
  const elapsed = s.state === "playing" ? Math.max(0, now - s.received_ms) * (s.speed / 1000) : 0;
  const position = s.position_ms + elapsed;
  return s.duration_ms != null ? Math.min(position, s.duration_ms) : position;
}

export function formatDuration(ms: number) {
  const total = Math.max(0, Math.floor(ms / 1000));
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = String(total % 60).padStart(2, "0");
  return h > 0 ? `${h}:${String(m).padStart(2, "0")}:${s}` : `${m}:${s}`;
}

const artworks = new Map<string, string>();
const MAX_ARTWORKS = 16;

/** Album artwork as a validated data URL, cached in a small bounded map. */
export function useArtwork(device: string | undefined, art: string | null, revision: number) {
  const key = device && art ? `${device}/${art}` : null;
  const [loaded, setLoaded] = useState<{ key: string; url: string }>();
  useEffect(() => {
    if (!key || !device || !art) return;
    const hit = artworks.get(key);
    if (hit) {
      setLoaded((previous) => previous?.key === key && previous.url === hit ? previous : { key, url: hit });
      return;
    }
    let cancelled = false;
    commands
      .getMediaArtwork(device, art)
      .then((value) => {
        if (cancelled || !value || !value.startsWith("data:image/png;base64,")) return;
        if (artworks.size >= MAX_ARTWORKS) {
          const oldest = artworks.keys().next().value;
          if (oldest) artworks.delete(oldest);
        }
        artworks.set(key, value);
        setLoaded({ key, url: value });
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [key, device, art, revision]);
  return key ? (artworks.get(key) ?? (loaded?.key === key ? loaded.url : undefined)) : undefined;
}

const MEDIA_RESULT: Record<string, string> = {
  unsupported: "The player does not support that.",
  not_found: "The player closed.",
  not_permitted: "Media controls are off on the phone.",
  failed: "The player did not respond.",
};

export function mediaProblem(result: string | null) {
  return result && result !== "ok" ? (MEDIA_RESULT[result] ?? MEDIA_RESULT.failed) : null;
}

// ---------- Ring ----------

const RING_REASON: Record<string, string> = {
  silent_mode: "The phone is in silent or vibrate mode, so Android keeps it quiet.",
  do_not_disturb: "Do Not Disturb is on, so Android keeps it quiet.",
  volume_zero: "The ring volume is zero.",
  focus_denied: "Another app is using audio (for example a call).",
  rate_limited: "Asked again too quickly. Try again in a moment.",
  unsupported: "No ringtone is available on the phone.",
  revoked: "Ringing is off on the phone.",
  error: "The phone did not answer.",
};

/** Text for a finished, suppressed or failed ring, or null. */
export function ringProblem(ring: RingState) {
  if (ring.phase === "suppressed" || ring.phase === "failed") {
    return ring.reason ? (RING_REASON[ring.reason] ?? RING_REASON.error) : RING_REASON.error;
  }
  return null;
}

/** Why ringing is unavailable for a device, or null when it is available. */
export function ringBlocker(
  connected: boolean,
  localAllowed: boolean,
  f: DeviceFeatures | undefined,
): string | null {
  if (!connected) return "Connect the phone to ring it.";
  if (!localAllowed) return "Ringing is off for this phone in Settings.";
  if (!f?.supports_ring) return "Update OpenLink on the phone to ring it.";
  if (!f.peer?.ring_receive) return "Allow ringing on the phone, in OpenLink › Notifications.";
  if (!f.effective.ring) return "Ringing is not available right now.";
  return null;
}
