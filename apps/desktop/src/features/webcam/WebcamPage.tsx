import { useCallback, useEffect, useRef, useState } from "react";
import { Camera01Icon, StopIcon } from "@hugeicons/core-free-icons";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { Button, Spinner } from "../../components/primitives";
import { EmptyState, SegmentedControl } from "../../components/controls";
import { useToast } from "../../components/overlays";
import { commands } from "../../lib/bindings";
import { deviceFeatures, setPermissions, useFeatures } from "../../lib/features";
import { ScreenViewer, type ScreenState, type ViewerStats } from "../../lib/screen";
import { PageHeader } from "../shell/AppShell";
import { DeviceSwitcher, useSelectedDevice } from "../shared/DeviceSwitcher";
import "../screen/screen.css";
import "./webcam.css";

const transport = { read: commands.readWebcamPacket, stop: commands.stopWebcam, keyframe: commands.requestWebcamKeyframe };
const ACTIVE = new Set(["requested", "waiting", "starting", "streaming"]);
const MODES = ["480p", "720p", "1080p"].flatMap((size) => [24, 30, 60].map((fps) => `${size} · ${fps} fps`));

export function WebcamPage() {
  const device = useSelectedDevice();
  const f = useFeatures((s) => deviceFeatures(s.view, device?.id));
  const toast = useToast();
  const [state, setState] = useState<ScreenState | null>(null);
  const [front, setFront] = useState(false);
  const [preferredMode, setPreferredMode] = useState<number | null>(null);
  const [mirror, setMirror] = useState(false);
  const [rotation, setRotation] = useState(0);
  const [starting, setStarting] = useState(false);
  const [picture, setPicture] = useState(false);
  const [stats, setStats] = useState<ViewerStats | null>(null);
  const [permissionBusy, setPermissionBusy] = useState(false);
  const [fullscreen, setFullscreen] = useState(false);
  const [adjusting, setAdjusting] = useState(false);
  const canvas = useRef<HTMLCanvasElement>(null);
  const viewer = useRef<ScreenViewer | null>(null);
  const mine = state?.device === device?.id ? state : null;
  const active = starting || (mine != null && ACTIVE.has(mine.phase));
  const otherActive = state != null && ACTIVE.has(state.phase) && state.device !== device?.id;
  const controlMask = mine?.requested_fps === 60 ? 0 : ((f?.peer?.webcam_controls ?? 0) >> (mine?.webcam_front ? 3 : 0)) & 7;
  const mask = f?.peer?.webcam_modes;
  const modes = MODES.map((label, index) => ({ label, index })).filter(({index}) => mask != null && (mask & (1 << (index + (front ? 9 : 0)))) !== 0);
  const mode = modes.some((m) => m.index === preferredMode) ? preferredMode : (modes.find((m) => m.index === 4)?.index ?? modes[0]?.index ?? null);
  const available = mask == null || modes.length > 0;
  const ready = !otherActive && available && !!device && device.connection === "connected" && device.permissions.webcam && f?.supports_webcam && f.peer?.webcam_send;

  useEffect(() => {
    let disposed = false;
    let received = false;
    let unlisten: (() => void) | undefined;
    void listen<ScreenState>("webcam", (event) => {
      if (!disposed) { received = true; setState(event.payload); }
    }).then(async (unsub) => {
      if (disposed) { unsub(); return; }
      unlisten = unsub;
      const initial = await commands.getWebcam();
      if (!disposed && !received) setState(initial);
    }).catch(() => undefined);
    return () => { disposed = true; unlisten?.(); };
  }, []);

  const stop = useCallback(() => {
    viewer.current?.stop();
    viewer.current = null;
    setPicture(false);
    setStarting(false);
    setStats(null);
  }, []);

  useEffect(() => {
    const onVisibility = () => { if (document.hidden) stop(); };
    document.addEventListener("visibilitychange", onVisibility);
    return () => { document.removeEventListener("visibilitychange", onVisibility); stop(); };
  }, [device?.id, stop]);

  useEffect(() => { if (!ready) stop(); }, [ready, stop]);

  const setFull = useCallback(async (on: boolean) => {
    setFullscreen(on);
    await getCurrentWindow().setFullscreen(on).catch(() => setFullscreen(false));
  }, []);
  useEffect(() => {
    if (!fullscreen) return;
    const key = (event: KeyboardEvent) => { if (event.key === "Escape") void setFull(false); };
    window.addEventListener("keydown", key);
    return () => { window.removeEventListener("keydown", key); void getCurrentWindow().setFullscreen(false).catch(() => undefined); };
  }, [fullscreen, setFull]);
  useEffect(() => { if (!picture && fullscreen) void setFull(false); }, [picture, fullscreen, setFull]);

  const adjust = async (control: number, value: number) => {
    const id = mine?.webcam_viewer;
    if (id == null || mine?.phase !== "streaming" || adjusting) return;
    setAdjusting(true);
    try { await commands.adjustWebcam(id, control, value); }
    catch (error) { toast({ title: "Camera adjustment failed", description: String(error), tone: "danger" }); }
    finally { setAdjusting(false); }
  };

  const start = async (systemCamera = false) => {
    if (!device || !ready || !canvas.current || viewer.current) return;
    setStarting(true);
    if (systemCamera) {
      try { await commands.startWebcam(device.id, front, true, mode); }
      catch (error) { toast({ title: "Virtual camera unavailable", description: String(error), tone: "danger" }); }
      finally { setStarting(false); }
      return;
    }
    const v = new ScreenViewer(canvas.current, setStats, () => setPicture(true), (error) => {
      if (viewer.current !== v) return;
      stop();
      if (error) toast({ title: "Camera preview stopped", description: String(error), tone: "danger" });
    }, transport);
    viewer.current = v;
    try {
      const id = await commands.startWebcam(device.id, front, false, mode);
      void v.read(id);
    } catch (error) {
      if (viewer.current !== v) return;
      stop();
      toast({ title: "Camera did not start", description: String(error), tone: "danger" });
    }
  };

  const permission = async () => {
    if (!device || permissionBusy) return;
    setPermissionBusy(true);
    try {
      if (device.permissions.webcam) stop();
      await setPermissions(device, { webcam: !device.permissions.webcam });
    } catch (error) {
      toast({ title: "Permission not changed", description: String(error), tone: "danger" });
    } finally { setPermissionBusy(false); }
  };

  const blocked = otherActive ? "Another phone has an active camera session." : !device ? "Pair a phone first." : !device.permissions.webcam ? "Allow camera requests on this PC first." :
    device.connection !== "connected" ? "Connect the phone to continue." : !f?.supports_webcam ? "Update OpenLink on the phone." :
    !f.peer?.webcam_send ? "Allow webcam access in OpenLink on the phone." : null;

  return <>
    <PageHeader title="Webcam" actions={<DeviceSwitcher device={device} />} />
    <div className="page-body screen-page">
      {blocked && !active ? <EmptyState icon={Camera01Icon} title="Camera unavailable" description={blocked}
        actions={device && !device.permissions.webcam ? <Button disabled={permissionBusy} onClick={() => void permission()}>Allow camera requests</Button> : undefined} /> : null}
      <div className={`screen-stage is-fit${fullscreen ? " is-fullscreen" : ""}`} hidden={!!blocked && !active} data-live={picture || undefined}>
        <canvas ref={canvas} className="screen-canvas" aria-label="Live camera preview" hidden={!picture}
          style={{ transform: "rotate(" + rotation + "deg) scaleX(" + (mirror ? -1 : 1) + ")" }} />
        {!picture && <div className="screen-idle">
          {active ? <>{mine?.phase !== "streaming" && <Spinner size={18} />}<p role="status" className="screen-waiting-title">{mine?.phase === "streaming" ? (mine.virtual_camera != null ? "OpenLink Camera is streaming" : "Receiving camera video") : "Waiting for phone approval"}</p>
            <p className="screen-waiting-text">{mine?.virtual_camera != null && mine.phase === "streaming" ? "Select OpenLink Camera in your video app. Sharing continues in the tray." : "Open Webcam on your phone to approve or decline."}</p></> :
            <><SegmentedControl label="Camera" value={front ? "front" : "rear"} options={[{value:"rear",label:"Rear"},{value:"front",label:"Front"}]} onValueChange={(v) => { setFront(v === "front"); setPreferredMode(null); }} />
            {mask != null && modes.length > 0 && <label>Capture quality <select aria-label="Capture quality" value={mode ?? ""} onChange={(e) => setPreferredMode(Number(e.target.value))}>
              {modes.map(({label,index}) => <option key={index} value={index}>{label}</option>)}
            </select></label>}
            {mask != null && modes.length === 0 && <p role="status">This camera has no compatible capture modes.</p>}
            {mode != null && mode % 3 === 2 && <p className="screen-idle-text">60 fps capture may use a high-speed sensor mode; bright lighting helps. Manual adjustments are unavailable in 60 fps mode.</p>}
            <Button icon={Camera01Icon} disabled={!ready} onClick={() => void start()}>Start preview</Button>
            <Button disabled={!ready} onClick={() => void start(true)}>Start virtual camera</Button>
            <p className="screen-idle-text">Video only; no audio or recording. Fresh phone consent is required for every session. The Windows virtual camera outputs 720p at 30 or 60 fps, depending on the requested mode.</p>
            {mine?.phase === "ended" && <p role="status" className="screen-idle-text">{mine.reason === "stopped" ? "Camera stopped" : mine.reason === "timeout" ? "Request expired" : mine.reason === "revoked" ? "Camera permission revoked" : "Camera session ended"}</p>}</>}
        </div>}
        {active && <div className="screen-toolbar" role="toolbar" aria-label="Camera controls">
          {picture && <><Button size="sm" onClick={() => setMirror(!mirror)}>{mirror ? "Unmirror" : "Mirror"}</Button>
          <Button size="sm" onClick={() => setRotation((v) => (v + 90) % 360)}>Rotate</Button>
          <Button size="sm" onClick={() => void setFull(!fullscreen)}>{fullscreen ? "Exit full screen" : "Full screen"}</Button></>}
          <Button size="sm" variant="danger" icon={StopIcon} onClick={() => {
            if (mine?.virtual_camera != null) void commands.stopWebcam(mine.virtual_camera).catch((error) => toast({ title: "Could not stop camera", description: String(error), tone: "danger" }));
            else stop();
          }}>Stop</Button>
        </div>}
        {mine?.phase === "streaming" && <dl className="screen-stats tabular" aria-label="Camera performance">
          <div><dt>Target</dt><dd>{mine.requested_fps} fps</dd></div>
          {picture && stats && <div><dt>Resolution</dt><dd>{stats.width} × {stats.height}</dd></div>}
          <div><dt>Incoming</dt><dd>{mine.received_fps} fps</dd></div>
          {picture && stats && <div><dt>Rendered</dt><dd>{stats.renderedFps} fps</dd></div>}
          <div><dt>Bitrate</dt><dd>{(mine.received_bitrate / 1_000_000).toFixed(1)} Mbit/s</dd></div>
          <div><dt>Dropped</dt><dd>{picture && stats ? stats.dropped : mine.dropped}</dd></div>
        </dl>}
      </div>
      {otherActive && state?.webcam_viewer != null && <Button size="sm" variant="danger" onClick={() => void commands.stopWebcam(state.webcam_viewer!).catch((error) => toast({ title: "Could not stop camera", description: String(error), tone: "danger" }))}>Stop active camera</Button>}
      {mine?.phase === "streaming" && mine.webcam_viewer != null && controlMask !== 0 && <div className="webcam-adjustments" role="group" aria-label="Phone camera adjustments">
        {(controlMask & 1) !== 0 && <div><span>Zoom</span><div className="webcam-adjust-buttons">{[0, 250, 500, 750, 1000].map((value) => <Button key={value} size="sm" disabled={adjusting} onClick={() => void adjust(0, value)}>{value === 0 ? "1x" : `${value / 10}%`}</Button>)}</div></div>}
        {(controlMask & 2) !== 0 && <div><span>Exposure</span><div className="webcam-adjust-buttons">{[["Darker",0],["Neutral",500],["Brighter",1000]].map(([label,value]) => <Button key={String(value)} size="sm" disabled={adjusting} onClick={() => void adjust(1, Number(value))}>{label}</Button>)}</div></div>}
        {(controlMask & 4) !== 0 && <div><span>Flashlight</span><div className="webcam-adjust-buttons"><Button size="sm" disabled={adjusting} onClick={() => void adjust(2, 1000)}>On</Button><Button size="sm" disabled={adjusting} onClick={() => void adjust(2, 0)}>Off</Button></div></div>}
      </div>}
      <p className="screen-idle-text">Windows 11 virtual camera requires the OpenLink Camera component. To change camera facing or quality, stop and request a new session.</p>
      {device?.permissions.webcam && <div><Button size="sm" disabled={permissionBusy} onClick={() => void permission()}>Revoke camera access</Button></div>}
    </div>
  </>;
}
