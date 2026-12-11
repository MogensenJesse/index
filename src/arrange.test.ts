import { describe, expect, test } from "vitest";
import { NO_FILTERS, arrange, autoStacks, filterFiles, nextIndex, nextMatch, typeAhead, type Arrangement } from "./arrange";
import { file } from "./testing";

const a = file("a.NEF", { created: "2026-01-01 10:00:00", rating: 2, label: "Select" });
const b = file("b.NEF", { created: "2026-01-01 10:00:01", rating: 5 });
const c = file("c.NEF", { created: "2026-01-01 10:00:02", rating: 0, width: 4000, height: 6000 });
const d = file("d.jpg", { created: "2026-01-01 09:00:00", rating: 5 });
const names = (files: { name: string }[]) => files.map((f) => f.name).join(" ");
const view = (over: Partial<Arrangement>) => arrange({ files: [d, c, b, a], filters: NO_FILTERS, stacks: [], expanded: new Set(), ...over });

describe("search", () => {
  const names = ["a.NEF", "B_0139.nef", "notes.pdf", "b_0140.NEF"];
  test("steps to the next name that holds the query, any case, wrapping round", () => {
    expect(nextMatch(names, "nef", -1)).toBe(0);
    expect(nextMatch(names, "nef", 0)).toBe(1);
    expect(nextMatch(names, "NEF", 3)).toBe(0);
    expect(nextMatch(names, "b_01", 3, true)).toBe(1);
    expect(nextMatch(names, "b_01", -1, true)).toBe(3);
    expect(nextMatch(names, "zzz", 0)).toBe(-1);
  });
});

describe("type to select", () => {
  const names = ["Photos", "pano.dng", "Plan.pdf", "zebra.jpg"];
  test("a fresh letter moves on to the next name starting with it, any case, wrapping round", () => {
    expect(typeAhead(names, "p", -1, true)).toBe(0);
    expect(typeAhead(names, "p", 0, true)).toBe(1);
    expect(typeAhead(names, "Z", 1, true)).toBe(3);
    expect(typeAhead(names, "p", 3, true)).toBe(0);
  });
  test("typing on narrows from the current name; one letter repeated cycles", () => {
    expect(typeAhead(names, "pl", 1, false)).toBe(2);
    expect(typeAhead(names, "pho", 0, false)).toBe(0);
    expect(typeAhead(names, "pp", 0, false)).toBe(1);
    expect(typeAhead(names, "ppp", 1, false)).toBe(2);
    expect(typeAhead(names, "q", 0, true)).toBe(-1);
  });
});

describe("arrange", () => {
  test("sorts by name, numbers by value", () => {
    expect(names(view({}).visible)).toBe("a.NEF b.NEF c.NEF d.jpg");
    expect(names(view({ files: [file("img10.jpg"), file("img9.jpg")] }).visible)).toBe("img9.jpg img10.jpg");
  });

  test("filters: any value within a facet, every facet", () => {
    expect(names(filterFiles([a, b, c, d], { ...NO_FILTERS, type: ["JPG", "NEF"], rating: ["★★★★★"] }))).toBe("b.NEF d.jpg");
    expect(names(filterFiles([a, b, c, d], { ...NO_FILTERS, orientation: ["Portrait"] }))).toBe("c.NEF");
    expect(names(filterFiles([a, b, c, d], { ...NO_FILTERS, label: ["Select"] }))).toBe("a.NEF");
  });

  test("a collapsed stack shows its oldest photo; expanded, all of them, kept together", () => {
    const stacks = [["c", "a"]]; // key "c"; members sort by capture time
    const collapsed = view({ stacks });
    expect(names(collapsed.visible)).toBe("a.NEF b.NEF d.jpg");
    expect(names(collapsed.ordered)).toBe("a.NEF c.NEF b.NEF d.jpg");
    expect(collapsed.stackOf.get(c.path)?.key).toBe("c");
    expect(names(view({ stacks, expanded: new Set(["c"]) }).visible)).toBe("a.NEF c.NEF b.NEF d.jpg");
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
