import { ComputerIcon, SmartPhone01Icon } from "@hugeicons/core-free-icons";
import { Icon, StatusDot, Tooltip, type StatusTone } from "../../components/primitives";
import { app, navigate, useApp } from "../../lib/app";
import { connectedDevices, useEngine } from "../../lib/engine";

/**
 * Real connection status. One connected phone shows its name and battery; several show a count,
 * so the footer never implies that one of them is the device selected elsewhere.
 */
export function SidebarStatus({ collapsed }: { collapsed: boolean }) {
  const info = useApp((state) => state.info);
  const view = useEngine((s) => s.view);
  const connected = connectedDevices(view);
  const only = connected.length === 1 ? connected[0] : undefined;

  let tone: StatusTone = "neutral";
  let title = info?.computer_name ?? "This PC";
  let detail = "Starting";
  let icon = ComputerIcon;
  if (view?.status.state === "failed") {
    tone = "danger";
    detail = "Not available";
  } else if (connected.length > 1) {
    tone = "success";
    icon = SmartPhone01Icon;
    title = `${connected.length} devices connected`;
    detail = "Connected";
  } else if (only) {
    tone = "success";
    icon = SmartPhone01Icon;
    title = only.display_name;
    detail = only.battery ? `${only.battery.level}%${only.battery.charging ? ", charging" : ""}` : "Connected";
  } else if (view?.listener.state === "listening") {
    tone = view.devices.length ? "neutral" : "accent";
    detail = view.devices.length ? "Not connected" : "Ready to pair";
  } else if (view?.listener.state === "failed") {
    tone = "danger";
    detail = "Not accepting connections";
  }

  const open = () => {
    if (only) {
      app.set({ selectedDevice: only.id });
      navigate("overview");
    } else {
      navigate(connected.length ? "overview" : "devices");
    }
  };

  const button = (
    <button
      type="button"
      className="sidebar-status"
      onClick={open}
      aria-label={collapsed ? `${title}, ${detail}` : undefined}
    >
      <span className="sidebar-status-icon">
        <Icon icon={icon} size={15} />
        {collapsed ? <StatusDot tone={tone} /> : null}
      </span>
      <span className="sidebar-status-text">
        <span className="sidebar-status-name">{title}</span>
        <span className="sidebar-status-detail">
          <StatusDot tone={tone} />
          <span className={only?.battery ? "tabular" : undefined}>{detail}</span>
        </span>
      </span>
    </button>
  );
  return collapsed ? (
    <Tooltip label={`${title} · ${detail}`} side="right">
      {button}
    </Tooltip>
  ) : (
    button
  );
}
