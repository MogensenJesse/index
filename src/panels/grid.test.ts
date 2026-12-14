import { expect, test } from "vitest";
import { EXTRA, GAP, PAD, gridLayout, tilesIn } from "./grid";

test("tiles stretch to fill the row, at least the chosen size", () => {
  const { cols, cell, rowHeight } = gridLayout(2 * PAD + 3 * 100 + 2 * GAP + 50, 100);
  expect(cols).toBe(3);
  expect(cell).toBeCloseTo(100 + 50 / 3);
  expect(rowHeight).toBeCloseTo(cell + EXTRA + GAP);
  expect(gridLayout(0, 160).cols).toBe(1);
});

test("a drag rectangle selects the tiles it touches, not the gaps, and stacks whole", () => {
  const items = ["a", "b", "c", "d", "e"].map((path) => ({ path }));
  const g = { cols: 2, cell: 100, rowHeight: 100 + EXTRA + GAP, items, pathsAt: (k: number) => (k === 2 ? ["c", "c2", "c3"] : [items[k].path]) };
  const x = (c: number) => PAD + c * (100 + GAP), y = (r: number) => PAD + r * g.rowHeight;
  expect(tilesIn(g, x(0) + 10, y(0) + 10, x(0) + 20, y(0) + 20)).toEqual(["a"]);
  expect(tilesIn(g, x(0) + 101, y(0), x(0) + 101 + GAP - 2, y(0) + 50)).toEqual([]); // in the gap between a and b
  expect(tilesIn(g, x(0), y(1), x(1) + 1, y(2) + 1)).toEqual(["c", "c2", "c3", "d", "e"]);
  expect(tilesIn(g, x(1), y(2), x(1) + 50, y(2) + 50)).toEqual([]); // past the last tile
});
