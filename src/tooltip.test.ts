import { describe, expect, test } from "vitest";
import { place } from "./components/Tooltip";

const view = { width: 800, height: 600 };
const size = { width: 100, height: 24 };

describe("tooltip placement", () => {
  test("centred below the element", () => {
    expect(place({ left: 300, top: 100, right: 340, bottom: 128 }, size, view)).toEqual({ x: 270, y: 134 });
  });
  test("above it when there's no room below", () => {
    expect(place({ left: 300, top: 560, right: 340, bottom: 588 }, size, view)).toEqual({ x: 270, y: 530 });
  });
  test("inside the window at the edges", () => {
    expect(place({ left: 0, top: 10, right: 20, bottom: 30 }, size, view).x).toBe(6);
    expect(place({ left: 780, top: 10, right: 800, bottom: 30 }, size, view).x).toBe(694);
  });
});
