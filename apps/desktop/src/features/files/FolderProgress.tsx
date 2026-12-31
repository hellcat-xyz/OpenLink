import { useEffect, useState } from "react";
import { commands, type FolderProgress_Serialize as FolderProgress } from "../../lib/bindings";
import { formatBytes, formatEta } from "../../lib/files";
import { Button } from "../../components/primitives";

export function useBatch(device: string | undefined, check = 0) {
  const [progress, setProgress] = useState<FolderProgress | null>(null);
  useEffect(() => {
    if (!device) return;
    let gone = false;
    let timer: number | undefined;
    async function update() {
      const p = await commands.explorerProgress().catch(() => null);
      if (gone) return;
      setProgress(p?.device === device ? p : null);
      if (p && !p.result) timer = window.setTimeout(() => void update(), 400);
    }
    void update();
    return () => { gone = true; clearTimeout(timer); };
  }, [device, check]);
  return progress?.device === device ? progress : null;
}

export function TransferSummary({ progress }: { progress: FolderProgress }) {
  return <div className="folder-progress" role="status">
      <strong>{progress.result || "Transferring"}</strong>
      <span>{progress.completed} verified{progress.skipped > 0 && " · " + progress.skipped + " skipped"} · {formatBytes(progress.bytes)}</span>
      {progress.resumed > 0 && <span>{formatBytes(progress.resumed)} reused</span>}
      {!progress.result && <>
        <progress max={Math.max(1, progress.total)} value={progress.bytes} aria-label="Bytes transferred" />
        {progress.speed > 0 && <span>{formatBytes(progress.speed)}/s · {formatEta((progress.total - progress.bytes) / progress.speed)} left in current file</span>}
        <Button size="sm" onClick={() => void commands.explorerCancel(progress.viewer)}>Cancel</Button>
      </>}
    </div>;
}

export function FolderActivity({ device }: { device: string }) {
  const progress = useBatch(device);
  return progress && <TransferSummary progress={progress} />;
}
