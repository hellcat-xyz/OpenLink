import { useEffect, useState } from "react";
import { Cancel01Icon, Download01Icon } from "@hugeicons/core-free-icons";
import { Button, IconButton } from "../../components/primitives";
import { commands } from "../../lib/bindings";
import { formatBytes } from "../../lib/files";
import type { Item } from "./Explorer";

const media = new Set(["audio/mpeg", "audio/wav", "audio/ogg", "audio/mp4", "video/mp4", "video/webm"]);
type Preview = { kind: "image" | "audio" | "video" | "text" | "note"; value: string };
const unavailable: Preview = { kind: "note", value: "No preview available. Download to inspect the original." };

function Contents({ viewer, item }: { viewer: number; item: Item }) {
  const [preview, setPreview] = useState<Preview>();
  useEffect(() => {
    let gone = false;
    let url: string | undefined;
    async function read(): Promise<Preview> {
      const pdf = item.mime === "application/pdf";
      const thumb = item.mime.startsWith("image/") && item.actions.includes("thumbnail");
      const text = ["text/plain", "text/csv", "text/markdown", "application/json"].includes(item.mime);
      if (!pdf && !thumb && ((!text && !media.has(item.mime)) || item.size == null || item.size > (text ? 262144 : 2097152))) return unavailable;
      const data = await commands.explorerPreview(viewer, item.id, pdf ? "pdf" : thumb ? "thumbnail" : "preview");
      if (gone || !(data instanceof ArrayBuffer)) return unavailable;
      if (text) return { kind: "text", value: new TextDecoder("utf-8", { fatal: true }).decode(data) };
      const kind = thumb || pdf ? "image" : item.mime.startsWith("audio/") ? "audio" : "video";
      const bytes = new Uint8Array(data);
      if (kind === "image" && (bytes[0] !== 255 || bytes[1] !== 216)) return unavailable;
      url = URL.createObjectURL(new Blob([data], { type: kind === "image" ? "image/jpeg" : item.mime }));
      return { kind, value: url };
    }
    void read().catch(() => unavailable).then(p => { if (!gone) setPreview(p); });
    return () => { gone = true; if (url) URL.revokeObjectURL(url); };
  }, [item, viewer]);
  const failed = () => setPreview(unavailable);
  if (!preview) return <p role="status">Loading preview…</p>;
  switch (preview.kind) {
    case "text": return <pre>{preview.value}</pre>;
    case "image": return <img alt={item.name} src={preview.value} onError={failed} />;
    case "audio": return <audio controls src={preview.value} onError={failed} />;
    case "video": return <video controls src={preview.value} onError={failed} />;
    case "note": return <p>{preview.value}</p>;
  }
}

export function Inspector({ viewer, item, close, download }: {
  viewer: number; item: Item; close: () => void; download: () => void;
}) {
  return <aside className="ex-inspector" aria-label="Properties">
    <div className="ex-bar"><strong>{item.name}</strong><div className="ex-spacer" /><IconButton icon={Cancel01Icon} label="Close properties" onClick={close} /></div>
    {!item.folder && <Contents key={item.id} viewer={viewer} item={item} />}
    <dl><dt>Type</dt><dd>{item.folder ? "Folder" : item.mime}</dd>
      {!item.folder && <><dt>Size</dt><dd>{item.size == null ? "Unknown" : formatBytes(item.size)}</dd></>}
      <dt>Modified</dt><dd>{item.modified == null ? "Unknown" : new Date(item.modified).toLocaleString()}</dd>
      <dt>Available actions</dt><dd>{item.actions.join(", ") || "Browse"}</dd>
    </dl>
    {(item.folder || item.actions.includes("download")) && <Button icon={Download01Icon} onClick={download}>Download</Button>}
  </aside>;
}
