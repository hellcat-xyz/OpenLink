import { useState } from "react";
import { CallRinging02Icon, StopCircleIcon } from "@hugeicons/core-free-icons";
import { Button, Tooltip } from "../../components/primitives";
import { commands } from "../../lib/bindings";
import type { DeviceView } from "../../lib/engine";
import { ringBlocker, ringProblem, useNow } from "../../lib/ext";
import { deviceFeatures, useFeatures } from "../../lib/features";

/** Ring phone / Stop ringing, showing the phone's actual state and countdown. */
export function RingButton({ device }: { device: DeviceView }) {
  const f = useFeatures((s) => deviceFeatures(s.view, device.id));
  const [error, setError] = useState<string | null>(null);
  const ring = f?.ring;
  const ringing = ring?.phase === "ringing" && ring.ends_ms != null;
  const now = useNow(ringing);
  const blocker = ringBlocker(device.connection === "connected", device.permissions.ring, f);
  // Not offered at all when the phone cannot support it or it is off on this PC.
  if (!device.permissions.ring && !ringing) return null;

  const remaining = ringing && ring?.ends_ms ? Math.max(0, Math.ceil((ring.ends_ms - now) / 1000)) : 0;
  const problem = error ?? (ring ? ringProblem(ring) : null);
  const run = (seconds: number | null) => {
    setError(null);
    commands.ringPhone(device.id, seconds).catch((e: unknown) => setError(String(e)));
  };

  const button = ringing ? (
    <Button size="sm" variant="danger" icon={StopCircleIcon} onClick={() => run(null)}>
      Stop ringing <span className="tabular">{remaining}s</span>
    </Button>
  ) : (
    <Button size="sm" icon={CallRinging02Icon} loading={ring?.pending} disabled={blocker != null} onClick={() => run(30)}>
      Ring phone
    </Button>
  );
  return (
    <span className="ring-control">
      <Tooltip label={blocker ?? problem ?? (ringing ? "Ringing on the phone" : "Ring for up to 30 seconds")}>{button}</Tooltip>
      {problem && !ringing ? (
        <span className="ring-note" role="status">
          {ring?.phase === "suppressed" ? "Not audible: " : "Not ringing: "}
          {problem}
        </span>
      ) : null}
    </span>
  );
}
