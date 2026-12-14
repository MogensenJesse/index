// Get photos from a card: which folder each photo goes to and what it's called. Pure functions, tested in
// importPlan.test.ts; import.rs copies.
import type { FileEntry } from "../api";
import { taken } from "../arrange";
import { dirname, pad, stemOf, withoutExt } from "../format";
import { fill, invalid } from "./rename";

export interface ImportOptions {
  /** The folder the photos go to (or their dated subfolders in it). */
  dest: string;
  subfolders: boolean;
  /** {yyyy} {mm} {dd} from each photo's shot date and {shoot}, the custom name; \ makes a folder in a folder. */
  folderTemplate: string;
  /** The custom name: {shoot} in both templates. */
  name: string;
  rename: boolean;
  /** As Batch rename: {name} (the camera's), {date}, {time} and {n}, from `start` with `digits` digits; and {shoot}. */
  template: string;
  start: number;
  digits: number;
  /** Raw files become DNGs after copying (originals into Originals\). */
  dng: boolean;
  /** When the photos are in, Index opens their folder. */
  openWhenDone: boolean;
}

export const IMPORT_DEFAULTS: ImportOptions = {
  dest: "",
  subfolders: true,
  folderTemplate: "{yyyy} {mm} {shoot}\\_RAW",
  name: "",
  rename: true,
  template: "{date}_{n}",
  start: 1,
  digits: 4,
  dng: true,
  openWhenDone: true,
};

/** A template under a name that says what it makes, as Bridge's Photo Downloader names them. */
export interface Choice {
  label: string;
  template: string;
}

/** The subfolder choices; Advanced… (the template itself) is the dialog's. */
export const FOLDER_CHOICES: Choice[] = [
  { label: "Custom name", template: "{shoot}" },
  { label: "Shot date (yyyymmdd)", template: "{yyyy}{mm}{dd}" },
  { label: "Shot date (yyyy-mm-dd)", template: "{yyyy}-{mm}-{dd}" },
  { label: "Shot year\\shot date (yyyy\\yyyy-mm-dd)", template: "{yyyy}\\{yyyy}-{mm}-{dd}" },
  { label: "Shot year\\month (yyyy\\mm)", template: "{yyyy}\\{mm}" },
  { label: "Shot month + custom name", template: "{yyyy} {mm} {shoot}" },
  { label: "Shot month + custom name\\_RAW", template: "{yyyy} {mm} {shoot}\\_RAW" },
];

/** The file name choices; Advanced… (the template itself) is the dialog's. */
export const NAME_CHOICES: Choice[] = [
  { label: "Shot date + number (yyyymmdd_0001)", template: "{date}_{n}" },
  { label: "Shot date and time (yyyymmdd_hhmmss)", template: "{date}_{time}" },
  { label: "Custom name + number", template: "{shoot}_{n}" },
  { label: "Shot date + custom name + number", template: "{date}_{shoot}_{n}" },
  { label: "Shot date + camera's name", template: "{date}_{name}" },
];

/** A photo's new name (without its extension) from the file name template. */
export const nameOf = (f: FileEntry, o: ImportOptions, n: number) => fill(o.template.split("{shoot}").join(o.name), f, n, o.digits);

/** One file to copy: from the card to its full new path. */
export interface Copy {
  from: FileEntry;
  to: string;
}

const base = (o: ImportOptions) => o.dest.replace(/[\\/]+$/, "");

/** The folder a photo goes to: the destination, or its dated subfolder there. Spaces left by an empty {shoot} go. */
export function folderOf(f: FileEntry, o: ImportOptions) {
  if (!o.subfolders) return base(o);
  const t = new Date(taken(f) * 1000);
  const rel = o.folderTemplate
    .split("{yyyy}").join(String(t.getFullYear()))
    .split("{mm}").join(pad(t.getMonth() + 1))
    .split("{dd}").join(pad(t.getDate()))
    .split("{shoot}").join(o.name);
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
    const key = `${dirname(f.path)}\\${stemOf(f.name)}`.toLowerCase();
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
      while (!free((stem = nameOf(group[0], o, n)))) n++;
      n++;
    } else {
      const wanted = o.rename ? nameOf(group[0], o, n) : withoutExt(group[0].name);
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

/** Why the import can't start, or null: no destination, no custom name for file names that use one, or a folder or
 * file name Windows refuses. */
export function importProblem(plan: Copy[], o: ImportOptions): string | null {
  if (!base(o)) return "Choose where the photos go";
  if (o.rename && o.template.includes("{shoot}") && !o.name.trim()) return "Type a custom name: the file names use it";
  for (const c of plan) {
    for (const part of c.to.slice(base(o).length + 1).split("\\")) {
      const why = invalid(part);
      if (why) return `"${part}" ${why}`;
    }
  }
  return null;
}

/** The folder that holds all of these: the one folder, or the nearest folder they're all in; null on several drives. */
export function commonFolder(folders: string[]) {
  const [first, ...rest] = folders.map((f) => f.split("\\"));
  if (!first) return null;
  let n = first.length;
  for (const p of rest) {
    let i = 0;
    while (i < n && i < p.length && p[i].toLowerCase() === first[i].toLowerCase()) i++;
    n = i;
  }
  const path = first.slice(0, n).join("\\");
  return /^[a-z]:$/i.test(path) ? `${path}\\` : path || null;
}

/** The folders a plan copies into, each once. */
export const foldersOf = (plan: Copy[]) => [...new Set(plan.map((c) => dirname(c.to)))];

/** The names already in each folder (as namesIn returns them), lower-case, as planImport's `existing`. */
export const existingNames = (folders: string[], names: string[][]) =>
  new Map(folders.map((f, i) => [f.toLowerCase(), new Set(names[i].map((n) => n.toLowerCase()))]));

/** Where a plan's first photo goes, under the destination: what the options show as an example. */
export const exampleOf = (plan: Copy[], o: ImportOptions) => plan[0]?.to.slice(base(o).length + 1);

export type Day = { key: string; label: string; files: FileEntry[] };

/** Photos by the day they were taken, oldest first, each day labelled like "Monday, 20 April 2026". */
export function byDay(files: FileEntry[]): Day[] {
  const days = new Map<string, Day>();
  for (const f of [...files].sort((a, b) => taken(a) - taken(b))) {
    const t = new Date(taken(f) * 1000);
    const key = t.toDateString();
    if (!days.has(key)) days.set(key, { key, label: t.toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long", year: "numeric" }), files: [] });
    days.get(key)!.files.push(f);
  }
  return [...days.values()];
}
