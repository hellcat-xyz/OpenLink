import { useState } from "react";
import {
  ArrowRight01Icon,
  ClipboardIcon,
  ComputerPhoneSyncIcon,
  FileUploadIcon,
  Folder01Icon,
  Notification03Icon,
  Settings01Icon,
  Sent02Icon,
} from "@hugeicons/core-free-icons";
import { Button, Icon } from "../../components/primitives";
import { useToast } from "../../components/overlays";
import { navigate } from "../../lib/app";
import type { DeviceView } from "../../lib/engine";
import { clipStatus, deviceFeatures, notificationBlocker, useFeatures } from "../../lib/features";
import { isActive, useFiles } from "../../lib/files";
import { ago, count } from "../../lib/format";
import { sendCurrentClipboard } from "../clipboard/ClipboardPage";
import { pickAndSend } from "../files/FilesPage";

const BLOCKED: Record<string, string> = {
  disabled_here: "Off",
  disconnected: "Shown while connected",
  unsupported: "Update OpenLink on the phone",
  waiting: "Starting",
  no_access: "Allow notification access on the phone",
  listener_off: "Stopped on the phone",
  disabled_phone: "Off on the phone",
  syncing: "Syncing",
};

/** "2 in progress", "6 files received 2 min ago"-style line from the real transfer list of one device. */
function useFilesLine(device: DeviceView, enabled: boolean): string {
  // Recomputed only when the transfer list changes (at most four times a second while bytes flow).
  const transfers = useFiles((s) => s.view?.transfers);
  if (!enabled) return "Off";
  const mine = transfers?.filter((t) => t.device === device.id) ?? [];
  const active = mine.filter(isActive);
  const waiting = active.filter((t) => t.status === "awaiting_decision").length;
  if (waiting) return `${count(waiting, "offer")} to accept`;
  if (active.length) return `${active.length} in progress`;
  const last = mine.find((t) => t.status === "completed");
  if (last) {
    const name = last.files.length === 1 ? last.files[0]?.name : count(last.files.length, "file");
    return `${name} ${last.direction === "incoming" ? "received" : "sent"} ${ago(last.finished_ms ?? last.created_ms)}`;
  }
  return "No transfers yet";
}

/** One line per feature with its real state, plus the actions that work right now. */
export function FeatureSummary({ device }: { device: DeviceView }) {
  const toast = useToast();
  const [busy, setBusy] = useState<"files" | "clipboard" | null>(null);
  const f = useFeatures((s) => deviceFeatures(s.view, device.id));
  const latest = useFeatures((s) => s.view?.clipboard.find((c) => c.device === device.id));
  const blocker = notificationBlocker(device, f);
  const current = f?.notifications.filter((n) => n.current && !n.hidden).length ?? 0;
  const notifications = blocker
    ? BLOCKED[blocker]
    : f?.unseen && f.unseen >= current
      ? `${f.unseen} unread`
      : current
        ? `${count(current, "notification")}${f?.unseen ? `, ${f.unseen} unread` : ""}`
        : "No notifications";
  const p = device.permissions;
  const clipboard = !p.clipboard_send && !p.clipboard_receive
    ? "Off"
    : latest
      ? latest.state === "waiting"
        ? `Text received ${ago(latest.at_ms)}, not copied`
        : `${clipStatus(latest)} ${ago(latest.at_ms)}`
      : p.clipboard_auto_send
        ? "Sends copies automatically"
        : "Nothing shared yet";
  const filesLine = useFilesLine(device, p.files_send || p.files_receive);

  const connected = device.connection === "connected";
  const canSendFiles = connected && !!f?.effective.files_to_peer;
  const canSendClip = connected && !!f?.effective.clipboard_to_peer;

  const sendFiles = () => {
    setBusy("files");
    pickAndSend(device)
      .then((message) => message && toast({ title: message, tone: "neutral" }))
      .catch((e: unknown) => toast({ title: "Not sent", description: String(e), tone: "danger" }))
      .finally(() => setBusy(null));
  };
  const sendClipboard = () => {
    setBusy("clipboard");
    let sensitive = false;
    sendCurrentClipboard(device, async () => {
      sensitive = true;
      return false;
    })
      .then((message) =>
        toast(
          sensitive
            ? { title: "Marked private by another app", description: "Send it from the Clipboard page to confirm.", tone: "neutral" }
            : { title: message, tone: "neutral" },
        ),
      )
      .catch((e: unknown) => toast({ title: "Not sent", description: String(e), tone: "danger" }))
      .finally(() => setBusy(null));
  };

  return (
    <>
      <div className="overview-section">
        <h3 className="overview-section-title">Features</h3>
        <div className="overview-actions" role="group" aria-label="Quick actions">
        {canSendFiles ? (
          <Button size="sm" icon={FileUploadIcon} loading={busy === "files"} onClick={sendFiles}>
            Send files
          </Button>
        ) : null}
        {canSendClip ? (
          <Button size="sm" icon={Sent02Icon} loading={busy === "clipboard"} onClick={sendClipboard}>
            Send clipboard
          </Button>
        ) : null}
          {f?.effective.screen && device.connection === "connected" ? (
            <Button size="sm" icon={ComputerPhoneSyncIcon} onClick={() => navigate("screen")}>
              Mirror screen
            </Button>
          ) : null}
          <Button size="sm" variant="ghost" icon={Settings01Icon} onClick={() => navigate("devices")}>
            Manage device
          </Button>
        </div>
      </div>
      <div className="panel feature-summary">
        <SummaryRow icon={Notification03Icon} label="Notifications" value={notifications ?? "Unavailable"} onClick={() => navigate("notifications")} />
        <SummaryRow icon={ClipboardIcon} label="Clipboard" value={clipboard} onClick={() => navigate("clipboard")} />
        <SummaryRow
          icon={Folder01Icon}
          label="Files"
          value={filesLine}
          onClick={() => navigate("files")}

        />
      </div>
    </>
  );
}

function SummaryRow({
  icon,
  label,
  value,
  onClick,
}: {
  icon: typeof ClipboardIcon;
  label: string;
  value: string;
  onClick: () => void;
}) {
  return (
    <button type="button" className="feature-summary-row" onClick={onClick}>
      <Icon icon={icon} size={15} />
      <span className="feature-summary-label">{label}</span>
      <span className="feature-summary-value" title={value}>
        {value}
      </span>
      <Icon icon={ArrowRight01Icon} size={14} className="feature-summary-go" />
    </button>
  );
}
