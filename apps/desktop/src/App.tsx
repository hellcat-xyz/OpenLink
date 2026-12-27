import { Tooltip } from "radix-ui";
import { ToastProvider } from "./components/overlays";
import { AppShell } from "./features/shell/AppShell";
import { OverviewPage } from "./features/overview/OverviewPage";
import { DevicesPage } from "./features/devices/DevicesPage";
import { SettingsPage } from "./features/settings/SettingsPage";
import { NotificationsPage } from "./features/notifications/NotificationsPage";
import { ClipboardPage } from "./features/clipboard/ClipboardPage";
import { FilesPage } from "./features/files/FilesPage";
import { MediaPage } from "./features/media/MediaPage";
import { ScreenPage } from "./features/screen/ScreenPage";
import { CommandPalette } from "./features/palette/CommandPalette";
import { PairingDialog } from "./features/pairing/PairingDialog";
import { useApp } from "./lib/app";

function CurrentView() {
  const view = useApp((state) => state.view);
  switch (view) {
    case "overview":
      return <OverviewPage />;
    case "devices":
      return <DevicesPage />;
    case "notifications":
      return <NotificationsPage />;
    case "clipboard":
      return <ClipboardPage />;
    case "files":
      return <FilesPage />;
    case "media":
      return <MediaPage />;
    case "screen":
      return <ScreenPage />;
    case "settings":
      return <SettingsPage />;
  }
}

export function App() {
  const ready = useApp((state) => state.settings !== null);
  const loadError = useApp((state) => state.loadError);
  if (loadError) {
    return (
      <div className="fatal" role="alert">
        <h1>OpenLink could not start</h1>
        <p className="selectable">{loadError}</p>
      </div>
    );
  }
  if (!ready) return null;
  return (
    <ToastProvider>
      <Tooltip.Provider delayDuration={500} skipDelayDuration={200}>
        <AppShell>
          <CurrentView />
        </AppShell>
        <CommandPalette />
        <PairingDialog />
      </Tooltip.Provider>
    </ToastProvider>
  );
}
