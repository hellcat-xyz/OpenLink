import { useId, useMemo, useState } from "react";
import { SegmentedControl, SettingsRow, Switch } from "../../components/controls";
import { Button } from "../../components/primitives";
import { ConfirmDialog, useToast } from "../../components/overlays";
import { updateSettings, useApp } from "../../lib/app";
import { useEngine, type DeviceView } from "../../lib/engine";
import { deviceLabel } from "../shared/DeviceSwitcher";
import { setPermissions, useFeatures, type Permissions } from "../../lib/features";
import { commands, type Settings_Serialize } from "../../lib/bindings";
import { useFiles } from "../../lib/files";
import type { SettingsItem } from "./items";

function useSaveSettings() {
  const toast = useToast();
  return (patch: Partial<Settings_Serialize>) =>
    updateSettings(patch).catch((e: unknown) => toast({ title: "Preference not saved", description: String(e), tone: "danger" }));
}

function Toggle({
  label,
  description,
  checked,
  disabled,
  onChange,
}: {
  label: string;
  description: string;
  checked: boolean;
  disabled?: boolean;
  onChange: (value: boolean) => void;
}) {
  const id = useId();
  return (
    <SettingsRow
      label={label}
      description={description}
      htmlFor={id}
      descriptionId={`${id}-d`}
      control={<Switch id={id} aria-describedby={`${id}-d`} checked={checked} disabled={disabled} onCheckedChange={onChange} />}
    />
  );
}

function PermissionToggle({
  device,
  field,
  label,
  description,
  requires,
}: {
  device: DeviceView;
  field: keyof Permissions;
  label: string;
  description: string;
  requires?: keyof Permissions;
}) {
  const toast = useToast();
  return (
    <Toggle
      label={label}
      description={description}
      checked={device.permissions[field]}
      disabled={requires ? !device.permissions[requires] : false}
      onChange={(value) =>
        void setPermissions(device, { [field]: value }).catch((e: unknown) =>
          toast({ title: "Permission not changed", description: String(e), tone: "danger" }),
        )
      }
    />
  );
}

function NoDevices() {
  return <SettingsRow label="No paired phones" description="Pair a phone first; then choose what it may share with this PC." />;
}

function NotificationDevices() {
  const devices = useEngine((s) => s.view?.devices ?? []);
  if (devices.length === 0) return <NoDevices />;
  return (
    <>
      {devices.map((device) => (
        <div key={device.id} className="settings-device">
          <SettingsRow label={deviceLabel(device, devices)} description="Off for new phones. Turning mirroring off deletes what this PC received." />
          <PermissionToggle
            device={device}
            field="notifications"
            label="Mirror notifications"
            description="Show this phone's notifications here, in memory only. The phone must also allow sharing."
          />
          <PermissionToggle
            device={device}
            field="notification_dismiss"
            requires="notifications"
            label="Dismiss on the phone"
            description="Remove notifications on the phone from this PC. The phone must allow it too."
          />
          <PermissionToggle
            device={device}
            field="notification_reply"
            requires="notifications"
            label="Reply to notifications"
            description="Send text through a notification's own reply action. Submitted is not proof of delivery. The phone must allow it too."
          />
        </div>
      ))}
    </>
  );
}

/** Media controls and Find my phone, per device. Off for new and existing phones. */
export function DeviceControlDevices() {
  const devices = useEngine((s) => s.view?.devices ?? []);
  if (devices.length === 0) return <NoDevices />;
  return (
    <>
      {devices.map((device) => (
        <div key={device.id} className="settings-device">
          <SettingsRow label={deviceLabel(device, devices)} description="Off for new phones. The phone has its own switches too." />
          <PermissionToggle
            device={device}
            field="media"
            label="Media controls"
            description="Show what is playing on the phone and control playback. Audio stays on the phone."
          />
          <PermissionToggle
            device={device}
            field="ring"
            label="Ring phone"
            description="Play the phone's ringtone for up to 30 seconds. Silent mode and Do Not Disturb still apply."
          />
          <PermissionToggle
            device={device}
            field="screen"
            label="Screen mirroring"
            description="View the phone's screen here. The phone asks for consent every time; nothing is recorded."
          />
          <PermissionToggle device={device} field="webcam" label="Webcam" description="Request a live camera preview. The phone must approve each session. Video is not recorded." />
        </div>
      ))}
    </>
  );
}

function ToastRows() {
  const settings = useApp((s) => s.settings);
  const save = useSaveSettings();
  if (!settings) return null;
  const now = Date.now();
  const muted = settings.toasts_muted_until_ms !== null && settings.toasts_muted_until_ms > now;
  return (
    <>
      <Toggle
        label="Show Windows notifications"
        description="A Windows notification for each new phone notification. Reconnecting never repeats old ones."
        checked={settings.notification_toasts}
        onChange={(v) => void save({ notification_toasts: v })}
      />
      <Toggle
        label="Show message previews"
        description="Off: only the app name, so titles and text do not appear on screen or on the lock screen. Windows decides what the lock screen shows."
        checked={settings.toast_previews}
        disabled={!settings.notification_toasts}
        onChange={(v) => void save({ toast_previews: v })}
      />
      <SettingsRow
        label="Mute"
        description={
          muted && settings.toasts_muted_until_ms
            ? `Muted until ${new Date(settings.toasts_muted_until_ms).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" })}.`
            : "Pause Windows notifications; mirroring continues."
        }
        control={
          muted ? (
            <Button size="sm" onClick={() => void save({ toasts_muted_until_ms: null })}>
              Unmute
            </Button>
          ) : (
            <Button size="sm" onClick={() => void save({ toasts_muted_until_ms: now + 3_600_000 })}>
              Mute for 1 hour
            </Button>
          )
        }
      />
    </>
  );
}

function MutedApps() {
  const settings = useApp((s) => s.settings);
  const save = useSaveSettings();
  const view = useFeatures((s) => s.view);
  const apps = useMemo(() => {
    const map = new Map<string, string>();
    for (const d of view?.devices ?? []) for (const n of d.notifications) map.set(n.package, n.app_name);
    for (const p of settings?.toast_muted_apps ?? []) if (!map.has(p)) map.set(p, p);
    return [...map.entries()].sort((a, b) => a[1].localeCompare(b[1]));
  }, [view, settings?.toast_muted_apps]);
  if (!settings) return null;
  if (apps.length === 0) {
    return <SettingsRow label="Apps" description="Apps appear here once their notifications are mirrored. To stop sharing an app entirely, exclude it on the phone." />;
  }
  return (
    <>
      {apps.map(([pkg, name]) => {
        const muted = settings.toast_muted_apps.includes(pkg);
        return (
          <Toggle
            key={pkg}
            label={name}
            description={muted ? "Mirrored, without Windows notifications" : "Windows notifications on"}
            checked={!muted}
            disabled={!settings.notification_toasts}
            onChange={(on) =>
              void save({
                toast_muted_apps: on ? settings.toast_muted_apps.filter((p) => p !== pkg) : [...settings.toast_muted_apps, pkg],
              })
            }
          />
        );
      })}
    </>
  );
}

function AutoSendToggle({ device }: { device: DeviceView }) {
  const [confirm, setConfirm] = useState(false);
  const toast = useToast();
  const enable = () =>
    setPermissions(device, { clipboard_auto_send: true }).catch((e: unknown) =>
      toast({ title: "Not enabled", description: String(e), tone: "danger" }),
    );
  return (
    <>
      <Toggle
        label="Send copies automatically"
        description="Text you copy on this PC is sent to this phone (one phone at most). Text that password managers mark as sensitive is skipped."
        checked={device.permissions.clipboard_auto_send}
        disabled={!device.permissions.clipboard_send}
        onChange={(on) => {
          if (on) setConfirm(true);
          else void setPermissions(device, { clipboard_auto_send: false });
        }}
      />
      <ConfirmDialog
        open={confirm}
        onOpenChange={setConfirm}
        title={`Send everything you copy to ${device.display_name}?`}
        description="Copied text can contain passwords, codes or private messages. OpenLink skips text that password managers mark as sensitive, but it cannot recognize every secret. Text goes only to this phone, encrypted, while it is connected."
        confirmLabel="Turn on"
        onConfirm={() => {
          setConfirm(false);
          void enable();
        }}
      />
    </>
  );
}

function ClipboardDevices() {
  const devices = useEngine((s) => s.view?.devices ?? []);
  if (devices.length === 0) return <NoDevices />;
  return (
    <>
      {devices.map((device) => (
        <div key={device.id} className="settings-device">
          <SettingsRow label={deviceLabel(device, devices)} description="Off for new phones. The phone has its own switches too." />
          <PermissionToggle device={device} field="clipboard_send" label="Send to this phone" description="Allows Send clipboard and Send text." />
          <PermissionToggle
            device={device}
            field="clipboard_receive"
            label="Receive from this phone"
            description="Text from the phone waits on the Clipboard page until you copy it."
          />
          <AutoSendToggle device={device} />
        </div>
      ))}
    </>
  );
}

function ClipboardPcRows() {
  const settings = useApp((s) => s.settings);
  const save = useSaveSettings();
  if (!settings) return null;
  const limit = String(settings.clipboard_history_limit) as "10" | "20" | "50";
  return (
    <>
      <Toggle
        label="Copy received text automatically"
        description="Writes text from a phone straight to the Windows clipboard. Off: it waits for you to select Copy."
        checked={settings.clipboard_auto_apply}
        onChange={(v) => void save({ clipboard_auto_apply: v })}
      />
      <Toggle
        label="Keep history"
        description="Keeps sent and received text in memory, never on disk, and clears it when OpenLink exits. Sensitive text is never kept."
        checked={settings.clipboard_history}
        onChange={(v) => void save({ clipboard_history: v })}
      />
      <SettingsRow
        label="History size"
        description="Items kept at most, and 1 MB of text in total. Each item is deleted after one hour."
        control={
          <SegmentedControl
            label="History size"
            value={["10", "20", "50"].includes(limit) ? limit : "20"}
            onValueChange={(v) => void save({ clipboard_history_limit: Number(v) })}
            options={[
              { value: "10", label: "10" },
              { value: "20", label: "20" },
              { value: "50", label: "50" },
            ]}
          />
        }
      />
    </>
  );
}

function FileDevices() {
  const devices = useEngine((s) => s.view?.devices ?? []);
  if (devices.length === 0) return <NoDevices />;
  return (
    <>
      {devices.map((device) => (
        <div key={device.id} className="settings-device">
          <SettingsRow label={deviceLabel(device, devices)} description="Off for new phones. The phone has its own switches too." />
          <PermissionToggle device={device} field="files_send" label="Send files to this phone" description="Each transfer still needs approval on the phone." />
          <PermissionToggle
            device={device}
            field="files_receive"
            label="Receive files from this phone"
            description="Each transfer waits for you to accept it. Files are kept only if their SHA-256 matches."
          />
        </div>
      ))}
    </>
  );
}

function DownloadFolderRow() {
  const dir = useFiles((s) => s.view?.download_dir ?? null);
  const toast = useToast();
  const fail = (title: string) => (e: unknown) => toast({ title, description: String(e), tone: "danger" });
  return (
    <SettingsRow
      label="Download folder"
      description={dir ?? "Downloads\\OpenLink"}
      control={
        <>
          <Button size="sm" onClick={() => void commands.openDownloadFolder().catch(fail("Folder not opened"))}>
            Open
          </Button>
          <Button size="sm" onClick={() => void commands.chooseDownloadFolder().catch(fail("Folder not changed"))}>
            Change…
          </Button>
        </>
      }
    />
  );
}

function FileSafetyRow() {
  return (
    <SettingsRow
      label="Safety"
      description="Names from the phone are cleaned before use, existing files are never overwritten (a number is added), incomplete or corrupted files are deleted, and OpenLink opens only photos, videos, audio, PDF and text files directly; other types open from Show in folder. Interrupted transfers are not resumed."
    />
  );
}

function AndroidLimitRow() {
  return (
    <SettingsRow
      label="On the phone"
      description="Android lets apps read the clipboard only while they are on screen. The phone sends text when you share it to OpenLink, paste it in OpenLink, or copy while OpenLink is open with automatic sending on there; never in the background."
    />
  );
}

export const featureItems: SettingsItem[] = [
  {
    id: "notification-devices",
    section: "notifications",
    group: "Phones",
    label: "Mirror notifications",
    keywords: "notifications mirror phone dismiss permission",
    Render: NotificationDevices,
  },
  {
    id: "toasts",
    section: "notifications",
    group: "Windows notifications",
    label: "Show Windows notifications",
    keywords: "toast preview mute lock screen",
    Render: ToastRows,
  },
  {
    id: "toast-apps",
    section: "notifications",
    group: "Windows notifications by app",
    label: "Apps",
    keywords: "mute app filter toast",
    Render: MutedApps,
  },
  {
    id: "clipboard-devices",
    section: "clipboard",
    group: "Phones",
    label: "Clipboard sharing",
    keywords: "clipboard send receive automatic copy paste",
    Render: ClipboardDevices,
  },
  {
    id: "clipboard-pc",
    section: "clipboard",
    group: "This PC",
    label: "Clipboard history",
    keywords: "history copy automatically memory",
    Render: ClipboardPcRows,
  },
  {
    id: "clipboard-android",
    section: "clipboard",
    group: "Android",
    label: "Android clipboard limits",
    keywords: "android background clipboard restriction",
    Render: AndroidLimitRow,
  },
  {
    id: "file-devices",
    section: "files",
    group: "Phones",
    label: "File transfer",
    keywords: "files send receive transfer permission",
    Render: FileDevices,
  },
  {
    id: "device-controls",
    section: "devices",
    group: "Phone controls",
    label: "Media controls and ring phone",
    keywords: "media music play pause ring find phone permission",
    Render: DeviceControlDevices,
  },
  {
    id: "file-folder",
    section: "files",
    group: "This PC",
    label: "Download folder",
    keywords: "download folder location received files",
    Render: DownloadFolderRow,
  },
  {
    id: "file-safety",
    section: "files",
    group: "This PC",
    label: "Safety",
    keywords: "overwrite integrity sha-256 executable",
    Render: FileSafetyRow,
  },
];
