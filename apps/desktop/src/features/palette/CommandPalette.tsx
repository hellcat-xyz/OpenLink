import { useState, type ReactNode } from "react";
import { Command } from "cmdk";
import type { IconSvgElement } from "@hugeicons/react";
import {
  ComputerIcon,
  DashboardSquare01Icon,
  Logout01Icon,
  Moon02Icon,
  PaintBoardIcon,
  Settings02Icon,
  SmartPhone01Icon,
  Sun03Icon,
} from "@hugeicons/core-free-icons";
import { Icon, Kbd } from "../../components/primitives";
import { useToast } from "../../components/overlays";
import { navigate, setPaletteOpen, updateSettings, useApp } from "../../lib/app";
import { commands } from "../../lib/bindings";
import { usePaletteExtensions, type PaletteAction } from "./extensions";
import "./palette.css";

function Item({
  icon,
  label,
  keywords,
  shortcut,
  onSelect,
  hint,
}: {
  icon: IconSvgElement;
  label: string;
  keywords?: string[];
  shortcut?: string[];
  hint?: ReactNode;
  onSelect: () => void;
}) {
  return (
    <Command.Item className="palette-item" value={label} keywords={keywords} onSelect={onSelect}>
      <span className="palette-item-icon">
        <Icon icon={icon} size={15} />
      </span>
      <span className="palette-item-label">{label}</span>
      {hint ? <span className="palette-item-hint">{hint}</span> : null}
      {shortcut ? <Kbd keys={shortcut} subtle /> : null}
    </Command.Item>
  );
}

export function CommandPalette() {
  const open = useApp((state) => state.paletteOpen);
  const theme = useApp((state) => state.settings?.theme);
  const [search, setSearch] = useState("");
  const toast = useToast();
  const extensions = usePaletteExtensions();

  const run = (action: () => void | Promise<unknown>) => () => {
    setPaletteOpen(false);
    setSearch("");
    Promise.resolve(action()).catch((error: unknown) =>
      toast({ title: "Command failed", description: String(error), tone: "danger" }),
    );
  };

  const groups = new Map<string, PaletteAction[]>();
  for (const action of extensions) {
    const list = groups.get(action.group);
    if (list) list.push(action);
    else groups.set(action.group, [action]);
  }

  return (
    <Command.Dialog
      open={open}
      onOpenChange={(next) => {
        setPaletteOpen(next);
        if (!next) setSearch("");
      }}
      label="Command palette"
      overlayClassName="dialog-overlay palette-overlay"
      contentClassName="palette"
      loop
    >
      <div className="palette-input-row">
        <Command.Input
          className="palette-input"
          placeholder="Search for a command"
          value={search}
          onValueChange={setSearch}
        />
        <Kbd keys={["Esc"]} subtle />
      </div>
      <Command.List className="palette-list">
        <Command.Empty className="palette-empty">No matching commands.</Command.Empty>
        {[...groups.entries()].map(([group, actions]) => (
          <Command.Group key={group} heading={group} className="palette-group">
            {actions.map((action) => (
              <Item
                key={action.id}
                icon={action.icon}
                label={action.label}
                keywords={action.keywords}
                {...(action.hint && /^Ctrl\+./.test(action.hint) ? { shortcut: action.hint.split("+") } : { hint: action.hint })}
                onSelect={run(action.run)}
              />
            ))}
          </Command.Group>
        ))}
        <Command.Group heading="Navigate" className="palette-group">
          <Item icon={DashboardSquare01Icon} label="Open Overview" shortcut={["Ctrl", "1"]} onSelect={run(() => navigate("overview"))} />
          <Item icon={SmartPhone01Icon} label="Open Devices" keywords={["phones", "paired"]} shortcut={["Ctrl", "2"]} onSelect={run(() => navigate("devices"))} />
          <Item icon={Settings02Icon} label="Open Settings" keywords={["preferences", "options"]} shortcut={["Ctrl", ","]} onSelect={run(() => navigate("settings", "general"))} />
          <Item icon={PaintBoardIcon} label="Open Appearance settings" keywords={["theme"]} onSelect={run(() => navigate("settings", "appearance"))} />
        </Command.Group>
        <Command.Group heading="Theme" className="palette-group">
          <Item icon={ComputerIcon} label="Use system theme" keywords={["appearance", "auto"]} hint={theme === "system" ? "Current" : undefined} onSelect={run(() => updateSettings({ theme: "system" }))} />
          <Item icon={Sun03Icon} label="Use light theme" keywords={["appearance"]} hint={theme === "light" ? "Current" : undefined} onSelect={run(() => updateSettings({ theme: "light" }))} />
          <Item icon={Moon02Icon} label="Use dark theme" keywords={["appearance"]} hint={theme === "dark" ? "Current" : undefined} onSelect={run(() => updateSettings({ theme: "dark" }))} />
        </Command.Group>
        <Command.Group heading="Application" className="palette-group">
          <Item icon={Logout01Icon} label="Quit OpenLink" keywords={["exit", "close"]} hint="Ends all connections" onSelect={run(() => commands.quitApp())} />
        </Command.Group>
      </Command.List>
    </Command.Dialog>
  );
}
