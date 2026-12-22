// The grid: subfolders first, then the files. Only the rows in view are rendered, so folders with thousands of photos
// scroll smoothly. Clicks, keys and the right-click menu select; a drag from empty space selects a rectangle, a drag
// from a tile moves the chosen items onto a folder tile (or the tree, or a Favorite).
import { useEffect, useLayoutEffect, useRef } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { chosenPaths, dragOver, dropOn, endDrag, openFiles, startDrag } from "../actions";
import { nextIndex, typeAhead } from "../arrange";
import { StatusBar } from "./StatusBar";
import { useSize } from "../hooks";
import { chosenNow, isOutdated, useApp, useArranged, useGridItems } from "../store";
import { GAP, PAD, TILE_MAX, TILE_MIN, gridLayout } from "./grid";
import { FolderTile, Tile } from "./Tile";
import { useDragSelect } from "./useDragSelect";

/** Where each tab's grid was scrolled to, by tab id. */
const scrolls = new Map<number, number>();

export default function Content() {
  const folder = useApp((s) => s.folder);
  const loading = useApp((s) => s.loading);
  const error = useApp((s) => s.error);
  const pinned = useApp((s) => !!s.folder && s.pinned.includes(s.folder));
  const total = useApp((s) => s.files.length);
  const folders = useApp((s) => s.folders);
  const thumbSize = useApp((s) => s.thumbSize);
  const selected = useApp((s) => s.selected);
  const lead = useApp((s) => s.lead);
  const { visible, stackOf } = useArranged();
  const expanded = useApp((s) => s.expanded);
  const outdated = useApp((s) => s.outdated);
  const query = useApp((s) => s.search).trim();
  const renaming = useApp((s) => s.renaming);
  const scroller = useRef<HTMLDivElement>(null);
  const tab = useApp((s) => s.tab);
  const [shownTab, leadTab] = [useRef(tab), useRef(tab)];
  const typed = useRef({ text: "", at: 0 }); // type-to-select: what was typed, and when
  const { width } = useSize(scroller);
  const items = useGridItems();
  const count = items.length;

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
      s.setThumbSize(Math.min(TILE_MAX, Math.max(TILE_MIN, Math.round((s.thumbSize - steps * 16) / 8) * 8)));
    };
    el.addEventListener("wheel", wheel, { passive: false });
    return () => el.removeEventListener("wheel", wheel);
  }, []);

  // The slider sets the smallest tile; tiles stretch to fill the row.
  const { cols, cell, rowHeight } = gridLayout(width, thumbSize);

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
  // A tab comes back where it was left; another folder in the same tab starts at the top. Before paint, so the scroll
  // the shorter or longer grid causes isn't saved as the tab's.
  useLayoutEffect(() => {
    const switched = shownTab.current !== tab;
    shownTab.current = tab;
    virtualizer.scrollToOffset(switched ? (scrolls.get(tab) ?? 0) : 0);
  }, [virtualizer, folder, tab]);
  useEffect(() => {
    // Keep the lead item in view while browsing with the keyboard here or in the loupe; not as another tab comes to
    // the front, where it was left.
    if (leadTab.current !== tab) return void (leadTab.current = tab);
    const i = items.findIndex((f) => f.path === lead);
    if (i >= 0) virtualizer.scrollToIndex(Math.floor(i / cols), { align: "auto" });
  }, [lead, tab]); // only when the lead moves, not on every layout change

  const rows = virtualizer.getVirtualItems();
  const first = (rows[0]?.index ?? 0) * cols;
  const end = Math.min(count, ((rows[rows.length - 1]?.index ?? -1) + 1) * cols);

  /** A photo in a collapsed stack stands for the whole stack. */
  const membersOf = (path: string) => {
    const stack = stackOf.get(path);
    return stack && !expanded.has(stack.key) ? stack.files.map((f) => f.path) : [path];
  };
  const isFolder = (k: number) => k < folders.length;
  const drag = useDragSelect(scroller, {
    cols,
    cell,
    rowHeight,
    items,
    pathsAt: (k) => (isFolder(k) ? [items[k].path] : membersOf(items[k].path)),
  });

  /** The tile under the pointer as an index into `items`; -1 for empty space. */
  const indexAt = (e: React.MouseEvent) => Number((e.target as HTMLElement).closest<HTMLElement>("[data-index]")?.dataset.index ?? -1);

  function onClick(e: React.MouseEvent) {
    if (drag.endsDrag()) return;
    const s = useApp.getState();
    const i = indexAt(e);
    if (i < 0) {
      if (!e.shiftKey && !e.ctrlKey) s.clearSelection(); // empty space deselects, as in Explorer and Bridge
      return;
    }
    s.select(items, i, e.shiftKey ? "range" : e.ctrlKey ? "toggle" : "single");
  }

  function onContextMenu(e: React.MouseEvent) {
    if (e.target instanceof HTMLInputElement) return; // a name being edited: keys.ts shows a text field's menu
    e.preventDefault();
    const s = useApp.getState();
    const i = indexAt(e);
    if (i < 0) {
      // Empty space: a menu for the open folder itself.
      s.clearSelection();
      return s.setMenu({ x: e.clientX, y: e.clientY, here: true });
    }
    // Like Explorer: right-clicking outside the selection selects that item first.
    if (!selected.has(items[i].path)) s.select(items, i, "single");
    else useApp.setState({ lead: items[i].path }); // Copy settings takes this photo's
    s.setMenu({ x: e.clientX, y: e.clientY });
  }

  function onDragStart(e: React.DragEvent) {
    const i = indexAt(e);
    if (i < 0) return e.preventDefault();
    const s = useApp.getState();
    // Like Explorer: dragging an item outside the selection takes that item alone.
    if (!selected.has(items[i].path)) s.select(items, i, "single");
    startDrag(e, chosenPaths());
  }

  /** The folder tile under a drag, with its path. */
  const folderAt = (e: React.DragEvent) => {
    const el = (e.target as HTMLElement).closest<HTMLElement>("[data-index]");
    const i = Number(el?.dataset.index ?? -1);
    return el && i >= 0 && isFolder(i) ? { el, path: items[i].path } : null;
  };

  function onDoubleClick(e: React.MouseEvent) {
    const i = indexAt(e);
    if (i < 0) return;
    // A folder opens; a collapsed stack opens whole, ready for Merge to HDR or Panorama in Camera Raw.
    if (isFolder(i)) useApp.getState().open(items[i].path);
    else openFiles(membersOf(items[i].path));
  }

  function onKeyDown(e: React.KeyboardEvent) {
    const s = useApp.getState();
    const i = items.findIndex((f) => f.path === s.lead);
    const next = nextIndex(e.key, i, count, cols);
    const t = typed.current;
    // Like Explorer, typing selects the first name that starts with it; a second's pause starts over. Space types
    // only mid-word, else it opens the loupe.
    if (e.key.length === 1 && !e.ctrlKey && !e.altKey && !e.metaKey && (e.key !== " " || Date.now() - t.at < 1000)) {
      const fresh = Date.now() - t.at >= 1000;
      t.text = (fresh ? "" : t.text) + e.key;
      t.at = Date.now();
      const found = typeAhead(items.map((f) => f.name), t.text, i, fresh);
      if (found >= 0) s.select(items, found, "single");
    } else if (next !== null) {
      if (count) s.select(items, next, e.shiftKey ? "range" : "single");
    } else if ((e.key === "Enter" || e.key === " ") && i >= 0 && isFolder(i)) s.open(items[i].path);
    // Enter opens the chosen photos in Camera Raw (a collapsed stack whole), Space the loupe.
    else if (e.key === "Enter") {
      const photos = chosenNow().map((f) => f.path);
      if (photos.length) openFiles(photos);
    } else if (e.key === " " && s.lead) s.setLoupe(true);
    else return;
    e.preventDefault();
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
  const filtered = !!folder && !error && !!total && !count;

  return (
    <div className="panel content">
      <div
        ref={scroller}
        className="grid"
        data-scrollbar
        tabIndex={0}
        onClick={onClick}
        onDoubleClick={onDoubleClick}
        onContextMenu={onContextMenu}
        onKeyDown={onKeyDown}
        onScroll={(e) => scrolls.set(tab, e.currentTarget.scrollTop)}
        onDragStart={onDragStart}
        onDragEnd={endDrag}
        onDragOver={(e) => {
          const t = folderAt(e);
          if (t) dragOver(e, t.path, t.el);
        }}
        onDragLeave={(e) => folderAt(e)?.el.classList.remove("drop-target")}
        onDrop={(e) => {
          const t = folderAt(e);
          if (t) dropOn(e, t.path);
        }}
        {...drag.handlers}
      >
        {message ? (
          <div className="empty-state">
            {message}
            {error && (
              // Enter and Space press these, rather than open what's selected
              <div className="btn-row" onKeyDown={(e) => e.stopPropagation()}>
                <button className="btn sm" onClick={() => useApp.getState().refresh()}>Try again</button>
                {pinned && <button className="btn sm" onClick={() => useApp.getState().togglePin(folder!)}>Unpin from Favorites</button>}
              </div>
            )}
            {filtered && (
              // Enter and Space press it, rather than open what's selected
              <button className="btn sm" onKeyDown={(e) => e.stopPropagation()} onClick={() => useApp.getState().clearFilters()}>Clear filters</button>
            )}
          </div>
        ) : (
          width > 0 && (
            <div style={{ height: virtualizer.getTotalSize(), position: "relative" }}>
              {/* The rows in view as one grid, each tile keyed by its path: a new column count moves tiles instead of
                  building them (and decoding their pictures) again. */}
              <div
                className="grid-row"
                style={{
                  transform: `translateY(${rows[0]?.start ?? 0}px)`,
                  left: PAD,
                  right: PAD,
                  gridTemplateColumns: `repeat(${cols}, 1fr)`,
                  gridAutoRows: rowHeight - GAP,
                  gap: GAP,
                }}
              >
                {items.slice(first, end).map(({ path }, j) => {
                  const k = first + j;
                  if (isFolder(k)) return <FolderTile key={path} folder={folders[k]} index={k} selected={selected.has(path)} lead={path === lead} query={query} renaming={path === renaming} />;
                  const f = visible[k - folders.length];
                  const stack = stackOf.get(f.path);
                  return (
                    <Tile
                      key={f.path}
                      file={f}
                      index={k}
                      selected={selected.has(f.path)}
                      lead={f.path === lead}
                      cell={cell}
                      stackKey={stack?.files[0] === f ? stack.key : undefined}
                      stackSize={stack?.files.length ?? 0}
                      stackPos={stack ? stack.files.indexOf(f) + 1 : 0}
                      stackOpen={!!stack && expanded.has(stack.key)}
                      outdated={isOutdated(f, outdated) && !f.rendered}
                      query={query}
                      renaming={f.path === renaming}
                    />
                  );
                })}
              </div>
              {drag.marquee && <div className="marquee" style={drag.marquee} />}
            </div>
          )
        )}
      </div>
      <StatusBar />
    </div>
  );
}
