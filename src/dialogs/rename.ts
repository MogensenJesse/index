// Batch rename's rules: the template, names Windows accepts, and clashes. Pure functions, tested in rename.test.ts.
import type { FileEntry } from "../api";
import { taken } from "../arrange";
import { stemOf, withoutExt } from "../format";

const pad = (n: number, digits = 2) => String(n).padStart(digits, "0");

/** Why Windows won't take this name, or null. The same rules as the Rust side (rename.rs), which checks again. */
export function invalid(name: string) {
  if (!name.trim()) return "is empty";
  if (/[\\/:*?"<>|\u0000-\u001f]/.test(name)) return 'has \\ / : * ? " < > | in it';
  if (/[. ]$/.test(name) || name.startsWith(" ")) return "starts with a space or ends with a dot or space";
  if (/^(con|prn|aux|nul|com\d|lpt\d)$/i.test(name)) return "is reserved by Windows";
  return null;
}

/** {name}, {date} (YYYYMMDD taken), {time} (HHMMSS) and {n} (the sequence number) filled in. */
export function fill(template: string, f: FileEntry, n: number, digits: number) {
  const t = new Date(taken(f) * 1000);
  return template
    .split("{name}").join(withoutExt(f.name))
    .split("{date}").join(`${t.getFullYear()}${pad(t.getMonth() + 1)}${pad(t.getDate())}`)
    .split("{time}").join(`${pad(t.getHours())}${pad(t.getMinutes())}${pad(t.getSeconds())}`)
    .split("{n}").join(pad(n, digits));
}

/** One name change: every file of a stem (a NEF and its JPEG) gets the one new stem. */
export interface Rename {
  files: FileEntry[];
  old: string;
  next: string;
}

/** The renames for these files in their order, numbered from `start`. */
export function planRenames(files: FileEntry[], template: string, start: number, digits: number): Rename[] {
  const byStem = new Map<string, FileEntry[]>();
  for (const f of files) byStem.set(stemOf(f.name), [...(byStem.get(stemOf(f.name)) ?? []), f]);
  return [...byStem.values()].map((g, i) => ({ files: g, old: withoutExt(g[0].name), next: fill(template, g[0], start + i, digits) }));
}

/** A file's new name: the new stem with the file's own extension. */
export const renamed = (r: Rename, f: FileEntry) => r.next + f.name.slice(r.old.length);

/** Why the plan can't run, or null: a name Windows refuses, two photos with one name, or a name another file in the
 * folder already has. */
export function problem(plan: Rename[], folder: FileEntry[]): string | null {
  for (const r of plan) {
    const why = invalid(r.next);
    if (why) return `"${r.next}" ${why}`;
  }
  const seen = new Set<string>();
  for (const r of plan) {
    if (seen.has(r.next.toLowerCase())) return `Two photos would both be named "${r.next}": add {n}`;
    seen.add(r.next.toLowerCase());
  }
  const leaving = new Set(plan.map((r) => r.old.toLowerCase()));
  const staying = new Set(folder.filter((f) => !leaving.has(stemOf(f.name))).map((f) => f.name.toLowerCase()));
  for (const r of plan) {
    const clash = r.files.map((f) => renamed(r, f)).find((n) => staying.has(n.toLowerCase()));
    if (clash) return `${clash} already exists`;
  }
  return null;
}
