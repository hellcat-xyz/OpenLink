import { useCallback, useEffect, useRef, useState } from "react";
import {
  ChartLineData01Icon,
  ComputerPhoneSyncIcon,
  FullScreenIcon,
  MinimizeScreenIcon,
  Settings02Icon,
  SquareArrowExpand01Icon,
  StopIcon,
  Unlink02Icon,
} from "@hugeicons/core-free-icons";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { Button, IconButton, Spinner } from "../../components/primitives";
import { EmptyState, SegmentedControl } from "../../components/controls";
import { useToast } from "../../components/overlays";
import { commands, type ScreenPreset } from "../../lib/bindings";
import { navigate } from "../../lib/app";
import type { DeviceView } from "../../lib/engine";
import { deviceFeatures, useFeatures, type DeviceFeatures } from "../../lib/features";
import { endReason, PRESETS, ScreenViewer, startScreenSync, useScreen, type ScreenState, type ViewerStats } from "../../lib/screen";
import { PageHeader } from "../shell/AppShell";
import { DeviceSwitcher, useSelectedDevice } from "../shared/DeviceSwitcher";
import "./screen.css";

/** Why mirroring cannot start for a device, or null when it can. */
export function screenBlocker(device: DeviceView | undefined, f: DeviceFeatures | undefined) {
  if (!device) return { title: "No phone paired", text: "Pair a phone to mirror its screen here." };
  if (!device.permissions.screen) return { title: "Screen mirroring is off", text: "Turn it on for this phone in Settings › Devices." };
  if (device.connection !== "connected") return { title: "Phone not connected", text: "Mirroring is available while the phone is connected." };
  if (!f?.supports_screen) return { title: "Not supported by the phone", text: "Update OpenLink on the phone to mirror its screen." };
  if (!f.peer) return { title: "Connecting", text: "Waiting for the phone's settings." };
  if (!f.peer.screen_send) return { title: "Off on the phone", text: "On the phone, allow screen sharing in OpenLink › Screen sharing." };
  return null;
}

const ACTIVE = new Set(["requested", "waiting", "starting", "streaming"]);

function formatRate(bps: number | null | undefined) {
  if (!bps) return "–";
  return bps >= 1_000_000 ? `${(bps / 1_000_000).toFixed(1)} Mbit/s` : `${Math.round(bps / 1000)} kbit/s`;
}

function Stats({ s, v }: { s: ScreenState; v: ViewerStats | null }) {
  const rows: [string, string][] = [
    ["Rendered", v ? `${v.renderedFps} fps` : "–"],
    ["Received", `${s.received_fps} fps, ${formatRate(s.received_bitrate)}`],
    ["Encoder target", `${formatRate(s.target_bitrate)}${s.fps ? `, ≤ ${s.fps} fps` : ""}`],
    ["Resolution", s.width && s.height ? `${s.width} × ${s.height}` : "–"],
    ["Dropped", `${s.dropped} on receive, ${v?.dropped ?? 0} in viewer`],
    ["Decoder", v?.decoder ? `${v.decoder === "prefer-hardware" ? "Hardware preferred" : "Software preferred"} (${v.codec ?? ""})` : "–"],
    ["Decode time", v?.decodeMs != null ? `${v.decodeMs.toFixed(1)} ms` : "–"],
    ["Network queueing", `${s.queue_delay_ms} ms`],
    ["Phone encoder", s.encoder ? `${s.encoder}${s.hardware_encoder ? " (hardware)" : s.hardware_encoder === false ? " (software)" : ""}` : "–"],
  ];
  return (
    <dl className="screen-stats tabular" aria-label="Performance">
      {rows.map(([k, val]) => (
        <div key={k}>
          <dt>{k}</dt>
          <dd>{val}</dd>
        </div>
      ))}
      <p className="screen-stats-note">Network queueing is how much later than usual the latest picture arrived (compared with the last 5–10 s), not end-to-end latency.</p>
    </dl>
  );
}

function Waiting({ s, device }: { s: ScreenState; device: DeviceView }) {
  const text =
    s.phase === "starting"
      ? "Connecting to the phone's screen"
      : `On ${device.display_name}, tap Start in the OpenLink notification, then choose what to share.`;
  return (
    <div className="screen-waiting" role="status">
      <Spinner size={18} />
      <p className="screen-waiting-title">{s.phase === "starting" ? "Starting" : "Waiting for the phone"}</p>
      <p className="screen-waiting-text">{text}</p>
    </div>
  );
}

export function ScreenPage() {
  const device = useSelectedDevice();
  const f = useFeatures((s) => deviceFeatures(s.view, device?.id));
  const state = useScreen((s) => s.view);
  const toast = useToast();
  const [preset, setPreset] = useState<ScreenPreset>("balanced");
  const [fit, setFit] = useState(true);
  const [showStats, setShowStats] = useState(false);
  const [fullscreen, setFullscreen] = useState(false);
  const [viewerStats, setViewerStats] = useState<ViewerStats | null>(null);
  const [hasPicture, setHasPicture] = useState(false);
  const [starting, setStarting] = useState(false);
  const canvas = useRef<HTMLCanvasElement>(null);
  const viewer = useRef<ScreenViewer | null>(null);

  useEffect(() => {
    void startScreenSync().catch(() => undefined);
  }, []);

  const mine = state?.device === device?.id ? state : null;
  const active = mine != null && ACTIVE.has(mine.phase);
  const blocker = screenBlocker(device, f);

  const teardown = useCallback(() => {
    viewer.current?.close();
    viewer.current = null;
    setStarting(false);
    setHasPicture(false);
    setViewerStats(null);
  }, []);

  const stop = useCallback(() => {
    viewer.current?.stop();
    teardown();
  }, [teardown]);

  const start = async () => {
    if (!device || !canvas.current || viewer.current) return;
    setStarting(true);
    const v = new ScreenViewer(canvas.current, setViewerStats, () => setHasPicture(true), (error) => {
      if (viewer.current !== v) return;
      teardown();
      if (error) toast({ title: "The viewer stopped", description: String(error), tone: "danger" });
    });
    viewer.current = v;
    try {
      const id = await commands.startScreen(device.id, { preset, short_side: null, fps: null, bitrate_kbps: null });
      void v.read(id);
    } catch (e: unknown) {
      if (viewer.current !== v) return;
      teardown();
      toast({ title: "Mirroring did not start", description: String(e), tone: "danger" });
    }
  };

  // Leaving the page or changing devices ends this viewer.
  useEffect(() => {
    let hiddenTimer = 0;
    const onVisibility = () => {
      window.clearTimeout(hiddenTimer);
      if (document.visibilityState === "hidden") hiddenTimer = window.setTimeout(stop, 5000);
    };
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      document.removeEventListener("visibilitychange", onVisibility);
      window.clearTimeout(hiddenTimer);
      if (viewer.current) stop();
    };
  }, [device?.id, stop]);

  const setFull = useCallback(async (on: boolean) => {
    setFullscreen(on);
    await getCurrentWindow().setFullscreen(on).catch(() => undefined);
  }, []);

  useEffect(() => {
    if (!fullscreen) return;
    const windowHandle = getCurrentWindow();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        void setFull(false);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
      void windowHandle.setFullscreen(false).catch(() => undefined);
    };
  }, [fullscreen, setFull]);

  useEffect(() => {
    if (!active && fullscreen) void setFull(false);
  }, [active, fullscreen, setFull]);

  const changePreset = (next: ScreenPreset) => {
    setPreset(next);
    if (active) {
      void viewer.current?.setQuality(next).catch((e: unknown) => toast({ title: "Quality not changed", description: String(e), tone: "danger" }));
    }
  };

  const streaming = active && hasPicture;
  return (
    <>
      <PageHeader
        title="Screen"
        actions={
          <>
            <SegmentedControl label="Quality" value={preset} options={PRESETS.map((p) => ({ value: p.value, label: p.label }))} onValueChange={(v) => changePreset(v as ScreenPreset)} />
            <DeviceSwitcher device={device} />
          </>
        }
      />
      <div className="page-body screen-page">
        {blocker && !active ? (
          <EmptyState
            icon={device?.connection === "connected" || !device ? ComputerPhoneSyncIcon : Unlink02Icon}
            title={blocker.title}
            description={blocker.text}
            actions={
              device && !device.permissions.screen ? (
                <Button size="sm" icon={Settings02Icon} onClick={() => navigate("settings", "devices")}>
                  Open Settings
                </Button>
              ) : undefined
            }
          />
        ) : null}
        <div className={`screen-stage${fullscreen ? " is-fullscreen" : ""}${fit ? " is-fit" : " is-actual"}`} hidden={!!blocker && !active} data-live={streaming || undefined}>
          <canvas ref={canvas} className="screen-canvas" aria-label={device ? `Screen of ${device.display_name}` : "Phone screen"} hidden={!streaming} />
          {!active && device && !blocker ? (
            <div className="screen-idle">
              {mine?.phase === "ended" ? <p className="screen-ended" role="status">{endReason(mine.reason)}</p> : null}
              <Button icon={ComputerPhoneSyncIcon} disabled={starting} onClick={() => void start()}>
                Start mirroring
              </Button>
              <p className="screen-idle-text">{PRESETS.find((p) => p.value === preset)?.detail}. You confirm on the phone each time.</p>
            </div>
          ) : null}
          {active && mine && !streaming && device ? <Waiting s={mine} device={device} /> : null}
          {active ? (
            <div className="screen-toolbar" role="toolbar" aria-label="Mirroring">
              <IconButton icon={fit ? SquareArrowExpand01Icon : MinimizeScreenIcon} label={fit ? "Actual size" : "Fit to window"} size="sm" onClick={() => setFit(!fit)} />
              <IconButton icon={ChartLineData01Icon} label={showStats ? "Hide performance" : "Show performance"} size="sm" aria-pressed={showStats} onClick={() => setShowStats(!showStats)} />
              <IconButton icon={fullscreen ? MinimizeScreenIcon : FullScreenIcon} label={fullscreen ? "Exit full screen" : "Full screen"} shortcut={fullscreen ? ["Esc"] : undefined} size="sm" onClick={() => void setFull(!fullscreen)} />
              <Button size="sm" variant="danger" icon={StopIcon} onClick={stop}>
                Stop
              </Button>
            </div>
          ) : null}
          {active && showStats && mine ? <Stats s={mine} v={viewerStats} /> : null}
        </div>
      </div>
    </>
  );
}
