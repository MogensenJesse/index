import { describe, expect, test } from "vitest";
import { file } from "../testing";
import { IMPORT_DEFAULTS, folderOf, foldersOf, importProblem, planImport } from "./importPlan";

describe("getting photos from a card", () => {
  const card = (name: string, created: string, folder = "100NIKON") => ({ ...file(name, { created }), path: `E:\\DCIM\\${folder}\\${name}` });
  const nef = card("DSC_0001.NEF", "2026-08-18 20:57:31");
  const jpg = card("DSC_0001.JPG", "2026-08-18 20:57:31");
  const next = card("DSC_0002.NEF", "2026-08-19 09:00:00");
  const sameName = card("DSC_0001.NEF", "2026-08-19 10:00:00", "101NIKON");
  const o = { ...IMPORT_DEFAULTS, dest: "D:\\Photos\\", name: "Schotland" };

  test("dated subfolders from the template", () => {
    expect(folderOf(nef, o)).toBe("D:\\Photos\\2026 08 Schotland\\_RAW");
    expect(folderOf(nef, { ...o, name: "" })).toBe("D:\\Photos\\2026 08\\_RAW");
    expect(folderOf(nef, { ...o, folderTemplate: "{yyyy}/{mm}-{dd}" })).toBe("D:\\Photos\\2026\\08-18");
    expect(folderOf(nef, { ...o, subfolders: false })).toBe("D:\\Photos");
  });

  test("a RAW+JPEG pair shares one new name; the same camera name in another card folder doesn't", () => {
    const plan = planImport([next, sameName, jpg, nef], o);
    expect(plan.map((c) => c.to)).toEqual([
      "D:\\Photos\\2026 08 Schotland\\_RAW\\20260818_0001.JPG",
      "D:\\Photos\\2026 08 Schotland\\_RAW\\20260818_0001.NEF",
      "D:\\Photos\\2026 08 Schotland\\_RAW\\20260819_0002.NEF",
      "D:\\Photos\\2026 08 Schotland\\_RAW\\20260819_0003.NEF",
    ]);
    expect(foldersOf(plan)).toEqual(["D:\\Photos\\2026 08 Schotland\\_RAW"]);
  });

  test("numbers already taken in the folder are skipped; without {n} or renaming, _2 is added", () => {
    const existing = new Map([["d:\\photos\\2026 08 schotland\\_raw", new Set(["20260818_0001.nef", "dsc_0001.nef"])]]);
    expect(planImport([nef, jpg], o, existing).map((c) => c.to.split("\\").pop())).toEqual(["20260818_0002.JPG", "20260818_0002.NEF"]);
    expect(planImport([nef], { ...o, rename: false }, existing).map((c) => c.to.split("\\").pop())).toEqual(["DSC_0001_2.NEF"]);
    expect(planImport([nef, next], { ...o, template: "trip" }).map((c) => c.to.split("\\").pop())).toEqual(["trip.NEF", "trip_2.NEF"]);
  });

  test("no destination, or a name Windows refuses, stops it", () => {
    expect(importProblem(planImport([nef], o), { ...o, dest: "" })).toBe("Choose where the photos go");
    expect(importProblem(planImport([nef], { ...o, name: "a:b" }), { ...o, name: "a:b" })).toBe('"2026 08 a:b" has \\ / : * ? " < > | in it');
    expect(importProblem(planImport([nef], o), o)).toBeNull();
  });
});
