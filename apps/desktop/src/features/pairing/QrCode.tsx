import { memo, useMemo } from "react";
import type { QrView } from "../../lib/bindings";

/**
 * Renders the engine's QR module matrix as one SVG path. Always dark modules on a white plate
 * with a 4-module quiet zone, so phone cameras read it in both themes.
 */
export const QrCode = memo(function QrCode({ qr, size = 200 }: { qr: QrView; size?: number }) {
  const path = useMemo(() => {
    let d = "";
    for (let y = 0; y < qr.size; y++) {
      let x = 0;
      while (x < qr.size) {
        if (qr.modules[y * qr.size + x] !== "1") {
          x++;
          continue;
        }
        let run = 1;
        while (x + run < qr.size && qr.modules[y * qr.size + x + run] === "1") run++;
        d += `M${x + 4} ${y + 4}h${run}v1h-${run}z`;
        x += run;
      }
    }
    return d;
  }, [qr]);
  const total = qr.size + 8;
  return (
    <svg
      className="qr"
      width={size}
      height={size}
      viewBox={`0 0 ${total} ${total}`}
      shapeRendering="crispEdges"
      role="img"
      aria-label="Pairing QR code. Scan it with OpenLink on your phone."
    >
      <rect width={total} height={total} fill="#ffffff" />
      <path d={path} fill="#111113" />
    </svg>
  );
});
