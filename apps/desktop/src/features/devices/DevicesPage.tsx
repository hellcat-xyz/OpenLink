import { useEffect, useRef, type KeyboardEvent } from "react";
import { Add01Icon, SmartPhone01Icon } from "@hugeicons/core-free-icons";
import { Button, Icon, StatusDot } from "../../components/primitives";
import { EmptyState } from "../../components/controls";
import { PageHeader } from "../shell/AppShell";
import { app, useApp } from "../../lib/app";
import { CONNECTION_LABEL, openPairing, useEngine } from "../../lib/engine";
import { DeviceDetails, connectionTone } from "./DeviceDetails";

export function DevicesPage() {
  const devices = useEngine((s) => s.view?.devices ?? []);
  const selectedId = useApp((s) => s.selectedDevice);
  const selected = devices.find((d) => d.id === selectedId) ?? devices[0];
  const listRef = useRef<HTMLUListElement>(null);

  useEffect(() => {
    if (selected && selected.id !== selectedId) app.set({ selectedDevice: selected.id });
  }, [selected, selectedId]);

  // Arrow keys move the selection; the list is one tab stop.
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    event.preventDefault();
    const index = devices.findIndex((d) => d.id === selected?.id);
    const next = devices[Math.min(devices.length - 1, Math.max(0, index + (event.key === "ArrowDown" ? 1 : -1)))];
    if (next) {
      app.set({ selectedDevice: next.id });
      listRef.current?.querySelector<HTMLButtonElement>(`[data-id="${CSS.escape(next.id)}"]`)?.focus();
    }
  };

  const add = (
    <Button size="sm" variant="primary" icon={Add01Icon} onClick={() => void openPairing()} shortcut={["Ctrl", "N"]}>
      Add device
    </Button>
  );

  if (devices.length === 0) {
    return (
      <>
        <PageHeader title="Devices" actions={add} />
        <div className="page-body page-empty">
          <EmptyState
            icon={SmartPhone01Icon}
            title="No paired devices"
            description="Phones you pair with this PC appear here with their connection status. Pairing takes a QR scan and a code check."
            actions={
              <Button variant="primary" icon={Add01Icon} onClick={() => void openPairing()}>
                Pair a device
              </Button>
            }
          />
        </div>
      </>
    );
  }

  return (
    <>
      <PageHeader title="Devices" subtitle={`${devices.length} paired`} actions={add} />
      <div className="devices-layout">
        <ul className="devices-list" role="listbox" aria-label="Paired devices" ref={listRef} onKeyDown={onKeyDown}>
          {devices.map((device) => {
            const isSelected = device.id === selected?.id;
            return (
              <li key={device.id} role="presentation">
                <button
                  type="button"
                  role="option"
                  data-id={device.id}
                  aria-selected={isSelected}
                  tabIndex={isSelected ? 0 : -1}
                  className="device-item"
                  onClick={() => app.set({ selectedDevice: device.id })}
                >
                  <Icon icon={SmartPhone01Icon} size={18} className="device-item-icon" />
                  <span className="device-item-text">
                    <span className="device-item-name">{device.display_name}</span>
                    <span className="device-item-status">
                      <StatusDot tone={connectionTone(device)} />
                      {CONNECTION_LABEL[device.connection]}
                    </span>
                  </span>
                  {device.battery ? <span className="device-item-battery tabular">{device.battery.level}%</span> : null}
                </button>
              </li>
            );
          })}
        </ul>
        <div className="devices-detail">{selected ? <DeviceDetails device={selected} /> : null}</div>
      </div>
    </>
  );
}
