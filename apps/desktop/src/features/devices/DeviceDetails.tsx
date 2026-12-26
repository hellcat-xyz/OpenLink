import { useState } from "react";
import {
  BatteryCharging01Icon,
  BatteryFullIcon,
  Delete02Icon,
  MoreHorizontalIcon,
  PencilEdit01Icon,
  SmartPhone01Icon,
  Unlink02Icon,
} from "@hugeicons/core-free-icons";
import { Button, Icon, IconButton, StatusDot, type StatusTone } from "../../components/primitives";
import { ConfirmDialog, Dialog, Menu, TextField, useToast } from "../../components/overlays";
import { commands } from "../../lib/bindings";
import { CONNECTION_LABEL, manufacturerLabel, modelLabel, osLabel, timeAgo, type DeviceView } from "../../lib/engine";
import { RingButton } from "./RingButton";
import "./devices.css";

export function connectionTone(device: DeviceView): StatusTone {
  switch (device.connection) {
    case "connected":
      return "success";
    case "connecting":
      return "accent";
    default:
      return "neutral";
  }
}

const PLUGGED: Record<string, string> = {
  ac: "charger",
  usb: "USB",
  wireless: "wireless charger",
  dock: "dock",
};

/** Ten-segment gauge; the number carries the value, the bar gives its shape at a glance. */
export function BatteryGauge({ level, charging }: { level: number; charging: boolean }) {
  const filled = Math.round(level / 10);
  const low = level <= 15 && !charging;
  return (
    <div className={`battery${low ? " battery-low" : ""}${charging ? " battery-charging" : ""}`}>
      <span className="battery-value tabular">
        {level}
        <span className="battery-unit">%</span>
      </span>
      <span className="battery-bar" aria-hidden="true">
        {Array.from({ length: 10 }, (_, i) => (
          <span key={i} className={i < filled ? "on" : undefined} />
        ))}
      </span>
    </div>
  );
}

function batteryText(device: DeviceView) {
  const b = device.battery;
  if (!b) return null;
  if (b.charging) return b.level >= 100 ? "Full" : `Charging${PLUGGED[b.plugged] ? ` via ${PLUGGED[b.plugged]}` : ""}`;
  return b.plugged !== "none" && b.plugged !== "unknown" ? "Plugged in, not charging" : "On battery";
}

function Row({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <div className="detail-row">
      <dt>{label}</dt>
      <dd>{children}</dd>
    </div>
  );
}

function RenameDialog({ device, open, onOpenChange }: { device: DeviceView; open: boolean; onOpenChange: (open: boolean) => void }) {
  const [name, setName] = useState(device.local_name ?? device.display_name);
  const [busy, setBusy] = useState(false);
  const toast = useToast();
  const bytes = new TextEncoder().encode(name.trim()).length;
  const invalid = bytes > 63;
  const save = () => {
    if (invalid) return;
    setBusy(true);
    commands
      .renameDevice(device.id, name.trim() === device.reported_name ? null : name.trim() || null)
      .then(() => onOpenChange(false))
      .catch((e: unknown) => toast({ title: "Name not saved", description: String(e), tone: "danger" }))
      .finally(() => setBusy(false));
  };
  return (
    <Dialog
      open={open}
      onOpenChange={onOpenChange}
      title="Rename device"
      description={`Shown only on this PC. The phone calls itself “${device.reported_name}”.`}
      width={400}
      footer={
        <>
          <Button variant="ghost" onClick={() => onOpenChange(false)}>
            Cancel
          </Button>
          <Button variant="primary" loading={busy} disabled={invalid} onClick={save}>
            Save
          </Button>
        </>
      }
    >
      <form
        onSubmit={(event) => {
          event.preventDefault();
          save();
        }}
      >
        <TextField
          aria-label="Device name"
          value={name}
          maxLength={63}
          autoFocus
          invalid={invalid}
          placeholder={device.reported_name}
          onChange={(event) => setName(event.target.value)}
        />
        <p className="field-hint">Leave empty to use the phone’s own name.</p>
      </form>
    </Dialog>
  );
}

/** Header, battery, and facts of one device, with its real actions. */
export function DeviceDetails({ device, compact = false }: { device: DeviceView; compact?: boolean }) {
  const toast = useToast();
  const [renaming, setRenaming] = useState(false);
  const [forgetting, setForgetting] = useState(false);
  const [busy, setBusy] = useState(false);
  const connected = device.connection === "connected";
  const model = modelLabel(device);
  const run = (action: () => Promise<unknown>, failure: string) => {
    setBusy(true);
    action()
      .catch((e: unknown) => toast({ title: failure, description: String(e), tone: "danger" }))
      .finally(() => setBusy(false));
  };

  let status = CONNECTION_LABEL[device.connection];
  if (connected && device.connected_since_ms) status = `Connected ${timeAgo(device.connected_since_ms)}`;
  else if (!device.connected_once) status = "Waiting for the first connection";
  else if (device.last_seen_ms && device.connection === "disconnected") status = `Last seen ${timeAgo(device.last_seen_ms)}`;

  return (
    <section className={`device-details${compact ? " compact" : ""}`} aria-label={device.display_name}>
      <header className="device-header">
        <span className="device-avatar">
          <Icon icon={SmartPhone01Icon} size={22} />
        </span>
        <div className="device-heading">
          <h2>{device.display_name}</h2>
          <p>
            {[model === device.display_name ? null : model, osLabel(device)].filter(Boolean).join(" · ")}
            {device.info && !device.info.live ? <span className="stale-tag">Last known</span> : null}
          </p>
          <p className="device-status">
            <StatusDot tone={connectionTone(device)} pulse={device.connection === "connecting"} />
            <span>{status}</span>
          </p>
        </div>
        <div className="device-actions">
          <RingButton device={device} />
          {connected ? (
            <Button size="sm" icon={Unlink02Icon} loading={busy} onClick={() => run(() => commands.disconnectDevice(device.id), "Could not disconnect")}>
              Disconnect
            </Button>
          ) : null}
          <Menu
            trigger={<IconButton icon={MoreHorizontalIcon} label="More actions" size="sm" />}
            items={[
              { label: "Rename…", icon: PencilEdit01Icon, onSelect: () => setRenaming(true) },
              "separator",
              { label: "Forget device…", icon: Delete02Icon, destructive: true, onSelect: () => setForgetting(true) },
            ]}
          />
        </div>
      </header>

      {device.connection === "disconnected_by_user" ? (
        <p className="device-explain">
          Disconnected from this PC. To reconnect, tap <strong>Connect</strong> in OpenLink on the phone.
        </p>
      ) : !connected ? (
        <p className="device-explain">
          Reconnects automatically when OpenLink runs on the phone and both devices share a network.
        </p>
      ) : null}

      <div className="device-panels">
        <div className="panel battery-panel">
          <div className="panel-label">
            <Icon icon={device.battery?.charging ? BatteryCharging01Icon : BatteryFullIcon} size={14} />
            Battery
          </div>
          {device.battery ? (
            <>
              <BatteryGauge level={device.battery.level} charging={device.battery.charging} />
              <span className="panel-caption">{batteryText(device)}</span>
            </>
          ) : (
            <span className="panel-empty">{connected ? "Waiting for the phone" : "Shown while connected"}</span>
          )}
        </div>
        <dl className="panel detail-list">
          {device.info?.manufacturer ? <Row label="Manufacturer">{manufacturerLabel(device.info.manufacturer)}</Row> : null}
          {device.info ? <Row label="Model"><span className="selectable">{device.info.model}</span></Row> : null}
          {device.info?.os_version ? (
            <Row label="Android">
              {device.info.os_version}
              {device.info.api_level ? <span className="muted"> · API {device.info.api_level}</span> : null}
            </Row>
          ) : null}
          {device.address ? (
            <Row label="Address">
              <span className="selectable tabular">{device.address}</span>
            </Row>
          ) : null}
          <Row label="Paired">{new Date(device.paired_at_ms).toLocaleDateString(undefined, { dateStyle: "medium" })}</Row>
          <Row label="Device ID">
            <span className="selectable mono device-id" title={device.id}>
              {device.id.slice(0, 8)}…
            </span>
          </Row>
        </dl>
      </div>

      <RenameDialog key={String(renaming)} device={device} open={renaming} onOpenChange={setRenaming} />
      <ConfirmDialog
        open={forgetting}
        onOpenChange={setForgetting}
        title={`Forget ${device.display_name}?`}
        description="The phone can no longer connect to this PC. If it is connected now, it is told to remove this PC too. To use it again, pair it again."
        confirmLabel="Forget device"
        destructive
        busy={busy}
        onConfirm={() =>
          run(async () => {
            await commands.forgetDevice(device.id);
            setForgetting(false);
          }, "Device not forgotten")
        }
      />
    </section>
  );
}
