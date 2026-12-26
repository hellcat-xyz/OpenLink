import {
  Add01Icon,
  HelpCircleIcon,
  LockIcon,
  NoInternetIcon,
  SmartPhone01Icon,
  UserBlock01Icon,
} from "@hugeicons/core-free-icons";
import { Button, Icon } from "../../components/primitives";
import { Notice } from "../../components/controls";
import { PageHeader } from "../shell/AppShell";
import { navigate, useApp, app } from "../../lib/app";
import { openPairing, useEngine, type DeviceView } from "../../lib/engine";
import { DeviceDetails } from "../devices/DeviceDetails";
import { FeatureSummary } from "./FeatureSummary";
import { NowPlayingCompact } from "../media/MediaPage";
import { SegmentedControl } from "../../components/controls";
import "./overview.css";

/** PC and phone joined by a locked link. Line art in theme colors; no raster assets. */
function LinkIllustration() {
  return (
    <svg className="link-art" width="232" height="88" viewBox="0 0 232 88" aria-hidden="true">
      <g fill="none" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round">
        <rect x="4" y="14" width="78" height="52" rx="6" className="art-device" />
        <path d="M30 78h26M43 66v12" className="art-device" />
        <rect x="11" y="21" width="64" height="38" rx="2.5" className="art-screen" />
        <rect x="178" y="10" width="40" height="70" rx="8" className="art-device" />
        <path d="M193 17h10" className="art-device" />
        <path d="M90 44h80" className="art-link" strokeDasharray="2 6" />
      </g>
      <g transform="translate(116 44)">
        <circle r="15" className="art-badge" />
        <path d="M-5 -1v-3a5 5 0 0 1 10 0v3M-7 -1h14v9h-14z" fill="none" strokeWidth="1.6" strokeLinejoin="round" className="art-lock" />
      </g>
    </svg>
  );
}

function Onboarding() {
  const listenerFailed = useEngine((s) => s.view?.listener.state === "failed");
  const status = useEngine((s) => s.view?.status);
  return (
    <div className="onboarding">
      <LinkIllustration />
      <h2 className="onboarding-title">Connect your phone</h2>
      <p className="onboarding-text">
        Pair your Android phone once with a QR code. It reconnects whenever both devices share a network.
      </p>
      {status?.state === "failed" ? (
        <Notice tone="danger" icon={HelpCircleIcon} title={status.title}>
          {status.detail}
        </Notice>
      ) : listenerFailed ? (
        <Notice tone="danger" icon={HelpCircleIcon} title="This PC is not accepting connections">
          OpenLink could not open its network port. Open Settings › Connection for details.
        </Notice>
      ) : null}
      <div className="onboarding-actions">
        <Button variant="primary" icon={Add01Icon} onClick={() => void openPairing()} disabled={status?.state !== "running"}>
          Pair a device
        </Button>
        <Button variant="ghost" icon={HelpCircleIcon} onClick={() => navigate("settings", "connection")}>
          Connection help
        </Button>
      </div>
      <ul className="onboarding-facts">
        <li>
          <Icon icon={NoInternetIcon} size={14} />
          Local network only
        </li>
        <li>
          <Icon icon={LockIcon} size={14} />
          TLS 1.3, both devices verified
        </li>
        <li>
          <Icon icon={UserBlock01Icon} size={14} />
          No account, no cloud
        </li>
      </ul>
    </div>
  );
}

function pickDevice(devices: DeviceView[], selected: string | null) {
  const connected = devices.filter((d) => d.connection === "connected");
  return devices.find((d) => d.id === selected) ?? connected[0] ?? devices[0];
}

export function OverviewPage() {
  const devices = useEngine((s) => s.view?.devices ?? []);
  const selectedId = useApp((s) => s.selectedDevice);
  const device = pickDevice(devices, selectedId);
  const add = (
    <Button size="sm" icon={Add01Icon} onClick={() => void openPairing()}>
      Add device
    </Button>
  );
  return (
    <>
      <PageHeader title="Overview" actions={add} />
      <div className="page-body">
        {device ? (
          <div className="overview">
            {devices.length > 1 ? (
              <SegmentedControl
                label="Device"
                value={device.id}
                options={devices.map((d) => ({ value: d.id, label: d.display_name, icon: SmartPhone01Icon }))}
                onValueChange={(id) => app.set({ selectedDevice: id })}
              />
            ) : null}
            <div className="overview-grid">
              <DeviceDetails device={device} />
              <div className="overview-side">
                <NowPlayingCompact device={device} />
                <FeatureSummary device={device} />
              </div>
            </div>
          </div>
        ) : (
          <Onboarding />
        )}
      </div>
    </>
  );
}
