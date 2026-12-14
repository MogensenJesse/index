// Get photos from a card: which folder each photo goes to and what it's called. Pure functions, tested in
// importPlan.test.ts; import.rs copies.
import type { FileEntry } from "../api";
import { taken } from "../arrange";
import { stemOf, withoutExt } from "../format";
import { fill, invalid } from "./rename";

export interface ImportOptions {
  /** The folder the photos go to (or their dated subfolders in it). */
  dest: string;
  subfolders: boolean;
  /** {yyyy} {mm} {dd} from each photo's shot date and {name} for `name`; \ makes a folder in a folder. */
  folderTemplate: string;
  name: string;
  rename: boolean;
  /** As Batch rename: {name} (the camera's), {date}, {time} and {n}, from `start` with `digits` digits. */
  template: string;
  start: number;
  digits: number;
  /** Raw files become DNGs after copying (originals into Originals\). */
  dng: boolean;
}

export const IMPORT_DEFAULTS: ImportOptions = {
  dest: "",
  subfolders: true,
  folderTemplate: "{yyyy} {mm} {name}\\_RAW",
  name: "",
  rename: true,
  template: "{date}_{n}",
  start: 1,
  digits: 4,
  dng: false,
};

/** One file to copy: from the card to its full new path. */
export interface Copy {
  from: FileEntry;
  to: string;
}

const pad = (n: number) => String(n).padStart(2, "0");
const base = (o: ImportOptions) => o.dest.replace(/[\\/]+$/, "");
const dirOf = (path: string) => path.slice(0, path.lastIndexOf("\\"));

/** The folder a photo goes to: the destination, or its dated subfolder there. Spaces left by an empty {name} go. */
export function folderOf(f: FileEntry, o: ImportOptions) {
  if (!o.subfolders) return base(o);
  const t = new Date(taken(f) * 1000);
  const rel = o.folderTemplate
    .split("{yyyy}").join(String(t.getFullYear()))
    .split("{mm}").join(pad(t.getMonth() + 1))
    .split("{dd}").join(pad(t.getDate()))
    .split("{name}").join(o.name);
  const parts = rel.split(/[\\/]/).map((p) => p.replace(/\s+/g, " ").trim()).filter(Boolean);
  return [base(o), ...parts].join("\\");
}

/**
 * Where each file goes, oldest first. A RAW and its JPEG (one name in one card folder) keep one name between them.
 * Never a name a file in the folder already has (`existing`: lower-case names per lower-case folder): with {n} the
 * number skips it, otherwise _2, _3 is added.
 */
export function planImport(files: FileEntry[], o: ImportOptions, existing = new Map<string, Set<string>>()): Copy[] {
  const groups = new Map<string, FileEntry[]>();
  for (const f of [...files].sort((a, b) => taken(a) - taken(b) || a.path.localeCompare(b.path))) {
    const key = `${dirOf(f.path)}\\${stemOf(f.name)}`.toLowerCase();
    groups.set(key, [...(groups.get(key) ?? []), f]);
  }
  const used = new Map<string, Set<string>>();
  const namesIn = (folder: string) => {
    const k = folder.toLowerCase();
    if (!used.has(k)) used.set(k, new Set(existing.get(k)));
    return used.get(k)!;
  };
  const ext = (f: FileEntry) => f.name.slice(withoutExt(f.name).length);
  let n = o.start;
  const out: Copy[] = [];
  for (const group of groups.values()) {
    const folder = folderOf(group[0], o);
    const there = namesIn(folder);
    const free = (stem: string) => group.every((f) => !there.has((stem + ext(f)).toLowerCase()));
    let stem: string;
    if (o.rename && o.template.includes("{n}")) {
      while (!free((stem = fill(o.template, group[0], n, o.digits)))) n++;
      n++;
    } else {
      const wanted = o.rename ? fill(o.template, group[0], n, o.digits) : withoutExt(group[0].name);
      stem = wanted;
      for (let k = 2; !free(stem); k++) stem = `${wanted}_${k}`;
    }
    for (const f of group) {
      there.add((stem + ext(f)).toLowerCase());
      out.push({ from: f, to: `${folder}\\${stem}${ext(f)}` });
    }
  }
  return out;
}

/** Why the import can't start, or null: no destination, or a folder or file name Windows refuses. */
export function importProblem(plan: Copy[], o: ImportOptions): string | null {
  if (!base(o)) return "Choose where the photos go";
  for (const c of plan) {
    for (const part of c.to.slice(base(o).length + 1).split("\\")) {
      const why = invalid(part);
      if (why) return `"${part}" ${why}`;
    }
  }
  return null;
}

/** The folders a plan copies into, each once. */
export const foldersOf = (plan: Copy[]) => [...new Set(plan.map((c) => dirOf(c.to)))];
