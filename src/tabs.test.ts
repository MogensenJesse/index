import { beforeEach, describe, expect, test, vi } from "vitest";
import { file } from "./testing";

// The backend: each folder holds one photo named after it; everything else answers nothing.
vi.mock("./api", () => ({
  api: new Proxy({}, {
    get: (_, name) => async (path: string) =>
      name === "listFiles" ? [file(`${path.slice(-1)}.nef`, { path: `${path}\\${path.slice(-1)}.nef` })] : name === "subfolders" || name === "loadStacks" ? [] : name === "loadFilters" ? {} : undefined,
  }),
}));
const { NO_FILTERS } = await import("./arrange");
const { tabFolder, useApp } = await import("./store");

const s = () => useApp.getState();
const shown = () => ({ folder: s().folder, files: s().files.map((f) => f.name), selected: [...s().selected], search: s().search, rating: s().filters.rating });
const folders = () => s().tabs.map((t) => tabFolder(s(), t));

describe("tabs", () => {
  beforeEach(async () => {
    useApp.setState({ tabs: [{ id: 0, folder: null }], tab: 0, folder: null });
    await s().open("C:\\a");
  });

  test("each tab keeps its folder, selection, search and filters", async () => {
    s().selectPaths(["C:\\a\\a.nef"]);
    s().setSearch("a");
    await s().newTab("C:\\b");
    expect(folders()).toEqual(["C:\\a", "C:\\b"]);
    expect(shown()).toEqual({ folder: "C:\\b", files: ["b.nef"], selected: [], search: "", rating: [] });
    s().toggleFilter("rating", "3");
    await s().stepTab(1); // round to the first
    expect(shown()).toEqual({ folder: "C:\\a", files: ["a.nef"], selected: ["C:\\a\\a.nef"], search: "a", rating: [] });
    await s().switchTab(1);
    expect(shown()).toEqual({ folder: "C:\\b", files: ["b.nef"], selected: [], search: "", rating: ["3"] });
    useApp.setState({ filters: NO_FILTERS });
  });

  test("a new tab opens the folder in front, next to it", async () => {
    await s().newTab("C:\\b");
    await s().switchTab(0);
    await s().newTab();
    expect(folders()).toEqual(["C:\\a", "C:\\a", "C:\\b"]);
    expect(s().tab).toBe(2);
    expect(s().back).toEqual([]); // its own history
  });

  test("favorites, tabs and history follow a folder that's renamed or moved", async () => {
    await s().open("C:\\a\\b");
    await s().newTab("C:\\c");
    useApp.setState({ pinned: ["C:\\a", "C:\\c"], outdated: { "C:\\a\\b\\x.dng": { at: 1, was: "1" } } });
    s().pathsMoved([["C:\\a", "C:\\z"]], false);
    expect([s().pinned, folders(), Object.keys(s().outdated)]).toEqual([["C:\\z", "C:\\c"], ["C:\\z\\b", "C:\\c"], ["C:\\z\\b\\x.dng"]]);
    await s().switchTab(0);
    expect([s().folder, s().back.at(-1), s().files.map((f) => f.path)]).toEqual(["C:\\z\\b", "C:\\z", ["C:\\z\\b\\b.nef"]]);
    s().pathsMoved([["C:\\z\\b", "C:\\b"]], false); // the open one
    expect(s().folder).toBe("C:\\b");
    useApp.setState({ pinned: [], outdated: {} });
  });

  test("a dragged tab takes its new place; the one in front stays in front", async () => {
    await s().newTab("C:\\b");
    await s().newTab("C:\\c");
    s().moveTab(2, 0);
    expect([folders(), s().folder]).toEqual([["C:\\c", "C:\\a", "C:\\b"], "C:\\c"]);
    s().moveTab(2, 2);
    expect(folders()).toEqual(["C:\\a", "C:\\b", "C:\\c"]);
  });

  test("closing others or those to the right keeps the clicked tab, shown if the one in front went", async () => {
    await s().newTab("C:\\b");
    await s().newTab("C:\\c");
    await s().newTab("C:\\d", 0); // right after the first
    expect(folders()).toEqual(["C:\\a", "C:\\d", "C:\\b", "C:\\c"]);
    await s().switchTab(1);
    await s().closeTabs([1, 2]); // to the right of d: b (in front) and c
    expect([folders(), s().folder]).toEqual([["C:\\a", "C:\\d"], "C:\\d"]);
    await s().closeTabs([3]); // others of a
    expect([folders(), s().folder]).toEqual([["C:\\a"], "C:\\a"]);
    await s().closeTabs([0]);
    expect(folders()).toEqual(["C:\\a"]);
  });

  test("closing the tab in front shows its neighbour; the last one stays", async () => {
    await s().newTab("C:\\b");
    await s().newTab("C:\\c");
    await s().switchTab(1);
    await s().closeTab(1);
    expect([folders(), s().folder]).toEqual([["C:\\a", "C:\\c"], "C:\\c"]);
    await s().closeTab(2);
    expect([folders(), s().folder]).toEqual([["C:\\a"], "C:\\a"]);
    await s().closeTab(0);
    expect(folders()).toEqual(["C:\\a"]);
  });
});
