import { describe, expect, test } from "vitest";
import { file } from "../testing";
import { fill, invalid, planRenames, problem, renamed } from "./rename";

describe("batch rename", () => {
  const nef = file("20260420_0139.NEF", { created: "2026-04-20 01:39:05" });
  const jpg = file("20260420_0139.JPG", { created: "2026-04-20 01:39:05" });
  const other = file("IMG_7.jpg", { created: "2026-04-21 12:00:00" });

  test("the template fills in name, date, time and number", () => {
    expect(fill("{date}_{time}_{n}", nef, 7, 3)).toBe("20260420_013905_007");
    expect(fill("trip-{name}", nef, 1, 1)).toBe("trip-20260420_0139");
  });

  test("names Windows refuses", () => {
    expect([invalid(""), invalid("a:b"), invalid("trailing."), invalid("CON"), invalid("com1"), invalid("fine")]).toEqual([
      "is empty",
      'has \\ / : * ? " < > | in it',
      "starts with a space or ends with a dot or space",
      "is reserved by Windows",
      "is reserved by Windows",
      null,
    ]);
  });

  test("a RAW+JPEG pair gets one new name", () => {
    const plan = planRenames([nef, jpg, other], "x_{n}", 1, 2);
    expect(plan.map((r) => [r.old, r.next, r.files.map((f) => renamed(r, f))])).toEqual([
      ["20260420_0139", "x_01", ["x_01.NEF", "x_01.JPG"]],
      ["IMG_7", "x_02", ["x_02.jpg"]],
    ]);
    expect(problem(plan, [nef, jpg, other])).toBeNull();
  });

  test("clashes are caught before anything is renamed", () => {
    expect(problem(planRenames([nef, other], "same", 1, 1), [nef, other])).toBe('Two photos would both be named "same": add {n}');
    // IMG_7.jpg stays, so the NEF+JPG pair can't become IMG_7.
    expect(problem(planRenames([nef, jpg], "IMG_7", 1, 1), [nef, jpg, other])).toBe("IMG_7.JPG already exists");
    expect(problem(planRenames([nef], "bad?", 1, 1), [nef])).toBe('"bad?" has \\ / : * ? " < > | in it');
  });
});
