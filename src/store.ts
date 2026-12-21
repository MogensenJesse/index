// The app's state: the open folder, what's selected and shown, and the actions that change them. Rules that need no
// state (sorting, filters, stacks) are in arrange.ts.
import { useMemo } from "react";
import { create } from "zustand";
import { createJSONStorage, persist, type PersistStorage } from "zustand/middleware";
import { api, type Compression, type Part, type DownloadEvent, type ExportFormat, type ExportProfile, type FileEntry, type FilesRead, type Folder, type Places } from "./api";
import { NO_FILTERS, arrange, awaitsDownload, type Arrangement, type Facet, type Filters } from "./arrange";
import { IMPORT_DEFAULTS, type ImportOptions } from "./dialogs/importPlan";
import { dirname } from "./format";

export type Theme = "dark" | "neutral" | "light";

/** An online-only photo's download: waiting its turn, running, finished or failed. */
type Fetch = "queued" | "downloading" | "done" | "failed";
type SelectMode = "single" | "toggle" | "range";
/** One row of a menu: its label, shortcut hint and action; null is a separator. */
export type MenuEntry = { label: string; keys?: string; run: () => void; disabled?: boolean } | null;
/** A right-click menu at x, y: the photo menu (here: on empty space, so about the open folder), or these items. */
/** An Export panel row: the size as typed ("1x", "2048px", see exportSize.ts), format, name suffix, quality (JPEG, WebP,
 *  AVIF) and color profile (sRGB when missing, as in rows saved before there was a choice). */
export type ExportRow = { size: string; format: ExportFormat; suffix: string; quality: number; profile?: ExportProfile };
export type Menu = { x: number; y: number; here?: boolean; items?: MenuEntry[] };
export type Dialog = "paste" | "rename" | "stack" | "import" | "update" | "history" | "diagnostics";
/** What a tab behind the one in front keeps for when it's shown again: its history, listing and choices. */
type TabState = Pick<AppState, "back" | "forward" | "files" | "folders" | "stacks" | "expanded" | "selected" | "anchor" | "lead" | "filters" | "search">;
/** An open tab: its folder (for the tab in front, the store's `folder` is the one that counts) and, behind, its state. */
export interface Tab {
  id: number;
  folder: string | null;
  saved?: TabState;
}

/** A passing message (done, or what went wrong), with a button when there's something to do about it. */
export interface Notice {
  text: string;
  error: boolean;
  action?: { label: string; run: () => void };
}

interface AppState {
  /** The open tabs in order, and the id of the one in front: the fields below, from `folder` to `search`, are its. */
  tabs: Tab[];
  tab: number;
  folder: string | null;
  back: string[];
  forward: string[];
  files: FileEntry[];
  /** The open folder's subfolders, shown as tiles before the files. */
  folders: Folder[];
  loading: boolean;
  error: string | null;
  thumbSize: number;
  /** The colour theme (tokens.css), and whether the accent is grey instead of lime. */
  theme: Theme;
  greyAccent: boolean;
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
  notice: Notice | null;
  /** Right-click menu position (here: on empty space, so it's about the open folder); the open dialog; Camera Raw
   * settings copied (source name, groups with counts). */
  menu: Menu | null;
  dialog: Dialog | null;
  clip: { from: string; parts: Part[] } | null;
  /** The folder's stacks as lower-case name stems (saved in the folder); expanded: stack keys shown open. */
  stacks: string[][];
  expanded: Set<string>;
  /** The drives and the user's known folders, for their icons (null until loaded). */
  places: Places | null;
  /** Favorites: pinned folders, in the order shown. */
  pinned: string[];
  /** Text typed in the search box: tiles whose name holds it stand out in Content. */
  search: string;
  /** The Export panel's rows (each photo is written once per row) and its folder (null: Export next to the photos). */
  exportRows: ExportRow[];
  exportDest: string | null;
  /** The file or folder whose name is being edited in the grid (F2, New folder). */
  renaming: string | null;
  /** Camera Raw setting groups left unticked the last time settings were pasted. */
  pasteChoice: PasteChoice;
  /** Named sets of paste choices, saved from the paste dialog. */
  pastePresets: Record<string, PasteChoice>;

  open: (path: string) => Promise<void>;
  /** A tab on `path` (the folder in front when left out), placed after tab `after` (the one in front), and shown. */
  newTab: (path?: string, after?: number) => Promise<void>;
  /** Shows this tab; the one in front keeps its state for when it's shown again. */
  switchTab: (id: number) => Promise<void>;
  /** Shows the next (1) or previous (-1) tab, round. */
  stepTab: (by: number) => Promise<void>;
  /** Closes a tab, never the last one; closing the one in front shows its neighbour. */
  closeTab: (id: number) => Promise<void>;
  /** Closes these tabs unless that would close all; if the one in front goes, the next one left shows (else the
   * nearest before it). */
  closeTabs: (ids: number[]) => Promise<void>;
  /** Puts a tab at this place in the row (dragged there). */
  moveTab: (id: number, to: number) => void;
  /** Replaces the folder's stacks and saves them into the folder. */
  setStacks: (stacks: string[][]) => Promise<void>;
  toggleStack: (key: string) => void;
  notify: (text: string, error?: boolean, action?: Notice["action"]) => void;
  dismissNotice: () => void;
  /** Get photos' choices (see importPlan.ts), remembered. */
  importOptions: ImportOptions;
  /** How the Convert button and Get photos compress DNGs. */
  dngCompression: Compression;
  setImportOptions: (change: Partial<ImportOptions>) => void;
  setDngCompression: (compression: Compression) => void;
  /** Most room, in GB, the previews Index keeps may take; past it, those used longest ago go. */
  previewCache: number;
  /** Sets the limit; resolves once the previews past it are gone. */
  setPreviewCache: (gb: number) => Promise<void>;
  /** Rating or labelling one photo selects the next one in the grid. */
  nextAfterRating: boolean;
  setNextAfterRating: (on: boolean) => void;
  /** The Export rows, from the ones there now (so a row changes without re-rendering every row). */
  setExportRows: (change: (rows: ExportRow[]) => ExportRow[]) => void;
  setExportDest: (dest: string | null) => void;
  setPasteChoice: (choice: PasteChoice) => void;
  setPastePresets: (presets: Record<string, PasteChoice>) => void;
  /** Rating and/or label on these files: shown at once, written to their XMP, put back if that fails. */
  setMeta: (paths: string[], change: { rating?: number; label?: string | null }) => Promise<void>;
  goBack: () => void;
  goForward: () => void;
  refresh: () => Promise<void>;
  setThumbSize: (px: number) => void;
  setTheme: (theme: Theme) => void;
  setGreyAccent: (grey: boolean) => void;
  toggleFilter: (facet: Facet, value: string) => void;
  clearFilters: () => void;
  /** Selects items[index] (a folder or file): alone, toggled (Ctrl) or as a range from the anchor (Shift). */
  select: (items: { path: string }[], index: number, mode: SelectMode) => void;
  selectAll: (items: { path: string }[]) => void;
  /** Exactly these paths selected; `lead` (also the new anchor) when given. */
  selectPaths: (paths: Iterable<string>, lead?: string | null) => void;
  clearSelection: () => void;
  setMenu: (menu: Menu | null) => void;
  togglePin: (path: string) => void;
  /** Moves a pinned folder up (-1) or down (1). */
  movePin: (path: string, by: number) => void;
  setSearch: (search: string) => void;
  setRenaming: (path: string | null) => void;
  setDialog: (dialog: Dialog | null) => void;
  setClip: (clip: AppState["clip"]) => void;
  /** These DNGs got pasted settings now: their previews are outdated until Camera Raw saves them. */
  markPasted: (paths: string[]) => void;
  setLoupe: (loupe: boolean) => void;
  setZoom: (zoom: boolean) => void;
  onDownload: (e: DownloadEvent) => void;
  /** Photos of the open folder read since it listed them as pending. */
  onFilesRead: (e: FilesRead) => void;
  setDownloadMode: (mode: "all" | "selected") => void;
  /** Downloads these online-only files, in order, instead of whatever was still waiting. */
  queueDownloads: (paths: string[]) => void;
}

/** The new listing, with each file that didn't change kept as the object it was (and the old array itself when
 * nothing did), so a reload re-renders only what changed. */
export function unchanged(old: FileEntry[], listed: FileEntry[]): FileEntry[] {
  const before = new Map(old.map((f) => [f.path, f]));
  const files = listed.map((f) => {
    const o = before.get(f.path);
    return o && JSON.stringify(o) === JSON.stringify(f) ? o : f;
  });
  return files.length === old.length && files.every((f, i) => f === old[i]) ? old : files;
}

/** `files` with each pending one replaced by its version in `read`, if that's of the same file (time and size). */
export function filledIn(files: FileEntry[], read: Map<string, FileEntry>): FileEntry[] {
  return files.map((f) => {
    const r = f.pending ? read.get(f.path) : undefined;
    return r && r.modified === f.modified && r.bytes === f.bytes ? r : f;
  });
}

/** The settings remembered between runs. */
/** Paste settings ticked (true) or unticked by hand, by name; one that isn't here follows its default. */
export type PasteChoice = Partial<Record<string, boolean>>;

const kept = (s: AppState) => ({ thumbSize: s.thumbSize, theme: s.theme, greyAccent: s.greyAccent, downloadMode: s.downloadMode, pasted: s.pasted, pinned: s.pinned, exportRows: s.exportRows, exportDest: s.exportDest, importOptions: s.importOptions, dngCompression: s.dngCompression, previewCache: s.previewCache, nextAfterRating: s.nextAfterRating, pasteChoice: s.pasteChoice, pastePresets: s.pastePresets });
type Kept = ReturnType<typeof kept>;

/** localStorage, written only when a remembered setting changed: zustand saves after every change to the store (each
 * step of a drag-select, each download). */
function savedWhenChanged(): PersistStorage<Kept> | undefined {
  const json = createJSONStorage<Kept>(() => window.localStorage);
  if (!json) return undefined; // no window (tests): nothing is remembered
  let last: Kept | undefined;
  return {
    ...json,
    setItem: (name, value) => {
      if (last && (Object.keys(value.state) as (keyof Kept)[]).every((k) => value.state[k] === last![k])) return;
      last = value.state;
      return json.setItem(name, value);
    },
  };
}

/** The saved settings over the defaults: a Get photos choice added since they were saved starts at its default. */
export function mergeSaved<T extends Kept>(saved: unknown, current: T): T {
  const s = saved as Partial<Kept>;
  return { ...current, ...s, importOptions: { ...current.importOptions, ...s.importOptions } };
}

/** Settings saved by an older version, brought up to version 2. */
export function migrateSaved(saved: unknown, version: number) {
  // Paste choices were per group before 2 (pasteOff, once a localStorage entry of its own): start at the safe default.
  const { pasteOff: _, ...s } = saved as Kept & { pasteOff?: string[] };
  globalThis.localStorage?.removeItem("paste-groups-off");
  const o = s.importOptions;
  if (version < 1 && o) s.importOptions = { ...o, dng: true, folderTemplate: o.folderTemplate.split("{name}").join("{shoot}") };
  return s;
}

export const useApp = create<AppState>()(
  persist(
    (set, get) => {
      let asked = 0; // listings asked for
      let shown = 0; // the newest listing applied: an older one that arrives later is dropped
      // The open folder's photos read in the background so far: a listing taken before they were read, or one that
      // arrives after them, still gets them.
      let read = new Map<string, FileEntry>();
      let unsaved: string | null = null; // the folder whose filters couldn't be saved, told once
      // The open folder's filters into the folder, so it opens filtered as you left it.
      const saveFilters = () => {
        const { folder, filters } = get();
        if (!folder) return;
        api.saveFilters(folder, filters).catch((e) => {
          if (unsaved !== folder) fail(e);
          unsaved = folder;
        });
      };
      async function load(path: string, history: Pick<AppState, "back" | "forward">) {
        const n = ++asked;
        const same = path === get().folder;
        if (!same) read = new Map();
        set({
          ...history,
          folder: path,
          loading: true,
          error: null,
          // A refresh keeps selection and filters; another folder starts clean.
          ...(same
            ? {}
            : { files: [], folders: [], stacks: [], expanded: new Set<string>(), selected: new Set<string>(), anchor: null, lead: null, filters: NO_FILTERS, loupe: false, search: "" }),
        });
        // Read on its own, so an online-only stacks file (another PC made it) never holds up the grid.
        api
          .loadStacks(path)
          // Stored only when they changed: new ones would sort the whole folder again.
          .then((stacks) => get().folder === path && JSON.stringify(stacks) !== JSON.stringify(get().stacks) && set({ stacks }))
          .catch((e) => get().folder === path && fail(e));
        // The filters it was left with, unless you've ticked something meanwhile.
        if (!same)
          api
            .loadFilters(path)
            .then((saved) => {
              if (get().folder !== path || get().filters !== NO_FILTERS) return;
              const filters = { ...NO_FILTERS };
              for (const facet of Object.keys(NO_FILTERS) as Facet[]) if (Array.isArray(saved[facet])) filters[facet] = saved[facet].map(String);
              if (Object.values(filters).some((v) => v.length)) set({ filters });
            })
            .catch((e) => get().folder === path && fail(e));
        try {
          const [listed, folders] = await Promise.all([api.listFiles(path), api.subfolders(path).catch(() => [] as Folder[])]);
          if (get().folder !== path || n < shown) return; // ignore answers for a folder already left, or outdated
          shown = n;
          const files = unchanged(get().files, filledIn(listed, read));
          // A DNG whose preview Camera Raw rendered after the paste is up to date again; one gone from this folder
          // (deleted, renamed, moved) is forgotten.
          const pasted = { ...get().pasted };
          const here = new Map(files.map((f) => [f.path, f]));
          const folderKey = path.replace(/\\$/, "").toLowerCase();
          const done = Object.keys(pasted).filter((p) => {
            const f = here.get(p);
            return f ? !isOutdated(f, pasted) : dirname(p).toLowerCase() === folderKey;
          });
          done.forEach((p) => delete pasted[p]);
          set({ files, folders, loading: false, ...(done.length ? { pasted } : {}) });
          if (get().fetchedFor !== path) {
            // First listing of this folder: in "all" mode its online-only photos download in grid order (a new
            // folder starts unfiltered). Either way this drops what another folder still had waiting.
            set({ fetchedFor: path });
            get().queueDownloads(get().downloadMode === "all" ? orderedNow().filter(awaitsDownload).map((f) => f.path) : []);
          }
        } catch (e) {
          if (get().folder === path) set({ error: String(e), loading: false });
        }
      }
      return {
        tabs: [{ id: 0, folder: null }],
        tab: 0,
        folder: null,
        back: [],
        forward: [],
        files: [],
        folders: [],
        loading: false,
        error: null,
        thumbSize: 160,
        theme: "dark",
        greyAccent: false,
        filters: NO_FILTERS,
        selected: new Set(),
        anchor: null,
        lead: null,
        loupe: false,
        zoom: false,
        fetching: {},
        fetchedFor: null,
        notice: null,
        pasteChoice: {},
        pastePresets: {},
        importOptions: IMPORT_DEFAULTS,
        dngCompression: "rounded",
        previewCache: 5,
        nextAfterRating: false,
        menu: null,
        dialog: null,
        clip: null,
        stacks: [],
        expanded: new Set(),
        places: null,
        pinned: [],
        exportRows: [{ size: "1x", format: "jpg", suffix: "", quality: 90 }],
        exportDest: null,
        search: "",
        renaming: null,
        downloadMode: "all",
        pasted: {},

        setStacks: async (stacks) => {
          const { folder, stacks: before } = get();
          if (!folder) return;
          set({ stacks });
          try {
            await api.saveStacks(folder, stacks);
          } catch (e) {
            if (get().folder === folder) set({ stacks: before }); // not another folder's, opened meanwhile
            fail(e);
          }
        },
        toggleStack: (key) => {
          const expanded = new Set(get().expanded);
          if (!expanded.delete(key)) expanded.add(key);
          set({ expanded });
        },
        notify: (text, error = false, action) => {
          const notice = { text, error, action };
          set({ notice });
          setTimeout(() => get().notice === notice && set({ notice: null }), error || action ? 8000 : 4000);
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
            // Back to what these files held; the rest may have changed (a refresh, another folder) since.
            const old = new Map(before.filter((f) => set_.has(f.path)).map((f) => [f.path, f]));
            set({ files: get().files.map((f) => old.get(f.path) ?? f) });
            fail(e);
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
        newTab: (path, after) => {
          const s = get();
          const id = Math.max(...s.tabs.map((t) => t.id)) + 1;
          const at = s.tabs.findIndex((t) => t.id === (after ?? s.tab)) + 1;
          set({ tabs: [...s.tabs.slice(0, at), { id, folder: path ?? s.folder }, ...s.tabs.slice(at)] });
          return get().switchTab(id);
        },
        switchTab: (id) => {
          const s = get();
          const to = s.tabs.find((t) => t.id === id);
          if (!to || id === s.tab) return Promise.resolve();
          const { back, forward, files, folders, stacks, expanded, selected, anchor, lead, filters, search } = s;
          const saved: TabState = { back, forward, files, folders, stacks, expanded, selected, anchor, lead, filters, search };
          const tabs = s.tabs.map((t) => (t.id === s.tab ? { id: t.id, folder: s.folder, saved } : t.id === id ? { id, folder: t.folder } : t));
          read = new Map(); // photos read for the folder left
          // The loupe, a name being edited and a menu were the other tab's.
          const shown = { tabs, tab: id, loupe: false, zoom: false, renaming: null, menu: null };
          // Shown at once as it was left, then listed again: load() keeps the selection and filters of the same folder.
          if (to.saved) {
            set({ ...shown, ...to.saved, folder: to.folder });
            return get().refresh();
          }
          // A tab not shown yet opens its folder as from no folder: clean, with the filters saved in the folder.
          set({ ...shown, folder: null });
          return to.folder ? load(to.folder, { back: [], forward: [] }) : Promise.resolve();
        },
        stepTab: (by) => {
          const { tabs, tab } = get();
          const i = tabs.findIndex((t) => t.id === tab);
          return get().switchTab(tabs[(i + by + tabs.length) % tabs.length].id);
        },
        closeTab: (id) => get().closeTabs([id]),
        closeTabs: async (ids) => {
          const { tabs, tab } = get();
          const kept = tabs.filter((t) => !ids.includes(t.id));
          if (!kept.length || kept.length === tabs.length) return;
          const i = tabs.findIndex((t) => t.id === tab);
          const next = ids.includes(tab) ? (kept.find((t) => tabs.indexOf(t) > i) ?? kept.at(-1)!) : null;
          const shown = next && get().switchTab(next.id);
          set({ tabs: get().tabs.filter((t) => !ids.includes(t.id)) });
          await shown;
        },
        moveTab: (id, to) => {
          const tab = get().tabs.find((t) => t.id === id);
          const tabs = get().tabs.filter((t) => t.id !== id);
          if (!tab || get().tabs[to] === tab) return;
          tabs.splice(to, 0, tab);
          set({ tabs });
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
        setThumbSize: (thumbSize) => set({ thumbSize }),
        setImportOptions: (change) => set({ importOptions: { ...get().importOptions, ...change } }),
        setDngCompression: (dngCompression) => set({ dngCompression }),
        setPreviewCache: (previewCache) => {
          set({ previewCache });
          return api.prunePreviews(previewCache).catch(() => {});
        },
        setNextAfterRating: (nextAfterRating) => set({ nextAfterRating }),
        setExportRows: (change) => set({ exportRows: change(get().exportRows) }),
        setExportDest: (exportDest) => set({ exportDest }),
        setPasteChoice: (pasteChoice) => set({ pasteChoice }),
        setPastePresets: (pastePresets) => set({ pastePresets }),
        dismissNotice: () => set({ notice: null }),
        setTheme: (theme) => set({ theme }),
        setGreyAccent: (greyAccent) => set({ greyAccent }),
        toggleFilter: (facet, value) => {
          const current = get().filters[facet];
          const next = current.includes(value) ? current.filter((v) => v !== value) : [...current, value];
          set({ filters: { ...get().filters, [facet]: next } });
          saveFilters();
        },
        clearFilters: () => {
          set({ filters: NO_FILTERS });
          saveFilters();
        },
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
        selectPaths: (paths, lead) => set({ selected: new Set(paths), ...(lead === undefined ? {} : { lead, anchor: lead }) }),
        clearSelection: () => set({ selected: new Set(), anchor: null, lead: null }),
        setMenu: (menu) => set({ menu }),
        togglePin: (path) => {
          const { pinned } = get();
          set({ pinned: pinned.includes(path) ? pinned.filter((p) => p !== path) : [...pinned, path] });
        },
        movePin: (path, by) => {
          const pinned = [...get().pinned];
          const i = pinned.indexOf(path);
          const j = i + by;
          if (i < 0 || j < 0 || j >= pinned.length) return;
          [pinned[i], pinned[j]] = [pinned[j], pinned[i]];
          set({ pinned });
        },
        setSearch: (search) => set({ search }),
        setRenaming: (renaming) => set({ renaming }),
        setDialog: (dialog) => set({ dialog }),
        setClip: (clip) => set({ clip }),
        markPasted: (paths) => {
          const now = Math.floor(Date.now() / 1000);
          set({ pasted: { ...get().pasted, ...Object.fromEntries(paths.map((p) => [p, now])) } });
        },
        setLoupe: (loupe) => set({ loupe, zoom: false }),
        setZoom: (zoom) => set({ zoom }),
        onDownload: ({ path, state }) => set({ fetching: { ...get().fetching, [path]: state } }),
        onFilesRead: ({ folder, files }) => {
          if (folder !== get().folder) return;
          files.forEach((f) => read.set(f.path, f));
          set({ files: filledIn(get().files, read) });
        },
        setDownloadMode: (downloadMode) => {
          set({ downloadMode });
          get().queueDownloads((downloadMode === "all" ? orderedNow() : chosenNow()).filter(awaitsDownload).map((f) => f.path));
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
    // Keep the tile size, download mode and Favorites, and remember outdated previews; history, filters, search and
    // selection start fresh.
    {
      name: "index",
      // The tabs are remembered by the app itself (see startTabs), not here.
      partialize: kept,
      // 1: Get photos converts to DNG unless you say not to, and its custom name is {shoot} (it was {name} in folders).
      // 2: paste choices are per setting, not per group.
      version: 2,
      storage: savedWhenChanged(),
      merge: mergeSaved,
      migrate: migrateSaved,
    },
  ),
);

/** The selected files in grid order (collapsed stacks' hidden photos included), for shortcuts and menus. */
export function chosenNow() {
  const s = useApp.getState();
  return arranged(s).ordered.filter((f) => s.selected.has(f.path));
}

/** With "next photo after rating" on and one photo chosen: what selects the photo after it in the grid. Found before
 * the rating, which a filter may hide the photo for. */
export function nextPhoto(files: { path: string }[]): (() => void) | undefined {
  const s = useApp.getState();
  if (!s.nextAfterRating || files.length !== 1) return;
  const { visible } = arranged(s);
  const i = visible.findIndex((f) => f.path === files[0].path);
  const after = i < 0 ? undefined : visible[i + 1];
  if (after) return () => useApp.getState().selectPaths([after.path], after.path);
}

/** Every file in grid order, for actions on "all" when nothing is selected. */
const orderedNow = () => arranged(useApp.getState()).ordered;

/** What Ctrl+A selects: the subfolders, then every photo, those inside collapsed stacks too (a stack is chosen whole). */
export function gridNow(): { path: string }[] {
  const s = useApp.getState();
  return [...s.folders, ...arranged(s).ordered];
}

/** Wires the store to the backend: the places and start folder, then the events that change what's shown. Returns
 * what undoes it. */
export function connect() {
  const places = () => api.places().then((places) => useApp.setState({ places }), fail);
  places();
  api.prunePreviews(useApp.getState().previewCache).catch(() => {});
  // The tabs from last time whose folders are still there, else the last folder or Pictures; saved as they change.
  let started = false;
  api
    .startTabs()
    .then(({ folders, active }) => {
      if (!folders.length) return;
      useApp.setState({ tabs: folders.map((folder, id) => ({ id, folder })), tab: active });
      useApp.getState().open(folders[active]);
    }, fail)
    .finally(() => (started = true));
  let saveSoon: ReturnType<typeof setTimeout> | undefined;
  const saveTabs = () => {
    const s = useApp.getState();
    const open = s.tabs.filter((t) => tabFolder(s, t));
    api.saveTabs({ folders: open.map((t) => tabFolder(s, t)!), active: Math.max(0, open.findIndex((t) => t.id === s.tab)) }).catch(() => {});
  };
  const offTabs = useApp.subscribe((s, p) => {
    if (!started || (s.tabs === p.tabs && s.tab === p.tab && s.folder === p.folder)) return;
    clearTimeout(saveSoon);
    saveSoon = setTimeout(saveTabs, 300);
  });
  const offs = [
    api.onFolderChanged(() => useApp.getState().refresh()),
    api.onDownload((e) => useApp.getState().onDownload(e)),
    api.onFilesRead((e) => useApp.getState().onFilesRead(e)),
    api.onPreviewsUpdated((path, rendered) => useApp.setState({ files: useApp.getState().files.map((f) => (f.path === path ? { ...f, rendered } : f)) })),
    api.onDrivesChanged(places),
    api.onCardInserted((drive) =>
      useApp.getState().notify(`Memory card in ${drive.slice(0, 2)}`, false, { label: "Get photos", run: () => useApp.getState().setDialog("import") }),
    ),
  ];
  // Camera Raw cut off while starting on the GPU (Photoshop killed, crashed) starts without it from then on, slower and
  // without saying why. Looked for at start and whenever Index comes back to the front; said once per finding.
  let gpuSaid = "";
  const checkGpu = () =>
    api.gpuOff().then((apps) => {
      const said = apps.join(" and ");
      if (said && said !== gpuSaid) {
        const s = useApp.getState();
        s.notify(`Camera Raw in ${said} will start without the GPU next time: it was cut off while starting on it`, false, {
          label: "Turn the GPU back on",
          run: () => api.gpuOn().then(() => s.notify("Camera Raw will use the GPU again"), fail),
        });
      }
      gpuSaid = said;
    }, () => {});
  checkGpu();
  window.addEventListener("focus", checkGpu);
  // "Download selected": the chosen online-only photos download, instead of whatever was still waiting.
  const offSelect = useApp.subscribe((s, prev) => {
    if (s.downloadMode !== "selected" || s.selected === prev.selected) return;
    const paths = chosenNow().filter(awaitsDownload).map((f) => f.path);
    // Selecting among photos on this PC, with nothing waiting to download, has nothing to ask the backend.
    if (paths.length || Object.values(s.fetching).includes("queued")) s.queueDownloads(paths);
  });
  return () => {
    window.removeEventListener("focus", checkGpu);
    clearTimeout(saveSoon);
    offTabs();
    offSelect();
    offs.forEach((off) => off.then((unlisten) => unlisten()));
  };
}

/** A tab's folder: the store's own for the tab in front. */
export const tabFolder = (s: { tab: number; folder: string | null }, t: Tab) => (t.id === s.tab ? s.folder : t.folder);

/** Shows what went wrong in the status bar: where a failed call to Windows or the backend ends up. */
export const fail = (e: unknown) => useApp.getState().notify(String(e), true);

/** The selected files, or every file when nothing is selected. */
export function chosenOrAll() {
  const chosen = chosenNow();
  return chosen.length ? chosen : orderedNow();
}

let last: { of: Arrangement; is: ReturnType<typeof arrange> } | undefined;
/** arrange() of the store's files, filters, stacks and open stacks: worked out once per change, shared by every
 * panel, shortcut and menu. */
function arranged(s: Arrangement) {
  const o = last?.of;
  if (!last || o!.files !== s.files || o!.filters !== s.filters || o!.stacks !== s.stacks || o!.expanded !== s.expanded)
    last = { of: { files: s.files, filters: s.filters, stacks: s.stacks, expanded: s.expanded }, is: arrange(s) };
  return last.is;
}

export const useArranged = () => useApp(arranged);

/** Everything the grid shows, in order: subfolders, then photos. Selection, search and the keyboard work on it. */
export function useGridItems(): { path: string; name: string }[] {
  const folders = useApp((s) => s.folders);
  const { visible } = useArranged();
  return useMemo(() => [...folders, ...visible], [folders, visible]);
}

/** A DNG pasted onto whose preview Camera Raw hasn't rendered again yet. */
export const isOutdated = (f: FileEntry, pasted: Record<string, number>) => (f.preview?.date ?? 0) < (pasted[f.path] ?? 0);

/** The folder's photos after filters, name order and stacks: what the grid shows and the loupe browses. */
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
