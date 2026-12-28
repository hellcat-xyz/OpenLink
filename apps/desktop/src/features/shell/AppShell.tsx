import { useEffect, type ReactNode } from "react";
import type { IconSvgElement } from "@hugeicons/react";
import {
  Camera01Icon,
  ClipboardIcon,
  ComputerPhoneSyncIcon,
  DashboardSquare01Icon,
  Folder01Icon,
  Image01Icon,
  MusicNote03Icon,
  Notification03Icon,
  Search01Icon,
  Settings02Icon,
  SidebarLeft01Icon,
  SidebarLeftIcon,
  SmartPhone01Icon,
} from "@hugeicons/core-free-icons";
import { Icon, IconButton, Kbd, Tooltip } from "../../components/primitives";
import { navigate, setPaletteOpen, toggleSidebar, useApp, type View } from "../../lib/app";
import { openPairing } from "../../lib/engine";
import { useFeatures } from "../../lib/features";
import { useFiles } from "../../lib/files";
import { SidebarStatus } from "./SidebarStatus";
import "./shell.css";

const NAV: { view: View; label: string; icon: IconSvgElement; shortcut: string[] }[] = [
  { view: "overview", label: "Overview", icon: DashboardSquare01Icon, shortcut: ["Ctrl", "1"] },
  { view: "devices", label: "Devices", icon: SmartPhone01Icon, shortcut: ["Ctrl", "2"] },
  { view: "notifications", label: "Notifications", icon: Notification03Icon, shortcut: ["Ctrl", "3"] },
  { view: "clipboard", label: "Clipboard", icon: ClipboardIcon, shortcut: ["Ctrl", "4"] },
  { view: "files", label: "Files", icon: Folder01Icon, shortcut: ["Ctrl", "5"] },
  { view: "media", label: "Media", icon: MusicNote03Icon, shortcut: ["Ctrl", "6"] },
  { view: "screen", label: "Screen", icon: ComputerPhoneSyncIcon, shortcut: ["Ctrl", "7"] },
  { view: "gallery", label: "Gallery", icon: Image01Icon, shortcut: ["Ctrl", "8"] },
  { view: "webcam", label: "Webcam", icon: Camera01Icon, shortcut: ["Ctrl", "9"] },
];

/** Incoming file offers waiting for this PC's user. */
function useWaitingFiles() {
  return useFiles((s) => s.view?.transfers.filter((t) => t.status === "awaiting_decision").length ?? 0);
}

/** Current notifications not yet seen on this PC, across devices. Real state only. */
function useUnseen() {
  return useFeatures((s) => s.view?.devices.reduce((sum, d) => sum + d.unseen, 0) ?? 0);
}

export function Logo({ size = 18 }: { size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" aria-hidden="true" className="logo">
      {/* A phone and a PC screen that overlap; the shared area is the link. */}
      <rect x="8.9" y="7.8" width="3.7" height="8.9" fill="var(--accent)" />
      <rect x="3" y="4.1" width="9.6" height="15.8" rx="2.3" fill="none" stroke="currentColor" strokeWidth="1.9" />
      <rect x="8.9" y="7.8" width="12.1" height="8.9" rx="1.9" fill="none" stroke="currentColor" strokeWidth="1.9" />
    </svg>
  );
}

function NavItem({
  view,
  label,
  icon,
  shortcut,
  active,
  badge,
  collapsed,
}: {
  view: View;
  label: string;
  icon: IconSvgElement;
  shortcut: string[];
  active: boolean;
  badge?: number;
  collapsed: boolean;
}) {
  const button = (
    <button
      type="button"
      className="nav-item"
      aria-current={active ? "page" : undefined}
      aria-label={collapsed ? label : undefined}
      onClick={() => navigate(view)}
      title={collapsed ? undefined : `${label} (${shortcut.join("+")})`}
    >
      <Icon icon={icon} size={16} />
      <span className="nav-label">{label}</span>
      {badge ? (
        <span className="nav-badge tabular" aria-label={`${badge} unread`}>
          {badge > 99 ? "99+" : badge}
        </span>
      ) : null}
    </button>
  );
  return collapsed ? (
    <Tooltip label={label} shortcut={shortcut} side="right">
      {button}
    </Tooltip>
  ) : (
    button
  );
}

/** Ctrl+1 to Ctrl+6 switch views, Ctrl+, opens settings, Ctrl+K the palette, Ctrl+B the sidebar. */
function useGlobalShortcuts() {
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (!event.ctrlKey || event.altKey || event.metaKey) return;
      const key = event.key.toLowerCase();
      if (key === "k" && !event.shiftKey) {
        event.preventDefault();
        setPaletteOpen(true);
      } else if (key === "b" && !event.shiftKey) {
        // Text fields keep Ctrl+B for themselves.
        const target = event.target as HTMLElement | null;
        if (target?.closest("input, textarea, [contenteditable='true']")) return;
        event.preventDefault();
        toggleSidebar();
      } else if (key === "1") {
        event.preventDefault();
        navigate("overview");
      } else if (key === "2") {
        event.preventDefault();
        navigate("devices");
      } else if (key === "3") {
        event.preventDefault();
        navigate("notifications");
      } else if (key === "4") {
        event.preventDefault();
        navigate("clipboard");
      } else if (key === "5") {
        event.preventDefault();
        navigate("files");
      } else if (key === "6") {
        event.preventDefault();
        navigate("media");
      } else if (key === "7") {
        event.preventDefault();
        navigate("screen");
      } else if (key === "8") {
        event.preventDefault();
        navigate("gallery");
      } else if (key === "9") {
        event.preventDefault();
        navigate("webcam");
      } else if (key === ",") {
        event.preventDefault();
        navigate("settings");
      } else if (key === "n" && !event.shiftKey) {
        event.preventDefault();
        void openPairing();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);
}

export function AppShell({ children }: { children: ReactNode }) {
  const view = useApp((state) => state.view);
  const collapsed = useApp((state) => state.sidebarCollapsed);
  const unseen = useUnseen();
  const waitingFiles = useWaitingFiles();
  useGlobalShortcuts();
  const search = (
    <button
      type="button"
      className="sidebar-search"
      aria-label={collapsed ? "Search" : undefined}
      onClick={() => setPaletteOpen(true)}
    >
      <Icon icon={Search01Icon} size={14} />
      <span className="nav-label">Search</span>
      <Kbd keys={["Ctrl", "K"]} subtle />
    </button>
  );
  return (
    <div className="shell" data-sidebar={collapsed ? "collapsed" : "expanded"}>
      <aside className="sidebar" aria-label="Navigation">
        <div className="sidebar-brand">
          <Logo />
          <span className="nav-label">OpenLink</span>
          <IconButton
            icon={collapsed ? SidebarLeft01Icon : SidebarLeftIcon}
            label={collapsed ? "Expand sidebar" : "Collapse sidebar"}
            shortcut={["Ctrl", "B"]}
            size="sm"
            className="sidebar-toggle"
            aria-expanded={!collapsed}
            onClick={toggleSidebar}
          />
        </div>
        {collapsed ? (
          <Tooltip label="Search" shortcut={["Ctrl", "K"]} side="right">
            {search}
          </Tooltip>
        ) : (
          search
        )}
        <nav className="sidebar-nav">
          {NAV.map((item) => (
            <NavItem
              key={item.view}
              {...item}
              collapsed={collapsed}
              active={view === item.view}
              badge={item.view === "notifications" ? unseen : item.view === "files" ? waitingFiles : undefined}
            />
          ))}
        </nav>
        <div className="sidebar-spacer" />
        <nav className="sidebar-nav" aria-label="Application">
          <NavItem
            view="settings"
            label="Settings"
            icon={Settings02Icon}
            shortcut={["Ctrl", ","]}
            active={view === "settings"}
            collapsed={collapsed}
          />
        </nav>
        <div className="sidebar-footer">
          <SidebarStatus collapsed={collapsed} />
        </div>
      </aside>
      <main className="content">
        {/* Keyed by view: each page enters with a short fade instead of popping in. */}
        <div key={view} className="view-enter">
          {children}
        </div>
      </main>
    </div>
  );
}

export function PageHeader({ title, subtitle, actions }: { title: string; subtitle?: ReactNode; actions?: ReactNode }) {
  return (
    <header className="page-header">
      <div className="page-header-text">
        <h1>{title}</h1>
        {subtitle ? <p className="page-subtitle">{subtitle}</p> : null}
      </div>
      {actions ? <div className="page-actions">{actions}</div> : null}
    </header>
  );
}
