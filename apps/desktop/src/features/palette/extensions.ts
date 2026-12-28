import type { IconSvgElement } from "@hugeicons/react";
import {
  Add01Icon,
  Camera01Icon,
  ClipboardIcon,
  Copy01Icon,
  FileUploadIcon,
  Folder01Icon,
  HelpCircleIcon,
  CallRinging02Icon,
  ComputerPhoneSyncIcon,
  MusicNote03Icon,
  NextIcon,
  PauseIcon,
  PlayIcon,
  StopCircleIcon,
  Notification03Icon,
  NotificationOff01Icon,
  PencilEdit01Icon,
  SecurityCheckIcon,
  Settings02Icon,
  SmartPhone01Icon,
  Unlink02Icon,
  Wifi01Icon,
} from "@hugeicons/core-free-icons";
import { app, navigate, updateSettings, useApp } from "../../lib/app";
import { deviceFeatures, useFeatures } from "../../lib/features";
import { sendCurrentClipboard } from "../clipboard/ClipboardPage";
import { pickAndSend } from "../files/FilesPage";
import { useFiles } from "../../lib/files";
import { commands } from "../../lib/bindings";
import { openPairing, useEngine } from "../../lib/engine";

/** A context-dependent palette command. */
export interface PaletteAction {
  id: string;
  group: string;
  icon: IconSvgElement;
  label: string;
  keywords?: string[];
  hint?: string;
  run: () => void | Promise<unknown>;
}

/**
 * Commands that depend on live engine state. Only applicable actions are listed: the PC cannot
 * dial a phone (the phone always connects), so there is no "reconnect" command here.
 */
export function usePaletteExtensions(): PaletteAction[] {
  const running = useEngine((s) => s.view?.status.state === "running");
  const devices = useEngine((s) => s.view?.devices);
  const selectedId = useApp((s) => s.selectedDevice);
  const mutedUntil = useApp((s) => s.settings?.toasts_muted_until_ms ?? null);
  const featuresView = useFeatures((s) => s.view);
  const transfers = useFiles((s) => s.view?.transfers);
  const waitingFiles = (transfers ?? []).filter((t) => t.status === "awaiting_decision");
  const actions: PaletteAction[] = [];
  const list = devices ?? [];
  const device = list.find((d) => d.id === selectedId) ?? list.find((d) => d.connection === "connected") ?? list[0];
  const f = deviceFeatures(featuresView, device?.id);
  if (running) {
    actions.push({
      id: "pair",
      group: "Devices",
      icon: Add01Icon,
      label: "Pair a device",
      keywords: ["add", "new", "qr", "phone"],
      hint: "Ctrl+N",
      run: () => openPairing(),
    });
  }
  for (const device of devices ?? []) {
    actions.push({
      id: `show-${device.id}`,
      group: "Devices",
      icon: SmartPhone01Icon,
      label: `Show ${device.display_name}`,
      keywords: ["device", "details", device.reported_name],
      run: () => {
        app.set({ selectedDevice: device.id });
        navigate("devices");
      },
    });
    if (device.connection === "connected") {
      actions.push({
        id: `disconnect-${device.id}`,
        group: "Devices",
        icon: Unlink02Icon,
        label: `Disconnect ${device.display_name}`,
        keywords: ["disconnect", "end", "session"],
        run: () => commands.disconnectDevice(device.id),
      });
    }
  }
  // Feature commands, listed only when they can work right now.
  actions.push(
    { id: "open-notifications", group: "Navigate", icon: Notification03Icon, label: "Open Notifications", keywords: ["phone", "mirror"], hint: "Ctrl+3", run: () => navigate("notifications") },
    { id: "open-clipboard", group: "Navigate", icon: ClipboardIcon, label: "Open Clipboard", keywords: ["copy", "paste", "text"], hint: "Ctrl+4", run: () => navigate("clipboard") },
    { id: "open-files", group: "Navigate", icon: Folder01Icon, label: "Open Files", keywords: ["transfer", "send", "receive", "download"], hint: "Ctrl+5", run: () => navigate("files") },
    { id: "open-download-folder", group: "Files", icon: Folder01Icon, label: "Open download folder", keywords: ["received", "explorer", "folder"], run: () => commands.openDownloadFolder() },
    { id: "file-settings", group: "Settings", icon: Settings02Icon, label: "Open file transfer settings", keywords: ["download", "folder", "location", "files"], run: () => navigate("settings", "files") },
    { id: "notification-settings", group: "Settings", icon: Settings02Icon, label: "Open notification settings", keywords: ["toast", "preview", "mute"], run: () => navigate("settings", "notifications") },
    { id: "clipboard-settings", group: "Settings", icon: Settings02Icon, label: "Open clipboard settings", keywords: ["history", "automatic"], run: () => navigate("settings", "clipboard") },
    { id: "feature-permissions", group: "Settings", icon: SecurityCheckIcon, label: "Open feature permissions", keywords: ["allow", "privacy", "phone"], run: () => navigate("settings", "notifications") },
  );
  const muted = mutedUntil !== null && mutedUntil > Date.now();
  actions.push({
    id: "toggle-mute",
    group: "Notifications",
    icon: muted ? Notification03Icon : NotificationOff01Icon,
    label: muted ? "Unmute Windows notifications" : "Mute Windows notifications for 1 hour",
    keywords: ["toast", "silence", "do not disturb"],
    run: () => updateSettings({ toasts_muted_until_ms: muted ? null : Date.now() + 3_600_000 }),
  });
  if (device && f?.effective.clipboard_to_peer && device.connection === "connected") {
    actions.push(
      {
        id: "send-clipboard",
        group: "Clipboard",
        icon: ClipboardIcon,
        label: `Send clipboard to ${device.display_name}`,
        keywords: ["copy", "paste", "share", "text"],
        run: async () => {
          const message = await sendCurrentClipboard(device, async () => false);
          if (message !== `Sent to ${device.display_name}.`) {
            throw new Error(message === "Not sent." ? "The copied text is marked sensitive. Send it from the Clipboard page to confirm." : message);
          }
        },
      },
      {
        id: "send-text",
        group: "Clipboard",
        icon: PencilEdit01Icon,
        label: `Send text to ${device.display_name}`,
        keywords: ["type", "compose", "write"],
        run: () => {
          navigate("clipboard");
          app.set({ composeOpen: true });
        },
      },
    );
  }
  if (device && f?.effective.files_to_peer && device.connection === "connected") {
    actions.push({
      id: "send-files",
      group: "Files",
      icon: FileUploadIcon,
      label: `Send files to ${device.display_name}`,
      keywords: ["upload", "transfer", "share", "file"],
      hint: "Ctrl+O",
      run: async () => {
        navigate("files");
        await pickAndSend(device);
      },
    });
  }
  actions.push({ id: "open-media", group: "Navigate", icon: MusicNote03Icon, label: "Open Media", keywords: ["music", "player", "playing"], hint: "Ctrl+6", run: () => navigate("media") });
  if (device && device.connection === "connected" && f?.effective.media) {
    const session = f.media.sessions.find((s) => s.state === "playing") ?? f.media.sessions[0];
    const playing = session?.state === "playing";
    if (session && (playing ? session.can_pause : session.can_play)) {
      actions.push({
        id: "media-toggle",
        group: "Media",
        icon: playing ? PauseIcon : PlayIcon,
        label: `${playing ? "Pause" : "Play"} ${session.title || session.app_name || "media"}`,
        keywords: ["music", "play", "pause", "resume"],
        run: () => commands.mediaControl(device.id, session.id, playing ? "pause" : "play", null),
      });
    }
    if (session?.can_next) {
      actions.push({ id: "media-next", group: "Media", icon: NextIcon, label: "Next track", keywords: ["skip", "music"], run: () => commands.mediaControl(device.id, session.id, "next", null) });
    }
  }
  actions.push({ id: "open-screen", group: "Navigate", icon: ComputerPhoneSyncIcon, label: "Open Screen", keywords: ["mirror", "screen", "display", "cast"], hint: "Ctrl+7", run: () => navigate("screen") });
  actions.push({ id: "open-webcam", group: "Navigate", icon: Camera01Icon, label: "Open Webcam", keywords: ["camera", "video", "preview"], hint: "Ctrl+9", run: () => navigate("webcam") });
  if (device && device.connection === "connected" && f?.effective.screen) {
    actions.push({
      id: "mirror-screen",
      group: "Devices",
      icon: ComputerPhoneSyncIcon,
      label: `Mirror ${device.display_name}'s screen`,
      keywords: ["mirror", "screen", "view", "cast", "display"],
      run: () => navigate("screen"),
    });
  }
  if (device && device.connection === "connected" && f?.effective.ring) {
    const ringing = f.ring.phase === "ringing";
    actions.push({
      id: "ring",
      group: "Devices",
      icon: ringing ? StopCircleIcon : CallRinging02Icon,
      label: ringing ? `Stop ringing ${device.display_name}` : `Ring ${device.display_name}`,
      keywords: ["find", "phone", "lost", "sound"],
      run: () => commands.ringPhone(device.id, ringing ? null : 30),
    });
  }
  if (waitingFiles.length > 0) {
    actions.push({
      id: "review-files",
      group: "Files",
      icon: Folder01Icon,
      label: `Review ${waitingFiles.length} incoming ${waitingFiles.length === 1 ? "transfer" : "transfers"}`,
      keywords: ["accept", "decline", "incoming"],
      run: () => navigate("files"),
    });
  }
  const received = featuresView?.clipboard.find((c) => c.direction === "incoming" && c.has_text);
  if (received) {
    actions.push({
      id: "copy-received",
      group: "Clipboard",
      icon: Copy01Icon,
      label: "Copy latest received text",
      keywords: ["paste", "phone", "clipboard"],
      hint: `${received.chars} characters`,
      run: () => commands.copyClipboardItem(received.transfer),
    });
  }
  actions.push(
    {
      id: "connection-help",
      group: "Help",
      icon: HelpCircleIcon,
      label: "Troubleshoot connections",
      keywords: ["help", "firewall", "cannot connect", "network"],
      run: () => navigate("settings", "connection"),
    },
    {
      id: "connection-status",
      group: "Help",
      icon: Wifi01Icon,
      label: "Show connection status",
      keywords: ["port", "address", "diagnostics", "ip"],
      run: () => navigate("settings", "connection"),
    },
  );
  return actions;
}
