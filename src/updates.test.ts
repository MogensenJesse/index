import { expect, test } from "vitest";
import { compareVersions, releasesBetween } from "./updates";

test("versions compare by number, with or without a v", () => {
  expect(compareVersions("0.10.0", "0.9.3")).toBe(1);
  expect(compareVersions("v1.2.0", "1.2")).toBe(0);
  expect(compareVersions("1.2.0", "1.2.1")).toBe(-1);
});

test("the notes are the published releases since this version, up to the update, newest first", () => {
  const r = (tag_name: string, extra = {}) => ({ tag_name, body: tag_name, draft: false, prerelease: false, ...extra });
  const releases = [r("v0.3.0"), r("v0.1.0"), r("v0.4.0", { draft: true }), r("v0.2.1"), r("v0.2.0", { prerelease: true }), r("v0.5.0")];
  expect(releasesBetween(releases, "0.1.0", "0.4.0").map((x) => x.version)).toEqual(["0.3.0", "0.2.1"]);
});
