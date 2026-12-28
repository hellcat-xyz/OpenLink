import { memo, useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type KeyboardEvent } from "react";
import { ContextMenu } from "radix-ui";
import { Download01Icon, Folder01Icon, Image01Icon, PlayIcon, Tick02Icon } from "@hugeicons/core-free-icons";
import type { Album, Media } from "../../lib/bindings";
import { dayGroup } from "../../lib/format";
import { Icon } from "../../components/primitives";
import type { Thumbnails } from "./thumbnails";

const calendarDate = new Intl.DateTimeFormat(undefined, { dateStyle: "medium" });

function dateHeading(timestamp: number) {
  if (!timestamp) return "Unknown date";
  const relative = dayGroup(timestamp);
  return relative === "Earlier" ? calendarDate.format(timestamp) : relative;
}

export type Tile = { media: Media; album?: never } | { album: Album; media?: never };
type Row = { day: string; top: number; tiles?: never } | { tiles: Tile[]; top: number; day?: never };

function tileId(tile: Tile) {
  return tile.media ? tile.media.id : tile.album.id;
}

const Thumbnail = memo(function Thumbnail({ id, cache, folder, video }: { id: string; cache: Thumbnails; folder?: boolean; video?: boolean }) {
  const [url, setUrl] = useState<string | null>(null);
  useEffect(() => {
    const task = new AbortController();
    void cache.load(id, task.signal).then((image) => {
      if (!task.signal.aborted) setUrl(image);
    });
    return () => task.abort();
  }, [cache, id]);
  return (
    <span className="gallery-thumb">
      {url ? <img src={url} alt="" draggable={false} /> : <Icon icon={folder ? Folder01Icon : video ? PlayIcon : Image01Icon} size={24} />}
    </span>
  );
});

interface GridProps {
  tiles: Tile[];
  pending: boolean;
  next: boolean;
  size: number;
  grouped: boolean;
  cache: Thumbnails;
  selected: ReadonlySet<string>;
  onMore: () => void;
  onOpen: (tile: Tile) => void;
  onToggle: (id: string, range?: boolean) => void;
  onDownload: (tile: Tile) => void;
}

export function GalleryGrid({ tiles, pending, next, size, grouped, cache, selected, onMore, onOpen, onToggle, onDownload }: GridProps) {
  const scroller = useRef<HTMLDivElement>(null);
  const [viewport, setViewport] = useState({ width: 600, height: 520, scroll: 0 });
  const [focus, setFocus] = useState<string | null>(null);
  const target = useRef<string | null>(null);
  const columns = Math.max(1, Math.floor((viewport.width + 10) / (size + 10)));
  const rowHeight = Math.floor((viewport.width - 10 * (columns - 1)) / columns) + 41;
  const layout = useMemo(() => {
    const rows: Row[] = [];
    const positions = new Map<string, number>();
    let top = 0;
    let row: Tile[] = [];
    let previousDay: string | null = null;
    const finish = () => {
      if (row.length === 0) return;
      rows.push({ top, tiles: row });
      for (const tile of row) positions.set(tileId(tile), top);
      top += rowHeight;
      row = [];
    };
    for (const tile of tiles) {
      const day = grouped && tile.media ? dateHeading(tile.media.added) : null;
      if (day !== null && day !== previousDay) {
        finish();
        rows.push({ top, day });
        top += 32;
        previousDay = day;
      }
      row.push(tile);
      if (row.length === columns) finish();
    }
    finish();
    return { rows, top, positions };
  }, [columns, grouped, rowHeight, tiles]);

  useLayoutEffect(() => {
    const element = scroller.current;
    if (!element) return;
    const resize = new ResizeObserver(() => {
      setViewport({ width: element.clientWidth, height: element.clientHeight, scroll: element.scrollTop });
    });
    resize.observe(element);
    return () => resize.disconnect();
  }, []);

  useEffect(() => {
    if (next && !pending && viewport.scroll + viewport.height + rowHeight * 3 >= layout.top) onMore();
  }, [layout.top, next, onMore, pending, rowHeight, viewport.height, viewport.scroll]);

  useLayoutEffect(() => {
    if (target.current === null) return;
    const el = scroller.current?.querySelector<HTMLButtonElement>(`[data-media-id="${target.current}"]`);
    if (el) {
      el.focus({ preventScroll: true });
      target.current = null;
    }
  });

  function keyDown(event: KeyboardEvent<HTMLButtonElement>, tile: Tile) {
    const id = tileId(tile);
    if (event.key === " " && tile.media) {
      event.preventDefault();
      onToggle(id, event.shiftKey);
      return;
    }
    const index = tiles.findIndex((entry) => tileId(entry) === id);
    const steps: Record<string, number> = { ArrowRight: 1, ArrowLeft: -1, ArrowDown: columns, ArrowUp: -columns };
    const step = steps[event.key];
    if (step === undefined && event.key !== "Home" && event.key !== "End") return;
    event.preventDefault();
    const nextIndex = event.key === "Home" ? 0 : event.key === "End" ? tiles.length - 1 : index + (step ?? 0);
    const nextTile = tiles[nextIndex];
    if (!nextTile) return;
    const nextId = tileId(nextTile);
    const scroll = scroller.current;
    const top = layout.positions.get(nextId);
    if (!scroll || top === undefined) return;
    if (top < scroll.scrollTop) scroll.scrollTop = top;
    if (top + rowHeight > scroll.scrollTop + scroll.clientHeight) scroll.scrollTop = top + rowHeight - scroll.clientHeight;
    target.current = nextId;
    setFocus(nextId);
    setViewport((value) => ({ ...value, scroll: scroll.scrollTop }));
    if (event.shiftKey && nextTile.media) onToggle(nextId, true);
  }

  const low = viewport.scroll - rowHeight;
  const high = viewport.scroll + viewport.height + rowHeight;
  let begin = 0;
  let end = layout.rows.length;
  while (begin < end) {
    const middle = Math.floor((begin + end) / 2);
    const row = layout.rows[middle];
    if (row && row.top + rowHeight < low) begin = middle + 1;
    else end = middle;
  }
  const visible: Row[] = [];
  for (let i = begin; i < layout.rows.length; i++) {
    const row = layout.rows[i];
    if (!row || row.top >= high) break;
    visible.push(row);
  }
  const tabStop = visible.some((row) => row.tiles?.some((tile) => tileId(tile) === focus))
    ? focus : visible.find((row) => row.tiles)?.tiles?.map(tileId)[0];

  return (
    <div className="gallery-scroll" ref={scroller} onScroll={(event) => {
      const scroll = event.currentTarget.scrollTop;
      setViewport((value) => ({ ...value, scroll }));
    }} aria-label="Gallery items" aria-busy={pending}>
      <div className="gallery-rows" style={{ height: layout.top, "--gallery-columns": columns } as CSSProperties}>
        {visible.map((row) => row.tiles ? (
          <div className="gallery-row" key={row.tiles[0] && tileId(row.tiles[0])} style={{ top: row.top }}>
            {row.tiles.map((tile) => {
              const id = tileId(tile);
              const name = tile.media ? tile.media.name : tile.album.name;
              const checked = selected.has(id);
              return (
                <ContextMenu.Root key={id}>
                  <ContextMenu.Trigger asChild>
                    <button type="button" className="gallery-tile" data-media-id={id}
                      data-selected={checked || undefined} aria-label={checked ? `${name}, selected` : name}
                      tabIndex={tabStop === id ? 0 : -1}
                      onFocus={() => setFocus(id)}
                      onKeyDown={(e) => keyDown(e, tile)}
                      onClick={(e) => {
                        if (tile.media && (e.ctrlKey || e.metaKey || e.shiftKey)) onToggle(id, e.shiftKey);
                        else onOpen(tile);
                      }}>
                      <Thumbnail key={tile.media ? tile.media.id : tile.album.cover} id={tile.media ? tile.media.id : tile.album.cover}
                        cache={cache} folder={!!tile.album} video={tile.media?.video} />
                      {checked && <span className="gallery-tile-mark"><Icon icon={Tick02Icon} size={13} /></span>}
                      {tile.media?.video && <span className="gallery-video-mark"><Icon icon={PlayIcon} size={13} /></span>}
                      <span className="gallery-tile-name" title={name}>{name}</span>
                      {tile.album && <span className="gallery-tile-count">{tile.album.count.toLocaleString()} items</span>}
                    </button>
                  </ContextMenu.Trigger>
                  <ContextMenu.Portal>
                    <ContextMenu.Content className="menu" collisionPadding={8}>
                      <ContextMenu.Item className="menu-item" onSelect={() => onOpen(tile)}>Open</ContextMenu.Item>
                      {tile.media && <ContextMenu.Item className="menu-item" onSelect={() => onToggle(id)}>{checked ? "Deselect" : "Select"}</ContextMenu.Item>}
                      <ContextMenu.Item className="menu-item" onSelect={() => onDownload(tile)}>
                        <Icon icon={Download01Icon} /> {tile.album ? "Download album" : "Download original"}
                      </ContextMenu.Item>
                    </ContextMenu.Content>
                  </ContextMenu.Portal>
                </ContextMenu.Root>
              );
            })}
          </div>
        ) : <h2 className="gallery-day" key={row.top} style={{ top: row.top }}>{row.day}</h2>)}
      </div>
      {pending && (
        <div className="gallery-skeletons" style={{ "--gallery-columns": columns } as CSSProperties} aria-label="Loading media">
          {Array.from({ length: columns * (tiles.length ? 1 : 2) }, (_, i) => <div key={i} className="gallery-thumb" />)}
        </div>
      )}
    </div>
  );
}
