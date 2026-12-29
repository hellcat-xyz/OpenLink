import { useCallback, useEffect, useRef, useState } from "react";
import { Camera01Icon, StopIcon } from "@hugeicons/core-free-icons";
import { listen } from "@tauri-apps/api/event";
import { Button, Spinner } from "../../components/primitives";
import { EmptyState, SegmentedControl } from "../../components/controls";
import { useToast } from "../../components/overlays";
import { commands } from "../../lib/bindings";
import { deviceFeatures, setPermissions, useFeatures } from "../../lib/features";
import { ScreenViewer, type ScreenState, type ViewerStats } from "../../lib/screen";
import { PageHeader } from "../shell/AppShell";
import { DeviceSwitcher, useSelectedDevice } from "../shared/DeviceSwitcher";
import "../screen/screen.css";

const transport = { read: commands.readWebcamPacket, stop: commands.stopWebcam, keyframe: commands.requestWebcamKeyframe };
const ACTIVE = new Set(["requested", "waiting", "starting", "streaming"]);

export function WebcamPage() {
  const device = useSelectedDevice();
  const f = useFeatures((s) => deviceFeatures(s.view, device?.id));
  const toast = useToast();
  const [state, setState] = useState<ScreenState | null>(null);
  const [front, setFront] = useState(false);
  const [mirror, setMirror] = useState(false);
  const [rotation, setRotation] = useState(0);
  const [starting, setStarting] = useState(false);
  const [picture, setPicture] = useState(false);
  const [stats, setStats] = useState<ViewerStats | null>(null);
  const [permissionBusy, setPermissionBusy] = useState(false);
  const canvas = useRef<HTMLCanvasElement>(null);
  const viewer = useRef<ScreenViewer | null>(null);
  const mine = state?.device === device?.id ? state : null;
  const active = starting || (mine != null && ACTIVE.has(mine.phase));
  const ready = !!device && device.connection === "connected" && device.permissions.webcam && f?.supports_webcam && f.peer?.webcam_send;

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

  const start = async (systemCamera = false) => {
    if (!device || !ready || !canvas.current || viewer.current) return;
    setStarting(true);
    if (systemCamera) {
      try { await commands.startWebcam(device.id, front, true); }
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
      const id = await commands.startWebcam(device.id, front, false);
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

  const blocked = !device ? "Pair a phone first." : !device.permissions.webcam ? "Allow camera requests on this PC first." :
    device.connection !== "connected" ? "Connect the phone to continue." : !f?.supports_webcam ? "Update OpenLink on the phone." :
    !f.peer?.webcam_send ? "Allow webcam access in OpenLink on the phone." : null;

  return <>
    <PageHeader title="Webcam" actions={<DeviceSwitcher device={device} />} />
    <div className="page-body screen-page">
      {blocked && !active ? <EmptyState icon={Camera01Icon} title="Camera unavailable" description={blocked}
        actions={device && !device.permissions.webcam ? <Button disabled={permissionBusy} onClick={() => void permission()}>Allow camera requests</Button> : undefined} /> : null}
      <div className="screen-stage is-fit" hidden={!!blocked && !active} data-live={picture || undefined}>
        <canvas ref={canvas} className="screen-canvas" aria-label="Live camera preview" hidden={!picture}
          style={{ transform: "rotate(" + rotation + "deg) scaleX(" + (mirror ? -1 : 1) + ")" }} />
        {!picture && <div className="screen-idle">
          {active ? <>{mine?.phase !== "streaming" && <Spinner size={18} />}<p role="status" className="screen-waiting-title">{mine?.phase === "streaming" ? (mine.virtual_camera != null ? "OpenLink Camera is streaming" : "Receiving camera video") : "Waiting for phone approval"}</p>
            <p className="screen-waiting-text">{mine?.virtual_camera != null && mine.phase === "streaming" ? "Select OpenLink Camera in your video app. Sharing continues in the tray." : "Open Webcam on your phone to approve or decline."}</p></> :
            <><SegmentedControl label="Camera" value={front ? "front" : "rear"} options={[{value:"rear",label:"Rear"},{value:"front",label:"Front"}]} onValueChange={(v) => setFront(v === "front")} />
            <Button icon={Camera01Icon} disabled={!ready} onClick={() => void start()}>Start preview</Button>
            <Button disabled={!ready} onClick={() => void start(true)}>Start virtual camera</Button>
            <p className="screen-idle-text">Up to 720p, 30 fps. Video only; no audio or recording. Fresh phone consent is required for every session.</p>
            {mine?.phase === "ended" && <p role="status" className="screen-idle-text">{mine.reason === "stopped" ? "Camera stopped" : mine.reason === "timeout" ? "Request expired" : mine.reason === "revoked" ? "Camera permission revoked" : "Camera session ended"}</p>}</>}
        </div>}
        {active && <div className="screen-toolbar" role="toolbar" aria-label="Camera controls">
          {picture && <><Button size="sm" onClick={() => setMirror(!mirror)}>{mirror ? "Unmirror" : "Mirror"}</Button>
          <Button size="sm" onClick={() => setRotation((v) => (v + 90) % 360)}>Rotate</Button></>}
          <Button size="sm" variant="danger" icon={StopIcon} onClick={() => {
            if (mine?.virtual_camera != null) void commands.stopWebcam(mine.virtual_camera).catch((error) => toast({ title: "Could not stop camera", description: String(error), tone: "danger" }));
            else stop();
          }}>Stop</Button>
        </div>}
        {picture && stats && <dl className="screen-stats tabular" aria-label="Camera performance">
          <div><dt>Resolution</dt><dd>{stats.width} × {stats.height}</dd></div>
          <div><dt>Rendered</dt><dd>{stats.renderedFps} fps</dd></div>
          <div><dt>Received</dt><dd>{((mine?.received_bitrate ?? 0) / 1_000_000).toFixed(1)} Mbit/s</dd></div>
          <div><dt>Dropped</dt><dd>{stats.dropped}</dd></div>
        </dl>}
      </div>
      <p className="screen-idle-text">Windows 11 virtual camera requires the OpenLink Camera component.</p>
      {device?.permissions.webcam && <div><Button size="sm" disabled={permissionBusy} onClick={() => void permission()}>Revoke camera access</Button></div>}
    </div>
  </>;
}
