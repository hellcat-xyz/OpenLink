import { useState } from "react";
import { Alert02Icon, Add01Icon } from "@hugeicons/core-free-icons";
import { SettingsRow, Notice } from "../../components/controls";
import { Button, StatusDot } from "../../components/primitives";
import { useToast } from "../../components/overlays";
import { navigate } from "../../lib/app";
import { commands, type NetworkProfile } from "../../lib/bindings";
import { openPairing, useEngine } from "../../lib/engine";
import type { SettingsItem } from "./items";

function ListenerRow() {
  const listener = useEngine((s) => s.view?.listener);
  let value = "Starting";
  let tone: "success" | "danger" | "neutral" = "neutral";
  let description = "Phones connect to this port. OpenLink uses 4716 unless another program holds it.";
  if (listener?.state === "listening") {
    value = `Port ${listener.port}`;
    tone = "success";
    if (listener.fallback) description = "Port 4716 was busy, so Windows assigned this port. QR codes include it.";
  } else if (listener?.state === "failed") {
    value = "Not accepting connections";
    tone = "danger";
    description = listener.message;
  }
  return (
    <SettingsRow
      label="Incoming connections"
      description={description}
      control={
        <span className="settings-value settings-status">
          <StatusDot tone={tone} />
          <span className="tabular">{value}</span>
        </span>
      }
    />
  );
}

function AddressRow() {
  const addresses = useEngine((s) => s.view?.local.addresses ?? []);
  return (
    <SettingsRow
      label="This PC’s addresses"
      description={addresses.length ? "Use one of these for a manual connection from the phone." : "No Wi-Fi or Ethernet network with a private address is connected."}
      control={<span className="settings-value selectable tabular">{addresses.join(", ") || "None"}</span>}
    />
  );
}

function DiscoveryRow() {
  const discovery = useEngine((s) => s.view?.discovery);
  const failed = discovery?.state === "failed";
  return (
    <SettingsRow
      label="Discovery on the local network"
      description={
        failed
          ? `${discovery.message}. Phones can still connect to addresses they already know or that you enter.`
          : "Paired phones find this PC through mDNS. Only an anonymous identifier is announced, never names."
      }
      control={
        <span className="settings-value settings-status">
          <StatusDot tone={discovery?.state === "advertising" ? "success" : failed ? "warning" : "neutral"} />
          {discovery?.state === "advertising" ? "Announcing" : failed ? "Unavailable" : "Off"}
        </span>
      }
    />
  );
}

function NetworkRow() {
  const [profiles, setProfiles] = useState<NetworkProfile[] | null>(null);
  const [busy, setBusy] = useState(false);
  const toast = useToast();
  const check = () => {
    setBusy(true);
    commands
      .networkProfiles()
      .then(setProfiles)
      .catch((e: unknown) => toast({ title: "Could not read network category", description: String(e), tone: "danger" }))
      .finally(() => setBusy(false));
  };
  const publicNets = profiles?.filter((p) => p.category === "public") ?? [];
  return (
    <>
      <SettingsRow
        label="Network category"
        description={
          profiles
            ? profiles.map((p) => `${p.interface}: ${p.category}`).join(", ") || "No connected network."
            : "Windows blocks incoming connections on Public networks unless you allowed OpenLink there."
        }
        control={
          <Button size="sm" loading={busy} onClick={check}>
            {profiles ? "Check again" : "Check"}
          </Button>
        }
      />
      {publicNets.length ? (
        <div className="settings-row settings-row-notice">
          <Notice tone="warning" icon={Alert02Icon} title={`${publicNets.map((p) => p.interface).join(", ")} is a Public network`}>
            If this is your home or office network, set it to Private in Windows Settings › Network &amp; internet,
            and allow OpenLink when Windows Firewall asks. OpenLink never changes firewall settings itself.
          </Notice>
        </div>
      ) : null}
    </>
  );
}

const TIPS: [string, string][] = [
  ["Use the same network", "The phone and this PC must be on the same Wi-Fi or LAN. Guest networks often isolate devices from each other."],
  ["Allow OpenLink through the firewall", "The first time OpenLink runs, Windows asks whether to allow it. Allow it on Private networks."],
  ["Allow local network access on the phone", "Android asks for local network access. Without it the phone cannot reach this PC."],
  ["Code expired or did not match", "Select New code in the pairing window. Reject any request whose code differs from the phone’s."],
];

function TipsRows() {
  return (
    <>
      {TIPS.map(([title, text]) => (
        <SettingsRow key={title} label={title} description={text} />
      ))}
    </>
  );
}

function DiagnosticsRow() {
  const view = useEngine((s) => s.view);
  const info = view
    ? [
        `engine: ${view.status.state}`,
        `listener: ${view.listener.state === "listening" ? `port ${view.listener.port}` : view.listener.state}`,
        `discovery: ${view.discovery.state}`,
        `addresses: ${view.local.addresses.length}`,
        `paired: ${view.devices.length}, connected: ${view.devices.filter((d) => d.connection === "connected").length}`,
        `device id: ${view.local.device_id.slice(0, 8)}…`,
      ].join("\n")
    : "engine: starting";
  return (
    <SettingsRow
      label="Diagnostics"
      description={<pre className="settings-diagnostics selectable">{info}</pre>}
    />
  );
}

function DevicesRow() {
  const devices = useEngine((s) => s.view?.devices ?? []);
  const connected = devices.filter((d) => d.connection === "connected").length;
  return (
    <SettingsRow
      label="Paired devices"
      description={devices.length ? `${devices.length} paired, ${connected} connected now.` : "No phone is paired with this PC."}
      control={
        <>
          <Button size="sm" variant="ghost" onClick={() => navigate("devices")}>
            Manage
          </Button>
          <Button size="sm" icon={Add01Icon} onClick={() => void openPairing()}>
            Pair a device
          </Button>
        </>
      }
    />
  );
}

function IdentityRow() {
  const id = useEngine((s) => s.view?.local.device_id ?? "");
  return (
    <SettingsRow
      label="This PC’s device ID"
      description={<span className="selectable mono settings-id">{id || "Not available"}</span>}
    />
  );
}

const Static = (label: string, description: string) => () => <SettingsRow label={label} description={description} />;

export const connectionItems: SettingsItem[] = [
  { id: "listener", section: "connection", group: "Status", label: "Incoming connections", keywords: "port listen firewall", Render: ListenerRow },
  { id: "addresses", section: "connection", group: "Status", label: "This PC’s addresses", keywords: "ip manual address", Render: AddressRow },
  { id: "discovery", section: "connection", group: "Status", label: "Discovery", keywords: "mdns discovery find network", Render: DiscoveryRow },
  { id: "network", section: "connection", group: "Status", label: "Network category", keywords: "public private firewall profile", Render: NetworkRow },
  { id: "tips", section: "connection", group: "Troubleshooting", label: "Troubleshooting", keywords: "help problem cannot connect firewall same network permission expired code", Render: TipsRows },
  { id: "diagnostics", section: "connection", group: "Diagnostics", label: "Diagnostics", keywords: "debug status log", Render: DiagnosticsRow },
  { id: "devices", section: "devices", group: "Devices", label: "Paired devices", keywords: "phone pair manage forget", Render: DevicesRow },
  { id: "identity", section: "privacy", group: "This PC", label: "Device ID", keywords: "fingerprint identity key", Render: IdentityRow },
  {
    id: "key",
    section: "privacy",
    group: "This PC",
    label: "Identity key",
    keywords: "private key credential manager",
    Render: Static("Identity key", "An ECDSA P-256 key stored in Windows Credential Manager for your account. It never leaves this PC."),
  },
  {
    id: "encryption",
    section: "privacy",
    group: "Connections",
    label: "Encryption",
    keywords: "tls encryption security",
    Render: Static("Encryption", "TLS 1.3 with mutual authentication. Each device checks the other’s key fingerprint, learned during pairing."),
  },
  {
    id: "data",
    section: "privacy",
    group: "Connections",
    label: "Your data",
    keywords: "privacy telemetry account cloud",
    Render: Static("Your data", "OpenLink has no account, no telemetry and no cloud service. Devices talk to each other directly on your network."),
  },
];
