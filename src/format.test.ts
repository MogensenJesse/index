import { describe, expect, test } from "vitest";
import { basename, cleanPath, movedPath, clock, crumbs, formatBytes, plural, stemOf, typeOf, withoutExt } from "./format";

describe("format", () => {
  test("plural says 1 photo, not 1 photos", () => {
    expect([plural(0, "photo"), plural(1, "photo"), plural(2, "photo"), plural(1, "stack"), plural(3, "match", "matches")]).toEqual([
      "0 photos",
      "1 photo",
      "2 photos",
      "1 stack",
      "3 matches",
    ]);
  });

  test("bytes count in 1024s, like Explorer", () => {
    expect([formatBytes(0), formatBytes(512), formatBytes(1536), formatBytes(30_828_544), formatBytes(5 * 1024 ** 3)]).toEqual([
      "0 B",
      "512 B",
      "1.5 KB",
      "29.4 MB",
      "5.0 GB",
    ]);
  });

  test("names: base, stem, type", () => {
    expect(basename("C:\\Photos\\a.NEF")).toBe("a.NEF");
    expect(basename("a.NEF")).toBe("a.NEF");
    expect(withoutExt("a.b.NEF")).toBe("a.b");
    expect(stemOf("20260420_0139.NEF")).toBe("20260420_0139");
    expect(stemOf("IMG.JPG")).toBe("img");
    expect([typeOf("a.jpg"), typeOf("Makefile")]).toEqual(["JPG", "FILE"]);
  });

  test("crumbs start at the drive", () => {
    expect(crumbs("C:\\Users\\me")).toEqual([
      { name: "C:", path: "C:\\" },
      { name: "Users", path: "C:\\Users" },
      { name: "me", path: "C:\\Users\\me" },
    ]);
  });

  test("a path follows its folder, or its own new name, and no other", () => {
    const folder: [string, string][] = [["C:\\Photos\\a", "D:\\b"]];
    expect(["C:\\photos\\A", "C:\\Photos\\a\\x.dng", "C:\\Photos\\a.b\\x.dng", "C:\\Photos"].map((p) => movedPath(p, folder)))
      .toEqual(["D:\\b", "D:\\b\\x.dng", "C:\\Photos\\a.b\\x.dng", "C:\\Photos"]);
    // Names swapped at once: each moves once.
    const stems: [string, string][] = [["C:\\x\\a", "C:\\x\\b"], ["C:\\x\\b", "C:\\x\\a"]];
    expect(["C:\\x\\a.DNG", "C:\\x\\b.dng", "C:\\x\\a\\1.dng", "C:\\x\\ab.dng"].map((p) => movedPath(p, stems, true)))
      .toEqual(["C:\\x\\b.DNG", "C:\\x\\a.dng", "C:\\x\\a\\1.dng", "C:\\x\\ab.dng"]);
  });

  test("pasted paths are cleaned up", () => {
    expect(cleanPath('"C:/Photos/2026/"')).toBe("C:\\Photos\\2026");
    expect(cleanPath("d:")).toBe("d:\\");
    expect(cleanPath("C:\\")).toBe("C:\\");
  });

  test("a video's length shows as a clock", () => {
    expect([clock(0.85), clock(17.92), clock(750), clock(3723.9)]).toEqual(["0:00", "0:17", "12:30", "1:02:03"]);
  });
});

test("a network path's crumbs start at its share", () => {
  expect(crumbs("\\\\nas\\photos\\2026")).toEqual([
    { name: "\\\\nas\\photos", path: "\\\\nas\\photos" },
    { name: "2026", path: "\\\\nas\\photos\\2026" },
  ]);
  expect(crumbs("C:\\Users\\me").map((c) => c.path)).toEqual(["C:\\", "C:\\Users", "C:\\Users\\me"]);
});
