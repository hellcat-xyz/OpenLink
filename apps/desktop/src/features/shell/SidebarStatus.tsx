import { ComputerIcon, SmartPhone01Icon } from "@hugeicons/core-free-icons";
import { Icon, StatusDot, type StatusTone } from "../../components/primitives";
import { navigate, useApp } from "../../lib/app";
import { connectedDevices, useEngine } from "../../lib/engine";

/** Real connection status: the connected phone, or this PC's reachability. */
export function SidebarStatus() {
  const info = useApp((state) => state.info);
  const view = useEngine((s) => s.view);
  const connected = connectedDevices(view);
  const first = connected[0];

  let tone: StatusTone = "neutral";
  let title = info?.computer_name ?? "This PC";
  let detail = "Starting";
  let icon = ComputerIcon;
  if (view?.status.state === "failed") {
    tone = "danger";
    detail = "Not available";
  } else if (first) {
    tone = "success";
    icon = SmartPhone01Icon;
    title = first.display_name;
    detail = first.battery
      ? `Connected · ${first.battery.level}%${first.battery.charging ? ", charging" : ""}`
      : "Connected";
    if (connected.length > 1) detail = `${connected.length} devices connected`;
  } else if (view?.listener.state === "listening") {
    tone = view.devices.length ? "neutral" : "accent";
    detail = view.devices.length ? "No device connected" : "Ready to pair";
  } else if (view?.listener.state === "failed") {
    tone = "danger";
    detail = "Not accepting connections";
  }

  return (
    <button type="button" className="sidebar-status" onClick={() => navigate(first ? "overview" : "devices")}>
      <Icon icon={icon} size={15} />
      <span className="sidebar-status-text">
        <span className="sidebar-status-name">{title}</span>
        <span className="sidebar-status-detail">
          <StatusDot tone={tone} />
          <span className={first?.battery ? "tabular" : undefined}>{detail}</span>
        </span>
      </span>
    </button>
  );
}
