import { ArrowRight01Icon, ClipboardIcon, Notification03Icon } from "@hugeicons/core-free-icons";
import { Icon } from "../../components/primitives";
import { navigate } from "../../lib/app";
import type { DeviceView } from "../../lib/engine";
import { clipStatus, deviceFeatures, notificationBlocker, useFeatures } from "../../lib/features";
import { count, shortTime } from "../../lib/format";

const BLOCKED: Record<string, string> = {
  disabled_here: "Off",
  disconnected: "Shown while connected",
  unsupported: "The phone's app is too old",
  waiting: "Starting",
  no_access: "Notification access not allowed on the phone",
  listener_off: "Listener stopped on the phone",
  disabled_phone: "Sharing is off on the phone",
  syncing: "Getting the current list",
};

/** One line per feature with its real state; the pages hold the details. */
export function FeatureSummary({ device }: { device: DeviceView }) {
  const f = useFeatures((s) => deviceFeatures(s.view, device.id));
  const latest = useFeatures((s) => s.view?.clipboard.find((c) => c.device === device.id));
  const blocker = notificationBlocker(device, f);
  const current = f?.notifications.filter((n) => n.current && !n.hidden).length ?? 0;
  const notifications = blocker
    ? BLOCKED[blocker]
    : `${count(current, "notification")}${f?.unseen ? `, ${f.unseen} unseen` : ""}`;
  const p = device.permissions;
  const clipboard = !p.clipboard_send && !p.clipboard_receive
    ? "Off"
    : latest
      ? `${latest.direction === "incoming" ? "Received" : "Sent"} ${shortTime(latest.at_ms)} · ${clipStatus(latest)}`
      : p.clipboard_auto_send
        ? "Sending copies automatically"
        : "Nothing shared yet";
  return (
    <div className="panel feature-summary">
      <button type="button" className="feature-summary-row" onClick={() => navigate("notifications")}>
        <Icon icon={Notification03Icon} size={15} />
        <span className="feature-summary-label">Notifications</span>
        <span className="feature-summary-value">{notifications}</span>
        <Icon icon={ArrowRight01Icon} size={14} className="feature-summary-go" />
      </button>
      <button type="button" className="feature-summary-row" onClick={() => navigate("clipboard")}>
        <Icon icon={ClipboardIcon} size={15} />
        <span className="feature-summary-label">Clipboard</span>
        <span className="feature-summary-value">{clipboard}</span>
        <Icon icon={ArrowRight01Icon} size={14} className="feature-summary-go" />
      </button>
    </div>
  );
}
