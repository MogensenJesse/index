import { expect, test } from "vitest";
import { file } from "../testing";
import { pastedOnto } from "./PasteDialog";

test("a paste marks the DNGs it changed, not the ones that failed nor other files", () => {
  const targets = [file("a.dng"), file("ab.dng"), file("c.dng"), file("d.NEF")];
  const marked = pastedOnto(targets, ["a.dng: read-only", "d.NEF: in use"]).map((f) => f.name);
  expect(marked).toEqual(["ab.dng", "c.dng"]);
});
