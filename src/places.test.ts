import { describe, expect, test } from "vitest";
import type { Places } from "./api";
import { placeKind } from "./places";

const places: Places = {
  drives: [{ path: "C:\\", kind: "fixed" }, { path: "Z:\\", kind: "network" }],
  known: [["C:\\Users\\sam", "home"], ["C:\\Users\\sam\\Pictures", "pictures"]],
};

describe("placeKind", () => {
  test("drives by their kind, with or without the trailing backslash", () => {
    expect(placeKind("C:\\", places)).toBe("fixed");
    expect(placeKind("z:", places)).toBe("network");
  });

  test("known folders, any letter case", () => {
    expect(placeKind("C:\\Users\\sam", places)).toBe("home");
    expect(placeKind("c:\\users\\SAM\\pictures\\", places)).toBe("pictures");
  });

  test("sync folders right in the home folder are cloud; anything else is a plain folder", () => {
    expect(placeKind("C:\\Users\\sam\\QSync", places)).toBe("cloud");
    expect(placeKind("C:\\Users\\sam\\OneDrive - Studio", places)).toBe("cloud");
    expect(placeKind("C:\\Users\\sam\\Pictures\\QSync", places)).toBeNull();
    expect(placeKind("C:\\Users\\sam\\Pictures\\2023", places)).toBeNull();
    expect(placeKind("C:\\Users\\sam", null)).toBeNull();
  });
});
