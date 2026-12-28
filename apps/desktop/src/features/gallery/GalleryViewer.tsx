import { useEffect, useRef, useState, type RefObject } from "react";
import { Dialog } from "radix-ui";
import {
  ArrowLeft01Icon, ArrowRight01Icon, Cancel01Icon, Copy01Icon, Download01Icon, InformationCircleIcon,
  Maximize01Icon, RotateRight01Icon, ZoomInAreaIcon, ZoomOutAreaIcon,
} from "@hugeicons/core-free-icons";
import { Button, IconButton, Spinner } from "../../components/primitives";
import { commands, type Media } from "../../lib/bindings";
import { formatBytes } from "../../lib/files";

const RANGE_BYTES = 2 * 1024 * 1024;
const MAX_PREVIEW = 32 * 1024 * 1024;
const MAX_PIXELS = 48_000_000;
const MAX_COPY_PIXELS = 20_000_000;
const imageFormats = new Set(["image/jpeg", "image/png", "image/gif", "image/webp", "image/avif", "image/bmp", "image/heic", "image/heif"]);
const date = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });

interface Props {
  viewer: number;
  item: Media;
  previous: (() => void) | undefined;
  next: (() => void) | undefined;
  onClose: () => void;
  onDownload: () => void;
}

async function photo(viewer: number, item: Media, signal: AbortSignal): Promise<string> {
  if (!imageFormats.has(item.mime)) throw new Error("This format has no full-size preview. You can download the original.");
  if (item.size > MAX_PREVIEW || item.width * item.height > MAX_PIXELS) {
    throw new Error("This photo exceeds the preview limit. You can download the original.");
  }
  const parts: ArrayBuffer[] = [];
  for (let offset = 0; offset < item.size; offset += RANGE_BYTES) {
    signal.throwIfAborted();
    const length = Math.min(RANGE_BYTES, item.size - offset);
    const data = await commands.galleryRead(viewer, item.id, offset, length);
    if (!(data instanceof ArrayBuffer) || data.byteLength !== length) throw new Error("The photo could not be read.");
    parts.push(data);
  }
  signal.throwIfAborted();
  return URL.createObjectURL(new Blob(parts, { type: item.mime }));
}

function clipboardImage(image: HTMLImageElement, rotation: number): Promise<Blob> {
  const { naturalWidth: width, naturalHeight: height } = image;
  if (!width || !height || width * height > MAX_COPY_PIXELS) return Promise.reject(new Error("This photo is too large for clipboard copy."));
  const canvas = document.createElement("canvas");
  canvas.width = rotation % 180 ? height : width;
  canvas.height = rotation % 180 ? width : height;
  const context = canvas.getContext("2d");
  if (!context) return Promise.reject(new Error("The clipboard image could not be prepared."));
  context.translate(canvas.width / 2, canvas.height / 2);
  context.rotate(rotation * Math.PI / 180);
  context.drawImage(image, -width / 2, -height / 2);
  return new Promise((resolve, reject) => canvas.toBlob((blob) => {
    canvas.width = 0;
    canvas.height = 0;
    if (blob) resolve(blob);
    else reject(new Error("The clipboard image could not be prepared."));
  }, "image/png"));
}

export function GalleryViewer(props: Props) {
  const area = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const node = area.current;
    return () => {
      if (node && (document.fullscreenElement === node || node.contains(document.fullscreenElement))) {
        void document.exitFullscreen().catch(() => {});
      }
    };
  }, []);
  return (
    <Dialog.Root open onOpenChange={(open) => { if (!open) props.onClose(); }}>
      <Dialog.Portal>
        <Dialog.Overlay className="gallery-view-overlay" />
        <Dialog.Content ref={area} className="gallery-viewer" aria-describedby={undefined}
          onKeyDown={(event) => {
            if (props.item.video || (event.target as HTMLElement).closest("select, input, video")) return;
            if (event.key === "ArrowLeft" && props.previous) { event.preventDefault(); props.previous(); }
            if (event.key === "ArrowRight" && props.next) { event.preventDefault(); props.next(); }
          }}>
          <MediaContents {...props} area={area} key={props.item.id} />
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

function MediaContents({ viewer, item, previous, next, onClose, onDownload, area }:
  Props & { area: RefObject<HTMLDivElement | null> }) {
  const stage = useRef<HTMLDivElement>(null);
  const image = useRef<HTMLImageElement>(null);
  const player = useRef<HTMLVideoElement>(null);
  const [src, setSrc] = useState<string>();
  const [error, setError] = useState("");
  const [message, setMessage] = useState("");
  const [info, setInfo] = useState(false);
  const [actual, setActual] = useState(false);
  const [zoom, setZoom] = useState(1);
  const [rotation, setRotation] = useState(0);
  const [pan, setPan] = useState({ x: 0, y: 0 });
  const [viewport, setViewport] = useState({ w: 0, h: 0 });
  const [dimensions, setDimensions] = useState({ w: 0, h: 0 });
  const [buffering, setBuffering] = useState(false);
  const [reload, setReload] = useState(0);
  const resume = useRef(0);
  const pointer = useRef<{ x: number; y: number; px: number; py: number } | null>(null);

  useEffect(() => {
    const node = stage.current;
    if (!node) return;
    const observer = new ResizeObserver(() => setViewport({ w: node.clientWidth, h: node.clientHeight }));
    observer.observe(node);
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    const task = new AbortController();
    let url: string | undefined;
    const request = Promise.resolve().then(() => {
      task.signal.throwIfAborted();
      if (!item.video) return photo(viewer, item, task.signal);
      if (!document.createElement("video").canPlayType(item.mime)) {
        throw new Error("Windows cannot preview this video format. You can download the original.");
      }
      return commands.galleryVideo(viewer, item.id, item.size, item.mime);
    });
    const dispose = (value: string) => {
      if (item.video) void commands.galleryCloseVideo(viewer, value).catch(() => {});
      else URL.revokeObjectURL(value);
    };
    void request.then((value) => {
      if (task.signal.aborted) dispose(value);
      else {
        url = value;
        setSrc(value);
      }
    }, (reason: unknown) => {
      if (!task.signal.aborted) setError(reason instanceof Error ? reason.message : String(reason));
    });
    return () => {
      task.abort();
      if (url) dispose(url);
    };
  }, [viewer, item, reload]);

  function copy() {
    const node = image.current;
    if (!node) return;
    if (!navigator.clipboard?.write || typeof ClipboardItem === "undefined") {
      setMessage("Image clipboard access is unavailable.");
      return;
    }
    if (node.naturalWidth * node.naturalHeight > MAX_COPY_PIXELS) {
      setMessage("This photo is too large for clipboard copy.");
      return;
    }
    void navigator.clipboard.write([new ClipboardItem({ "image/png": clipboardImage(node, rotation) })])
      .then(() => setMessage("Image copied."), () => setMessage("Could not copy the image."));
  }

  function fullscreen() {
    const operation = document.fullscreenElement ? document.exitFullscreen() : area.current?.requestFullscreen();
    void operation?.catch(() => setMessage("Fullscreen is unavailable."));
  }

  function retryVideo() {
    resume.current = player.current?.currentTime ?? resume.current;
    setSrc(undefined);
    setError("");
    setBuffering(false);
    setReload((n) => n + 1);
  }

  const turned = rotation % 180 !== 0;
  const width = dimensions.w || item.width || 1;
  const height = dimensions.h || item.height || 1;
  const fit = Math.min(1, Math.max(1, viewport.w - 24) / (turned ? height : width), Math.max(1, viewport.h - 24) / (turned ? width : height));
  const scale = (actual ? 1 : fit) * zoom;
  const panX = Math.max(0, ((turned ? height : width) * scale - viewport.w) / 2);
  const panY = Math.max(0, ((turned ? width : height) * scale - viewport.h) / 2);

  return (
    <>
      <header className="gallery-view-top">
        <IconButton icon={Cancel01Icon} label="Close viewer" onClick={onClose} />
        <Dialog.Title title={item.name}>{item.name}</Dialog.Title>
        <IconButton icon={InformationCircleIcon} label="Media information" aria-pressed={info} onClick={() => setInfo(!info)} />
        <IconButton icon={Maximize01Icon} label="Toggle fullscreen" onClick={fullscreen} />
        <IconButton icon={Download01Icon} label="Download original" onClick={onDownload} />
      </header>
      <div className="gallery-view-body">
        <div className="gallery-view-stage" ref={stage}
          onPointerDown={(event) => {
            if (item.video || !src || !(panX || panY) || event.button !== 0) return;
            const { clientX: x, clientY: y } = event;
            pointer.current = { x, y, px: pan.x, py: pan.y };
            event.currentTarget.setPointerCapture(event.pointerId);
          }}
          onPointerMove={(event) => {
            const p = pointer.current;
            if (p) setPan({
              x: Math.max(-panX, Math.min(panX, p.px + event.clientX - p.x)),
              y: Math.max(-panY, Math.min(panY, p.py + event.clientY - p.y)),
            });
          }}
          onPointerUp={() => { pointer.current = null; }}
          onLostPointerCapture={() => { pointer.current = null; }}>
          {!src && !error && <span role="status" className="gallery-view-note"><Spinner /> Loading {item.video ? "video" : "photo"}…</span>}
          {src && item.video && (
            <video ref={player} controls playsInline preload="metadata" src={src}
              onWaiting={() => setBuffering(true)} onPlaying={() => setBuffering(false)}
              onCanPlay={() => setBuffering(false)}
              onLoadedMetadata={() => {
                const video = player.current;
                if (video && resume.current > 0) video.currentTime = Math.min(resume.current, video.duration);
              }}
              onTimeUpdate={() => { if (player.current) resume.current = player.current.currentTime; }}
              onError={() => {
                setBuffering(false);
                setError(player.current?.error?.code === MediaError.MEDIA_ERR_SRC_NOT_SUPPORTED
                  ? "This video could not be decoded or reached. You can download the original."
                  : "Playback stopped. Retry to resume.");
              }} />
          )}
          {src && !item.video && !error && (
            <img ref={image} className="gallery-original" src={src} alt={item.name} draggable={false}
              style={{
                width: width * scale, height: height * scale,
                transform: `translate(-50%, -50%) translate(${pan.x}px, ${pan.y}px) rotate(${rotation}deg)`,
                cursor: panX || panY ? "grab" : "auto",
              }}
              onLoad={(e) => {
                const { naturalWidth: w, naturalHeight: h } = e.currentTarget;
                if (w * h > MAX_PIXELS) setError("This photo exceeds the preview limit.");
                else setDimensions({ w, h });
              }}
              onError={() => setError("Windows cannot decode this photo. You can download the original.")} />
          )}
          {buffering && !error && <span className="gallery-buffering" role="status">Buffering…</span>}
          {error && <div className="gallery-view-note" role="alert">
            {error}
            {item.video && <Button size="sm" onClick={retryVideo}>Retry playback</Button>}
          </div>}
        </div>
        {info && (
          <aside className="gallery-info" aria-label="Media information">
            <dl>
              <dt>Filename</dt><dd>{item.name}</dd>
              {item.album && <><dt>Album</dt><dd>{item.album}</dd></>}
              <dt>Format</dt><dd>{item.mime}</dd>
              <dt>Size</dt><dd>{formatBytes(item.size)}</dd>
              {item.width > 0 && item.height > 0 && <><dt>Dimensions</dt><dd>{item.width} × {item.height}</dd></>}
              {item.captured > 0 && <><dt>Captured</dt><dd>{date.format(item.captured)}</dd></>}
              {item.added > 0 && <><dt>Added</dt><dd>{date.format(item.added)}</dd></>}
              {item.duration > 0 && <><dt>Duration</dt><dd>{Math.floor(item.duration / 60_000)}:{String(Math.floor(item.duration / 1000) % 60).padStart(2, "0")}</dd></>}
            </dl>
          </aside>
        )}
      </div>
      <footer className="gallery-view-bottom">
        {!item.video ? (
          <>
            <IconButton icon={ArrowLeft01Icon} label="Previous photo" disabled={!previous} onClick={previous} />
            <IconButton icon={ArrowRight01Icon} label="Next photo" disabled={!next} onClick={next} />
            <span className="gallery-spacer" />
            <IconButton icon={ZoomOutAreaIcon} label="Zoom out" disabled={zoom <= 0.25} onClick={() => { setZoom(Math.max(0.25, zoom / 1.25)); setPan({ x: 0, y: 0 }); }} />
            <Button size="sm" onClick={() => { setActual(!actual); setZoom(1); setPan({ x: 0, y: 0 }); }}>{actual ? "Fit to window" : "Actual size"}</Button>
            <IconButton icon={ZoomInAreaIcon} label="Zoom in" disabled={zoom >= 8} onClick={() => setZoom(Math.min(8, zoom * 1.25))} />
            <IconButton icon={RotateRight01Icon} label="Rotate clockwise" onClick={() => { setRotation((rotation + 90) % 360); setPan({ x: 0, y: 0 }); }} />
            <IconButton icon={Copy01Icon} label="Copy image" disabled={!src || !!error || !dimensions.w} onClick={copy} />
          </>
        ) : (
          <label>Playback speed <select defaultValue="1" onChange={(e) => { if (player.current) player.current.playbackRate = Number(e.target.value); }}>
            {[0.5, 0.75, 1, 1.25, 1.5, 2].map((rate) => <option key={rate} value={rate}>{rate}×</option>)}
          </select></label>
        )}
        {message && <span role="status" className="gallery-copy-status">{message}</span>}
      </footer>
    </>
  );
}
