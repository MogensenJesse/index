import { beforeEach, describe, expect, test } from "vitest";
import type { FileEntry } from "./api";
import { file as photo } from "./testing";
import { IMPORT_DEFAULTS } from "./dialogs/importPlan";
import { filledIn, gridNow, mergeSaved, migrateSaved, nextPhoto, unchanged, useApp } from "./store";

const items = ["a", "b", "c", "d", "e"].map((p) => ({ path: p }));
const state = () => {
  const s = useApp.getState();
  return { selected: [...s.selected].sort().join(""), anchor: s.anchor, lead: s.lead };
};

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

describe("saved settings", () => {

  test("settings from before version 1 turn DNG on and name the custom folder {shoot}", () => {
    const old = { importOptions: { ...IMPORT_DEFAULTS, dng: false, folderTemplate: "{yyyy} {mm} {name}\\_RAW" } };
    const now = migrateSaved(old, 0);
    expect(now.importOptions.dng).toBe(true);
    expect(now.importOptions.folderTemplate).toBe("{yyyy} {mm} {shoot}\\_RAW");
  });

  test("paste choices per group, from before version 2, give way to the safe default", () => {
    const now = migrateSaved({ thumbSize: 200, pasteOff: ["Crop"] }, 1);
    expect(now).toEqual({ thumbSize: 200 });
  });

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
