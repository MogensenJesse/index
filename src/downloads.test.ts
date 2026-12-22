import { beforeEach, expect, test, vi } from "vitest";
import type { FileEntry } from "./api";
import { file } from "./testing";

// The backend: one folder whose listing each test sets, and what was asked to download.
let listing: FileEntry[] = [];
let asked: string[] = [];
let rating: string[] = [];
vi.mock("./api", () => ({
  api: new Proxy({}, {
    get: (_, name) => async (arg: unknown) => {
      if (name === "listFiles") return listing;
      if (name === "loadFilters") return { rating };
      if (name === "download") asked = (arg as string[]).map((p) => p.slice(p.lastIndexOf("\\") + 1));
      return ["subfolders", "loadStacks"].includes(name as string) ? [] : undefined;
    },
  }),
}));
const { useApp } = await import("./store");

const s = () => useApp.getState();
beforeEach(() => {
  [listing, asked, rating] = [[], [], []];
  useApp.setState({ tabs: [{ id: 0, folder: null }], tab: 0, folder: null, fetchedFor: null, fetching: {}, downloadMode: "all" });
});

test("Downloads: all takes the photos the filters hide too, after those shown", async () => {
  rating = ["★★★"];
  listing = [file("a.jpg", { online: true }), file("b.jpg", { online: true, rating: 3 }), file("c.jpg")];
  await s().open("C:\\x");
  s().setDownloadMode("all"); // the filters have loaded
  expect(asked).toEqual(["b.jpg", "a.jpg"]);
});

test("photos that come in later join the queue; one you made online-only yourself doesn't", async () => {
  listing = [file("a.jpg", { online: true }), file("b.jpg")];
  await s().open("C:\\x");
  expect(asked).toEqual(["a.jpg"]);
  listing = [...listing.slice(0, 1), file("b.jpg", { online: true }), file("c.jpg", { online: true })];
  await s().refresh();
  expect(asked).toEqual(["a.jpg", "c.jpg"]);
  asked = [];
  s().onDownload({ path: "C:\\test\\a.jpg", state: "failed" });
  await s().refresh();
  expect(asked).toEqual([]);
});

test("a passing notice leaves by itself; an error stays until dismissed", () => {
  vi.useFakeTimers();
  s().notify("Moved 1 item");
  vi.advanceTimersByTime(5000);
  expect(s().notice).toBeNull();
  s().notify("2 photos not changed", true, undefined, { list: ["a", "b"] });
  vi.advanceTimersByTime(60_000);
  expect(s().notice?.list).toEqual(["a", "b"]);
  s().dismissNotice();
  expect(s().notice).toBeNull();
  vi.useRealTimers();
});
