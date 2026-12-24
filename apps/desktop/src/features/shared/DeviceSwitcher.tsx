import { useEffect } from "react";
import { SmartPhone01Icon } from "@hugeicons/core-free-icons";
import { SegmentedControl } from "../../components/controls";
import { app, useApp } from "../../lib/app";
import { useEngine, type DeviceView } from "../../lib/engine";

/** The selected paired device: the stored selection, else the first connected, else the first. */
export function useSelectedDevice(): DeviceView | undefined {
  const devices = useEngine((s) => s.view?.devices);
  const selectedId = useApp((s) => s.selectedDevice);
  const list = devices ?? [];
  const device =
    list.find((d) => d.id === selectedId) ?? list.find((d) => d.connection === "connected") ?? list[0];
  useEffect(() => {
    if (device && device.id !== selectedId) app.set({ selectedDevice: device.id });
  }, [device, selectedId]);
  return device;
}

/** The device's name, followed by the start of its ID when another paired phone has the same
 *  name (for example after OpenLink was reinstalled on one of them). */
export function deviceLabel(device: DeviceView, devices: readonly DeviceView[]): string {
  return devices.some((o) => o.id !== device.id && o.display_name === device.display_name)
    ? `${device.display_name} (${device.id.slice(0, 8)})`
    : device.display_name;
}

/** Device choice for feature pages; shown only when more than one phone is paired. */
export function DeviceSwitcher({ device }: { device: DeviceView | undefined }) {
  const devices = useEngine((s) => s.view?.devices) ?? [];
  if (devices.length < 2 || !device) return null;
  return (
    <SegmentedControl
      label="Phone"
      value={device.id}
      options={devices.map((d) => ({ value: d.id, label: deviceLabel(d, devices), icon: SmartPhone01Icon }))}
      onValueChange={(id) => app.set({ selectedDevice: id })}
    />
  );
}
