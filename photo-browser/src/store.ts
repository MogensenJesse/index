import { useMemo } from "react";
import { create } from "zustand";
import { persist } from "zustand/middleware";
import { api, type DownloadEvent, type FileEntry, type Folder } from "./api";

export type SortKey = "name" | "date" | "rating";
/** An online-only photo's download: waiting its turn, running, finished or failed. */
export type Fetch = "queued" | "downloading" | "done" | "failed";
export type Facet = "label" | "rating" | "type" | "orientation";
export type Filters = Record<Facet, string[]>;
export type SelectMode = "single" | "toggle" | "range";

const NO_FILTERS: Filters = { label: [], rating: [], type: [], orientation: [] };

interface AppState {
  folder: string | null;
  back: string[];
  forward: string[];
  files: FileEntry[];
  /** The open folder's subfolders, shown as tiles before the files. */
  folders: Folder[];
  loading: boolean;
  error: string | null;
  sort: SortKey;
  thumbSize: number;
  filters: Filters;
  /** Selected paths (subfolders and files). anchor: start of Shift ranges. lead: the item keys move from; Preview and
   * Metadata show it when it's a photo. */
  selected: Set<string>;
  anchor: string | null;
  lead: string | null;
  /** Full-screen loupe on the lead photo; zoom = show it at 100 %. */
  loupe: boolean;
  zoom: boolean;
  /** Downloads of online-only photos by path; fetchedFor: the folder they were started for. */
  fetching: Record<string, Fetch>;
  fetchedFor: string | null;
  /** Online-only photos download all at once when a folder opens, or only when selected. */
  downloadMode: "all" | "selected";
  /** DNGs that got pasted settings, with when (unix seconds): their preview is outdated until Camera Raw saves them. */
  pasted: Record<string, number>;
  /** A short message in the status bar (done, or what went wrong). */
  notice: { text: string; error: boolean } | null;
  /** Right-click menu position (here: on empty space, so it's about the open folder); the open dialog; Camera Raw
   * settings copied (source name, groups with counts). */
  menu: { x: number; y: number; here?: boolean } | null;
  dialog: "paste" | "rename" | "stack" | null;
  clip: { from: string; groups: [string, number][] } | null;
  /** The folder's stacks as lower-case name stems (saved in the folder); expanded: stack keys shown open. */
  stacks: string[][];
  expanded: Set<string>;

  open: (path: string) => Promise<void>;
  /** Replaces the folder's stacks and saves them into the folder. */
  setStacks: (stacks: string[][]) => Promise<void>;
  toggleStack: (key: string) => void;
  notify: (text: string, error?: boolean) => void;
  /** Rating and/or label on these files: shown at once, written to their XMP, put back if that fails. */
  setMeta: (paths: string[], change: { rating?: number; label?: string | null }) => Promise<void>;
  goBack: () => void;
  goForward: () => void;
  refresh: () => Promise<void>;
  setSort: (sort: SortKey) => void;
  setThumbSize: (px: number) => void;
  toggleFilter: (facet: Facet, value: string) => void;
  clearFilters: () => void;
  /** Selects items[index] (a folder or file): alone, toggled (Ctrl) or as a range from the anchor (Shift). */
  select: (items: { path: string }[], index: number, mode: SelectMode) => void;
  selectAll: (items: { path: string }[]) => void;
  setLoupe: (loupe: boolean) => void;
  setZoom: (zoom: boolean) => void;
  onDownload: (e: DownloadEvent) => void;
  setDownloadMode: (mode: "all" | "selected") => void;
  /** Downloads these online-only files, in order, instead of whatever was still waiting. */
  queueDownloads: (paths: string[]) => void;
}

export const useApp = create<AppState>()(
  persist(
    (set, get) => {
      async function load(path: string, history: Pick<AppState, "back" | "forward">) {
        const same = path === get().folder;
        set({
          ...history,
          folder: path,
          loading: true,
          error: null,
          // A refresh keeps selection and filters; another folder starts clean.
          ...(same
            ? {}
            : { files: [], folders: [], stacks: [], expanded: new Set<string>(), selected: new Set<string>(), anchor: null, lead: null, filters: NO_FILTERS, loupe: false }),
        });
        // Read on its own, so an online-only stacks file (another PC made it) never holds up the grid.
        api
          .loadStacks(path)
          .then((stacks) => get().folder === path && set({ stacks }))
          .catch((e) => get().folder === path && get().notify(String(e), true));
        try {
          const [files, folders] = await Promise.all([api.listFiles(path), api.subfolders(path).catch(() => [] as Folder[])]);
          if (get().folder !== path) return; // ignore answers for a folder already left
          // A DNG whose preview Camera Raw rendered after the paste is up to date again.
          const pasted = { ...get().pasted };
          const renewed = files.filter((f) => pasted[f.path] && (f.preview?.date ?? 0) >= pasted[f.path]);
          renewed.forEach((f) => delete pasted[f.path]);
          set({ files, folders, loading: false, ...(renewed.length ? { pasted } : {}) });
          if (get().fetchedFor !== path) {
            // First listing of this folder: in "all" mode its online-only photos download in grid order (a new
            // folder starts unfiltered). Either way this drops what another folder still had waiting.
            set({ fetchedFor: path });
            get().queueDownloads(get().downloadMode === "all" ? onlineInOrder() : []);
          }
        } catch (e) {
          if (get().folder === path) set({ error: String(e), loading: false });
        }
      }
      return {
        folder: null,
        back: [],
        forward: [],
        files: [],
        folders: [],
        loading: false,
        error: null,
        sort: "name",
        thumbSize: 160,
        filters: NO_FILTERS,
        selected: new Set(),
        anchor: null,
        lead: null,
        loupe: false,
        zoom: false,
        fetching: {},
        fetchedFor: null,
        notice: null,
        menu: null,
        dialog: null,
        clip: null,
        stacks: [],
        expanded: new Set(),

        setStacks: async (stacks) => {
          const { folder, stacks: before } = get();
          if (!folder) return;
          set({ stacks });
          try {
            await api.saveStacks(folder, stacks);
          } catch (e) {
            set({ stacks: before });
            get().notify(String(e), true);
          }
        },
        toggleStack: (key) => {
          const expanded = new Set(get().expanded);
          if (!expanded.delete(key)) expanded.add(key);
          set({ expanded });
        },
        notify: (text, error = false) => {
          const notice = { text, error };
          set({ notice });
          setTimeout(() => get().notice === notice && set({ notice: null }), error ? 8000 : 4000);
        },
        setMeta: async (paths, change) => {
          const before = get().files;
          const set_ = new Set(paths);
          set({ files: before.map((f) => (set_.has(f.path) ? { ...f, ...change } : f)) });
          try {
            const failed = await api.setMeta(paths, change.rating, change.label === undefined ? undefined : (change.label ?? ""));
            if (failed.length) {
              get().notify(`${failed.length} not changed. ${failed[0]}`, true);
              get().refresh(); // shows what the files really hold
            }
          } catch (e) {
            set({ files: before });
            get().notify(String(e), true);
          }
        },
        open: (path) => {
          const { folder, back } = get();
          if (path === folder) {
            set({ fetchedFor: null }); // opening it again retries failed downloads
            return get().refresh();
          }
          return load(path, { back: folder ? [...back, folder] : back, forward: [] });
        },
        goBack: () => {
          const { folder, back, forward } = get();
          if (!back.length) return;
          load(back[back.length - 1], { back: back.slice(0, -1), forward: folder ? [folder, ...forward] : forward });
        },
        goForward: () => {
          const { folder, back, forward } = get();
          if (!forward.length) return;
          load(forward[0], { back: folder ? [...back, folder] : back, forward: forward.slice(1) });
        },
        refresh: async () => {
          const { folder, back, forward } = get();
          if (folder) await load(folder, { back, forward });
        },
        setSort: (sort) => set({ sort }),
        setThumbSize: (thumbSize) => set({ thumbSize }),
        toggleFilter: (facet, value) => {
          const current = get().filters[facet];
          const next = current.includes(value) ? current.filter((v) => v !== value) : [...current, value];
          set({ filters: { ...get().filters, [facet]: next } });
        },
        clearFilters: () => set({ filters: NO_FILTERS }),
        select: (visible, index, mode) => {
          const path = visible[index]?.path;
          if (!path) return;
          const { selected, anchor } = get();
          if (mode === "toggle") {
            const next = new Set(selected);
            const removed = next.delete(path);
            if (!removed) next.add(path);
            set({ selected: next, anchor: path, lead: removed ? ([...next].pop() ?? null) : path });
          } else if (mode === "range" && anchor) {
            const from = Math.max(0, visible.findIndex((f) => f.path === anchor));
            const [a, b] = from < index ? [from, index] : [index, from];
            set({ selected: new Set(visible.slice(a, b + 1).map((f) => f.path)), lead: path });
          } else {
            set({ selected: new Set([path]), anchor: path, lead: path });
          }
        },
        selectAll: (visible) => set({ selected: new Set(visible.map((f) => f.path)) }),
        setLoupe: (loupe) => set({ loupe, zoom: false }),
        setZoom: (zoom) => set({ zoom }),
        onDownload: ({ path, state }) => set({ fetching: { ...get().fetching, [path]: state } }),
        downloadMode: "all",
        pasted: {},
        setDownloadMode: (downloadMode) => {
          set({ downloadMode });
          const s = get();
          s.queueDownloads(downloadMode === "all" ? onlineInOrder() : chosenNow().filter((f) => f.online && f.media).map((f) => f.path));
        },
        queueDownloads: (paths) => {
          // Running, finished and failed downloads keep their state; anything still waiting is replaced.
          const fetching = Object.fromEntries(Object.entries(get().fetching).filter(([, s]) => s !== "queued"));
          for (const p of paths) if (fetching[p] !== "downloading") fetching[p] = "queued";
          set({ fetching });
          api.download(paths).catch(() => set({ fetching: {} }));
        },
      };
    },
    // Keep the sort, size and download mode, and remember outdated previews; history, filters and selection start
    // fresh.
    {
      name: "index",
      // The folder is remembered by the app itself (see startFolder), not here.
      partialize: (s) => ({ sort: s.sort, thumbSize: s.thumbSize, downloadMode: s.downloadMode, pasted: s.pasted }),
    },
  ),
);

/** "20260420_0139.NEF" → "20260420_0139": stacks and renames work on stems, so RAW+JPEG pairs stay together. */
export const stemOf = (name: string) => name.replace(/\.[^.]*$/, "").toLowerCase();

/** A stack as shown: key (its first saved stem) and member files, oldest shot first. */
export interface Stack {
  key: string;
  files: FileEntry[];
}

/**
 * The folder's files after filters and sort, each stack's members kept together at its first member's place.
 * ordered: every file; visible: what the grid shows (a collapsed stack only as its top photo).
 */
export function arrange(s: Pick<AppState, "files" | "filters" | "sort" | "stacks" | "expanded">) {
  const sorted = [...filterFiles(s.files, s.filters)].sort(ORDER[s.sort]);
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
    const stack = { key: s.stacks[i][0], files: files.sort((a, b) => taken(a) - taken(b) || byName(a, b)) };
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

/** The selected files in grid order (collapsed stacks' hidden photos included), for shortcuts and menus. */
export function chosenNow() {
  const s = useApp.getState();
  return arrange(s).ordered.filter((f) => s.selected.has(f.path));
}

/** Opens files the way a double-click does: photos in Camera Raw via Photoshop, other files in their default app.
 * A slow start shows in the status bar, problems too. Resolves to whether it worked. */
export function openFiles(paths: string[]) {
  const s = useApp.getState();
  const slow = setTimeout(() => s.notify("Opening Camera Raw…"), 700);
  return api
    .openFiles(paths)
    .then(
      () => true,
      (e) => (s.notify(String(e), true), false),
    )
    .finally(() => clearTimeout(slow));
}

/** Every file in grid order, for actions on "all" when nothing is selected. */
export const orderedNow = () => arrange(useApp.getState()).ordered;

/** The folder's online-only photos in grid order: what "Download all" fetches. */
const onlineInOrder = () => orderedNow().filter((f) => f.online && f.media).map((f) => f.path);

/** C:\Users\me → [C:\, C:\Users, C:\Users\me] with display names. */
export function crumbs(path: string) {
  const parts = path.split("\\").filter(Boolean);
  return parts.map((name, i) => ({ name, path: i === 0 ? `${name}\\` : parts.slice(0, i + 1).join("\\") }));
}

/** Capture time from EXIF when the photo records it, else the file's modified time (unix seconds). */
export const taken = (f: FileEntry) => (f.created ? Date.parse(f.created.replace(" ", "T")) / 1000 : f.modified);
const byName = (a: FileEntry, b: FileEntry) => a.name.localeCompare(b.name, undefined, { numeric: true });
const ORDER: Record<SortKey, (a: FileEntry, b: FileEntry) => number> = {
  name: byName,
  date: (a, b) => taken(a) - taken(b) || byName(a, b),
  rating: (a, b) => (b.rating ?? 0) - (a.rating ?? 0) || byName(a, b),
};

/** Width/height as displayed: orientations 5–8 turn the photo a quarter. */
export function displaySize(f: FileEntry): [number, number] | null {
  if (!f.width || !f.height) return null;
  return (f.rotation ?? 1) >= 5 ? [f.height, f.width] : [f.width, f.height];
}

/** The value each photo has for a filter facet, as shown in the Filter panel. */
export const FACETS: Record<Facet, (f: FileEntry) => string> = {
  label: (f) => f.label || "No label",
  rating: (f) => (f.rating === -1 ? "Rejected" : f.rating ? "★".repeat(f.rating) : "No rating"),
  type: (f) => f.name.split(".").pop()!.toUpperCase(),
  orientation: (f) => {
    const size = displaySize(f);
    if (!size) return "Unknown";
    return size[0] > size[1] ? "Landscape" : size[0] < size[1] ? "Portrait" : "Square";
  },
};

/** Within a facet any ticked value matches; across facets all must match (as in Bridge). */
export function filterFiles(files: FileEntry[], filters: Filters) {
  const active = (Object.keys(filters) as Facet[]).filter((k) => filters[k].length);
  return active.length ? files.filter((f) => active.every((k) => filters[k].includes(FACETS[k](f)))) : files;
}

export function useArranged() {
  const files = useApp((s) => s.files);
  const sort = useApp((s) => s.sort);
  const filters = useApp((s) => s.filters);
  const stacks = useApp((s) => s.stacks);
  const expanded = useApp((s) => s.expanded);
  return useMemo(() => arrange({ files, sort, filters, stacks, expanded }), [files, sort, filters, stacks, expanded]);
}

/** The folder's photos after filters, sort and stacks: what the grid shows and the loupe browses. */
export const useVisible = () => useArranged().visible;

/** The selected photos that pass the filters, in grid order (with collapsed stacks' hidden photos): what Preview,
 * Metadata and the toolbar act on. */
export function useChosen() {
  const { ordered } = useArranged();
  const selected = useApp((s) => s.selected);
  return useMemo(() => ordered.filter((f) => selected.has(f.path)), [ordered, selected]);
}

/** The photo keyboard navigation and the loupe are on. */
export function useLead() {
  const files = useApp((s) => s.files);
  const lead = useApp((s) => s.lead);
  return useMemo(() => files.find((f) => f.path === lead) ?? null, [files, lead]);
}
