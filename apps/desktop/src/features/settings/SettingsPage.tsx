import { useDeferredValue, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import type { IconSvgElement } from "@hugeicons/react";
import {
  ClipboardIcon,
  Folder01Icon,
  InformationCircleIcon,
  Notification03Icon,
  PaintBoardIcon,
  SecurityCheckIcon,
  Settings05Icon,
  SmartPhone01Icon,
  Wifi01Icon,
} from "@hugeicons/core-free-icons";
import { Icon, Kbd } from "../../components/primitives";
import { TextField } from "../../components/overlays";
import { PageHeader } from "../shell/AppShell";
import { navigate, useApp, type SettingsSection } from "../../lib/app";
import { settingsItems as baseItems, type SettingsItem } from "./items";
import { connectionItems } from "./connection";
import { featureItems } from "./features";

const settingsItems: SettingsItem[] = [...baseItems, ...connectionItems, ...featureItems];
import "./settings.css";

interface SectionMeta {
  id: SettingsSection;
  label: string;
  icon: IconSvgElement;
}

const SECTIONS: SectionMeta[] = [
  { id: "general", label: "General", icon: Settings05Icon },
  { id: "appearance", label: "Appearance", icon: PaintBoardIcon },
  { id: "connection", label: "Connection", icon: Wifi01Icon },
  { id: "devices", label: "Devices", icon: SmartPhone01Icon },
  { id: "notifications", label: "Notifications", icon: Notification03Icon },
  { id: "clipboard", label: "Clipboard", icon: ClipboardIcon },
  { id: "files", label: "Files", icon: Folder01Icon },
  { id: "privacy", label: "Privacy and security", icon: SecurityCheckIcon },
  { id: "about", label: "About", icon: InformationCircleIcon },
];

function matches(item: SettingsItem, query: string) {
  const haystack = `${item.label} ${item.description ?? ""} ${item.keywords ?? ""}`.toLowerCase();
  return query
    .toLowerCase()
    .split(/\s+/)
    .filter(Boolean)
    .every((word) => haystack.includes(word));
}

function Group({ title, items }: { title: string; items: SettingsItem[] }) {
  return (
    <section className="settings-group">
      <header className="settings-group-header">
        <h2>{title}</h2>
      </header>
      <div className="settings-group-body">
        {items.map((item) => (
          <item.Render key={item.id} />
        ))}
      </div>
    </section>
  );
}

function groupByTitle(items: SettingsItem[]) {
  const groups = new Map<string, SettingsItem[]>();
  for (const item of items) {
    const list = groups.get(item.group);
    if (list) list.push(item);
    else groups.set(item.group, [item]);
  }
  return [...groups.entries()];
}

export function SettingsPage() {
  const section = useApp((state) => state.settingsSection);
  const [query, setQuery] = useState("");
  const deferredQuery = useDeferredValue(query.trim());
  const searchRef = useRef<HTMLInputElement>(null);

  // Ctrl+F searches the settings while this page is open.
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.ctrlKey && !event.altKey && !event.shiftKey && event.key.toLowerCase() === "f") {
        event.preventDefault();
        searchRef.current?.focus();
        searchRef.current?.select();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  const visible = useMemo(() => {
    const available = settingsItems.filter((item) => SECTIONS.some((s) => s.id === item.section));
    if (deferredQuery) return available.filter((item) => matches(item, deferredQuery));
    return available.filter((item) => item.section === section);
  }, [deferredQuery, section]);

  let body: ReactNode;
  if (deferredQuery && visible.length === 0) {
    body = <p className="settings-no-results">No settings match “{deferredQuery}”.</p>;
  } else if (deferredQuery) {
    body = SECTIONS.map((meta) => {
      const items = visible.filter((item) => item.section === meta.id);
      return items.length ? <Group key={meta.id} title={meta.label} items={items} /> : null;
    });
  } else {
    body = groupByTitle(visible).map(([title, items]) => <Group key={title} title={title} items={items} />);
  }

  return (
    <>
      <PageHeader title="Settings" />
      <div className="settings-layout">
        <nav className="settings-nav" aria-label="Settings categories">
          <div className="settings-search">
            <TextField
              ref={searchRef}
              type="search"
              placeholder="Search settings"
              aria-label="Search settings"
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === "Escape" && query) {
                  event.stopPropagation();
                  setQuery("");
                }
              }}
            />
            {query ? null : (
              <span className="settings-search-hint">
                <Kbd keys={["Ctrl", "F"]} subtle />
              </span>
            )}
          </div>
          {SECTIONS.map((meta) => (
            <button
              key={meta.id}
              type="button"
              className="settings-nav-item"
              aria-current={!deferredQuery && section === meta.id ? "page" : undefined}
              onClick={() => {
                setQuery("");
                navigate("settings", meta.id);
              }}
            >
              <Icon icon={meta.icon} size={15} />
              <span>{meta.label}</span>
            </button>
          ))}
        </nav>
        <div className="settings-content" aria-live="polite">
          <div className="settings-content-inner">{body}</div>
        </div>
      </div>
    </>
  );
}
