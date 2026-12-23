import type { IconSvgElement } from "@hugeicons/react";
import { Add01Icon, HelpCircleIcon, SmartPhone01Icon, Unlink02Icon, Wifi01Icon } from "@hugeicons/core-free-icons";
import { app, navigate } from "../../lib/app";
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
  const actions: PaletteAction[] = [];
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
