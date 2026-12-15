import { expect, test } from "vitest";
import { file } from "../testing";
import { byGroup, pastedOnto } from "./PasteDialog";

test("a paste marks the DNGs it changed, not the ones that failed nor other files", () => {
  const targets = [file("a.dng"), file("ab.dng"), file("c.dng"), file("d.NEF")];
  const marked = pastedOnto(targets, ["a.dng: read-only", "d.NEF: in use"]).map((f) => f.name);
  expect(marked).toEqual(["ab.dng", "c.dng"]);
});

test("settings group under their panel group, in the order copied", () => {
  const groups = byGroup([["Light", "Exposure", true], ["Light", "Contrast", true], ["Crop", "Crop", false]]);
  expect(groups.map(([g, parts]) => [g, parts.map((p) => p[1])])).toEqual([["Light", ["Exposure", "Contrast"]], ["Crop", ["Crop"]]]);
});
