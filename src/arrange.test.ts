import { describe, expect, test } from "vitest";
import { NO_FILTERS, arrange, autoStacks, filterFiles, nextIndex, type Arrangement } from "./arrange";
import { file } from "./testing";

const a = file("a.NEF", { created: "2026-01-01 10:00:00", rating: 2, label: "Select" });
const b = file("b.NEF", { created: "2026-01-01 10:00:01", rating: 5 });
const c = file("c.NEF", { created: "2026-01-01 10:00:02", rating: 0, width: 4000, height: 6000 });
const d = file("d.jpg", { created: "2026-01-01 09:00:00", rating: 5 });
const names = (files: { name: string }[]) => files.map((f) => f.name).join(" ");
const view = (over: Partial<Arrangement>) => arrange({ files: [d, c, b, a], filters: NO_FILTERS, sort: "name", stacks: [], expanded: new Set(), ...over });

describe("arrange", () => {
  test("sorts by name, date or rating", () => {
    expect(names(view({}).visible)).toBe("a.NEF b.NEF c.NEF d.jpg");
    expect(names(view({ sort: "date" }).visible)).toBe("d.jpg a.NEF b.NEF c.NEF");
    expect(names(view({ sort: "rating" }).visible)).toBe("b.NEF d.jpg a.NEF c.NEF");
  });

  test("filters: any value within a facet, every facet", () => {
    expect(names(filterFiles([a, b, c, d], { ...NO_FILTERS, type: ["JPG", "NEF"], rating: ["★★★★★"] }))).toBe("b.NEF d.jpg");
    expect(names(filterFiles([a, b, c, d], { ...NO_FILTERS, orientation: ["Portrait"] }))).toBe("c.NEF");
    expect(names(filterFiles([a, b, c, d], { ...NO_FILTERS, label: ["Select"] }))).toBe("a.NEF");
  });

  test("a collapsed stack shows its oldest photo; expanded, all of them, kept together", () => {
    const stacks = [["c", "a"]]; // key "c"; members sort by capture time
    const collapsed = view({ stacks, sort: "rating" });
    expect(names(collapsed.visible)).toBe("b.NEF d.jpg a.NEF");
    expect(names(collapsed.ordered)).toBe("b.NEF d.jpg a.NEF c.NEF");
    expect(collapsed.stackOf.get(c.path)?.key).toBe("c");
    expect(names(view({ stacks, sort: "rating", expanded: new Set(["c"]) }).visible)).toBe("b.NEF d.jpg a.NEF c.NEF");
  });

  test("a stack with one photo left (the other filtered out) is just a photo", () => {
    const r = view({ stacks: [["a", "d"]], filters: { ...NO_FILTERS, type: ["NEF"] } });
    expect(names(r.visible)).toBe("a.NEF b.NEF c.NEF");
    expect(r.stackOf.size).toBe(0);
  });

  test("auto-stack groups shots taken close together", () => {
    expect(autoStacks([d, c, b, a], 5)).toEqual([["a", "b", "c"]]);
    expect(autoStacks([d, c, b, a], 0)).toEqual([]);
  });

  test("arrow keys move through a grid", () => {
    // 10 items, 4 columns: rows 0-3, 4-7, 8-9.
    expect([nextIndex("ArrowRight", 3, 10, 4), nextIndex("ArrowRight", 9, 10, 4), nextIndex("ArrowLeft", 0, 10, 4)]).toEqual([4, 9, 0]);
    expect([nextIndex("ArrowDown", 5, 10, 4), nextIndex("ArrowDown", 7, 10, 4), nextIndex("ArrowDown", -1, 10, 4)]).toEqual([9, 7, 0]);
    expect([nextIndex("ArrowUp", 9, 10, 4), nextIndex("ArrowUp", 2, 10, 4)]).toEqual([5, 2]);
    expect([nextIndex("Home", 5, 10, 4), nextIndex("End", 5, 10, 4), nextIndex("a", 5, 10, 4)]).toEqual([0, 9, null]);
  });
});
