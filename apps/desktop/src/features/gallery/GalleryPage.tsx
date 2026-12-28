import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowLeft01Icon, Download01Icon, Folder01Icon, Image01Icon, ReloadIcon, Search01Icon,
} from "@hugeicons/core-free-icons";
import { EmptyState } from "../../components/controls";
import { Button, Icon, IconButton } from "../../components/primitives";
import { commands, type Album, type GalleryOffer } from "../../lib/bindings";
import { deviceFeatures, useFeatures } from "../../lib/features";
import { formatBytes, transferStatus, useFiles } from "../../lib/files";
import { DeviceSwitcher, useSelectedDevice } from "../shared/DeviceSwitcher";
import { PageHeader } from "../shell/AppShell";
import { GalleryGrid, type Tile } from "./GalleryGrid";
import { GalleryViewer } from "./GalleryViewer";
import { Thumbnails } from "./thumbnails";
import "./gallery.css";

const views = [
  ["all", "All media"], ["photos", "Photos"], ["videos", "Videos"], ["albums", "Albums & folders"], ["recent", "Recently added"],
] as const;
type View = typeof views[number][0];
type Collection = { view: View; album: Album | null; search: string; sort: string };
type Download = { ids: string[]; album: Album | null; offset: number };
const COLLECTION_WINDOW = 768;

export function GalleryPage() {
  const device = useSelectedDevice();
  const feature = useFeatures((state) => deviceFeatures(state.view, device?.id));
  const [retry, setRetry] = useState(0);
  const [visible, setVisible] = useState(!document.hidden);
  useEffect(() => {
    const update = () => setVisible(!document.hidden);
    document.addEventListener("visibilitychange", update);
    return () => document.removeEventListener("visibilitychange", update);
  }, []);
  const usable = device?.connection === "connected" && feature?.connected;
  const enabled = usable && feature.supports_gallery && feature.effective.gallery;
  const empty = !usable ? {
    title: "Connect your phone",
    description: "Gallery is available when an Android phone is connected.",
  } : !feature.supports_gallery ? {
    title: "Gallery unavailable",
    description: "Update OpenLink on your phone to use Gallery.",
  } : {
    title: "Gallery access is off",
    description: "Open Gallery access in OpenLink on your phone and choose which media Android can share.",
  };
  return (
    <section className="page gallery-page">
      <PageHeader title="Gallery" actions={<DeviceSwitcher device={device} />} />
      <div className="gallery-content">
        {visible && enabled && device ? (
          <GalleryConnection key={`${device.id}/${feature.gallery_epoch}/${retry}`} device={device.id} peer={device.display_name}
            revision={feature.gallery_revision}
            canDownload={feature.effective.files_from_peer} onReconnect={() => setRetry((value) => value + 1)} />
        ) : <EmptyState icon={Image01Icon} {...empty} />}
      </div>
    </section>
  );
}

// Serializes mount and teardown across page switches and WebView development remounts.
let leaseLifecycle: Promise<unknown> = Promise.resolve();

function GalleryConnection({ device, peer, canDownload, onReconnect, revision }: {
  device: string; peer: string; canDownload: boolean; onReconnect: () => void; revision: number;
}) {
  const [viewer, setViewer] = useState<number>();
  const [error, setError] = useState("");
  useEffect(() => {
    let gone = false;
    const start = leaseLifecycle.catch(() => {}).then(() => gone ? undefined : commands.galleryStart(device));
    leaseLifecycle = start;
    void start.then((id) => { if (!gone && id !== undefined) setViewer(id); },
      (reason: unknown) => { if (!gone) setError(String(reason)); });
    return () => {
      gone = true;
      leaseLifecycle = start.then((id) => id === undefined ? undefined : commands.galleryStop(id), () => {});
    };
  }, [device]);
  if (viewer === undefined) {
    return <EmptyState icon={Image01Icon} title={error ? "Could not open Gallery" : "Opening Gallery…"}
      description={error || "Connecting to the phone’s media library."}
      actions={error && <Button icon={ReloadIcon} onClick={onReconnect}>Retry</Button>} />;
  }
  return <GalleryBrowser viewer={viewer} peer={peer} canDownload={canDownload} onReconnect={onReconnect} revision={revision} />;
}

function GalleryBrowser({ viewer, peer, canDownload, onReconnect, revision }: {
  viewer: number; peer: string; canDownload: boolean; onReconnect: () => void; revision: number;
}) {
  const [view, setView] = useState<View>("all");
  const [album, setAlbum] = useState<Album | null>(null);
  const [search, setSearch] = useState("");
  const [settledSearch, setSettledSearch] = useState("");
  const [sort, setSort] = useState("date");
  const [size, setSize] = useState(144);
  const [clear, setClear] = useState(0);
  const [scope, setScope] = useState("");
  const [download, setDownload] = useState<Download | null>(null);
  const cache = useMemo(() => new Thumbnails((id) => commands.galleryThumbnail(viewer, id)), [viewer, clear, revision]);
  useEffect(() => {
    const timer = window.setTimeout(() => setSettledSearch(search), 180);
    return () => window.clearTimeout(timer);
  }, [search]);
  useEffect(() => () => cache.clear(), [cache]);

  function changeView(nextView: View) {
    setAlbum(null);
    setSearch("");
    setSettledSearch("");
    setView(nextView);
  }

  return (
    <>
      <div className="gallery-toolbar">
        <div className="gallery-tabs" role="group" aria-label="Gallery views">
          {views.map(([value, label]) => (
            <Button variant={view === value ? "secondary" : "ghost"} size="sm" key={value}
              aria-pressed={view === value} onClick={() => changeView(value)}>{label}</Button>
          ))}
        </div>
        <div className="gallery-tools">
          <label className="gallery-search">
            <Icon icon={Search01Icon} />
            <input value={search} maxLength={128} placeholder={view === "albums" && !album ? "Search albums" : "Search media"}
              aria-label="Search by filename or album" onChange={(e) => setSearch(e.target.value)} />
          </label>
          {(view !== "albums" || album) && (
            <select value={sort} onChange={(e) => setSort(e.target.value)} aria-label="Sort gallery">
              <option value="date">Newest</option>
              <option value="name">Name</option>
              <option value="size">Size</option>
              <option value="type">Media type</option>
            </select>
          )}
          <select value={size} onChange={(e) => setSize(Number(e.target.value))} aria-label="Thumbnail size">
            <option value={112}>Small</option><option value={144}>Medium</option><option value={200}>Large</option>
          </select>
          <IconButton icon={ReloadIcon} label="Clear thumbnail cache" size="sm" onClick={() => setClear((n) => n + 1)} />
        </div>
      </div>
      {(album || scope && scope !== "full") && (
        <div className="gallery-subbar">
          {album && <Button icon={ArrowLeft01Icon} size="sm" variant="ghost" onClick={() => changeView("albums")}>Albums</Button>}
          {album && <strong title={album.name}>{album.name}</strong>}
          {album && <Button icon={Download01Icon} size="sm" disabled={!!download} onClick={() => setDownload({ album, ids: [], offset: 0 })}>Download album</Button>}
          {scope && scope !== "full" && <span className="gallery-scope">
            {scope === "selected" ? "Selected media" : scope === "photos" ? "Photos only" : "Videos only"}
          </span>}
        </div>
      )}
      <WindowedCollection key={JSON.stringify([view, album?.id, settledSearch, sort, clear, revision])} viewer={viewer}
        filter={{ view, album, search: settledSearch, sort }} size={size} cache={cache}
        onScope={setScope} onReconnect={onReconnect} onAlbum={(folder) => {
          setAlbum(folder);
          setSearch("");
          setSettledSearch("");
        }} downloadBusy={!!download} onDownload={(request) => setDownload(request)} />
      {download && <GalleryDownload key={JSON.stringify(download)} viewer={viewer} request={download} peer={peer}
        enabled={canDownload} onClose={() => setDownload(null)} onNext={(request) => setDownload(request)} />}
    </>
  );
}

interface CollectionProps {
  viewer: number;
  filter: Collection;
  size: number;
  cache: Thumbnails;
  onScope: (scope: string) => void;
  onReconnect: () => void;
  onAlbum: (album: Album) => void;
  downloadBusy: boolean;
  onDownload: (request: Download) => void;
}

function WindowedCollection(props: CollectionProps) {
  const [first, setFirst] = useState(0);
  return <GalleryCollection key={first} {...props} first={first} onWindow={setFirst} />;
}

function GalleryCollection({ viewer, filter, size, cache, onScope, onReconnect, onAlbum, downloadBusy, onDownload, first, onWindow }:
  CollectionProps & { first: number; onWindow: (first: number) => void }) {
  const { view, album, search, sort } = filter;
  const [tiles, setTiles] = useState<Tile[]>([]);
  const [pending, setPending] = useState(true);
  const [next, setNext] = useState<number | null>(first);
  const [error, setError] = useState("");
  const [selection, setSelection] = useState<Set<string>>(new Set());
  const [open, setOpen] = useState<number | null>(null);
  const lastSelection = useRef<string | null>(null);
  const inflight = useRef(false);
  const mounted = useRef(false);
  const ids = useRef(new Set<string>());
  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);

  const load = useCallback((offset: number) => {
    if (inflight.current) return;
    inflight.current = true;
    setPending(true);
    void commands.galleryList(viewer, { view: album ? "all" : view, album: album?.id ?? null, search, sort, offset }).then((page) => {
      if (!mounted.current) return;
      const batch: Tile[] = [];
      for (const item of page.items) {
        if (!ids.current.has(item.id)) batch.push({ media: item });
        ids.current.add(item.id);
      }
      for (const folder of page.albums) {
        if (!ids.current.has(folder.id)) batch.push({ album: folder });
        ids.current.add(folder.id);
      }
      setTiles((value) => value.concat(batch));
      setNext(page.next);
      onScope(page.scope);
    }, (reason: unknown) => {
      if (mounted.current) { setError(String(reason)); setNext(null); }
    }).finally(() => {
      inflight.current = false;
      if (mounted.current) setPending(false);
    });
  }, [album, onScope, search, sort, view, viewer]);

  const nextInWindow = next !== null && next < first + COLLECTION_WINDOW ? next : null;
  useEffect(() => { load(first); }, [first, load]);
  const more = useCallback(() => { if (nextInWindow !== null) load(nextInWindow); }, [load, nextInWindow]);

  function toggle(id: string, range = false) {
    const anchor = lastSelection.current;
    lastSelection.current = id;
    setSelection((previous) => {
      const changed = new Set(previous);
      const start = range && anchor ? tiles.findIndex((tile) => tile.media?.id === anchor) : -1;
      const end = range ? tiles.findIndex((tile) => tile.media?.id === id) : -1;
      if (start >= 0 && end >= 0) {
        for (const tile of tiles.slice(Math.min(start, end), Math.max(start, end) + 1)) {
          if (tile.media) changed.add(tile.media.id);
        }
      } else if (changed.has(id)) changed.delete(id);
      else changed.add(id);
      return changed;
    });
  }

  const tile = open === null ? undefined : tiles[open];
  const item = tile?.media;
  const previousPhoto = open !== null && item && !item.video ? tiles.findLastIndex((entry, i) => i < open && entry.media && !entry.media.video) : -1;
  const nextPhoto = open !== null && item && !item.video ? tiles.findIndex((entry, i) => i > open && entry.media && !entry.media.video) : -1;
  const wantNext = useRef(false);
  useEffect(() => {
    if (!wantNext.current || pending) return;
    if (nextPhoto >= 0) {
      wantNext.current = false;
      setOpen(nextPhoto);
    } else if (nextInWindow !== null) load(nextInWindow);
    else wantNext.current = false;
  }, [load, nextInWindow, nextPhoto, pending]);

  const request = (entry: Tile) => {
    if (downloadBusy) return;
    onDownload(entry.album ? { album: entry.album, ids: [], offset: 0 } : { album: null, ids: [entry.media.id], offset: 0 });
  };
  if (error) return <EmptyState icon={Image01Icon} title="Gallery connection stopped" description={error}
    actions={<Button icon={ReloadIcon} onClick={onReconnect}>Reconnect</Button>} />;
  if (!pending && tiles.length === 0) return <EmptyState icon={album ? Folder01Icon : Image01Icon}
    title={search ? "No matching media" : "No media to show"}
    description={search ? "Try a different filename or album name." : "Media Android makes available will appear here."} />;
  return (
    <>
      {selection.size > 0 && <div className="gallery-selection">
        <span role="status">{selection.size.toLocaleString()} selected</span>
        <Button size="sm" icon={Download01Icon} disabled={downloadBusy}
          onClick={() => onDownload({ album: null, ids: [...selection], offset: 0 })}>Download</Button>
        <Button size="sm" variant="ghost" onClick={() => setSelection(new Set())}>Clear selection</Button>
      </div>}
      <GalleryGrid tiles={tiles} pending={pending} next={nextInWindow !== null} onMore={more} size={size}
        grouped={sort === "date" && (view !== "albums" || !!album)} cache={cache} selected={selection}
        onOpen={(entry) => { if (entry.album) onAlbum(entry.album); else setOpen(tiles.indexOf(entry)); }}
        onToggle={toggle} onDownload={request} />
      {(first > 0 || (next !== null && nextInWindow === null)) && (
        <div className="gallery-page-nav">
          <Button size="sm" disabled={first === 0} onClick={() => onWindow(first - COLLECTION_WINDOW)}>Previous page</Button>
          <span>{(first + 1).toLocaleString()}–{(first + tiles.length).toLocaleString()}</span>
          <Button size="sm" disabled={next === null || nextInWindow !== null}
            onClick={() => onWindow(first + COLLECTION_WINDOW)}>Next page</Button>
        </div>
      )}
      {item && (
        <GalleryViewer viewer={viewer} item={item}
          previous={previousPhoto < 0 ? undefined : () => setOpen(previousPhoto)}
          next={nextPhoto >= 0 ? () => setOpen(nextPhoto) : item.video || nextInWindow === null ? undefined : () => {
            wantNext.current = true;
            load(nextInWindow);
          }}
          onClose={() => { wantNext.current = false; setOpen(null); }}
          onDownload={() => { if (tile && !downloadBusy) { setOpen(null); request(tile); } }} />
      )}
    </>
  );
}

function GalleryDownload({ viewer, request, peer, enabled, onClose, onNext }: {
  viewer: number; request: Download; peer: string; enabled: boolean;
  onClose: () => void; onNext: (request: Download) => void;
}) {
  const [offer, setOffer] = useState<{ id: string; next: number | null }>();
  const [error, setError] = useState("");
  const pendingOffer = useRef<Promise<GalleryOffer> | null>(null);
  const transfer = useFiles((state) => state.view?.transfers.find((entry) => entry.id === offer?.id));
  useEffect(() => {
    if (!enabled) return;
    let gone = false;
    const { ids, album, offset } = request;
    const response = pendingOffer.current ??= commands.galleryDownload(
      viewer, ids.slice(offset, offset + 64), album?.id ?? null, album ? offset : 0,
    );
    void response.then((result) => {
      if (!gone) setOffer({ id: result.transfer, next: album ? result.next ?? null : ids.length > offset + 64 ? offset + 64 : null });
    }, (reason: unknown) => { if (!gone) setError(String(reason)); });
    return () => { gone = true; };
  }, [enabled, request, viewer]);
  useEffect(() => {
    if (!offer || transfer) return;
    const timer = window.setTimeout(() => setError("The file offer did not arrive. Try the download again."), 10000);
    return () => window.clearTimeout(timer);
  }, [offer, transfer]);

  function run(result: Promise<unknown>) {
    void result.catch((reason: unknown) => setError(String(reason)));
  }

  const status = transfer?.status;
  return (
    <div className="gallery-transfer" aria-label="Gallery download">
      <div><strong>{request.album?.name ?? "Gallery download"}</strong>
        <span role="status">{error || (!enabled ? "Enable file sending on the phone and receiving on this PC." : transfer ? transferStatus(transfer, peer) : "Preparing file offer…")}</span>
      </div>
      {status === "awaiting_decision" && transfer && <>
        <Button size="sm" variant="primary" onClick={() => run(commands.respondFileOffer(transfer.id, true))}>Accept</Button>
        <Button size="sm" variant="ghost" onClick={() => run(commands.respondFileOffer(transfer.id, false))}>Decline</Button>
      </>}
      {(status === "connecting" || status === "running") && transfer && <>
        <progress max={transfer.total || 1} value={transfer.bytes} aria-label="Download progress" />
        <span className="tabular">{formatBytes(transfer.bytes)} / {formatBytes(transfer.total)}</span>
        <Button size="sm" variant="ghost" onClick={() => run(commands.cancelFileTransfer(transfer.id))}>Cancel</Button>
      </>}
      {status === "completed" && <>
        {offer?.next != null && <Button size="sm" variant="primary"
          onClick={() => onNext({ ...request, offset: offer.next! })}>Download next batch</Button>}
        <Button size="sm" onClick={() => run(commands.openDownloadFolder())}>Open download folder</Button>
      </>}
      {(error || !enabled || status === "completed" || status === "rejected" || status === "stopped") &&
        <Button size="sm" variant="ghost" onClick={onClose}>Dismiss</Button>}
    </div>
  );
}
