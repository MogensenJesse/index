// The grid: subfolders first, then the files. Only the rows in view are rendered, so folders with thousands of photos
// scroll smoothly. A status bar underneath counts items and the selection.
import { memo, useEffect, useMemo, useRef, useState } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import type { FileEntry, Folder } from "../api";
import { LabelDot, Photo, Stars } from "../bits";
import { openFiles, useApp, useArranged, useChosen } from "../store";

const PAD = 12; // around the grid
const GAP = 8; // between columns and rows
const EXTRA = 18; // tile height minus tile width: 6 px top padding + 24 px caption - 2 × 6 px side padding

export default function Content() {
  const folder = useApp((s) => s.folder);
  const loading = useApp((s) => s.loading);
  const error = useApp((s) => s.error);
  const total = useApp((s) => s.files.length);
  const folders = useApp((s) => s.folders);
  const thumbSize = useApp((s) => s.thumbSize);
  const selected = useApp((s) => s.selected);
  const lead = useApp((s) => s.lead);
  const { visible, stackOf } = useArranged();
  const expanded = useApp((s) => s.expanded);
  const pasted = useApp((s) => s.pasted);
  const scroller = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(0);
  // Everything the grid shows, in order: subfolders, then photos. Selection and the keyboard work on this list.
  const items = useMemo<{ path: string }[]>(() => [...folders, ...visible], [folders, visible]);
  const count = items.length;

  useEffect(() => {
    const el = scroller.current!;
    const observer = new ResizeObserver(() => setWidth(el.clientWidth));
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  // Ctrl+wheel sizes the tiles like the slider. Native and non-passive, so the page itself doesn't zoom or scroll.
  useEffect(() => {
    const el = scroller.current!;
    let acc = 0; // touchpads send many small steps
    const wheel = (e: WheelEvent) => {
      if (!e.ctrlKey) return;
      e.preventDefault();
      acc += e.deltaY;
      const steps = Math.trunc(acc / 100);
      if (!steps) return;
      acc -= steps * 100;
      const s = useApp.getState();
      s.setThumbSize(Math.min(320, Math.max(96, Math.round((s.thumbSize - steps * 16) / 8) * 8)));
    };
    el.addEventListener("wheel", wheel, { passive: false });
    return () => el.removeEventListener("wheel", wheel);
  }, []);

  // The slider sets the smallest tile; tiles stretch to fill the row.
  const inner = Math.max(0, width - PAD * 2);
  const cols = Math.max(1, Math.floor((inner + GAP) / (thumbSize + GAP)));
  const cell = Math.max(0, (inner - GAP * (cols - 1)) / cols);
  const rowHeight = cell + EXTRA + GAP;
  const big = cell * devicePixelRatio > 512; // the grid thumbnail (at least 512 px) would look soft

  const virtualizer = useVirtualizer({
    count: Math.ceil(count / cols),
    getScrollElement: () => scroller.current,
    estimateSize: () => rowHeight,
    overscan: 3,
    paddingStart: PAD,
    paddingEnd: PAD,
  });
  useEffect(() => {
    virtualizer.measure();
  }, [virtualizer, rowHeight]);
  useEffect(() => {
    virtualizer.scrollToOffset(0);
  }, [virtualizer, folder]);
  useEffect(() => {
    // Keep the lead item in view while browsing with the keyboard here or in the loupe.
    const i = items.findIndex((f) => f.path === lead);
    if (i >= 0) virtualizer.scrollToIndex(Math.floor(i / cols), { align: "auto" });
  }, [lead]); // eslint-disable-line react-hooks/exhaustive-deps

  /** The tile under the pointer as an index into `items`; -1 for empty space. */
  const indexAt = (e: React.MouseEvent) =>
    Number((e.target as HTMLElement).closest<HTMLElement>("[data-index]")?.dataset.index ?? -1);
  const folderAt = (e: React.MouseEvent) => (e.target as HTMLElement).closest<HTMLElement>("[data-folder]")?.dataset.folder;
  /** A photo in a collapsed stack stands for the whole stack. */
  const membersOf = (path: string) => {
    const stack = stackOf.get(path);
    return stack && !expanded.has(stack.key) ? stack.files.map((f) => f.path) : [path];
  };
  const clear = () => useApp.setState({ selected: new Set(), anchor: null, lead: null });

  // Drag-select: a rectangle from empty space; every tile it touches is selected (Ctrl: added to the selection).
  const drag = useRef<{ x: number; y: number; px: number; py: number; base: Set<string>; moved: boolean; frame: number } | null>(null);
  const dragged = useRef(false); // the click that ends a drag keeps the selection
  const [marquee, setMarquee] = useState<{ left: number; top: number; width: number; height: number } | null>(null);

  /** Pointer position in grid content coordinates (what the tile maths uses). */
  const contentPoint = (clientX: number, clientY: number) => {
    const el = scroller.current!;
    const r = el.getBoundingClientRect();
    return { x: clientX - r.left + el.scrollLeft, y: clientY - r.top + el.scrollTop };
  };

  /** Paths of the tiles a content-space rectangle touches, from the grid maths (also rows not rendered). */
  function hits(x0: number, y0: number, x1: number, y1: number) {
    const out: string[] = [];
    const colAt = (x: number) => Math.floor((x - PAD) / (cell + GAP));
    const rowAt = (y: number) => Math.floor((y - PAD) / rowHeight);
    const [c0, c1] = [Math.max(0, colAt(x0)), Math.min(cols - 1, colAt(x1))];
    const [r0, r1] = [Math.max(0, rowAt(y0)), Math.min(Math.ceil(count / cols) - 1, rowAt(y1))];
    for (let r = r0; r <= r1; r++)
      for (let c = c0; c <= c1; c++) {
        const k = r * cols + c;
        if (k >= count) break;
        const left = PAD + c * (cell + GAP), top = PAD + r * rowHeight; // the tile, without the gap after it
        if (left > x1 || left + cell < x0 || top > y1 || top + cell + EXTRA < y0) continue;
        out.push(...(k < folders.length ? [items[k].path] : membersOf(items[k].path)));
      }
    return out;
  }

  function onPointerDown(e: React.PointerEvent) {
    const el = scroller.current!;
    // Only from empty space with the left button; not on the scrollbar.
    if (e.button !== 0 || indexAt(e) >= 0 || e.clientX - el.getBoundingClientRect().left >= el.clientWidth || !count) return;
    dragged.current = false;
    const { x, y } = contentPoint(e.clientX, e.clientY);
    const base = e.ctrlKey || e.shiftKey ? new Set(useApp.getState().selected) : new Set<string>();
    drag.current = { x, y, px: e.clientX, py: e.clientY, base, moved: false, frame: 0 };
    el.setPointerCapture(e.pointerId);
    el.focus();
  }

  function update() {
    const d = drag.current;
    if (!d) return;
    const el = scroller.current!;
    const r = el.getBoundingClientRect();
    // Near the top or bottom edge the grid scrolls, faster the closer the pointer gets.
    const edge = 32;
    const speed = d.py < r.top + edge ? -(r.top + edge - d.py) : d.py > r.bottom - edge ? d.py - (r.bottom - edge) : 0;
    if (speed) el.scrollTop += Math.max(-40, Math.min(40, speed / 2));
    const { x, y } = contentPoint(d.px, d.py);
    const [x0, x1, y0, y1] = [Math.min(d.x, x), Math.max(d.x, x), Math.min(d.y, y), Math.max(d.y, y)];
    setMarquee({ left: x0, top: y0, width: x1 - x0, height: y1 - y0 });
    useApp.setState({ selected: new Set([...d.base, ...hits(x0, y0, x1, y1)]) });
    d.frame = speed ? requestAnimationFrame(update) : 0;
  }

  function onPointerMove(e: React.PointerEvent) {
    const d = drag.current;
    if (!d) return;
    if (!d.moved && Math.hypot(e.clientX - d.px, e.clientY - d.py) < 4) return;
    d.moved = true;
    [d.px, d.py] = [e.clientX, e.clientY];
    if (!d.frame) update();
  }

  function onPointerUp() {
    const d = drag.current;
    if (!d) return;
    cancelAnimationFrame(d.frame);
    drag.current = null;
    setMarquee(null);
    if (!d.moved) return;
    dragged.current = true;
    // The last tile in grid order becomes the lead, so Preview and Metadata follow the drag.
    const s = useApp.getState();
    const last = [...items].reverse().find((f) => s.selected.has(f.path));
    useApp.setState({ lead: last?.path ?? null, anchor: last?.path ?? null });
  }

  function onClick(e: React.MouseEvent) {
    if (dragged.current) return void (dragged.current = false);
    const i = indexAt(e);
    if (i >= 0) {
      useApp.getState().select(items, i, e.shiftKey ? "range" : e.ctrlKey ? "toggle" : "single");
      // A collapsed stack is selected whole, so convert, rating and paste act on every photo in it.
      const members = i >= folders.length ? membersOf(items[i].path) : [];
      if (members.length > 1) {
        const selected = new Set(useApp.getState().selected);
        const on = selected.has(items[i].path);
        members.forEach((p) => (on ? selected.add(p) : selected.delete(p)));
        useApp.setState({ selected });
      }
    }
    // Empty space deselects, as in Explorer and Bridge.
    else if (!e.shiftKey && !e.ctrlKey) clear();
  }

  function onContextMenu(e: React.MouseEvent) {
    e.preventDefault();
    const i = indexAt(e);
    if (i < 0) {
      // Empty space: a menu for the open folder itself.
      clear();
      return useApp.setState({ menu: { x: e.clientX, y: e.clientY, here: true } });
    }
    // Like Explorer: right-clicking outside the selection selects that item first.
    if (!selected.has(items[i].path)) {
      useApp.getState().select(items, i, "single");
      if (i >= folders.length) useApp.setState({ selected: new Set(membersOf(items[i].path)) });
    }
    useApp.setState({ menu: { x: e.clientX, y: e.clientY } });
  }

  function onDoubleClick(e: React.MouseEvent) {
    const sub = folderAt(e);
    if (sub) return useApp.getState().open(sub);
    const file = visible[indexAt(e) - folders.length];
    if (!file) return;
    // A collapsed stack opens whole, ready for Merge to HDR or Panorama in Camera Raw.
    openFiles(membersOf(file.path));
  }

  function onKeyDown(e: React.KeyboardEvent) {
    const s = useApp.getState();
    const i = items.findIndex((f) => f.path === s.lead);
    const last = count - 1;
    let next: number;
    if (e.key === "ArrowRight") next = Math.min(i + 1, last);
    else if (e.key === "ArrowLeft") next = Math.max(i - 1, 0);
    else if (e.key === "ArrowDown") next = i < 0 ? 0 : i + cols <= last ? i + cols : i;
    else if (e.key === "ArrowUp") next = i - cols >= 0 ? i - cols : Math.max(i, 0);
    else if (e.key === "Home") next = 0;
    else if (e.key === "End") next = last;
    else if (e.key === "Enter" || e.key === " ") {
      // Enter on a folder opens it; on a photo, the loupe.
      if (i >= 0 && i < folders.length) s.open(folders[i].path);
      else if (s.lead) s.setLoupe(true);
      e.preventDefault();
      return;
    } else if (e.key === "a" && e.ctrlKey) {
      s.selectAll(items);
      e.preventDefault();
      return;
    } else return;
    e.preventDefault();
    if (last >= 0) s.select(items, next, e.shiftKey ? "range" : "single");
  }

  const message = !folder
    ? "Pick a folder"
    : error
      ? error
      : loading && !total && !folders.length
        ? "Loading…"
        : !total && !folders.length
          ? "This folder is empty"
          : !count
            ? "No photos match the filters"
            : null;

  return (
    <div className="panel content">
      <div
        ref={scroller}
        className="grid"
        tabIndex={0}
        onClick={onClick}
        onDoubleClick={onDoubleClick}
        onContextMenu={onContextMenu}
        onKeyDown={onKeyDown}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        onPointerCancel={onPointerUp}
      >
        {message ? (
          <div className="empty fill">{message}</div>
        ) : (
          width > 0 && (
            <div style={{ height: virtualizer.getTotalSize(), position: "relative" }}>
              {virtualizer.getVirtualItems().map((row) => (
                <div
                  key={row.key}
                  className="grid-row"
                  style={{
                    transform: `translateY(${row.start}px)`,
                    left: PAD,
                    right: PAD,
                    gridTemplateColumns: `repeat(${cols}, 1fr)`,
                    columnGap: GAP,
                  }}
                >
                  {Array.from({ length: Math.min(cols, count - row.index * cols) }, (_, j) => {
                    const k = row.index * cols + j;
                    const path = items[k].path;
                    if (k < folders.length)
                      return <FolderTile key={path} folder={folders[k]} index={k} selected={selected.has(path)} lead={path === lead} />;
                    const f = visible[k - folders.length];
                    const stack = stackOf.get(f.path);
                    return (
                      <Tile
                        key={f.path}
                        file={f}
                        index={k}
                        selected={selected.has(f.path)}
                        lead={f.path === lead}
                        big={big}
                        stackKey={stack?.files[0] === f ? stack.key : undefined}
                        stackSize={stack?.files.length ?? 0}
                        stackPos={stack ? stack.files.indexOf(f) + 1 : 0}
                        stackOpen={!!stack && expanded.has(stack.key)}
                        outdated={(f.preview?.date ?? 0) < (pasted[f.path] ?? 0)}
                      />
                    );
                  })}
                </div>
              ))}
              {marquee && <div className="marquee" style={marquee} />}
            </div>
          )
        )}
      </div>
      {folder && <StatusBar />}
    </div>
  );
}

/** 1024-based like Explorer: 51.4 MB. */
export function formatBytes(n: number) {
  const units = ["B", "KB", "MB", "GB", "TB"];
  const i = n > 0 ? Math.min(units.length - 1, Math.floor(Math.log(n) / Math.log(1024))) : 0;
  return `${(n / 1024 ** i).toFixed(i ? 1 : 0)} ${units[i]}`;
}

/** "45 items, 3 hidden, 2 selected – 51.4 MB" as in Bridge, or a short notice when there is one. */
function StatusBar() {
  const folders = useApp((s) => s.folders.length);
  const folderPicks = useApp((s) => s.folders.filter((f) => s.selected.has(f.path)).length);
  const total = useApp((s) => s.files.length);
  const notice = useApp((s) => s.notice);
  // Photos tucked in a collapsed stack still count as items; "hidden" means hidden by the filters.
  const { ordered: visible } = useArranged();
  const chosen = useChosen();
  const hidden = total - visible.length;
  const bytes = chosen.reduce((n, f) => n + f.bytes, 0);
  return (
    <div className="status" role="status">
      {notice ? (
        <span className={notice.error ? "error" : undefined}>{notice.text}</span>
      ) : (
        <span>
          {folders + visible.length} items
          {hidden > 0 && `, ${hidden} hidden`}
          {folderPicks + chosen.length > 0 && `, ${folderPicks + chosen.length} selected`}
          {chosen.length > 0 && ` – ${formatBytes(bytes)}`}
        </span>
      )}
    </div>
  );
}

const FOLDER_ICON = ""; // Segoe Fluent Icons: folder

const FolderTile = memo(function FolderTile({ folder, index, selected, lead }: { folder: Folder; index: number; selected: boolean; lead: boolean }) {
  return (
    <div
      className={`tile folder${selected ? " selected" : ""}${lead ? " lead" : ""}`}
      data-folder={folder.path}
      data-index={index}
      title={`${folder.name} (double-click to open)`}
    >
      <div className="fit frame">
        <span className="icon folder-icon" aria-hidden>
          {FOLDER_ICON}
        </span>
      </div>
      <div className="caption">
        <span className="name">{folder.name}</span>
      </div>
    </div>
  );
});

interface TileProps {
  file: FileEntry;
  index: number;
  selected: boolean;
  lead: boolean;
  big: boolean;
  /** Set on a stack's top photo, which carries the count badge. */
  stackKey?: string;
  /** Photos in this photo's stack (0: not stacked), its place in it (1-based), and whether the stack is expanded. */
  stackSize: number;
  stackPos: number;
  stackOpen: boolean;
  /** Settings were pasted after the preview was rendered. */
  outdated: boolean;
}

const Tile = memo(function Tile({ file, index, selected, lead, big, stackKey, stackSize, stackPos, stackOpen, outdated }: TileProps) {
  const stacked = stackSize > 0 ? (stackOpen ? " stacked" : " stack") : "";
  return (
    <div className={`tile${selected ? " selected" : ""}${lead ? " lead" : ""}${stacked}`} data-index={index} title={file.name}>
      <div className="fit frame">
        <Photo file={file} sizes={big ? ["medium", "thumb"] : ["thumb", "medium"]} />
        {stackKey ? (
          <button
            className="badge"
            title={stackOpen ? "Collapse stack" : `Stack of ${stackSize}: expand`}
            onClick={(e) => (e.stopPropagation(), useApp.getState().toggleStack(stackKey))}
            onDoubleClick={(e) => e.stopPropagation()}
          >
            {STACK_ICON} {stackOpen ? `1/${stackSize}` : stackSize}
          </button>
        ) : (
          stackOpen && <span className="chip" title={`Photo ${stackPos} of a stack of ${stackSize}`}>{stackPos}/{stackSize}</span>
        )}
        {outdated && (
          <span className="outdated" title="Pasted settings don't show yet: open it in Camera Raw, change anything and click Done to update the preview">
            {"\u21BB"}
          </span>
        )}
      </div>
      <div className="caption">
        <LabelDot label={file.label} />
        <span className="name">{file.name}</span>
        <Stars rating={file.rating} />
      </div>
    </div>
  );
});

const STACK_ICON = "⧉"; // ⧉ two joined squares
