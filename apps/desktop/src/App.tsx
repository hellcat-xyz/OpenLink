import { lazy, Suspense } from "react";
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
import { CommandPalette } from "./features/palette/CommandPalette";
import { PairingDialog } from "./features/pairing/PairingDialog";
import { useApp } from "./lib/app";

const GalleryPage = lazy(() => import("./features/gallery/GalleryPage").then((module) => ({ default: module.GalleryPage })));

const ScreenPage = lazy(() => import("./features/screen/ScreenPage").then((module) => ({ default: module.ScreenPage })));

const WebcamPage = lazy(() => import("./features/webcam/WebcamPage").then((module) => ({ default: module.WebcamPage })));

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
      return <Suspense fallback={null}><ScreenPage /></Suspense>;
    case "gallery":
      return <Suspense fallback={null}><GalleryPage /></Suspense>;
    case "webcam":
      return <Suspense fallback={null}><WebcamPage /></Suspense>;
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
