import { useDeferredValue, useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import {
  Alert02Icon,
  CheckmarkCircle02Icon,
  Delete02Icon,
  FilterHorizontalIcon,
  MoreHorizontalIcon,
  Notification03Icon,
  NotificationOff01Icon,
  Refresh01Icon,
  Search01Icon,
  Settings02Icon,
  SmartPhone01Icon,
  Unlink02Icon,
  ViewOffIcon,
} from "@hugeicons/core-free-icons";
import { Button, IconButton, Icon, Kbd } from "../../components/primitives";
import { EmptyState, Notice, SegmentedControl } from "../../components/controls";
import { ConfirmDialog, Menu, TextField, useToast, type MenuItem } from "../../components/overlays";
import { PageHeader } from "../shell/AppShell";
import { app, navigate, updateSettings, useApp } from "../../lib/app";
import { commands } from "../../lib/bindings";
import { openPairing, type DeviceView } from "../../lib/engine";
import {
  deviceFeatures,
  dismissProblem,
  notificationBlocker,
  setPermissions,
  useFeatures,
  type DeviceFeatures,
  type MirroredNotification,
} from "../../lib/features";
import { count, dayGroup, fullTime, shortTime } from "../../lib/format";
import { DeviceSwitcher, useSelectedDevice } from "../shared/DeviceSwitcher";
import { AppIcon } from "./AppIcon";

type Grouping = "time" | "app";

function matches(n: MirroredNotification, query: string) {
  if (!query) return true;
  const hay = `${n.app_name} ${n.title} ${n.text} ${n.big_text ?? ""}`.toLowerCase();
  return query
    .toLowerCase()
    .split(/\s+/)
    .filter(Boolean)
    .every((w) => hay.includes(w));
}

function group(list: MirroredNotification[], by: Grouping): [string, MirroredNotification[]][] {
  const groups = new Map<string, MirroredNotification[]>();
  for (const n of list) {
    const key = by === "app" ? n.app_name : dayGroup(n.posted_ms);
    const entries = groups.get(key);
    if (entries) entries.push(n);
    else groups.set(key, [n]);
  }
  return [...groups.entries()];
}

/** What to show instead of the list when nothing is mirrored, with a real next step. */
function Blocked({ device, f }: { device: DeviceView; f: DeviceFeatures | undefined }) {
  const toast = useToast();
  const reason = notificationBlocker(device, f);
  const enable = () =>
    setPermissions(device, { notifications: true }).catch((e: unknown) =>
      toast({ title: "Not enabled", description: String(e), tone: "danger" }),
    );
  switch (reason) {
    case "disabled_here":
      return (
        <EmptyState
          icon={Notification03Icon}
          title="Notification mirroring is off"
          description={`Show ${device.display_name}'s notifications here. They come straight from the phone over your network and stay in memory on this PC; nothing is uploaded. The phone also has to allow sharing, in OpenLink › Notifications there.`}
          actions={
            <>
              <Button variant="primary" onClick={() => void enable()}>
                Mirror notifications
              </Button>
              <Button variant="ghost" icon={Settings02Icon} onClick={() => navigate("settings", "notifications")}>
                Notification settings
              </Button>
            </>
          }
        />
      );
    case "disconnected":
      return (
        <EmptyState
          icon={Unlink02Icon}
          title={`${device.display_name} is not connected`}
          description="Notifications appear when the phone connects. Open OpenLink on the phone if it does not reconnect on its own."
        />
      );
    case "unsupported":
      return (
        <EmptyState
          icon={Alert02Icon}
          title="The phone's OpenLink is too old"
          description="Update OpenLink on the phone to mirror notifications. Battery and device information keep working."
        />
      );
    case "no_access":
      return (
        <EmptyState
          icon={NotificationOff01Icon}
          title="Notification access is not allowed on the phone"
          description="On the phone, open OpenLink › Notifications and tap Open notification access settings. Android asks you to allow it there; OpenLink cannot grant it itself."
        />
      );
    case "listener_off":
      return (
        <EmptyState
          icon={NotificationOff01Icon}
          title="Android has stopped OpenLink's notification listener"
          description="On the phone, open OpenLink › Notifications and tap Reconnect listener. Some battery savers stop it."
        />
      );
    case "disabled_phone":
      return (
        <EmptyState
          icon={SmartPhone01Icon}
          title="Sharing is off on the phone"
          description="On the phone, open OpenLink › Notifications and turn on Share notifications."
        />
      );
    case "waiting":
    case "syncing":
      return (
        <EmptyState
          icon={Refresh01Icon}
          title="Getting notifications from the phone"
          description="The phone is sending its current notifications."
        />
      );
    default:
      return null;
  }
}

function Row({
  n,
  device,
  revision,
  selected,
  onSelect,
}: {
  n: MirroredNotification;
  device: string;
  revision: number;
  selected: boolean;
  onSelect: () => void;
}) {
  return (
    <button
      type="button"
      role="option"
      aria-selected={selected}
      tabIndex={selected ? 0 : -1}
      data-key={n.key}
      className={`list-row${n.current ? "" : " list-row-stale"}`}
      onClick={onSelect}
    >
      <AppIcon device={device} icon={n.icon} revision={revision} />
      <span className="list-row-main">
        <span className="list-row-meta">
          <span className="list-row-source">{n.app_name}</span>
          <span className="tabular">{shortTime(n.posted_ms)}</span>
        </span>
        {n.title ? <span className="list-row-title">{n.title}</span> : null}
        {n.text ? <span className="list-row-preview">{n.text}</span> : null}
      </span>
      <span className="unseen-dot" data-seen={n.seen || !n.current} aria-label={n.seen ? undefined : "Unseen"} />
    </button>
  );
}

function Details({
  n,
  device,
  f,
  revision,
}: {
  n: MirroredNotification;
  device: DeviceView;
  f: DeviceFeatures;
  revision: number;
}) {
  const toast = useToast();
  const run = (action: Promise<unknown>, failure: string) =>
    action.catch((e: unknown) => toast({ title: failure, description: String(e), tone: "danger" }));
  const canDismiss = n.current && n.dismissible && f.effective.dismiss;
  const pending = n.dismiss.state === "pending";
  const problem = dismissProblem(n);
  let dismissNote: string | null = null;
  if (!n.current) dismissNote = "This is the last copy received before the phone disconnected; it may no longer be on the phone.";
  else if (!n.dismissible) dismissNote = "The app keeps this notification on the phone (ongoing); it cannot be dismissed.";
  else if (!device.permissions.notification_dismiss) dismissNote = "Dismissing on the phone is off for this phone in Settings › Notifications.";
  else if (!f.effective.dismiss) dismissNote = "The phone does not allow dismissing from this PC. Turn it on in OpenLink › Notifications on the phone.";
  return (
    <article aria-label={`${n.app_name} notification`}>
      <header className="detail-heading">
        <AppIcon device={device.id} icon={n.icon} revision={revision} size="lg" />
        <div>
          <h2>{n.app_name}</h2>
          <p>
            {fullTime(n.posted_ms)}
            {n.current ? "" : " · not current"}
          </p>
        </div>
      </header>
      {n.title ? <h3 className="detail-title selectable">{n.title}</h3> : null}
      <p className="detail-text selectable">{n.big_text ?? n.text}</p>
      {n.redacted ? (
        <p className="detail-note">The phone hides the content of this notification. You can allow private previews in OpenLink › Notifications on the phone.</p>
      ) : null}
      <div className="detail-actions">
        <Button
          size="sm"
          variant="primary"
          icon={Delete02Icon}
          disabled={!canDismiss || n.dismiss.state === "dismissed"}
          loading={pending}
          onClick={() => void run(commands.dismissNotification(device.id, n.key), "Not dismissed")}
        >
          {n.dismiss.state === "dismissed" ? "Dismissed on phone" : "Dismiss on phone"}
        </Button>
        <Button size="sm" icon={ViewOffIcon} onClick={() => void run(commands.hideNotification(device.id, n.key), "Not hidden")}>
          Hide on this PC
        </Button>
      </div>
      {problem ? <p className="detail-note" role="status">Not dismissed. {problem}</p> : null}
      {dismissNote ? <p className="detail-note">{dismissNote}</p> : null}
      <p className="detail-note">
        Dismiss on phone removes it from the phone too. Hide on this PC only removes it from this list; the phone keeps it.
      </p>
    </article>
  );
}

export function NotificationsPage() {
  const device = useSelectedDevice();
  const f = useFeatures((s) => deviceFeatures(s.view, device?.id));
  const settings = useApp((s) => s.settings);
  const focus = useApp((s) => s.focusNotification);
  const toast = useToast();
  const [query, setQuery] = useState("");
  const deferred = useDeferredValue(query.trim());
  const [appFilter, setAppFilter] = useState<string | null>(null);
  const [grouping, setGrouping] = useState<Grouping>("time");
  const [showHidden, setShowHidden] = useState(false);
  const [selectedKey, setSelectedKey] = useState<string | null>(null);
  const [confirmAll, setConfirmAll] = useState(false);
  const searchRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLDivElement>(null);

  const all = f?.notifications ?? [];
  const apps = useMemo(() => {
    const seen = new Map<string, string>();
    for (const n of all) if (!seen.has(n.package)) seen.set(n.package, n.app_name);
    return [...seen.entries()].sort((a, b) => a[1].localeCompare(b[1]));
  }, [all]);
  const visible = useMemo(
    () => all.filter((n) => (showHidden || !n.hidden) && (!appFilter || n.package === appFilter) && matches(n, deferred)),
    [all, showHidden, appFilter, deferred],
  );
  const groups = useMemo(() => group(visible, grouping), [visible, grouping]);
  const flat = useMemo(() => groups.flatMap(([, items]) => items), [groups]);
  const selected = flat.find((n) => n.key === selectedKey) ?? flat[0];
  const hiddenCount = all.filter((n) => n.hidden).length;
  const stale = all.length > 0 && all.every((n) => !n.current);

  // A toast click opens its notification.
  useEffect(() => {
    if (focus && all.some((n) => n.key === focus)) {
      setSelectedKey(focus);
      setAppFilter(null);
      app.set({ focusNotification: null });
    }
  }, [focus, all]);

  // Opening a notification marks it seen on this PC (never on the phone).
  useEffect(() => {
    if (device && selected && selected.current && !selected.seen) {
      void commands.markNotificationsSeen(device.id, [selected.key]).catch(() => {});
    }
  }, [device, selected]);

  // Ctrl+F searches this view.
  useEffect(() => {
    const onKeyDown = (event: globalThis.KeyboardEvent) => {
      if (event.ctrlKey && !event.altKey && !event.shiftKey && event.key.toLowerCase() === "f") {
        event.preventDefault();
        searchRef.current?.focus();
        searchRef.current?.select();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  const onListKey = (event: KeyboardEvent) => {
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    event.preventDefault();
    const index = flat.findIndex((n) => n.key === selected?.key);
    const next = flat[Math.min(flat.length - 1, Math.max(0, index + (event.key === "ArrowDown" ? 1 : -1)))];
    if (next) {
      setSelectedKey(next.key);
      listRef.current?.querySelector<HTMLButtonElement>(`[data-key="${CSS.escape(next.key)}"]`)?.focus();
    }
  };

  const now = Date.now();
  const mutedUntil = settings?.toasts_muted_until_ms ?? null;
  const muted = mutedUntil !== null && mutedUntil > now;
  const mute = (ms: number | null) =>
    updateSettings({ toasts_muted_until_ms: ms }).catch((e: unknown) =>
      toast({ title: "Not saved", description: String(e), tone: "danger" }),
    );
  const tomorrow = () => {
    const d = new Date();
    d.setDate(d.getDate() + 1);
    d.setHours(8, 0, 0, 0);
    return d.getTime();
  };
  const dismissible = all.filter((n) => n.current && n.dismissible && !n.hidden && n.dismiss.state !== "pending");
  const dismissAll = async () => {
    if (!device) return;
    setConfirmAll(false);
    let failed = 0;
    // The engine accepts 32 waiting dismissals; the rest can be dismissed afterwards.
    for (const n of dismissible.slice(0, 32)) {
      await commands.dismissNotification(device.id, n.key).catch(() => {
        failed += 1;
      });
    }
    if (failed) toast({ title: `${failed} not dismissed`, tone: "danger" });
  };

  const menu: (MenuItem | "separator")[] = [
    muted
      ? { label: "Unmute Windows notifications", icon: Notification03Icon, onSelect: () => void mute(null) }
      : { label: "Mute for 1 hour", icon: NotificationOff01Icon, onSelect: () => void mute(now + 3_600_000) },
    ...(muted ? [] : [{ label: "Mute until tomorrow, 8:00", icon: NotificationOff01Icon, onSelect: () => void mute(tomorrow()) }]),
    "separator",
    {
      label: showHidden ? "Hide hidden notifications" : `Show hidden notifications (${hiddenCount})`,
      icon: ViewOffIcon,
      disabled: hiddenCount === 0 && !showHidden,
      onSelect: () => setShowHidden((v) => !v),
    },
    {
      label: `Dismiss all on phone… (${dismissible.length})`,
      icon: Delete02Icon,
      destructive: true,
      disabled: !f?.effective.dismiss || dismissible.length === 0,
      onSelect: () => setConfirmAll(true),
    },
    "separator",
    { label: "Notification settings", icon: Settings02Icon, onSelect: () => navigate("settings", "notifications") },
  ];

  const header = (
    <PageHeader
      title="Notifications"
      subtitle={device && all.length ? `${count(all.length, "notification")} from ${device.display_name}` : undefined}
      actions={
        device ? (
          <>
            <DeviceSwitcher device={device} />
            <IconButton
              icon={CheckmarkCircle02Icon}
              label="Mark all as seen"
              size="sm"
              disabled={!f?.unseen}
              onClick={() => void commands.markNotificationsSeen(device.id, null).catch(() => {})}
            />
            <IconButton
              icon={Refresh01Icon}
              label="Get the current list from the phone"
              size="sm"
              disabled={!f?.effective.notifications}
              onClick={() =>
                void commands
                  .refreshNotifications(device.id)
                  .catch((e: unknown) => toast({ title: "Not refreshed", description: String(e), tone: "danger" }))
              }
            />
            <Menu trigger={<IconButton icon={MoreHorizontalIcon} label="More" size="sm" />} items={menu} />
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
            description="Pair your Android phone to see its notifications here."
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

  const blocker = notificationBlocker(device, f);
  if (all.length === 0 && blocker) {
    return (
      <>
        {header}
        <div className="page-center">
          <Blocked device={device} f={f} />
        </div>
      </>
    );
  }

  return (
    <>
      {header}
      {stale ? (
        <div className="banner-row">
          <Notice tone="warning" icon={Unlink02Icon} title={`${device.display_name} is not connected`}>
            These are the notifications received before it disconnected. They may be out of date and cannot be dismissed until it reconnects.
          </Notice>
        </div>
      ) : blocker === "disabled_phone" || blocker === "no_access" ? (
        <div className="banner-row">
          <Notice tone="warning" icon={NotificationOff01Icon} title="The phone stopped sharing">
            The list is no longer updated. Check OpenLink › Notifications on the phone.
          </Notice>
        </div>
      ) : null}
      <div className="toolbar">
        <div className="toolbar-search">
          <Icon icon={Search01Icon} size={13} className="toolbar-search-icon" />
          <TextField
            ref={searchRef}
            type="search"
            placeholder="Search notifications"
            aria-label="Search notifications"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape" && query) {
                e.stopPropagation();
                setQuery("");
              }
            }}
          />
        </div>
        {query ? null : <Kbd keys={["Ctrl", "F"]} subtle />}
        <Menu
          align="start"
          trigger={
            <Button size="sm" variant="ghost" icon={FilterHorizontalIcon}>
              {appFilter ? (apps.find(([p]) => p === appFilter)?.[1] ?? "App") : "All apps"}
            </Button>
          }
          items={[
            { label: "All apps", onSelect: () => setAppFilter(null) },
            ...(apps.length ? (["separator"] as const) : []),
            ...apps.map(([pkg, name]) => ({ label: name, onSelect: () => setAppFilter(pkg) })),
          ]}
        />
        <span className="toolbar-spacer" />
        <SegmentedControl<Grouping>
          label="Group by"
          value={grouping}
          onValueChange={setGrouping}
          options={[
            { value: "time", label: "Time" },
            { value: "app", label: "App" },
          ]}
        />
        {muted ? (
          <span className="muted" style={{ fontSize: "var(--text-xs)" }}>
            Windows notifications muted
          </span>
        ) : null}
      </div>
      <div className="split">
        <div className="split-list" role="listbox" aria-label="Notifications" ref={listRef} onKeyDown={onListKey}>
          {flat.length === 0 ? (
            <p className="detail-note" style={{ padding: "12px 8px" }}>
              {all.length === 0 ? "No notifications on the phone right now." : "Nothing matches."}
            </p>
          ) : (
            groups.map(([title, items]) => (
              <div key={title} role="group" aria-label={title}>
                <div className="list-group-header">
                  <span>{title}</span>
                  <span className="tabular">{items.length}</span>
                </div>
                {items.map((n) => (
                  <Row
                    key={n.key}
                    n={n}
                    device={device.id}
                    revision={f?.icon_revision ?? 0}
                    selected={n.key === selected?.key}
                    onSelect={() => setSelectedKey(n.key)}
                  />
                ))}
              </div>
            ))
          )}
        </div>
        <div className="split-detail">
          {selected && f ? (
            <Details n={selected} device={device} f={f} revision={f.icon_revision} />
          ) : (
            <EmptyState
              icon={Notification03Icon}
              title={all.length === 0 ? "No notifications" : "Select a notification"}
              description={
                all.length === 0
                  ? `${device.display_name} has no shared notifications right now. New ones appear here as they arrive.`
                  : "Its full text and actions appear here."
              }
            />
          )}
        </div>
      </div>
      <ConfirmDialog
        open={confirmAll}
        onOpenChange={setConfirmAll}
        title={`Dismiss ${count(Math.min(32, dismissible.length), "notification")} on the phone?`}
        description={`They are removed from ${device.display_name}. Ongoing notifications and those hidden on this PC are not affected.`}
        confirmLabel="Dismiss on phone"
        destructive
        onConfirm={() => void dismissAll()}
      />
    </>
  );
}
