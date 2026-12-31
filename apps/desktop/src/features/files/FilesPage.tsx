import { lazy, Suspense, memo, useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import type { IconSvgElement } from "@hugeicons/react";
import {
  ArrowDown02Icon,
  ArrowUp02Icon,
  Cancel01Icon,
  Delete02Icon,
  DocumentAttachmentIcon,
  File01Icon,
  FileZipIcon,
  Image01Icon,
  MusicNote01Icon,
  Pdf01Icon,
  Video01Icon,
  DragDropIcon,
  FileDownloadIcon,
  FileUploadIcon,
  Folder01Icon,
  FolderOpenIcon,
  Settings02Icon,
  SmartPhone01Icon,
  Tick02Icon,
  Unlink02Icon,
} from "@hugeicons/core-free-icons";
import { Button, Icon, IconButton } from "../../components/primitives";
import { EmptyState, Notice, SegmentedControl } from "../../components/controls";
import { Dialog, useToast } from "../../components/overlays";
import { PageHeader } from "../shell/AppShell";
import { navigate } from "../../lib/app";
import { commands } from "../../lib/bindings";

/** Mirrors `DIRECT_OPEN` in src-tauri/src/files.rs, which enforces it; this only hides Open. */
const DIRECT_OPEN = new Set(["jpg", "jpeg", "png", "gif", "webp", "bmp", "heic", "heif", "avif", "tif", "tiff", "mp3", "m4a", "aac", "flac", "wav", "ogg", "opus", "amr", "mp4", "m4v", "mov", "mkv", "webm", "avi", "3gp", "pdf", "txt", "log", "csv"]);

function opensDirectly(name: string): boolean {
  const dot = name.lastIndexOf(".");
  return dot > 0 && DIRECT_OPEN.has(name.slice(dot + 1).toLowerCase());
}
import { openPairing, useEngine, type DeviceView } from "../../lib/engine";
import { deviceFeatures, setPermissions, useFeatures } from "../../lib/features";
import { files, formatBytes, formatEta, isActive, transferStatus, useFiles, type Transfer } from "../../lib/files";
import { DeviceSwitcher, deviceLabel, useSelectedDevice } from "../shared/DeviceSwitcher";
import { FolderActivity } from "./FolderProgress";
import "./files.css";

const TYPE_ICONS: [RegExp, IconSvgElement][] = [
  [/\.(jpe?g|png|gif|webp|heic|heif|bmp|svg|avif)$/i, Image01Icon],
  [/\.(mp4|mkv|mov|webm|avi|3gp)$/i, Video01Icon],
  [/\.(mp3|m4a|aac|flac|wav|ogg|opus)$/i, MusicNote01Icon],
  [/\.(zip|7z|rar|tar|gz|xz|apk)$/i, FileZipIcon],
  [/\.pdf$/i, Pdf01Icon],
  [/\.(txt|md|csv|log|json|docx?|odt|rtf|xlsx?|pptx?)$/i, DocumentAttachmentIcon],
];

/** "Downloads\OpenLink" from a full Windows path; the full path stays in the tooltip. */
function shortPath(path: string) {
  const parts = path.split(/[\\/]+/).filter(Boolean);
  return parts.length > 2 ? parts.slice(-2).join("\\") : path;
}

/** An icon chosen from the file name only; contents are never inspected. */
export function fileTypeIcon(name: string): IconSvgElement {
  return TYPE_ICONS.find(([pattern]) => pattern.test(name))?.[1] ?? File01Icon;
}

/** Opens the native picker and offers the chosen files. Returns a message for a toast, or null. */
export async function pickAndSend(device: DeviceView): Promise<string | null> {
  const id = await commands.pickFilesToSend(device.id);
  return id ? `Offered to ${device.display_name}` : null;
}

function useRun() {
  const toast = useToast();
  return (action: () => Promise<unknown>, failure: string, success?: string) =>
    action()
      .then(() => {
        if (success) toast({ title: success, tone: "neutral" });
      })
      .catch((e: unknown) => toast({ title: failure, description: String(e), tone: "danger" }));
}

const TransferRow = memo(function TransferRow({ t, peer }: { t: Transfer; peer: string }) {
  const run = useRun();
  const incoming = t.direction === "incoming";
  const title = t.files.length === 1 ? (t.files[0]?.name ?? "1 file") : `${t.files.length} files`;
  const fraction = t.total > 0 ? Math.min(1, t.bytes / t.total) : t.status === "completed" ? 1 : 0;
  const tone = t.status === "completed" ? "success" : t.status === "stopped" && t.reason !== "cancelled" ? "danger" : isActive(t) ? "accent" : "muted";
  const canCancel = t.status === "waiting_for_peer" || t.status === "connecting" || t.status === "running";
  // Every byte arrived but the transfer is not complete until the SHA-256 check passed.
  const verifying = t.status === "running" && t.total > 0 && t.bytes >= t.total;
  const available = t.files.map((f, i) => ({ f, i })).filter(({ f }) => f.available);
  return (
    <div className="transfer-row" tabIndex={0} data-transfer={t.id} aria-label={`${title}, ${transferStatus(t, peer)}`}>
      <span className={`transfer-icon transfer-icon-${incoming ? "in" : "out"}`} aria-hidden="true">
        <Icon icon={t.files.length === 1 ? fileTypeIcon(t.files[0]?.name ?? "") : incoming ? FileDownloadIcon : FileUploadIcon} size={16} />
        <span className="transfer-direction">
          <Icon icon={incoming ? ArrowDown02Icon : ArrowUp02Icon} size={10} />
        </span>
      </span>
      <div className="transfer-main">
        <div className="transfer-line">
          <span className="transfer-title" title={t.files.map((f) => f.name).join("\n")}>
            {title}
          </span>
          <span className="transfer-size tabular">{formatBytes(t.total)}</span>
        </div>
        <div className="transfer-line transfer-sub">
          <span className={`transfer-status transfer-status-${tone}`} role="status">
            {incoming ? `From ${peer}` : `To ${peer}`} · {transferStatus(t, peer)}
          </span>
          {t.status === "running" && !verifying ? (
            <span className="tabular transfer-rate">
              {formatBytes(t.bytes)} of {formatBytes(t.total)}
              {t.speed_bps > 0 ? ` · ${formatBytes(t.speed_bps)}/s · ${formatEta((t.total - t.bytes) / t.speed_bps)}` : ""}
            </span>
          ) : null}
        </div>
        {t.status === "running" || t.status === "connecting" ? (
          <div className="transfer-bar" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(fraction * 100)} aria-label="Progress">
            <div className="transfer-bar-fill" style={{ transform: `scaleX(${fraction})` }} />
          </div>
        ) : null}
        {t.status === "awaiting_decision" ? (
          <div className="transfer-actions">
            {t.files.length > 1 ? <p className="transfer-names">{t.files.map((f) => f.name).join(", ")}</p> : null}
            <Button size="sm" variant="primary" icon={Tick02Icon} onClick={() => void run(() => commands.respondFileOffer(t.id, true), "Not accepted")}>
              Accept
            </Button>
            <Button size="sm" variant="ghost" onClick={() => void run(() => commands.respondFileOffer(t.id, false), "Not declined")}>
              Decline
            </Button>
          </div>
        ) : null}
        {incoming && available.length > 0 && !isActive(t) ? (
          <div className="transfer-files">
            {available.slice(0, 6).map(({ f, i }) => (
              <div key={i} className="transfer-file">
                <span className="transfer-file-name">{f.name}</span>
                {opensDirectly(f.name) ? (
                  <Button size="sm" variant="ghost" onClick={() => void run(() => commands.openTransferredFile(t.id, i), "Not opened")}>
                    Open
                  </Button>
                ) : null}
                <Button size="sm" variant="ghost" icon={FolderOpenIcon} onClick={() => void run(() => commands.revealTransferredFile(t.id, i), "Not shown")}>
                  Show in folder
                </Button>
              </div>
            ))}
            {available.length > 6 ? <p className="transfer-names">and {available.length - 6} more in the same folder</p> : null}
          </div>
        ) : null}
      </div>
      {canCancel ? (
        <IconButton icon={Cancel01Icon} label="Cancel transfer" size="sm" onClick={() => void run(() => commands.cancelFileTransfer(t.id), "Not cancelled")} />
      ) : null}
    </div>
  );
});

function DropDialog({ devices, selected }: { devices: DeviceView[]; selected: DeviceView | undefined }) {
  const dropped = useFiles((s) => s.dropped);
  const featuresView = useFeatures((s) => s.view);
  const ready = devices.filter((d) => d.connection === "connected" && deviceFeatures(featuresView, d.id)?.effective.files_to_peer);
  const [target, setTarget] = useState<string | undefined>(undefined);
  const [busy, setBusy] = useState(false);
  const toast = useToast();
  const device = ready.find((d) => d.id === target) ?? ready.find((d) => d.id === selected?.id) ?? ready[0];
  const close = () => {
    if (dropped) void commands.discardDroppedFiles(dropped.id);
    files.set({ dropped: null });
  };
  const total = dropped?.files.reduce((sum, f) => sum + f.size, 0) ?? 0;
  const send = () => {
    if (!dropped || !device) return;
    setBusy(true);
    commands
      .sendDroppedFiles(dropped.id, device.id)
      .then(() => {
        files.set({ dropped: null });
        toast({ title: `Offered to ${device.display_name}`, tone: "neutral" });
      })
      .catch((e: unknown) => toast({ title: "Not sent", description: String(e), tone: "danger" }))
      .finally(() => setBusy(false));
  };
  return (
    <Dialog
      open={dropped !== null}
      onOpenChange={(open) => {
        if (!open) close();
      }}
      title={dropped ? `Send ${dropped.files.length} ${dropped.files.length === 1 ? "file" : "files"}, ${formatBytes(total)}` : "Send files"}
      width={480}
      footer={
        <>
          <Button variant="ghost" onClick={close}>
            Cancel
          </Button>
          <Button variant="primary" icon={FileUploadIcon} loading={busy} disabled={!device || !dropped?.files.length} onClick={send}>
            {device ? `Send to ${device.display_name}` : "Send"}
          </Button>
        </>
      }
    >
      {dropped ? (
        <div className="drop-dialog">
          <ul className="drop-list">
            {dropped.files.slice(0, 12).map((f, i) => (
              <li key={i}>
                <span className="drop-name">{f.name}</span>
                <span className="tabular drop-size">{formatBytes(f.size)}</span>
              </li>
            ))}
          </ul>
          {dropped.files.length > 12 ? <p className="detail-note">and {dropped.files.length - 12} more</p> : null}
          {dropped.skipped > 0 ? <p className="detail-note">{dropped.skipped} dropped {dropped.skipped === 1 ? "item is" : "items are"} not a file (folders are not sent) or over the 64-file limit.</p> : null}
          {ready.length > 1 ? (
            <SegmentedControl
              label="Send to"
              value={device?.id ?? ""}
              options={ready.map((d) => ({ value: d.id, label: deviceLabel(d, devices), icon: SmartPhone01Icon }))}
              onValueChange={setTarget}
            />
          ) : null}
          {ready.length === 0 ? <p className="detail-note">No connected phone accepts files. Turn on file transfer in Settings › Files and on the phone.</p> : null}
        </div>
      ) : null}
    </Dialog>
  );
}

const Explorer = lazy(() => import("./Explorer"));

export function FilesPage() {
  const [tab, setTab] = useState<"browse" | "transfers">("transfers");
  const browse = tab === "browse";
  const device = useSelectedDevice();
  const devices = useEngine((s) => s.view?.devices ?? []);
  const f = useFeatures((s) => deviceFeatures(s.view, device?.id));
  const view = useFiles((s) => s.view);
  const dragging = useFiles((s) => s.dragging);
  const run = useRun();
  const toast = useToast();
  const listRef = useRef<HTMLDivElement>(null);
  const [picking, setPicking] = useState(false);
  const names = useMemo(() => new Map(devices.map((d) => [d.id, deviceLabel(d, devices)])), [devices]);
  const transfers = view?.transfers ?? [];
  const waiting = transfers.filter((t) => t.status === "awaiting_decision");
  const rest = transfers.filter((t) => t.status !== "awaiting_decision");
  const canSend = !!device && device.connection === "connected" && !!f?.effective.files_to_peer;

  const pick = () => {
    if (!device || !canSend) return;
    setPicking(true);
    pickAndSend(device)
      .then((message) => message && toast({ title: message, tone: "neutral" }))
      .catch((e: unknown) => toast({ title: "Not sent", description: String(e), tone: "danger" }))
      .finally(() => setPicking(false));
  };

  useEffect(() => {
    const onKeyDown = (event: globalThis.KeyboardEvent) => {
      if (!browse && event.ctrlKey && !event.altKey && !event.shiftKey && event.key.toLowerCase() === "o") {
        event.preventDefault();
        pick();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  });

  const onListKey = (event: KeyboardEvent) => {
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    const rows = [...(listRef.current?.querySelectorAll<HTMLElement>(".transfer-row") ?? [])];
    const index = rows.indexOf(document.activeElement as HTMLElement);
    if (index < 0) return;
    event.preventDefault();
    rows[Math.min(rows.length - 1, Math.max(0, index + (event.key === "ArrowDown" ? 1 : -1)))]?.focus();
  };

  const header = (
    <PageHeader
      title="Files"
      subtitle={!browse && view?.download_dir ? <span title={view.download_dir}>Saving to {shortPath(view.download_dir)}</span> : undefined}
      actions={
        <>
          {device && <SegmentedControl label="Files view" value={tab} onValueChange={setTab}
            options={[{ value: "browse", label: "Browse" }, { value: "transfers", label: waiting.length ? "Transfers (" + waiting.length + ")" : "Transfers" }]} />}
          {device ? <DeviceSwitcher device={device} /> : null}
          {!browse && <><Button size="sm" icon={Folder01Icon} onClick={() => void run(() => commands.openDownloadFolder(), "Folder not opened")}>
            Open folder
          </Button>
          {device ? (
            <Button size="sm" variant="primary" icon={FileUploadIcon} disabled={!canSend} loading={picking} onClick={pick} shortcut={["Ctrl", "O"]}>
              Send files
            </Button>
          ) : null}
          </>}
          <IconButton icon={Settings02Icon} label="File settings" size="sm" onClick={() => navigate("settings", "files")} />
        </>
      }
    />
  );

  if (!device) {
    return (
      <>
        {header}
        <div className="page-center">
          <EmptyState
            icon={SmartPhone01Icon}
            title="No paired phone"
            description="Pair your Android phone to send files between it and this PC."
            actions={
              <Button variant="primary" onClick={() => void openPairing()}>
                Pair a device
              </Button>
            }
          />
        </div>
      </>
    );
  }

  if (browse) {
    return <>{header}<Suspense fallback={<div className="page-center" role="status">Opening folders...</div>}>
      <Explorer key={device.id + "/" + f?.explorer_epoch} device={device.id} connected={device.connection === "connected" && !!f?.connected}
        supported={!!f?.supports_explorer} />
    </Suspense></>;
  }

  const activity = <FolderActivity device={device.id} />;
  const p = device.permissions;
  if (!p.files_send && !p.files_receive && transfers.length === 0) {
    return (
      <>
        {header}
        {activity}
        <div className="page-center">
          <EmptyState
            icon={Folder01Icon}
            title="File transfer is off"
            description={`Send files of any size between this PC and ${device.display_name}, directly over your network and encrypted. Every incoming transfer waits for your approval, and every file is checked byte for byte.`}
            actions={
              <>
                <Button
                  variant="primary"
                  onClick={() =>
                    void setPermissions(device, { files_send: true, files_receive: true }).catch((e: unknown) =>
                      toast({ title: "Not enabled", description: String(e), tone: "danger" }),
                    )
                  }
                >
                  Turn on file transfer
                </Button>
                <Button variant="ghost" icon={Settings02Icon} onClick={() => navigate("settings", "files")}>
                  File settings
                </Button>
              </>
            }
          />
        </div>
        <DropDialog devices={devices} selected={device} />
      </>
    );
  }

  let banner: React.ReactNode = null;
  if (device.connection !== "connected") {
    banner = (
      <Notice tone="info" icon={Unlink02Icon} title={`${device.display_name} is not connected`}>
        Files are sent only while connected. A transfer that is interrupted is not resumed; send it again.
      </Notice>
    );
  } else if (!f?.supports_files) {
    banner = (
      <Notice tone="warning" icon={SmartPhone01Icon} title="The phone's OpenLink is too old for file transfer">
        Update OpenLink on the phone.
      </Notice>
    );
  } else if ((p.files_send && !f.effective.files_to_peer) || (p.files_receive && !f.effective.files_from_peer)) {
    banner = (
      <Notice tone="info" icon={SmartPhone01Icon} title="Part of file transfer is off on the phone">
        {p.files_send && !f.effective.files_to_peer ? "The phone does not accept files from this PC. " : ""}
        {p.files_receive && !f.effective.files_from_peer ? "The phone does not send files to this PC. " : ""}
        Change it in OpenLink › Files on the phone.
      </Notice>
    );
  }

  return (
    <>
      {header}
      {activity}
      <div className="files-page">
        {banner}
        <button
          type="button"
          className={`drop-zone${dragging ? " drop-zone-active" : ""}`}
          disabled={!canSend}
          onClick={pick}
          aria-label={`Drop files here or choose files to send to ${device.display_name}`}
        >
          <Icon icon={DragDropIcon} size={18} />
          <span>{dragging ? "Release to choose where to send" : canSend ? `Drop files here, or choose files to send to ${device.display_name}` : "Sending is not available right now"}</span>
        </button>
        {transfers.length === 0 ? (
          <p className="files-empty">No transfers yet.</p>
        ) : (
          <div className="transfer-list" ref={listRef} onKeyDown={onListKey}>
            {waiting.length > 0 ? (
              <section aria-label="Waiting for approval">
                <h2 className="list-group-header">Waiting for you</h2>
                {waiting.map((t) => (
                  <TransferRow key={t.id} t={t} peer={names.get(t.device) ?? "the phone"} />
                ))}
              </section>
            ) : null}
            {rest.length > 0 ? (
              <section aria-label="Transfers">
                <h2 className="list-group-header transfer-group-header">
                  <span>Transfers</span>
                  {rest.some((t) => !isActive(t)) ? (
                    <Button size="sm" variant="ghost" icon={Delete02Icon} onClick={() => void run(() => commands.clearFileTransfers(), "Not cleared")}>
                      Clear finished
                    </Button>
                  ) : null}
                </h2>
                {rest.map((t) => (
                  <TransferRow key={t.id} t={t} peer={names.get(t.device) ?? "the phone"} />
                ))}
              </section>
            ) : null}
          </div>
        )}
      </div>
      <DropDialog devices={devices} selected={device} />
    </>
  );
}
