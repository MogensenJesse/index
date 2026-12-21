// The grid's geometry, shared by the tiles, the virtualized rows and drag-select. Pure, tested in grid.test.ts.

/** Grid geometry in px: padding around the grid, the gap between tiles, and tile height minus tile width (6 px top
 * padding + 24 px caption - 2 × 6 px side padding; see .tile and .caption in kit.css). */
export const PAD = 12;
export const GAP = 8;
export const EXTRA = 18;
/** The tile size range, px. */
export const [TILE_MIN, TILE_MAX] = [96, 320];

/** Columns, tile width and row height for a grid `width` px wide whose tiles are at least `size` px: tiles stretch to
 * fill the row. */
export function gridLayout(width: number, size: number) {
  const inner = Math.max(0, width - PAD * 2);
  const cols = Math.max(1, Math.floor((inner + GAP) / (size + GAP)));
  const cell = Math.max(0, (inner - GAP * (cols - 1)) / cols);
  return { cols, cell, rowHeight: cell + EXTRA + GAP };
}

/** The grid's layout, in content pixels, and what each tile stands for. */
export interface GridMaths {
  cols: number;
  /** Tile width. */
  cell: number;
  rowHeight: number;
  items: { path: string }[];
  /** The paths tile `k` selects: a collapsed stack's top photo stands for the whole stack. */
  pathsAt: (k: number) => string[];
}

/** Paths of the tiles a content-space rectangle touches (gaps between tiles don't count). */
export function tilesIn(g: GridMaths, x0: number, y0: number, x1: number, y1: number) {
  const out: string[] = [];
  const count = g.items.length;
  const colAt = (x: number) => Math.floor((x - PAD) / (g.cell + GAP));
  const rowAt = (y: number) => Math.floor((y - PAD) / g.rowHeight);
  const [c0, c1] = [Math.max(0, colAt(x0)), Math.min(g.cols - 1, colAt(x1))];
  const [r0, r1] = [Math.max(0, rowAt(y0)), Math.min(Math.ceil(count / g.cols) - 1, rowAt(y1))];
  for (let r = r0; r <= r1; r++)
    for (let c = c0; c <= c1; c++) {
      const k = r * g.cols + c;
      if (k >= count) break;
      const left = PAD + c * (g.cell + GAP), top = PAD + r * g.rowHeight; // the tile, without the gap after it
      if (left > x1 || left + g.cell < x0 || top > y1 || top + g.cell + EXTRA < y0) continue;
      out.push(...g.pathsAt(k));
    }
  return out;
}
