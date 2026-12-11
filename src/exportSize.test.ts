import { expect, test } from "vitest";
import { parseSize } from "./exportSize";

test("reads Figma-style sizes", () => {
  expect(parseSize("1x")).toEqual({ kind: "full" });
  expect(parseSize(" 0,5X ")).toEqual({ kind: "scale", value: 0.5 });
  expect(parseSize("1600w")).toEqual({ kind: "width", value: 1600 });
  expect(parseSize("1200h")).toEqual({ kind: "height", value: 1200 });
  expect(parseSize("2048px")).toEqual({ kind: "edge", value: 2048 });
  expect(parseSize("1080")).toEqual({ kind: "edge", value: 1080 });
});

test("refuses what it can't read", () => {
  for (const bad of ["", "big", "0x", "0px", "10.5px", "-2x", "2 x 3"]) expect(parseSize(bad)).toBeNull();
});
