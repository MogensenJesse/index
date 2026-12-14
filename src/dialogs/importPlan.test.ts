import { describe, expect, test } from "vitest";
import { file } from "../testing";
import { FOLDER_CHOICES, IMPORT_DEFAULTS, NAME_CHOICES, byDay, commonFolder, exampleOf, existingNames, folderOf, foldersOf, importProblem, nameOf, planImport } from "./importPlan";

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

  test("photos by day, oldest first; the example is the first one's place under the destination", () => {
    const days = byDay([next, nef, jpg]);
    expect(days.map((d) => d.files.map((f) => f.name))).toEqual([["DSC_0001.NEF", "DSC_0001.JPG"], ["DSC_0002.NEF"]]);
    expect(days[0].label).toContain("2026");
    expect(exampleOf(planImport([nef], o), o)).toBe("2026 08 Schotland\\_RAW\\20260818_0001.NEF");
    expect(exampleOf([], o)).toBeUndefined();
  });

  test("names already in a folder count whatever their case", () => {
    const existing = existingNames(["D:\\Photos\\2026 08 Schotland\\_RAW"], [["20260818_0001.nef"]]);
    expect(planImport([nef], o, existing)[0].to).toBe("D:\\Photos\\2026 08 Schotland\\_RAW\\20260818_0002.NEF");
  });

  test("afterwards, the folder that holds all the photos opens", () => {
    expect(commonFolder(["D:\\Photos\\2026 08 Schotland\\_RAW"])).toBe("D:\\Photos\\2026 08 Schotland\\_RAW");
    expect(commonFolder(["D:\\Photos\\2026 08 Schotland\\_RAW", "D:\\photos\\2026 09 Schotland\\_RAW"])).toBe("D:\\Photos");
    expect(commonFolder(["D:\\2026-08-18", "D:\\2026-08-19"])).toBe("D:\\");
    expect([commonFolder(["C:\\A", "D:\\A"]), commonFolder([])]).toEqual([null, null]);
  });

  test("each choice makes what its label says, the custom name in folders and file names", () => {
    const folders = FOLDER_CHOICES.map((c) => folderOf(nef, { ...o, folderTemplate: c.template }).slice("D:\\Photos\\".length));
    expect(folders).toEqual(["Schotland", "20260818", "2026-08-18", "2026\\2026-08-18", "2026\\08", "2026 08 Schotland", "2026 08 Schotland\\_RAW"]);
    expect(NAME_CHOICES.map((c) => nameOf(nef, { ...o, template: c.template }, 7))).toEqual([
      "20260818_0007",
      `20260818_${nameOf(nef, { ...o, template: "{time}" }, 7)}`,
      "Schotland_0007",
      "20260818_Schotland_0007",
      "20260818_DSC_0001",
    ]);
    expect(importProblem(planImport([nef], o), { ...o, name: "", template: "{shoot}_{n}" })).toBe("Type a custom name: the file names use it");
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
