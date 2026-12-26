import { useMemo, useState } from "react";
import {
  MusicNote03Icon,
  NextIcon,
  PauseIcon,
  PlayIcon,
  PreviousIcon,
  Settings02Icon,
  Unlink02Icon,
} from "@hugeicons/core-free-icons";
import { Button, Icon, IconButton } from "../../components/primitives";
import { EmptyState, SegmentedControl } from "../../components/controls";
import { useToast } from "../../components/overlays";
import { commands } from "../../lib/bindings";
import { navigate } from "../../lib/app";
import type { DeviceView } from "../../lib/engine";
import { formatDuration, mediaPosition, mediaProblem, useArtwork, useNow, type MediaSession } from "../../lib/ext";
import { deviceFeatures, useFeatures, type DeviceFeatures } from "../../lib/features";
import { PageHeader } from "../shell/AppShell";
import { DeviceSwitcher, useSelectedDevice } from "../shared/DeviceSwitcher";
import "./media.css";

/** Why media is not shown for a device, or null when it is. */
export function mediaBlocker(device: DeviceView | undefined, f: DeviceFeatures | undefined) {
  if (!device) return { title: "No phone paired", text: "Pair a phone to control its media here." };
  if (!device.permissions.media) return { title: "Media controls are off", text: "Turn them on for this phone in Settings › Devices." };
  if (device.connection !== "connected") return { title: "Phone not connected", text: "Media appears when the phone connects." };
  if (!f?.supports_media) return { title: "Not supported by the phone", text: "Update OpenLink on the phone to use media controls." };
  if (!f.peer) return { title: "Connecting", text: "Waiting for the phone's settings." };
  if (f.peer.notification_access !== "granted") return { title: "Notification access needed", text: "On the phone, allow notification access for OpenLink. Media sessions are read through it." };
  if (!f.peer.media_send) return { title: "Off on the phone", text: "On the phone, turn on Media controls in OpenLink › Notifications." };
  return null;
}

function Artwork({ device, session, revision, size }: { device: string; session: MediaSession; revision: number; size: "lg" | "sm" }) {
  const url = useArtwork(device, session.artwork, revision);
  return (
    <div className={`media-art media-art-${size}`}>
      {url ? <img src={url} alt="" draggable={false} /> : <Icon icon={MusicNote03Icon} size={size === "lg" ? 40 : 18} />}
    </div>
  );
}

function useControl(device: string, session: MediaSession) {
  const toast = useToast();
  return (action: "play" | "pause" | "previous" | "next" | "seek", position: number | null = null) =>
    commands
      .mediaControl(device, session.id, action, position == null ? null : Math.round(position))
      .catch((e: unknown) => toast({ title: "Not sent to the player", description: String(e), tone: "danger" }));
}

/** Previous, play/pause and next; only what the session supports is enabled. */
export function Transport({ device, session, size = "md" }: { device: string; session: MediaSession; size?: "md" | "sm" }) {
  const control = useControl(device, session);
  const playing = session.state === "playing" || session.state === "buffering";
  const btn = size === "sm" ? "sm" : "md";
  return (
    <div className={`media-transport media-transport-${size}`}>
      <IconButton icon={PreviousIcon} label="Previous" size={btn} disabled={!session.can_previous} onClick={() => void control("previous")} />
      {playing ? (
        <IconButton icon={PauseIcon} label="Pause" size={btn} className="media-play" disabled={!session.can_pause} onClick={() => void control("pause")} />
      ) : (
        <IconButton icon={PlayIcon} label="Play" size={btn} className="media-play" disabled={!session.can_play} onClick={() => void control("play")} />
      )}
      <IconButton icon={NextIcon} label="Next" size={btn} disabled={!session.can_next} onClick={() => void control("next")} />
    </div>
  );
}

/** Progress, extrapolated locally from the last reported position; seekable when supported. */
function Progress({ device, session }: { device: string; session: MediaSession }) {
  const control = useControl(device, session);
  const now = useNow(session.state === "playing" && session.position_ms != null);
  const [dragging, setDragging] = useState<number | null>(null);
  const position = dragging ?? mediaPosition(session, now);
  const duration = session.duration_ms;
  if (position == null || duration == null || duration <= 0) {
    return <p className="media-progress-none">{session.state === "playing" ? "Playing" : "Progress not available"}</p>;
  }
  const commit = () => {
    if (dragging != null) void control("seek", dragging);
    setDragging(null);
  };
  return (
    <div className="media-progress">
      <span className="tabular">{formatDuration(position)}</span>
      <input
        type="range"
        className="media-slider"
        min={0}
        max={duration}
        step={1000}
        value={position}
        disabled={!session.can_seek}
        aria-label="Playback position"
        aria-valuetext={`${formatDuration(position)} of ${formatDuration(duration)}`}
        style={{ ["--progress" as string]: `${(position / duration) * 100}%` }}
        onChange={(e) => setDragging(Number(e.target.value))}
        onPointerUp={commit}
        onKeyUp={(e) => {
          if (e.key.startsWith("Arrow") || e.key === "Home" || e.key === "End" || e.key === "PageUp" || e.key === "PageDown") commit();
        }}
        onBlur={() => setDragging(null)}
      />
      <span className="tabular">{formatDuration(duration)}</span>
    </div>
  );
}

const STATE: Record<string, string> = { playing: "Playing", paused: "Paused", buffering: "Buffering", stopped: "Stopped", unknown: "" };

function NowPlaying({ device, f, session }: { device: string; f: DeviceFeatures; session: MediaSession }) {
  const problem = mediaProblem(f.media.last_result);
  return (
    <section className="now-playing" aria-label={`${session.app_name || "Player"}: ${session.title}`}>
      <Artwork device={device} session={session} revision={f.media.artwork_revision} size="lg" />
      <div className="now-playing-main">
        <p className="media-app">
          {session.app_name || "Media player"}
          {STATE[session.state] ? <span className="media-state">{STATE[session.state]}</span> : null}
        </p>
        <h2 className="media-title selectable">{session.title || "Unknown title"}</h2>
        <p className="media-artist selectable">{[session.artist, session.album].filter(Boolean).join(", ") || "Unknown artist"}</p>
        <Transport device={device} session={session} />
        <Progress device={device} session={session} />
        {problem ? (
          <p className="detail-note" role="status">
            {problem}
          </p>
        ) : null}
      </div>
    </section>
  );
}

/** Picks the selected session if it still exists, else a playing one, else the first. */
export function pickSession(sessions: MediaSession[], selected: string | null) {
  return sessions.find((s) => s.id === selected) ?? sessions.find((s) => s.state === "playing") ?? sessions[0];
}

export function MediaPage() {
  const device = useSelectedDevice();
  const f = useFeatures((s) => deviceFeatures(s.view, device?.id));
  const [selected, setSelected] = useState<string | null>(null);
  const sessions = useMemo(() => f?.media.sessions ?? [], [f]);
  const blocker = mediaBlocker(device, f);
  const session = pickSession(sessions, selected);
  return (
    <>
      <PageHeader title="Media" subtitle="Control playback on the phone. Audio stays on the phone." actions={<DeviceSwitcher device={device} />} />
      <div className="page-body media-page">
        {blocker ? (
          <EmptyState
            icon={device?.connection === "connected" || !device ? MusicNote03Icon : Unlink02Icon}
            title={blocker.title}
            description={blocker.text}
            actions={
              device && !device.permissions.media ? (
                <Button size="sm" icon={Settings02Icon} onClick={() => navigate("settings", "devices")}>
                  Open Settings
                </Button>
              ) : undefined
            }
          />
        ) : !session || !f || !device ? (
          <EmptyState icon={MusicNote03Icon} title="Nothing playing" description="Start playback in an app on the phone. It appears here." />
        ) : (
          <>
            {sessions.length > 1 ? (
              <SegmentedControl
                label="Player"
                value={session.id}
                options={sessions.map((s) => ({ value: s.id, label: s.app_name || s.title || "Player", icon: MusicNote03Icon }))}
                onValueChange={setSelected}
              />
            ) : null}
            <NowPlaying device={device.id} f={f} session={session} />
          </>
        )}
      </div>
    </>
  );
}

/** Compact now-playing row for Overview; renders nothing when no media is available. */
export function NowPlayingCompact({ device }: { device: DeviceView }) {
  const f = useFeatures((s) => deviceFeatures(s.view, device.id));
  if (!f || mediaBlocker(device, f)) return null;
  const session = pickSession(f.media.sessions, null);
  if (!session) return null;
  return (
    <section className="now-playing-compact" aria-label="Now playing">
      <button type="button" className="now-playing-open" onClick={() => navigate("media")} title="Open Media (Ctrl+6)">
        <Artwork device={device.id} session={session} revision={f.media.artwork_revision} size="sm" />
        <span className="now-playing-text">
          <span className="media-title-sm">{session.title || "Unknown title"}</span>
          <span className="media-artist-sm">{session.artist || session.app_name}</span>
        </span>
      </button>
      <Transport device={device.id} session={session} size="sm" />
    </section>
  );
}
