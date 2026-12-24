import { useEffect, useId, useState, type ComponentType } from "react";
import { ComputerIcon, Moon02Icon, Sun03Icon } from "@hugeicons/core-free-icons";
import { SegmentedControl, SettingsRow, Switch } from "../../components/controls";
import { Button } from "../../components/primitives";
import { Dialog, useToast } from "../../components/overlays";
import { updateSettings, useApp, type SettingsSection } from "../../lib/app";
import { commands, type Settings_Serialize, type ThemePreference } from "../../lib/bindings";

/** One searchable setting. `Render` draws the row; `keywords` widen search matches. */
export interface SettingsItem {
  id: string;
  section: SettingsSection;
  group: string;
  label: string;
  description?: string;
  keywords?: string;
  Render: ComponentType;
}

function useSave() {
  const toast = useToast();
  return (patch: Partial<Settings_Serialize>) =>
    updateSettings(patch).catch((error: unknown) =>
      toast({ title: "Preference not saved", description: String(error), tone: "danger" }),
    );
}

function ToggleRow({
  label,
  description,
  setting,
}: {
  label: string;
  description: string;
  setting: "close_to_tray" | "start_minimized" | "background_memory_saver";
}) {
  const value = useApp((state) => state.settings?.[setting] ?? false);
  const save = useSave();
  const id = useId();
  return (
    <SettingsRow
      label={label}
      description={description}
      htmlFor={id}
      descriptionId={`${id}-d`}
      control={
        <Switch
          id={id}
          aria-describedby={`${id}-d`}
          checked={value}
          onCheckedChange={(checked) => void save({ [setting]: checked })}
        />
      }
    />
  );
}

function LaunchAtLoginRow() {
  const [enabled, setEnabled] = useState<boolean | null>(null);
  const [error, setError] = useState<string | null>(null);
  const id = useId();
  useEffect(() => {
    let live = true;
    void commands.getLaunchAtLogin().then((value) => live && setEnabled(value));
    return () => {
      live = false;
    };
  }, []);
  const change = async (next: boolean) => {
    setError(null);
    try {
      setEnabled(await commands.setLaunchAtLogin(next));
    } catch (failure) {
      setError(String(failure));
    }
  };
  return (
    <SettingsRow
      label="Start with Windows"
      description={error ?? "Open OpenLink in the tray when you sign in."}
      htmlFor={id}
      descriptionId={`${id}-d`}
      control={
        <Switch
          id={id}
          aria-describedby={`${id}-d`}
          checked={enabled ?? false}
          disabled={enabled === null}
          onCheckedChange={(checked) => void change(checked)}
        />
      }
    />
  );
}

function ThemeRow() {
  const theme = useApp((state) => state.settings?.theme ?? "system");
  const save = useSave();
  return (
    <SettingsRow
      label="Theme"
      description="System follows the Windows app mode."
      control={
        <SegmentedControl<ThemePreference>
          label="Theme"
          value={theme}
          onValueChange={(value) => void save({ theme: value })}
          options={[
            { value: "system", label: "System", icon: ComputerIcon },
            { value: "light", label: "Light", icon: Sun03Icon },
            { value: "dark", label: "Dark", icon: Moon02Icon },
          ]}
        />
      }
    />
  );
}

function VersionRow() {
  const version = useApp((state) => state.info?.version ?? "");
  return (
    <SettingsRow
      label="Version"
      control={<span className="settings-value selectable tabular">{version}</span>}
    />
  );
}

function LicenseRow() {
  return (
    <SettingsRow
      label="License"
      description="OpenLink is free software under the MIT License."
      control={<span className="settings-value">MIT</span>}
    />
  );
}

function SourceRow() {
  return (
    <SettingsRow
      label="Source code"
      control={<span className="settings-value selectable">github.com/hellcat-xyz/OpenLink</span>}
    />
  );
}

const THIRD_PARTY: [string, string][] = [
  ["Tauri", "MIT or Apache-2.0"],
  ["rustls, tokio-rustls", "Apache-2.0, MIT or ISC"],
  ["aws-lc-rs", "ISC and Apache-2.0, OpenSSL"],
  ["Tokio", "MIT"],
  ["React", "MIT"],
  ["Radix UI", "MIT"],
  ["cmdk", "MIT"],
  ["Motion", "MIT"],
  ["Hugeicons (free set)", "MIT"],
  ["Geist typeface", "SIL Open Font License 1.1"],
];

function ThirdPartyRow() {
  const [open, setOpen] = useState(false);
  return (
    <>
      <SettingsRow
        label="Open-source components"
        description="Libraries and assets that OpenLink is built with."
        control={
          <Button size="sm" onClick={() => setOpen(true)}>
            View licenses
          </Button>
        }
      />
      <Dialog open={open} onOpenChange={setOpen} title="Open-source components" width={420}>
        <ul className="license-list">
          {THIRD_PARTY.map(([name, license]) => (
            <li key={name}>
              <span>{name}</span>
              <span className="license-name">{license}</span>
            </li>
          ))}
        </ul>
        <p className="license-footnote">
          Each component's full license text is published with its source code.
        </p>
      </Dialog>
    </>
  );
}

export const settingsItems: SettingsItem[] = [
  {
    id: "close-to-tray",
    section: "general",
    group: "Window",
    label: "Keep running in the tray",
    description: "Closing the window keeps OpenLink connected in the notification area.",
    keywords: "close minimize background tray quit",
    Render: () => (
      <ToggleRow
        setting="close_to_tray"
        label="Keep running in the tray"
        description="Closing the window keeps OpenLink connected in the notification area."
      />
    ),
  },
  {
    id: "start-minimized",
    section: "general",
    group: "Window",
    label: "Start in the tray",
    description: "Open without showing the window.",
    keywords: "startup hidden minimized launch",
    Render: () => (
      <ToggleRow
        setting="start_minimized"
        label="Start in the tray"
        description="Open without showing the window."
      />
    ),
  },
  {
    id: "memory-saver",
    section: "general",
    group: "Window",
    label: "Release the window in the tray",
    description: "Frees the window’s memory while OpenLink runs in the tray. Reopening takes a moment longer.",
    keywords: "memory ram background performance webview resources",
    Render: () => (
      <ToggleRow
        setting="background_memory_saver"
        label="Release the window in the tray"
        description="Frees the window’s memory while OpenLink runs in the tray. Reopening takes a moment longer."
      />
    ),
  },
  {
    id: "launch-at-login",
    section: "general",
    group: "Startup",
    label: "Start with Windows",
    description: "Open OpenLink in the tray when you sign in.",
    keywords: "startup login sign in boot autostart launch",
    Render: LaunchAtLoginRow,
  },
  {
    id: "theme",
    section: "appearance",
    group: "Theme",
    label: "Theme",
    description: "System follows the Windows app mode.",
    keywords: "dark light mode color appearance",
    Render: ThemeRow,
  },
  {
    id: "version",
    section: "about",
    group: "OpenLink",
    label: "Version",
    keywords: "about build release",
    Render: VersionRow,
  },
  {
    id: "license",
    section: "about",
    group: "OpenLink",
    label: "License",
    keywords: "mit open source",
    Render: LicenseRow,
  },
  {
    id: "source",
    section: "about",
    group: "OpenLink",
    label: "Source code",
    keywords: "github repository",
    Render: SourceRow,
  },
  {
    id: "third-party",
    section: "about",
    group: "OpenLink",
    label: "Open-source components",
    keywords: "licenses third party attribution",
    Render: ThirdPartyRow,
  },
];
