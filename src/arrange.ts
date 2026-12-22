// What the grid shows and in which order: filters, name order and stacks, plus the other rules about photos that need no
// state. Pure functions, tested in arrange.test.ts; store.ts applies them to the open folder.
import type { FileEntry } from "./api";
import { exifDate, stemOf, typeOf } from "./format";

export type Facet = "label" | "rating" | "type" | "orientation" | "ai";
export type Filters = Record<Facet, string[]>;

export const NO_FILTERS: Filters = { label: [], rating: [], type: [], orientation: [], ai: [] };

/** The Filter panel's value for photos whose AI edits Camera Raw must update. */
export const AI_UPDATE = "AI edits to update";

/** Bridge's default label colours, in its order: Ctrl+6 to Ctrl+9 set the first four. */
export const LABEL_COLORS: Record<string, string> = {
  Select: "var(--label-select)",
  Second: "var(--label-second)",
  Approved: "var(--label-approved)",
  Review: "var(--label-review)",
  "To Do": "var(--label-todo)",
};
export const LABELS = Object.keys(LABEL_COLORS);

/** A photo, which Camera Raw opens and Export takes: not a video, nor another file (PDF, document). */
export const isPhoto = (f: FileEntry) => f.media && !f.video;

/** An online-only photo: it downloads before it can show (QSync placeholders). Other files never download. */
export const awaitsDownload = (f: FileEntry) => f.online && f.media;

/** Capture time from EXIF when the photo records it, else the file's modified time (unix seconds). */
export const taken = (f: FileEntry) => (f.created ? exifDate(f.created).getTime() / 1000 : f.modified);
// One collator for every comparison: localeCompare with options builds one per call.
const names = new Intl.Collator(undefined, { numeric: true });
const byName = (a: FileEntry, b: FileEntry) => names.compare(a.name, b.name);
const byTaken = (a: FileEntry, b: FileEntry) => taken(a) - taken(b) || byName(a, b);

/** Width/height as displayed: orientations 5–8 turn the photo a quarter. */
export function displaySize(f: FileEntry): [number, number] | null {
  if (!f.width || !f.height) return null;
  return f.rotation >= 5 ? [f.height, f.width] : [f.width, f.height];
}

/** The value each photo has for a filter facet, as shown in the Filter panel. */
export const FACETS: Record<Facet, (f: FileEntry) => string> = {
  label: (f) => f.label || "No label",
  rating: (f) => (f.rating === -1 ? "Rejected" : f.rating ? "★".repeat(f.rating) : "No rating"),
  type: (f) => typeOf(f.name),
  orientation: (f) => {
    const size = displaySize(f);
    if (!size) return "Unknown";
    return size[0] > size[1] ? "Landscape" : size[0] < size[1] ? "Portrait" : "Square";
  },
  ai: (f) => (f.aiUpdate ? AI_UPDATE : "Up to date"),
};

/** Within a facet any ticked value matches; across facets all must match (as in Bridge). */
export function filterFiles(files: FileEntry[], filters: Filters) {
  const active = (Object.keys(filters) as Facet[]).filter((k) => filters[k].length);
  return active.length ? files.filter((f) => active.every((k) => filters[k].includes(FACETS[k](f)))) : files;
}

/** A stack as shown: key (its first saved stem) and member files, oldest shot first. */
export interface Stack {
  key: string;
  files: FileEntry[];
}

export interface Arrangement {
  files: FileEntry[];
  filters: Filters;
  /** Saved stacks as lower-case name stems. */
  stacks: string[][];
  /** Keys of the stacks shown open. */
  expanded: Set<string>;
}

/**
 * The folder's files after filters, by name, each stack's members kept together at its first member's place.
 * ordered: every file; visible: what the grid shows (a collapsed stack only as its top photo).
 */
export function arrange(s: Arrangement) {
  const sorted = [...filterFiles(s.files, s.filters)].sort(byName);
  const which = new Map<string, number>();
  s.stacks.forEach((stack, i) => stack.forEach((stem) => which.set(stem, i)));
  const members = new Map<number, FileEntry[]>();
  for (const f of sorted) {
    const i = which.get(stemOf(f.name));
    if (i !== undefined) members.set(i, [...(members.get(i) ?? []), f]);
  }
  const stackOf = new Map<string, Stack>();
  for (const [i, files] of members) {
    if (files.length < 2) continue; // a stack with one photo left (filtered, deleted) is just a photo
    const stack = { key: s.stacks[i][0], files: files.sort(byTaken) };
    files.forEach((f) => stackOf.set(f.path, stack));
  }
  const ordered: FileEntry[] = [];
  const visible: FileEntry[] = [];
  const done = new Set<Stack>();
  for (const f of sorted) {
    const stack = stackOf.get(f.path);
    if (!stack) {
      ordered.push(f);
      visible.push(f);
    } else if (!done.has(stack)) {
      done.add(stack);
      ordered.push(...stack.files);
      visible.push(...(s.expanded.has(stack.key) ? stack.files : [stack.files[0]]));
    }
  }
  return { ordered, visible, stackOf };
}

/** The distinct stems of these files, in order. */
export const stems = (files: FileEntry[]) => [...new Set(files.map((f) => stemOf(f.name)))];

/** Photos taken within `gap` seconds of the previous one share a stack (brackets, panorama rows). */
export function autoStacks(files: FileEntry[], gap: number): string[][] {
  const sorted = [...files].sort((a, b) => taken(a) - taken(b));
  const groups: FileEntry[][] = [];
  for (const f of sorted) {
    const last = groups[groups.length - 1];
    if (last && taken(f) - taken(last[last.length - 1]) <= gap) last.push(f);
    else groups.push([f]);
  }
  return groups.map(stems).filter((g) => g.length > 1);
}

/** Where an arrow, Home or End key moves from item `i` in a grid `cols` wide with `count` items; null for other keys.
 * Down on the last row stays put; with nothing current (-1), Down starts at the first item. */
export function nextIndex(key: string, i: number, count: number, cols: number): number | null {
  const last = count - 1;
  switch (key) {
    case "ArrowRight":
      return Math.min(i + 1, last);
    case "ArrowLeft":
      return Math.max(i - 1, 0);
    case "ArrowDown":
      return i < 0 ? 0 : i + cols <= last ? i + cols : i;
    case "ArrowUp":
      return i - cols >= 0 ? i - cols : Math.max(i, 0);
    case "Home":
      return 0;
    case "End":
      return last;
    default:
      return null;
  }
}

/** The search box's rule: the name holds the query, any letter case. */
export const matches = (name: string, query: string) => name.toLowerCase().includes(query.toLowerCase());

/** The next item after `from` (back: before it) whose name matches, wrapping round; -1 when none does. */
export function nextMatch(names: string[], query: string, from: number, back = false) {
  const n = names.length;
  const start = from < 0 && back ? n : from; // nothing selected: forward starts at the top, back at the bottom
  for (let k = 1; k <= n; k++) {
    const i = (((start + (back ? -k : k)) % n) + n) % n;
    if (matches(names[i], query)) return i;
  }
  return -1;
}

/** Explorer's type-to-select: the next name (wrapping round) that starts with what was typed. A fresh search, or one
 * letter typed again and again, moves on past `from` (cycling through the matches); a longer word may stay on it. */
export function typeAhead(names: string[], typed: string, from: number, fresh: boolean) {
  const n = names.length;
  const again = /^(.)\1+$/s.test(typed); // "ppp": the next name starting with p
  const prefix = (again ? typed[0] : typed).toLowerCase();
  const start = fresh || again ? from + 1 : Math.max(from, 0);
  for (let k = 0; k < n; k++) {
    const i = (start + k) % n;
    if (names[i].toLowerCase().startsWith(prefix)) return i;
  }
  return -1;
}
