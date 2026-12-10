// From Graphene (src/lib/scrollbars.test.ts): the thumb maths.
import { expect, test } from "vitest";
import { scrollTopAfterDrag, thumbMetrics } from "./scrollbars";

test("nothing scrolls, no thumb", () => {
  expect(thumbMetrics(0, 500, 500, 496)).toBeNull();
  expect(thumbMetrics(0, 500, 501, 496)).toBeNull();
  expect(thumbMetrics(0, 500, 900, 0)).toBeNull();
});

test("the thumb is as long as the visible share of the content, never under 28px", () => {
  expect(thumbMetrics(0, 500, 1000, 496)).toEqual({ size: 248, offset: 0 });
  expect(thumbMetrics(0, 500, 100000, 496)?.size).toBe(28);
});

test("the thumb rides from the top of the track to its bottom with the scroll", () => {
  expect(thumbMetrics(0, 500, 1000, 496)?.offset).toBe(0);
  expect(thumbMetrics(250, 500, 1000, 496)?.offset).toBe(124);
  expect(thumbMetrics(500, 500, 1000, 496)?.offset).toBe(496 - 248);
  // overscroll (elastic or a late resize) stays on the track
  expect(thumbMetrics(900, 500, 1000, 496)?.offset).toBe(248);
  expect(thumbMetrics(-40, 500, 1000, 496)?.offset).toBe(0);
});

test("dragging the thumb by its whole room scrolls the whole way, and never past the ends", () => {
  // 1000 of content in 500 of view, thumb 248 in a track of 496: 248 px of room for 500 px of scroll
  expect(scrollTopAfterDrag(0, 248, 500, 1000, 248, 496)).toBe(500);
  expect(scrollTopAfterDrag(0, 124, 500, 1000, 248, 496)).toBe(250);
  expect(scrollTopAfterDrag(100, 9999, 500, 1000, 248, 496)).toBe(500);
  expect(scrollTopAfterDrag(100, -9999, 500, 1000, 248, 496)).toBe(0);
  // a thumb that fills the track cannot move
  expect(scrollTopAfterDrag(7, 50, 500, 1000, 496, 496)).toBe(7);
});
