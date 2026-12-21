import { expect, test } from "vitest";
import { file } from "../testing";
import type { Part } from "../api";
import { pastedOnto } from "../actions";
import { byGroup, columns, presetOf, remembered } from "./PasteDialog";

test("a paste marks the DNGs it changed, not the ones that failed nor other files", () => {
  const targets = [file("a.dng"), file("ab.dng"), file("c.dng"), file("d.NEF")];
  const marked = pastedOnto(targets, ["a.dng: read-only", "d.NEF: in use"]).map((f) => f.name);
  expect(marked).toEqual(["ab.dng", "c.dng"]);
});

test("settings group under their panel group, in the order copied", () => {
  const groups = byGroup([["Light", "Exposure", true], ["Light", "Contrast", true], ["Crop", "Crop", false]]);
  expect(groups.map(([g, parts]) => [g, parts.map((p) => p[1])])).toEqual([["Light", ["Exposure", "Contrast"]], ["Crop", ["Crop"]]]);
});

test("hand choices are remembered, except for masks: another photo's Mask 1 is another mask", () => {
  const parts: Part[] = [["Light", "Exposure", true], ["Masks", "Mask “Sky”", false], ["Masks", "Older local adjustments", false]];
  expect(remembered({ Exposure: false, "Mask “Sky”": true, "Older local adjustments": true }, parts)).toEqual({ Exposure: false });
});

test("groups split over three columns in order, the first ones a group longer", () => {
  expect(columns([1, 2, 3, 4, 5, 6, 7])).toEqual([[1, 2, 3], [4, 5, 6], [7]]);
  expect(columns([1, 2])).toEqual([[1], [2], []]);
});

test("a preset shows while the ticks are its own, and not once one changes", () => {
  const parts: Part[] = [["Light", "Exposure", true], ["Crop", "Crop", false]];
  const presets = { Look: { Exposure: true }, "With crop": { Exposure: true, Crop: true } };
  expect(presetOf(presets, parts, {})).toBe("Look"); // Crop at its default (off), as Look leaves it
  expect(presetOf(presets, parts, { Crop: true })).toBe("With crop");
  expect(presetOf(presets, parts, { Exposure: false })).toBe("");
});
