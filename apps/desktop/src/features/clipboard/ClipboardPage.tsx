import { useDeferredValue, useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import {
  ArrowDownLeft02Icon,
  ArrowUpRight02Icon,
  ClipboardIcon,
  Copy01Icon,
  Delete02Icon,
  PencilEdit01Icon,
  Search01Icon,
  SentIcon,
  Settings02Icon,
  SmartPhone01Icon,
  Unlink02Icon,
} from "@hugeicons/core-free-icons";
import { Button, Icon, IconButton } from "../../components/primitives";
import { EmptyState, Notice } from "../../components/controls";
import { ConfirmDialog, Dialog, TextField, useToast } from "../../components/overlays";
import { PageHeader } from "../shell/AppShell";
import { app, navigate, useApp } from "../../lib/app";
import { commands } from "../../lib/bindings";
import { openPairing, useEngine, type DeviceView } from "../../lib/engine";
import { clipStatus, deviceFeatures, setPermissions, useFeatures, type ClipItem } from "../../lib/features";
import { count, fullTime, shortTime } from "../../lib/format";
import { DeviceSwitcher, useSelectedDevice } from "../shared/DeviceSwitcher";
import "./clipboard.css";

const MAX_BYTES = 65_536;
const encoder = new TextEncoder();

/** Sends the Windows clipboard; asks before sending text a password manager marked sensitive. */
export async function sendCurrentClipboard(
  device: DeviceView,
  confirmSensitive: (chars: number) => Promise<boolean>,
): Promise<string> {
  let result = await commands.sendCurrentClipboard(device.id, false);
  if (result.result === "sensitive") {
    if (!(await confirmSensitive(result.chars))) return "Not sent.";
    result = await commands.sendCurrentClipboard(device.id, true);
  }
  switch (result.result) {
    case "sent":
      return `Sent to ${device.display_name}.`;
    case "empty":
      return "The Windows clipboard is empty.";
    case "unsupported":
      return "The Windows clipboard holds something other than text. Only text is shared.";
    case "too_large":
      return "The copied text is larger than 64 KB. OpenLink never cuts text; copy a shorter part.";
    case "sensitive":
      return "Not sent.";
  }
}

function useConfirm() {
  const [pending, setPending] = useState<{ chars: number; resolve: (ok: boolean) => void } | null>(null);
  const ask = (chars: number) => new Promise<boolean>((resolve) => setPending({ chars, resolve }));
  const dialog = (
    <ConfirmDialog
      open={pending !== null}
      onOpenChange={(open) => {
        if (!open) {
          pending?.resolve(false);
          setPending(null);
        }
      }}
      title="Send sensitive text?"
      description={`The program you copied from marked these ${pending?.chars ?? 0} characters as sensitive, for example a password. They go only to the selected phone, encrypted, and are not kept in history.`}
      confirmLabel="Send"
      onConfirm={() => {
        pending?.resolve(true);
        setPending(null);
      }}
    />
  );
  return [ask, dialog] as const;
}

function ComposeDialog({ device }: { device: DeviceView }) {
  const open = useApp((s) => s.composeOpen);
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const toast = useToast();
  const bytes = encoder.encode(text).length;
  const tooLarge = bytes > MAX_BYTES;
  const close = (next: boolean) => app.set({ composeOpen: next });
  const send = () => {
    if (!text || tooLarge) return;
    setBusy(true);
    commands
      .sendClipboardText(device.id, text, false)
      .then(() => {
        setText("");
        close(false);
        toast({ title: `Sent to ${device.display_name}`, tone: "neutral" });
      })
      .catch((e: unknown) => toast({ title: "Not sent", description: String(e), tone: "danger" }))
      .finally(() => setBusy(false));
  };
  return (
    <Dialog
      open={open}
      onOpenChange={close}
      title={`Send text to ${device.display_name}`}
      width={520}
      footer={
        <>
          <span className={`compose-count tabular${tooLarge ? " compose-count-over" : ""}`}>
            {tooLarge ? "Larger than 64 KB; it will not be cut" : `${bytes.toLocaleString()} of 65,536 bytes`}
          </span>
          <Button variant="ghost" onClick={() => close(false)}>
            Cancel
          </Button>
          <Button variant="primary" icon={SentIcon} loading={busy} disabled={!text || tooLarge} onClick={send} shortcut={["Ctrl", "Enter"]}>
            Send
          </Button>
        </>
      }
    >
      <textarea
        className="text-field compose-text"
        aria-label="Text to send"
        value={text}
        autoFocus
        spellCheck={false}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter" && e.ctrlKey) {
            e.preventDefault();
            send();
          }
        }}
      />
    </Dialog>
  );
}

function ClipRow({ item, name, selected, onSelect }: { item: ClipItem; name: string; selected: boolean; onSelect: () => void }) {
  const incoming = item.direction === "incoming";
  return (
    <button
      type="button"
      role="option"
      aria-selected={selected}
      tabIndex={selected ? 0 : -1}
      data-key={item.transfer}
      className="list-row"
      onClick={onSelect}
    >
      <span className="app-icon" aria-hidden="true">
        <Icon icon={incoming ? ArrowDownLeft02Icon : ArrowUpRight02Icon} size={14} />
      </span>
      <span className="list-row-main">
        <span className="list-row-meta">
          <span className="list-row-source">{incoming ? `From ${name}` : `To ${name}`}</span>
          <span className="tabular">{shortTime(item.at_ms)}</span>
        </span>
        <span className="list-row-title clip-preview">
          {item.sensitive ? "Sensitive text" : (item.preview ?? `${count(item.chars, "character")}, not kept`)}
        </span>
        <span className="list-row-preview">{clipStatus(item)}</span>
      </span>
      <span className="unseen-dot" data-seen={item.state !== "waiting"} />
    </button>
  );
}

function ClipDetails({ item, device, name }: { item: ClipItem; device: DeviceView | undefined; name: string }) {
  const toast = useToast();
  const [text, setText] = useState<string | null>(null);
  const [reveal, setReveal] = useState(false);
  useEffect(() => {
    let live = true;
    setText(null);
    setReveal(false);
    if (item.has_text) {
      void commands.getClipboardText(item.transfer).then((t) => {
        if (live) setText(t);
      });
    }
    return () => {
      live = false;
    };
  }, [item.transfer, item.has_text]);
  const run = (action: () => Promise<unknown>, done: string, failure: string) =>
    action()
      .then(() => toast({ title: done, tone: "neutral" }))
      .catch((e: unknown) => toast({ title: failure, description: String(e), tone: "danger" }));
  const incoming = item.direction === "incoming";
  const hidden = item.sensitive && !reveal;
  return (
    <article aria-label="Clipboard text">
      <header className="detail-heading">
        <span className="app-icon app-icon-lg" aria-hidden="true">
          <Icon icon={incoming ? ArrowDownLeft02Icon : ArrowUpRight02Icon} size={18} />
        </span>
        <div>
          <h2>{incoming ? `From ${name}` : `To ${name}`}</h2>
          <p>
            {fullTime(item.at_ms)} · {count(item.chars, "character")}
            {item.origin === "automatic" ? " · sent automatically" : item.origin === "share" ? " · shared from an app" : ""}
          </p>
        </div>
      </header>
      <p className="detail-note" role="status">
        {clipStatus(item)}
      </p>
      {!item.has_text ? (
        <p className="detail-note">The text is no longer kept in memory.</p>
      ) : hidden ? (
        <div className="detail-actions">
          <Button size="sm" onClick={() => setReveal(true)}>
            Show sensitive text
          </Button>
        </div>
      ) : (
        <pre className="clip-text selectable">{text ?? ""}</pre>
      )}
      <div className="detail-actions">
        <Button
          size="sm"
          variant="primary"
          icon={Copy01Icon}
          disabled={!item.has_text}
          onClick={() => void run(() => commands.copyClipboardItem(item.transfer), "Copied to the Windows clipboard", "Not copied")}
        >
          Copy
        </Button>
        {device && text !== null && !incoming ? (
          <Button
            size="sm"
            icon={SentIcon}
            disabled={device.connection !== "connected"}
            onClick={() => void run(() => commands.sendClipboardText(device.id, text, item.sensitive), "Sent again", "Not sent")}
          >
            Send again
          </Button>
        ) : null}
        <Button size="sm" variant="ghost" icon={Delete02Icon} onClick={() => void run(() => commands.deleteClipboardItems(item.transfer), "Deleted", "Not deleted")}>
          Delete
        </Button>
      </div>
      {incoming && item.state === "waiting" ? (
        <p className="detail-note">Copy writes it to the Windows clipboard and tells the phone. It is deleted from memory after 10 minutes{item.sensitive ? " (2 minutes for sensitive text)" : ""}.</p>
      ) : null}
    </article>
  );
}

export function ClipboardPage() {
  const device = useSelectedDevice();
  const devices = useEngine((s) => s.view?.devices ?? []);
  const f = useFeatures((s) => deviceFeatures(s.view, device?.id));
  const items = useFeatures((s) => s.view?.clipboard ?? []);
  const history = useApp((s) => s.settings?.clipboard_history ?? false);
  const toast = useToast();
  const [ask, confirmDialog] = useConfirm();
  const [query, setQuery] = useState("");
  const deferred = useDeferredValue(query.trim().toLowerCase());
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [confirmClear, setConfirmClear] = useState(false);
  const [sending, setSending] = useState(false);
  const listRef = useRef<HTMLDivElement>(null);
  const searchRef = useRef<HTMLInputElement>(null);

  const names = useMemo(() => new Map(devices.map((d) => [d.id, d.display_name])), [devices]);
  const visible = useMemo(
    () => (deferred ? items.filter((i) => !i.sensitive && (i.preview ?? "").toLowerCase().includes(deferred)) : items),
    [items, deferred],
  );
  const selected = visible.find((i) => i.transfer === selectedId) ?? visible[0];

  useEffect(() => {
    const onKeyDown = (event: globalThis.KeyboardEvent) => {
      if (event.ctrlKey && !event.altKey && !event.shiftKey && event.key.toLowerCase() === "f" && history) {
        event.preventDefault();
        searchRef.current?.focus();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [history]);

  const onListKey = (event: KeyboardEvent) => {
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    event.preventDefault();
    const index = visible.findIndex((i) => i.transfer === selected?.transfer);
    const next = visible[Math.min(visible.length - 1, Math.max(0, index + (event.key === "ArrowDown" ? 1 : -1)))];
    if (next) {
      setSelectedId(next.transfer);
      listRef.current?.querySelector<HTMLButtonElement>(`[data-key="${CSS.escape(next.transfer)}"]`)?.focus();
    }
  };

  const canSend = !!device && device.connection === "connected" && !!f?.effective.clipboard_to_peer;
  const sendClipboard = () => {
    if (!device) return;
    setSending(true);
    sendCurrentClipboard(device, ask)
      .then((message) => toast({ title: message, tone: "neutral" }))
      .catch((e: unknown) => toast({ title: "Not sent", description: String(e), tone: "danger" }))
      .finally(() => setSending(false));
  };

  const header = (
    <PageHeader
      title="Clipboard"
      subtitle={history ? "History is kept in memory and cleared when OpenLink exits" : undefined}
      actions={
        device ? (
          <>
            <DeviceSwitcher device={device} />
            <Button size="sm" icon={PencilEdit01Icon} disabled={!canSend} onClick={() => app.set({ composeOpen: true })}>
              Send text
            </Button>
            <Button size="sm" variant="primary" icon={ClipboardIcon} disabled={!canSend} loading={sending} onClick={sendClipboard}>
              Send clipboard
            </Button>
            <IconButton icon={Settings02Icon} label="Clipboard settings" size="sm" onClick={() => navigate("settings", "clipboard")} />
          </>
        ) : null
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
            description="Pair your Android phone to share text between it and this PC."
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

  const p = device.permissions;
  const off = !p.clipboard_send && !p.clipboard_receive;
  let banner: React.ReactNode = null;
  if (off) {
    banner = null;
  } else if (device.connection !== "connected") {
    banner = (
      <Notice tone="info" icon={Unlink02Icon} title={`${device.display_name} is not connected`}>
        Text is sent only while connected. Nothing is queued, so copied text is never delivered later.
      </Notice>
    );
  } else if (!f?.supports_clipboard) {
    banner = (
      <Notice tone="warning" icon={SmartPhone01Icon} title="The phone's OpenLink is too old for clipboard sharing">
        Update OpenLink on the phone.
      </Notice>
    );
  } else if ((p.clipboard_send && !f.effective.clipboard_to_peer) || (p.clipboard_receive && !f.effective.clipboard_from_peer)) {
    banner = (
      <Notice tone="info" icon={SmartPhone01Icon} title="Part of clipboard sharing is off on the phone">
        {p.clipboard_send && !f.effective.clipboard_to_peer ? "The phone does not accept text from this PC. " : ""}
        {p.clipboard_receive && !f.effective.clipboard_from_peer ? "The phone does not send text to this PC. " : ""}
        Change it in OpenLink › Clipboard on the phone.
      </Notice>
    );
  }

  if (off) {
    return (
      <>
        {header}
        <div className="page-center">
          <EmptyState
            icon={ClipboardIcon}
            title="Clipboard sharing is off"
            description={`Send text between this PC and ${device.display_name}, directly over your network. Nothing goes through a server, and nothing is kept on disk.`}
            actions={
              <>
                <Button
                  variant="primary"
                  onClick={() =>
                    void setPermissions(device, { clipboard_send: true, clipboard_receive: true }).catch((e: unknown) =>
                      toast({ title: "Not enabled", description: String(e), tone: "danger" }),
                    )
                  }
                >
                  Turn on sharing
                </Button>
                <Button variant="ghost" icon={Settings02Icon} onClick={() => navigate("settings", "clipboard")}>
                  Clipboard settings
                </Button>
              </>
            }
          />
        </div>
      </>
    );
  }

  return (
    <>
      {header}
      {banner ? <div className="banner-row">{banner}</div> : null}
      {history ? (
        <div className="toolbar">
          <div className="toolbar-search">
            <Icon icon={Search01Icon} size={13} className="toolbar-search-icon" />
            <TextField
              ref={searchRef}
              type="search"
              placeholder="Search history"
              aria-label="Search clipboard history"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
            />
          </div>
          <span className="toolbar-spacer" />
          <Button size="sm" variant="ghost" icon={Delete02Icon} disabled={items.length === 0} onClick={() => setConfirmClear(true)}>
            Clear history
          </Button>
        </div>
      ) : null}
      <div className="split">
        <div className="split-list" role="listbox" aria-label="Clipboard transfers" ref={listRef} onKeyDown={onListKey}>
          {visible.length === 0 ? (
            <p className="detail-note" style={{ padding: "12px 8px" }}>
              {items.length === 0
                ? history
                  ? "Sent and received text appears here until OpenLink exits."
                  : "The latest text you send or receive appears here. Turn on history in Settings to keep more."
                : "Nothing matches."}
            </p>
          ) : (
            visible.map((item) => (
              <ClipRow
                key={item.transfer}
                item={item}
                name={names.get(item.device) ?? "phone"}
                selected={item.transfer === selected?.transfer}
                onSelect={() => setSelectedId(item.transfer)}
              />
            ))
          )}
        </div>
        <div className="split-detail">
          {selected ? (
            <ClipDetails item={selected} device={devices.find((d) => d.id === selected.device)} name={names.get(selected.device) ?? "phone"} />
          ) : (
            <EmptyState
              icon={ClipboardIcon}
              title="Nothing shared yet"
              description={`Copy text on this PC and select Send clipboard, or share text from ${device.display_name} with Share › OpenLink. Android lets apps read the clipboard only while they are on screen, so the phone never sends what you copy in the background.`}
            />
          )}
        </div>
      </div>
      <ComposeDialog device={device} />
      {confirmDialog}
      <ConfirmDialog
        open={confirmClear}
        onOpenChange={setConfirmClear}
        title="Clear clipboard history?"
        description="All sent and received text is deleted from this PC's memory. Transfers in progress continue."
        confirmLabel="Clear history"
        destructive
        onConfirm={() => {
          setConfirmClear(false);
          void commands.deleteClipboardItems(null);
        }}
      />
    </>
  );
}
