import { beforeEach, describe, expect, test } from "vitest";
import type { FileEntry } from "./api";
import { file as photo } from "./testing";
import { IMPORT_DEFAULTS } from "./dialogs/importPlan";
import { NO_FILTERS } from "./arrange";
import { chosenNow, filledIn, gridNow, isOutdated, mergeSaved, nextPhoto, unchanged, useApp } from "./store";

const items = ["a", "b", "c", "d", "e"].map((p) => ({ path: p }));
const state = () => {
  const s = useApp.getState();
  return { selected: [...s.selected].sort().join(""), anchor: s.anchor, lead: s.lead };
};

test("a DNG is outdated once its settings change, until they're back or Camera Raw rendered it", () => {
  const dng = { ...photo("a.dng"), preview: { date: 1000, full: true } };
  const { settingsChanged } = useApp.getState();
  const now = () => isOutdated(dng, useApp.getState().outdated);
  settingsChanged([[dng.path, "1", "2"]]); // My Style
  expect(now()).toBe(true);
  settingsChanged([[dng.path, "2", "3"]]); // then a paste
  settingsChanged([[dng.path, "3", "2"]]); // undone: still My Style's
  expect(now()).toBe(true);
  settingsChanged([[dng.path, "2", "1"]]);
  expect(now()).toBe(false);
  settingsChanged([[dng.path, "1", "2"]]);
  expect(isOutdated({ ...dng, preview: { date: Date.now(), full: true } }, useApp.getState().outdated)).toBe(false);
  useApp.setState({ outdated: {} });
});

describe("selection", () => {
  beforeEach(() => useApp.getState().clearSelection());

  test("a click selects one item", () => {
    const { select } = useApp.getState();
    select(items, 1, "single");
    select(items, 3, "single");
    expect(state()).toEqual({ selected: "d", anchor: "d", lead: "d" });
  });

  test("Ctrl+click adds and removes", () => {
    const { select } = useApp.getState();
    select(items, 0, "single");
    select(items, 2, "toggle");
    expect(state()).toEqual({ selected: "ac", anchor: "c", lead: "c" });
    select(items, 2, "toggle");
    expect(state()).toEqual({ selected: "a", anchor: "c", lead: "a" });
  });

  test("Shift+click selects the range from the anchor, either way", () => {
    const { select } = useApp.getState();
    select(items, 1, "single");
    select(items, 3, "range");
    expect(state()).toEqual({ selected: "bcd", anchor: "b", lead: "d" });
    select(items, 0, "range");
    expect(state()).toEqual({ selected: "ab", anchor: "b", lead: "a" });
  });

  test("a collapsed stack is selected whole, by a click or a key; an open one photo by photo", () => {
    const [a, b, c] = ["a.jpg", "b.jpg", "c.jpg"].map((n) => photo(n));
    const names = () => [...useApp.getState().selected].map((p) => p.slice(p.lastIndexOf("\\") + 1)).sort();
    useApp.setState({ files: [a, b, c], stacks: [["a", "b"]], expanded: new Set() });
    const { select } = useApp.getState();
    select([a, c], 0, "single");
    expect(names()).toEqual(["a.jpg", "b.jpg"]);
    select([a, c], 1, "toggle");
    select([a, c], 0, "toggle");
    expect(names()).toEqual(["c.jpg"]);
    select([a, c], 1, "range");
    expect(names()).toEqual(["a.jpg", "b.jpg", "c.jpg"]);
    useApp.setState({ expanded: new Set(["a"]) });
    select([a, b, c], 0, "single");
    expect(names()).toEqual(["a.jpg"]);
    useApp.setState({ files: [], stacks: [], expanded: new Set() });
  });

  test("selectPaths keeps the lead unless given one", () => {
    const { select, selectPaths } = useApp.getState();
    select(items, 4, "single");
    selectPaths(["a", "b"]);
    expect(state()).toEqual({ selected: "ab", anchor: "e", lead: "e" });
    selectPaths(["a", "b"], "b");
    expect(state()).toEqual({ selected: "ab", anchor: "b", lead: "b" });
  });
});

test("a reload keeps unchanged files as the same objects, and the same list when nothing changed", () => {
  const file = (path: string, rating: number) => ({ path, name: path, rating }) as unknown as FileEntry;
  const old = [file("a", 0), file("b", 0)];
  expect(unchanged(old, [file("a", 0), file("b", 0)])).toBe(old);
  const next = unchanged(old, [file("a", 0), file("b", 3)]);
  expect(next[0]).toBe(old[0]);
  expect(next[1]).not.toBe(old[1]);
  expect(next[1].rating).toBe(3);
  expect(unchanged(old, [file("a", 0)])).toEqual([old[0]]);
});

test("a pending photo takes its read version, unless the file changed since", () => {
  const pending = [photo("a.nef", { pending: true }), photo("b.nef", { pending: true }), photo("c.nef", { rating: 1 })];
  const read = new Map([
    ["C:\\test\\a.nef", photo("a.nef", { rating: 2 })],
    ["C:\\test\\b.nef", photo("b.nef", { rating: 3, modified: 1 })], // read before it was rewritten
    ["C:\\test\\c.nef", photo("c.nef", { rating: 4 })], // c is already read: its listing stands
  ]);
  expect(filledIn(pending, read).map((f) => [f.pending, f.rating])).toEqual([[false, 2], [true, 0], [false, 1]]);
});

test("Ctrl+A takes in the photos of a collapsed stack, as a click on it does", () => {
  useApp.setState({ files: [photo("a.nef"), photo("b.nef"), photo("c.nef")], folders: [], stacks: [["a", "b"]], expanded: new Set() });
  expect(gridNow().map((f) => f.path)).toEqual(["C:\\test\\a.nef", "C:\\test\\b.nef", "C:\\test\\c.nef"]);
});

test("rating one photo goes to the next when that's on; not the last, not several, not when off", () => {
  const files = ["a", "b", "c"].map((n) => photo(`${n}.nef`));
  useApp.setState({ files, stacks: [], nextAfterRating: true });
  nextPhoto([files[0]])?.();
  expect(useApp.getState().lead).toBe(files[1].path);
  expect(nextPhoto([files[2]])).toBeUndefined();
  expect(nextPhoto(files.slice(0, 2))).toBeUndefined();
  useApp.setState({ nextAfterRating: false });
  expect(nextPhoto([files[0]])).toBeUndefined();
});

test("the next photo after a collapsed stack is one tile on, and a stack there is chosen whole", () => {
  const files = ["a", "b", "c", "d"].map((n) => photo(`${n}.nef`));
  useApp.setState({ files, stacks: [["a", "b"], ["c", "d"]], expanded: new Set(), nextAfterRating: true });
  nextPhoto(files.slice(0, 2))?.();
  expect(state()).toMatchObject({ selected: files[2].path + files[3].path, lead: files[2].path });
  useApp.setState({ stacks: [], nextAfterRating: false });
});

describe("the current photo leaves the grid", () => {
  const [a, b, c, d] = ["a", "b", "c", "d"].map((n) => photo(`${n}.nef`));
  const names = () => {
    const name = (p: string | null) => p && p.slice(p.lastIndexOf("\\") + 1);
    const s = useApp.getState();
    return { lead: name(s.lead), selected: [...s.selected].map(name) };
  };
  const rate = (...rated: FileEntry[]) => useApp.setState({ files: useApp.getState().files.map((f) => (rated.some((r) => r.path === f.path) ? { ...f, rating: 3 } : f)) });
  beforeEach(() => useApp.setState({ files: [a, b, c, d], folders: [], stacks: [], expanded: new Set(), filters: NO_FILTERS, selected: new Set([b.path]), lead: b.path, anchor: b.path, loupe: false }));

  test("rated under a filter: the next one is chosen, after the last the one before", () => {
    useApp.setState({ filters: { ...NO_FILTERS, rating: ["No rating"] } });
    rate(b);
    expect(names()).toEqual({ lead: "c.nef", selected: ["c.nef"] });
    rate(c);
    rate(d);
    expect(names()).toEqual({ lead: "a.nef", selected: ["a.nef"] });
    rate(a);
    expect(names()).toEqual({ lead: null, selected: [] });
  });

  test("several rated at once: the first left after them; some of them left: those stay chosen", () => {
    useApp.setState({ filters: { ...NO_FILTERS, rating: ["No rating"] }, selected: new Set([a.path, b.path]) });
    rate(a, b);
    expect(names().lead).toBe("c.nef");
    useApp.getState().selectPaths([c.path, d.path], c.path);
    rate(c);
    expect(names().lead).toBe("d.nef");
  });

  test("deleted: the next one; converted: its DNG", () => {
    useApp.setState({ files: [a, c, d] });
    expect(names()).toEqual({ lead: "c.nef", selected: ["c.nef"] });
    useApp.setState({ files: [a, photo("c.dng", { raw: false }), d] });
    expect(names()).toEqual({ lead: "c.dng", selected: ["c.dng"] });
  });

  test("the last photo deleted: never a folder instead", () => {
    useApp.setState({ files: [b], folders: [{ name: "x", path: "C:\\test\\x", hasChildren: false }] });
    useApp.setState({ files: [] });
    expect(names()).toEqual({ lead: null, selected: [] });
  });

  test("stacked: the stack's top photo, the stack chosen whole", () => {
    useApp.setState({ stacks: [["a", "b"]] });
    expect(names()).toEqual({ lead: "a.nef", selected: ["b.nef", "a.nef"] });
  });

  test("a filter ticked moves the keys' place, not the selection", () => {
    useApp.setState({ files: [a, b, { ...c, rating: 3 }, d] });
    useApp.setState({ filters: { ...NO_FILTERS, rating: ["★★★"] } });
    expect(names()).toEqual({ lead: "c.nef", selected: ["b.nef"] });
  });

  test("Shift+click whose start is gone chooses only the photo clicked", () => {
    useApp.setState({ anchor: "C:\\test\\gone.nef" });
    useApp.getState().select([a, b, c, d], 3, "range");
    expect(names()).toEqual({ lead: "d.nef", selected: ["d.nef"] });
  });

  test("the loupe's keys act on the photo it shows, not on all that are chosen", () => {
    useApp.setState({ selected: new Set([a.path, b.path, c.path]) });
    expect(chosenNow().length).toBe(3);
    useApp.setState({ loupe: true });
    expect(chosenNow().map((f) => f.name)).toEqual(["b.nef"]);
  });

  test("Ctrl+A gives the keys a place when they had none", () => {
    useApp.getState().clearSelection();
    useApp.getState().selectAll(gridNow());
    expect(names().lead).toBe("a.nef");
  });
});

describe("saved settings", () => {

  test("a choice added since the settings were saved starts at its default; saved ones are kept", () => {
    const current = useApp.getState();
    const saved = { thumbSize: 200, importOptions: { dest: "D:\\Photos" }, pasteChoice: { Crop: true } };
    const merged = mergeSaved(saved, current);
    expect(merged.thumbSize).toBe(200);
    expect(merged.importOptions).toEqual({ ...IMPORT_DEFAULTS, dest: "D:\\Photos" });
    expect(merged.pasteChoice).toEqual({ Crop: true });
    expect(mergeSaved({}, current).pasteChoice).toEqual({});
  });
});
