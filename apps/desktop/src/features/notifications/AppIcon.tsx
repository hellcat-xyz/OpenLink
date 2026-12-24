import { useEffect, useState } from "react";
import { Notification03Icon } from "@hugeicons/core-free-icons";
import { Icon } from "../../components/primitives";
import { cachedIcon, loadIcon } from "../../lib/features";

/**
 * The app's icon as sent by the phone (a validated PNG data URL), or a neutral fallback.
 * `revision` changes when new icons arrive, so a missing icon is retried then.
 */
export function AppIcon({
  device,
  icon,
  revision,
  size = "sm",
}: {
  device: string;
  icon: string | null;
  revision: number;
  size?: "sm" | "lg";
}) {
  const [url, setUrl] = useState(() => cachedIcon(device, icon));
  useEffect(() => {
    if (!icon) {
      setUrl(undefined);
      return;
    }
    let live = true;
    void loadIcon(device, icon).then((u) => {
      if (live) setUrl(u ?? undefined);
    });
    return () => {
      live = false;
    };
  }, [device, icon, revision]);
  return (
    <span className={`app-icon app-icon-${size}`} aria-hidden="true">
      {url ? <img src={url} alt="" draggable={false} /> : <Icon icon={Notification03Icon} size={size === "lg" ? 18 : 14} />}
    </span>
  );
}
