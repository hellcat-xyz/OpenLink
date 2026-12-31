import { useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { ContextMenu } from "radix-ui";
import {
  ArrowLeft01Icon, ArrowRight01Icon, ArrowUp02Icon, ArrowDown02Icon, Folder01Icon,
  ReloadIcon, Download01Icon, FileUploadIcon, Search01Icon, Cancel01Icon,
  Copy01Icon, Delete02Icon, InformationCircleIcon, FolderAddIcon, GridViewIcon, ListViewIcon,
} from "@hugeicons/core-free-icons";
import { Button, Icon, IconButton } from "../../components/primitives";
import { Dialog, useToast } from "../../components/overlays";
import { EmptyState } from "../../components/controls";
import { commands, type FolderProgress_Serialize as FolderProgress, type Operation, type Selection } from "../../lib/bindings";
import { TransferSummary, useBatch } from "./FolderProgress";
import { files, formatBytes, useFiles } from "../../lib/files";
import { fileTypeIcon } from "./FilesPage";
import { Inspector } from "./Inspector";
import "./explorer.css";

export type Item = Awaited<ReturnType<typeof commands.explorerPage>>["items"][number];
type Props = { device: string; connected: boolean; supported: boolean };
type Path = Item[];
type Intent = "rename" | "mkdir" | "delete" | "paste" | Selection;
const collator = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });
const date = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });
const displayType = (item: Item) => item.folder ? "Folder" : item.name.split(".").length > 1 ? item.name.split(".").at(-1)!.toUpperCase() : item.mime;
let lifecycle: Promise<unknown> = Promise.resolve();

export default function Explorer({ device, connected, supported }: Props) {
  const [viewer, setViewer] = useState<number>();
  const [retry, setRetry] = useState(0);
  const [error, setError] = useState("");
  const [visible, setVisible] = useState(!document.hidden);
  const [check, setCheck] = useState(0);
  const reconnect = () => { setViewer(undefined); setError(""); setRetry(n => n + 1); };
  useEffect(() => {
    const change = () => { setViewer(undefined); setVisible(!document.hidden); };
    document.addEventListener("visibilitychange", change);
    return () => document.removeEventListener("visibilitychange", change);
  }, []);
  useEffect(() => {
    if (!visible || !connected || !supported) return;
    let gone = false;
    const start = lifecycle.catch(() => {}).then(() => gone ? undefined : commands.explorerStart(device));
    lifecycle = start;
    void start.then(id => { if (!gone) setViewer(id); }, (reason: unknown) => { if (!gone) setError(String(reason)); });
    return () => {
      gone = true;
      lifecycle = start.then(id => id === undefined ? undefined : commands.explorerStop(id), () => {});
    };
  }, [device, retry, visible, connected, supported]);
  const progress = useBatch(visible && connected && supported ? device : undefined, check);
  if (!connected || !supported) return <div className="page-center"><EmptyState icon={Folder01Icon}
    title={connected ? "Browsing unavailable" : "Connect your phone"}
    description={connected ? "Update OpenLink on the phone to browse shared folders." : "Your shared folders will appear when the phone reconnects."} /></div>;
  return <section className="explorer" aria-label="Browse shared folders">
    {visible && viewer !== undefined ?
      <Browser key={viewer} viewer={viewer} reconnect={reconnect} progress={progress} started={() => setCheck(n => n + 1)} /> :
      <div className="page-center"><EmptyState icon={Folder01Icon} title={error ? "Could not open folders" : "Connecting…"}
        description={error || "Waiting for your phone."} actions={error && <Button onClick={reconnect}>Retry</Button>} /></div>}
    {progress && <TransferSummary progress={progress} />}
  </section>;
}

function Browser({ viewer, progress, reconnect, started }: {
  viewer: number; progress: FolderProgress | null; reconnect: () => void; started: () => void;
}) {
  const mounted = useRef(true);
  useEffect(() => { mounted.current = true; return () => { mounted.current = false; }; }, []);
  const [history, setHistory] = useState<Path[]>([[]]);
  const [index, setIndex] = useState(0);
  const path = history[index]!;
  const folder = path.at(-1);
  const [revision, setRevision] = useState(0);
  const [rows, setRows] = useState<Item[]>([]);
  const parents = useRef(new Map<string, Path>());
  const [selected, setSelected] = useState(new Set<string>());
  const [clip, setClip] = useState<{ items: Item[]; cut: boolean }>();
  const [details, setDetails] = useState<Item>();
  const [intent, setIntent] = useState<Intent>();
  const [name, setName] = useState("");
  const [keep, setKeep] = useState(true);
  const [grid, setGrid] = useState(false);
  const [sort, setSort] = useState("name");
  const [desc, setDesc] = useState(false);
  const [first, setFirst] = useState(true);
  const [search, setSearch] = useState("");
  const [recursive, setRecursive] = useState(false);
  const [busy, setBusy] = useState(false);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState("");
  const [limited, setLimited] = useState(false);
  const [size, setSize] = useState([600, 400]);
  const [scroll, setScroll] = useState(0);
  const [cursor, setCursor] = useState(0);
  const anchor = useRef(0);
  const crumbs = useRef<HTMLElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const stop = useRef<AbortController | null>(null);
  const toast = useToast();
  const dropped = useFiles(s => s.dropped);
  const dragging = useFiles(s => s.dragging);
  const transferring = !!progress && !progress.result;
  const locked = busy || transferring;
  const writable = !error && !!folder?.actions.includes("create");
  const deep = recursive && !!search.trim() && !!folder;
  const columns = grid ? Math.max(1, Math.floor(size[0]! / 140)) : 1;
  const height = grid ? 102 : 37;
  const start = Math.max(0, Math.floor(scroll / height) - 3) * columns;
  const refresh = () => setRevision(n => n + 1);
  function navigate(next: Path) {
    if (locked) return;
    if (next.length > 32) { toast({ title: "Folder depth limit reached", tone: "neutral" }); return; }
    const stack = [...history.slice(0, index + 1), next].slice(-64);
    setHistory(stack); setIndex(stack.length - 1); setSearch(""); setRecursive(false);
  }
  function travel(delta: number) {
    if (locked || !history[index + delta]) return;
    setSearch(""); setRecursive(false); setIndex(index + delta);
  }
  useLayoutEffect(() => {
    const nav = crumbs.current;
    if (nav) nav.scrollLeft = nav.scrollWidth;
  }, [path, size[0]]);
  useEffect(() => {
    const node = list.current!;
    const observer = new ResizeObserver(([entry]) => {
      if (entry) setSize([entry.contentRect.width, entry.contentRect.height]);
    });
    observer.observe(node);
    return () => observer.disconnect();
  }, []);
  useEffect(() => {
    if (transferring) return;
    const controller = new AbortController();
    stop.current = controller;
    const signal = controller.signal;
    setLoading(true); setError(""); setRows([]); setLimited(false); setDetails(undefined); setSelected(new Set());
    async function load() {
      parents.current.clear();
      const stack = [{ parent: folder, depth: 0, trail: path }];
      const seen = new Set<string>();
      const found: Item[] = [];
      const deadline = performance.now() + 15000;
      let dirs = 0;
      while (stack.length) {
        const { parent, depth, trail } = stack.pop()!;
        let offset = 0;
        dirs++;
        do {
          signal.throwIfAborted();
          const page = await commands.explorerPage(viewer, parent ? { op: "list", id: parent.id, offset } : { op: "roots" });
          signal.throwIfAborted();
          for (const item of page.items) {
            if (seen.has(item.id)) continue;
            seen.add(item.id); found.push(item);
            if (deep) parents.current.set(item.id, trail);
            if (deep && item.folder) {
              if (depth < 6 && dirs + stack.length < 64) stack.push({ parent: item, depth: depth + 1, trail: [...trail, item] });
              else setLimited(true);
            }
          }
          if (found.length === page.items.length || found.length % 768 < 96 || deep) setRows(found.slice());
          offset = page.next ?? 0;
          if (found.length >= (deep ? 4096 : 16384) || (deep && performance.now() > deadline)) {
            setLimited(true); setRows(found); return;
          }
        } while (offset);
      }
      setRows(found);
    }
    void load().catch((e: unknown) => {
      if (!signal.aborted) { setError(String(e)); setRows([]); }
    }).finally(() => { if (!signal.aborted) setLoading(false); });
    return () => controller.abort();
  }, [viewer, path, folder, revision, deep, transferring]);

  const items = useMemo(() => {
    const query = search.trim().toLowerCase();
    return rows.filter(e => e.name.toLowerCase().includes(query)).sort((a, b) => {
      if (first && a.folder !== b.folder) return a.folder ? -1 : 1;
      const order = sort === "size" ? (a.size ?? -1) - (b.size ?? -1) :
        sort === "modified" ? (a.modified ?? -1) - (b.modified ?? -1) :
        sort === "type" ? collator.compare(displayType(a), displayType(b)) : 0;
      return (desc ? -1 : 1) * (order || collator.compare(a.name, b.name));
    });
  }, [rows, search, sort, first, desc]);
  useEffect(() => {
    setCursor(0); anchor.current = 0; setScroll(0); list.current?.scrollTo(0, 0);
    setSelected(new Set());
  }, [folder, search, sort, desc, grid, first, revision]);
  const picked = useMemo(() => items.filter(e => selected.has(e.id)), [items, selected]);
  const only = picked.length === 1 ? picked[0] : undefined;
  const can = (action: string) => !locked && !loading && !!picked.length && picked.every(e => e.actions.includes(action));
  const download = !locked && !loading && !!picked.length && picked.every(e => e.folder || e.actions.includes("download"));
  function select(i: number, add = false, range = false) {
    const item = items[i];
    if (!item) return;
    const next = new Set(add ? selected : []);
    if (range) {
      for (let j = Math.min(i, anchor.current); j <= Math.max(i, anchor.current); j++) next.add(items[j]!.id);
    } else {
      if (next.has(item.id)) next.delete(item.id); else next.add(item.id);
      anchor.current = i;
    }
    setSelected(next); setCursor(i);
  }
  function open(item: Item) {
    if (locked) return;
    if (item.folder) navigate([...(parents.current.get(item.id) ?? path), item]); else setDetails(item);
  }
  function ask(action: Intent) {
    if (locked || loading) return;
    setName(action === "rename" ? only?.name ?? "" : "");
    setKeep(typeof action !== "string" || (action === "paste" && !clip?.cut));
    setIntent(action);
  }
  function close() {
    if (typeof intent === "object" && intent.kind === "drop") {
      void commands.discardDroppedFiles(intent.id); files.set({ dropped: null });
    }
    setIntent(undefined);
  }
  useEffect(() => {
    if (dropped && !locked && !loading) { setKeep(true); setIntent({ kind: "drop", to: folder?.id ?? "", id: dropped.id }); }
  }, [dropped, folder, locked, loading]);
  async function commit() {
    if (!intent || locked) return;
    setBusy(true);
    setIntent(undefined);
    try {
      if (typeof intent === "object") {
        if (intent.kind === "drop") files.set({ dropped: null });
        if (await commands.explorerTransfer(viewer, intent, keep)) {
          started();
          const latest = await commands.explorerProgress();
          if (latest?.result) refresh();
        }
        return;
      }
      const operations: Operation[] = [];
      if (intent === "mkdir" && folder) operations.push({ op: "mkdir", name, id: folder.id, keep });
      if (intent === "rename" && only) operations.push({ op: "rename", name, id: only.id, keep });
      if (intent === "delete") for (const { id } of picked) operations.push({ op: "delete", id });
      if (intent === "paste" && clip && folder) {
        for (const { id } of clip.items) operations.push(clip.cut ? { op: "move", id, to: folder.id } : { op: "copy", id, to: folder.id, keep });
        setClip(undefined);
      }
      let skipped = 0;
      for (const op of operations) {
        if (!mounted.current) return;
        try { await commands.explorerPage(viewer, op); }
        catch (err) {
          if (String(err) === "Name already exists") skipped++; else throw err;
        }
      }
      if (skipped) toast({ title: skipped + " skipped because the name already exists", tone: "neutral" });
      refresh();
    } catch (reason) {
      toast({ title: "Check the destination before retrying", description: String(reason), tone: "danger" }); refresh();
    } finally { setBusy(false); }
  }

  const paste = !locked && !loading && writable && !!clip;
  function action(key: string) {
    if (key === "download" && download) ask({ kind: "download", ids: picked.map(e => e.id) });
    if (key === "rename" && only && can("rename")) ask("rename");
    if (key === "delete" && can("delete")) ask("delete");
    if (key === "copy" && can("copy")) setClip({ items: picked, cut: false });
    if (key === "cut" && can("move")) setClip({ items: picked, cut: true });
    if (key === "paste" && paste) ask("paste");
    if (key === "properties" && only) setDetails(only);
  }
  function keyboard(e: KeyboardEvent) {
    if (intent || locked || !(e.target instanceof HTMLElement) || e.target.closest("input,select,textarea,[role=menu]")) return;
    const key = e.key.toLowerCase();
    if (key === "f5") refresh();
    else if (e.altKey && key === "arrowleft") travel(-1);
    else if (e.altKey && key === "arrowright") travel(1);
    else if (e.ctrlKey && key === "a") setSelected(new Set(items.map(i => i.id)));
    else if (e.ctrlKey && key === "c") action("copy");
    else if (e.ctrlKey && key === "x") action("cut");
    else if (e.ctrlKey && key === "v") action("paste");
    else if (key === "delete") action("delete");
    else if (key === "f2") action("rename");
    else if (key === "escape") { setDetails(undefined); setSelected(new Set()); setClip(undefined); }
    else if (e.target !== list.current) return;
    else if (key === "enter" && items[cursor]) open(items[cursor]!);
    else if (key === " ") select(cursor, true);
    else {
      const delta = ({ arrowup: -columns, arrowdown: columns, arrowleft: -1, arrowright: 1, home: -items.length, end: items.length } as Record<string, number>)[key];
      if (delta == null) return;
      const i = Math.max(0, Math.min(items.length - 1, cursor + delta));
      select(i, e.ctrlKey, e.shiftKey);
      const y = Math.floor(i / columns) * height;
      if (y < scroll || y + height > scroll + size[1]!) list.current!.scrollTop = y < scroll ? y : y + height - size[1]!;
    }
    e.preventDefault(); e.stopPropagation();
  }
  const options = [
    ["download", "Download", download], ["copy", "Copy", can("copy")], ["cut", "Cut", can("move")],
    ["paste", "Paste", paste], ["rename", "Rename", only && can("rename")], ["properties", "Properties", only],
    ["delete", "Delete permanently…", can("delete")],
  ] as const;
  const dialogTitle = typeof intent === "object" ? intent.kind === "download" ? "Download selection" :
    intent.kind === "folder" ? "Upload folder" : "Upload files" :
    intent === "delete" ? "Delete permanently?" : intent === "rename" ? "Rename" : intent === "mkdir" ? "New folder" :
    clip?.cut ? "Move selection" : "Copy selection";
  const invalidDrop = typeof intent === "object" && intent.kind === "drop" && !writable;
  const naming = intent === "rename" || intent === "mkdir";
  return <div className="ex-body" onKeyDown={keyboard}>
    <div className="ex-bar">
      <IconButton label="Back" icon={ArrowLeft01Icon} disabled={!index || locked} onClick={() => travel(-1)} />
      <IconButton label="Forward" icon={ArrowRight01Icon} disabled={index === history.length - 1 || locked} onClick={() => travel(1)} />
      <nav ref={crumbs} aria-label="Folder path" className="ex-crumbs">
        <button title="Shared folders" aria-current={folder ? undefined : "location"} onClick={() => navigate([])}><span>Shared folders</span></button>
        {path.map((p, i) => <button key={p.id} title={p.name} aria-current={i === path.length - 1 ? "location" : undefined} onClick={() => navigate(path.slice(0, i + 1))}><Icon size={13} icon={ArrowRight01Icon} /><span>{p.name}</span></button>)}
      </nav>
      <IconButton label="Refresh" icon={ReloadIcon} disabled={locked} onClick={refresh} />
      <label className="ex-search"><Icon icon={Search01Icon} size={15} /><input aria-label="Search current folder" placeholder="Search here…" type="search"
        maxLength={128} value={search} onChange={e => setSearch(e.target.value)} /></label>
    </div>
    <div className="ex-bar ex-tools">
      {writable && folder && <>
        <Button size="sm" icon={FileUploadIcon} disabled={locked || loading} onClick={() => ask({ kind: "files", to: folder.id })}>Upload</Button>
        <Button size="sm" disabled={locked || loading} onClick={() => ask({ kind: "folder", to: folder.id })}>Upload folder</Button>
        <IconButton label="New folder" icon={FolderAddIcon} disabled={locked || loading} onClick={() => ask("mkdir")} />
      </>}
      {clip && <Button size="sm" disabled={!paste} onClick={() => action("paste")}>Paste {clip.items.length}</Button>}
      {folder && search && <label><input type="checkbox" checked={recursive} onChange={e => setRecursive(e.target.checked)} /> Include subfolders</label>}
      <div className="ex-spacer" />
      <label><input type="checkbox" checked={first} onChange={e => setFirst(e.target.checked)} /> Folders first</label>
      <select aria-label="Sort by" value={sort} onChange={e => setSort(e.target.value)}>
        <option value="name">Name</option><option value="size">Size</option><option value="type">Type</option><option value="modified">Modified</option>
      </select>
      <IconButton icon={desc ? ArrowDown02Icon : ArrowUp02Icon} label={desc ? "Sort ascending" : "Sort descending"} onClick={() => setDesc(!desc)} />
      <IconButton icon={grid ? ListViewIcon : GridViewIcon} label={grid ? "List view" : "Grid view"} onClick={() => setGrid(!grid)} />
    </div>
    <div className="ex-main">
      <div className="ex-table">
        {!grid && <div className="ex-line ex-head"><span>Name</span><span>Type</span><span>Modified</span><span>Size</span></div>}
        <ContextMenu.Root>
          <ContextMenu.Trigger asChild>
            <div className="ex-scroll" ref={list} onScroll={e => setScroll(e.currentTarget.scrollTop)}
              role="listbox" aria-label="Folder contents" aria-multiselectable tabIndex={0}
              aria-activedescendant={items[cursor] ? "ex-" + cursor : undefined}>
              <div style={{ height: Math.ceil(items.length / columns) * height, position: "relative" }}>
                {items.slice(start, start + (Math.ceil(size[1]! / height) + 7) * columns).map((item, j) => {
                  const i = start + j;
                  return <button type="button" role="option" aria-selected={selected.has(item.id)} key={item.id} id={"ex-" + i} title={deep ? [...(parents.current.get(item.id) ?? []), item].map(entry => entry.name).join(" / ") : item.name}
                    className={(grid ? "ex-tile" : "ex-line") + (cursor === i ? " ex-active" : "")}
                    style={{ top: Math.floor(i / columns) * height, height: height - 2, width: 100 / columns + "%", left: (i % columns) * 100 / columns + "%" }}
                    tabIndex={-1} onClick={e => { list.current?.focus(); select(i, e.ctrlKey, e.shiftKey); }}
                    onDoubleClick={() => open(item)} onContextMenu={() => { if (!selected.has(item.id)) select(i); }}>
                    <span><Icon icon={item.folder ? Folder01Icon : fileTypeIcon(item.name)} size={grid ? 33 : 17} className={item.folder ? "ex-folder" : ""} />
                      <bdi>{item.name}</bdi></span>
                    {!grid && <><span>{!folder ? item.actions.includes("create") ? "Can edit" : "Read only" : displayType(item)}</span>
                      <span>{item.modified != null ? date.format(item.modified) : "—"}</span>
                      <span>{item.size != null ? formatBytes(item.size) : "—"}</span></>}
                  </button>;
                })}
              </div>
              {error ? <EmptyState icon={Folder01Icon} title="Could not read this folder" description={error} actions={<Button onClick={reconnect}>Reconnect</Button>} /> :
                !items.length && <EmptyState icon={search ? Search01Icon : Folder01Icon}
                  title={loading ? "Reading folder…" : search ? "No matches" : folder ? "Empty folder" : "No shared folders"}
                  description={loading ? "Waiting for the phone." : search ? "Try another name." : folder ? writable ? "Drop files here to upload." : "This folder is read only." :
                    "On your phone, open Files → Shared folders. Add a local folder, enable this PC and allow remote browsing."} />}
            </div>
          </ContextMenu.Trigger>
          <ContextMenu.Portal><ContextMenu.Content className="menu">
            {options.map(([id, label, enabled]) => enabled && <ContextMenu.Item key={id} className={"menu-item" + (id === "delete" ? " menu-item-destructive" : "")}
              onSelect={() => action(id)}>{label}</ContextMenu.Item>)}
          </ContextMenu.Content></ContextMenu.Portal>
        </ContextMenu.Root>
      </div>
      {details && <Inspector item={details} viewer={viewer} close={() => setDetails(undefined)}
        download={() => ask({ kind: "download", ids: [details.id] })} />}
    </div>
    <div className="ex-bar ex-foot">
      <span role="status">{picked.length ? picked.length + " selected" : items.length + (items.length === 1 ? " item" : " items")}{limited && " · Search limit reached"}{loading && " · Loading…"}
        {dragging && (writable ? " · Drop here to upload" : " · Choose a writable folder")}</span>
      {loading && <Button size="sm" variant="ghost" onClick={() => { stop.current?.abort(); setLoading(false); setLimited(true); }}>Stop</Button>}
      <div className="ex-spacer" />
      {busy && <Button size="sm" onClick={reconnect}>Cancel operation</Button>}
      {picked.length > 0 && options.map(([id, label, enabled]) => enabled && id !== "paste" && (
        id === "download" || id === "properties" || id === "copy" || id === "delete" ?
          <IconButton key={id} icon={id === "download" ? Download01Icon : id === "properties" ? InformationCircleIcon : id === "copy" ? Copy01Icon : Delete02Icon}
            label={label} onClick={() => action(id)} /> :
          <Button key={id} variant="ghost" size="sm" onClick={() => action(id)}>{label}</Button>))}
      {picked.length > 0 && <IconButton icon={Cancel01Icon} label="Clear selection" onClick={() => setSelected(new Set())} />}
    </div>
    <Dialog open={!!intent} onOpenChange={v => { if (!v) close(); }} title={dialogTitle} footer={<>
      <Button variant="ghost" onClick={close}>Cancel</Button>
      <Button variant={intent === "delete" ? "danger" : "primary"} disabled={invalidDrop || (naming && !name.trim())}
        onClick={() => void commit()}>{intent === "delete" ? "Delete permanently" : typeof intent === "object" && intent.kind !== "drop" ? "Choose…" : "Confirm"}</Button>
    </>}>
      <div className="ex-question">
        {intent === "delete" ? <p>{picked.length} selected. Folders and all their contents will be permanently deleted from your phone. This cannot be undone.</p> :
          invalidDrop ? <p>Choose a writable folder before dropping files.</p> :
          typeof intent === "object" && intent.kind === "download" ? <p>Choose a Windows destination. Folders include their contents.</p> :
          <p>In {path.map(p => p.name).join(" / ") || "Shared folders"}</p>}
        {typeof intent === "object" && intent.kind === "drop" && <p>Up to 64 dropped items, including the contents of folders. Links are skipped or refused.</p>}
        {intent === "delete" && <p>{picked.slice(0, 5).map(i => i.name).join(", ")}{picked.length > 5 && "…"}</p>}
        {naming && <input autoFocus aria-label="Name" value={name} maxLength={255} placeholder="Name…" onChange={e => setName(e.target.value)}
          onKeyDown={e => { if (e.key === "Enter" && name.trim()) void commit(); }} />}
        {typeof intent === "object" && !invalidDrop && <p>After an interruption, select the same files and destination. OpenLink verifies saved data before resuming when supported.</p>}
        {intent !== "delete" && !invalidDrop && <label>If a name exists
          <select value={keep ? "keep" : "skip"} disabled={intent === "paste" && clip?.cut} onChange={e => setKeep(e.target.value === "keep")}>
            <option value="skip">Skip</option><option value="keep">Keep both</option>
          </select> for this batch</label>}
      </div>
    </Dialog>
  </div>;
}
