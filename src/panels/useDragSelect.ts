// Drag-select on the grid: a rectangle from empty space selects every tile it touches (Ctrl or Shift: added to the
// selection). Hits come from the grid maths, so rows scrolled out of view count too; near the top or bottom edge the
// grid scrolls.
import { useRef, useState, type RefObject } from "react";
import { useApp } from "../store";

/** The grid's layout, in content pixels, and what each tile stands for. */
export interface GridMaths {
  pad: number;
  gap: number;
  /** Tile height minus tile width. */
  extra: number;
  cols: number;
  /** Tile width. */
  cell: number;
  rowHeight: number;
  items: { path: string }[];
  /** The paths tile `k` selects: a collapsed stack's top photo stands for the whole stack. */
  pathsAt: (k: number) => string[];
}

type Drag = { x: number; y: number; px: number; py: number; base: Set<string>; moved: boolean; frame: number };

export function useDragSelect(scroller: RefObject<HTMLDivElement | null>, g: GridMaths) {
  const drag = useRef<Drag | null>(null);
  const dragged = useRef(false); // the click that ends a drag keeps the selection
  const [marquee, setMarquee] = useState<{ left: number; top: number; width: number; height: number } | null>(null);
  const count = g.items.length;

  /** Pointer position in grid content coordinates (what the tile maths uses). */
  const contentPoint = (clientX: number, clientY: number) => {
    const el = scroller.current!;
    const r = el.getBoundingClientRect();
    return { x: clientX - r.left + el.scrollLeft, y: clientY - r.top + el.scrollTop };
  };

  /** Paths of the tiles a content-space rectangle touches. */
  function hits(x0: number, y0: number, x1: number, y1: number) {
    const out: string[] = [];
    const colAt = (x: number) => Math.floor((x - g.pad) / (g.cell + g.gap));
    const rowAt = (y: number) => Math.floor((y - g.pad) / g.rowHeight);
    const [c0, c1] = [Math.max(0, colAt(x0)), Math.min(g.cols - 1, colAt(x1))];
    const [r0, r1] = [Math.max(0, rowAt(y0)), Math.min(Math.ceil(count / g.cols) - 1, rowAt(y1))];
    for (let r = r0; r <= r1; r++)
      for (let c = c0; c <= c1; c++) {
        const k = r * g.cols + c;
        if (k >= count) break;
        const left = g.pad + c * (g.cell + g.gap), top = g.pad + r * g.rowHeight; // the tile, without the gap after it
        if (left > x1 || left + g.cell < x0 || top > y1 || top + g.cell + g.extra < y0) continue;
        out.push(...g.pathsAt(k));
      }
    return out;
  }

  function onPointerDown(e: React.PointerEvent) {
    const el = scroller.current!;
    const onTile = (e.target as HTMLElement).closest("[data-index]");
    // Only from empty space with the left button; not on the scrollbar.
    if (e.button !== 0 || onTile || e.clientX - el.getBoundingClientRect().left >= el.clientWidth || !count) return;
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
    // Only when the rectangle took in or let go of a tile: every new selection re-renders the panels.
    const next = new Set([...d.base, ...hits(x0, y0, x1, y1)]);
    const now = useApp.getState().selected;
    if (next.size !== now.size || [...next].some((p) => !now.has(p))) useApp.getState().selectPaths(next);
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
    const last = [...g.items].reverse().find((f) => s.selected.has(f.path));
    s.selectPaths(s.selected, last?.path ?? null);
  }

  /** True once for the click that ends a drag. */
  function endsDrag() {
    const was = dragged.current;
    dragged.current = false;
    return was;
  }

  return { marquee, endsDrag, handlers: { onPointerDown, onPointerMove, onPointerUp, onPointerCancel: onPointerUp } };
}
