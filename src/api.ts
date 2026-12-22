import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { ExportSize } from "./exportSize";

// What photos hold changes one thing at a time, in the order pressed, so a second rating never lands before the first
// and Ctrl+Z undoes the change just made; it also waits for the renames, moves and deletes still going.
let last: Promise<unknown> = Promise.resolve();
const inTurn = <T>(run: () => Promise<T>) => {
  const mine = last.then(run);
  last = mine.catch(() => {});
  return mine;
};
const jobs = new Set<Promise<unknown>>();
const fileJob = <T>(job: Promise<T>) => {
  jobs.add(job);
  const done = () => void jobs.delete(job);
  job.then(done, done);
  return job;
};
const undoing = (args: { id: number | null; sure: boolean; redo: boolean }) => inTurn(() => Promise.allSettled(jobs).then(() => invoke<UndoResult>("undo", args)));

/** thumb: grid tiles (512 px); medium: big tiles (about 1,000 px); large: Preview and the loupe (2,048 px); full: zoom. */
export type Size = "thumb" | "medium" | "large" | "full" | "video";

export interface Folder {
  name: string;
  path: string;
  /** Has a subfolder of its own (drives: assumed). */
  hasChildren: boolean;
}

/** Everything comes from the file itself (and a raw file's .xmp sidecar); online-only files are never read. */
export interface FileEntry {
  name: string;
  path: string;
  bytes: number;
  /** Unix seconds. */
  modified: number;
  /** A raw format DNG Converter can turn into DNG. */
  raw: boolean;
  /** An MP4 or MOV; a DNG. Sent only when true. */
  video?: boolean;
  dng?: boolean;
  /** A photo or video; other files (PDF, documents) show as an icon and never download. */
  media: boolean;
  /** Only a placeholder on this PC (QSync online-only): never read, so nothing downloads. */
  online: boolean;
  /** Not read yet: a folder new to Index lists at once, and its photos follow in "files-read" events. */
  pending: boolean;
  /** The preview Index can show. date (unix seconds) versions its URL; full: over 2048 px, so it can zoom to 100 %. */
  preview: { date: number; full: boolean } | null;
  /** When Camera Raw rendered it as its settings are now (unix seconds): that render shows, except at 100 %. */
  rendered?: number;
  rating: number;
  label: string | null;
  /** EXIF orientation (1–8); previews are stored unrotated. */
  rotation: number;
  width: number | null;
  height: number | null;
  /** EXIF DateTimeOriginal, "YYYY-MM-DD HH:MM:SS". */
  created: string | null;
  camera: string | null;
  lens: string | null;
  /** Seconds. */
  shutter: number | null;
  aperture: number | null;
  /** EV. */
  compensation: number | null;
  iso: number | null;
  focalLength: number | null;
  /** Marked for Camera Raw to update its AI edits: pasted AI masks, a DNG made from a raw file with AI edits. */
  aiUpdate?: boolean;
  /** A video's length in seconds and frames per second. */
  duration?: number;
  fps?: number;
}

export type DriveKind = "fixed" | "removable" | "network" | "cd";
export type KnownKind = "home" | "desktop" | "documents" | "downloads" | "pictures" | "music" | "videos";
export interface Places {
  drives: { path: string; kind: DriveKind }[];
  /** [path, kind] of each known folder the system reports. */
  known: [string, KnownKind][];
}

/** A copied Camera Raw setting: its panel group, its name, and whether it pastes unless unticked (off: what belongs to
 * one photo, like its crop or masks). */
export type Part = [group: string, setting: string, byDefault: boolean];

export const api = {
  /** The drives with their kind, and the user's known folders (home, Desktop, Documents, ...). */
  places: () => invoke<Places>("places"),
  subfolders: (path: string) => invoke<Folder[]>("subfolders", { path }),
  /** A typed folder path as Windows writes it; fails for a path that isn't a folder. */
  folderPath: (path: string) => invoke<string>("folder_path", { path }),
  listFiles: (path: string) => invoke<FileEntry[]>("list_files", { path }),
  /** The tabs from last time whose folders are still there (else Pictures), and the one in front. */
  startTabs: () => invoke<SavedTabs>("start_tabs"),
  saveTabs: (tabs: SavedTabs) => invoke<void>("save_tabs", { tabs }),
  /** Deletes the previews Index keeps that were used longest ago, until the rest fit in `gb` GB (0: all of them). */
  prunePreviews: (gb: number) => invoke<void>("prune_previews", { gb }),
  /** How much room the previews Index keeps take, in bytes. */
  previewCacheSize: () => invoke<number>("preview_cache_size"),
  /** Starts converting raw files of one folder to DNG; progress arrives through onConvertProgress. */
  convertToDng: (paths: string[], compression: Compression) => invoke<void>("convert_to_dng", { paths, compression }),
  onConvertProgress: (handler: (p: ConvertProgress) => void) => listen<ConvertProgress>("convert-progress", (e) => handler(e.payload)),
  /** Starts exporting photos into `dest`, once per row; progress arrives through onExportProgress. `outdated`: the DNGs
   * among them whose settings changed since their preview was rendered, which are rendered first. */
  exportPhotos: (paths: string[], outdated: string[], rows: ExportRowJob[], dest: string) => invoke<void>("export_photos", { paths, outdated, rows, dest }),
  onExportProgress: (handler: (p: ExportProgress) => void) => listen<ExportProgress>("export-progress", (e) => handler(e.payload)),
  /** Windows' folder picker, opened at `start`; null when cancelled. */
  pickFolder: (start?: string) => invoke<string | null>("pick_folder", { start }),
  /** Downloads these online-only files in the background, in order, instead of whatever was still waiting. */
  download: (paths: string[]) => invoke<void>("download", { paths }),
  /** Photos open in Camera Raw via Photoshop, other files in their default app. */
  openFiles: (paths: string[]) => invoke<void>("open_files", { paths }),
  /** Memory cards: removable drives with a DCIM folder. */
  cards: () => invoke<string[]>("cards"),
  /** The photos and videos on a card (under its DCIM) or in a folder, read like a folder's. */
  scanCard: (source: string) => invoke<[files: FileEntry[], known: string[]]>("scan_card", { source }),
  /** The file names in each folder (none for a folder that isn't there yet). */
  namesIn: (folders: string[]) => invoke<string[][]>("names_in", { folders }),
  /** Copies [from, to] pairs, never over a file, then converts the raw files to DNG when `dng`; progress arrives
   * through onImportProgress. */
  importFiles: (pairs: [string, string][], dng: Compression | null) => invoke<void>("import_files", { pairs, dng }),
  /** Stops a long job after the photos it's on; what's done stays. Its progress says when it has. */
  stop: (job: Job) => invoke<void>("stop", { job }),
  /** The long jobs running now, in words ("exporting"). */
  runningJobs: () => invoke<string[]>("running_jobs"),
  /** The window closes once the jobs it was asked to stop have. */
  onClosing: (handler: () => void) => listen("closing", handler),
  onImportProgress: (handler: (p: ImportProgress) => void) => listen<ImportProgress>("import-progress", (e) => handler(e.payload)),
  /** A drive came or went. */
  onDrivesChanged: (handler: () => void) => listen("drives-changed", () => handler()),
  /** A memory card was put in: its drive, "E:\". */
  onCardInserted: (handler: (drive: string) => void) => listen<string>("card-inserted", (e) => handler(e.payload)),
  /** Photoshop's Image Processor with these photos, as Bridge hands them over; resolves when its dialog closes. */
  imageProcessor: (paths: string[]) => invoke<void>("image_processor", { paths }),
  /** Photos My Style has learned from, and whether its image model is on this PC. */
  styleInfo: () => invoke<{ learned: number; model: boolean }>("style_info"),
  /** Runs My Style on photos or folders (reset: forgets everything learned); resolves to its report. */
  runStyle: (cmd: "learn" | "apply" | "clean" | "reset", paths: string[]) => invoke<string>("run_style", { cmd, paths }),
  /** What a running My Style is doing: downloading the model, how many photos are done. */
  onStyleProgress: (handler: (step: StyleProgress) => void) => listen<StyleProgress>("style-progress", (e) => handler(e.payload)),
  /** Takes the photos off "AI edits to update" (Camera Raw updated them); returns failures. */
  aiUpdated: (paths: string[]) => inTurn(() => invoke<string[]>("ai_updated", { paths })),
  /** Puts files and folders on the Windows clipboard, to paste here or in Explorer; cut: to move them. */
  copyFiles: (paths: string[], cut: boolean) => invoke<void>("copy_files", { paths, cut }),
  /** Pastes the clipboard's files into the folder, moved when they were cut; resolves to what happened. */
  pasteFiles: (dest: string) => fileJob(invoke<string>("paste_files", { dest })),
  /** Moves (copy: copies) files and folders into the folder; resolves to what happened. */
  moveFiles: (paths: string[], dest: string, copy: boolean) => fileJob(invoke<string>("move_files", { paths, dest, copy })),
  /** To the Recycle Bin, or (permanent) deleted for good once Windows has asked; resolves to what happened. */
  deleteFiles: (paths: string[], permanent: boolean) => fileJob(invoke<string>("delete_files", { paths, permanent })),
  /** Makes "New folder" (or "New folder (2)"...) in the folder; resolves to its path. */
  newFolder: (parent: string) => invoke<string>("new_folder", { parent }),
  /** Renames a folder, or a photo with its sidecar (name without the extension); resolves to the new path. */
  renameItem: (path: string, name: string) => fileJob(invoke<string>("rename_item", { path, name })),
  /** Selects the file or folder in Explorer; inside: opens the folder itself. */
  reveal: (path: string, inside = false) => invoke<void>("reveal", { path, inside }),
  /** The clipboard's text, read by the app (the webview's own clipboard API asks the user first). */
  clipboardText: () => invoke<string | null>("clipboard_text"),
  /** Writes rating (-1..5) and/or label ("" removes it) into each file's XMP; returns "name: reason" failures. */
  setMeta: (paths: string[], rating?: number, label?: string) => inTurn(() => invoke<string[]>("set_meta", { paths, rating, label })),
  /** Copies a photo's Camera Raw settings; returns the settings found, in Camera Raw's panel order. */
  copyDevelop: (path: string) => invoke<Part[]>("copy_develop", { path }),
  /** Renames by name stem ([old, new] pairs); sidecars and same-name files move along. */
  renameFiles: (folder: string, pairs: [string, string][]) => fileJob(invoke<void>("rename_files", { folder, pairs })),
  loadStacks: (folder: string) => invoke<string[][]>("load_stacks", { folder }),
  saveStacks: (folder: string, stacks: string[][]) => inTurn(() => invoke<void>("save_stacks", { folder, stacks })),
  /** The folder's filters as last left (saved in the folder), ticked values per facet. */
  loadFilters: (folder: string) => invoke<Record<string, string[]>>("load_filters", { folder }),
  saveFilters: (folder: string, filters: Record<string, string[]>) => invoke<void>("save_filters", { folder, filters }),
  /** Camera Raw's defaults again on each photo, crop and masks too; returns failures. */
  resetDevelop: (paths: string[]) => inTurn(() => invoke<string[]>("reset_develop", { paths })),
  /** Pastes the chosen copied settings (by name, as in Part); returns failures. */
  pasteDevelop: (paths: string[], chosen: string[]) => inTurn(() => invoke<string[]>("paste_develop", { paths, chosen })),
  /** The apps ("Photoshop", "Lightroom") whose Camera Raw starts without the GPU next time: it was cut off while
   * starting on it. gpuOn lets it use the GPU again. */
  gpuOff: () => invoke<string[]>("gpu_off"),
  gpuOn: () => invoke<number>("gpu_on"),
  /** Versions, Index's folders, Camera Raw and its fresh previews: the Diagnostics dialog. */
  diagnostics: () => invoke<Diagnostics>("diagnostics"),
  /** Starts a Camera Raw helper to see that it answers; how long that took (seconds). */
  checkHelper: () => invoke<number>("check_helper"),
  /** What Index changed (ratings, labels, settings, renames, moves, stacks...), newest first. */
  history: () => invoke<HistoryEntry[]>("history_list"),
  /** What Ctrl+Z would undo now, if anything. */
  undoTarget: () => invoke<HistoryEntry | null>("undo_target"),
  /** What Ctrl+Y would redo: the undo it takes back (its label starts "Undo "). */
  redoTarget: () => invoke<HistoryEntry | null>("redo_target"),
  /** Undoes the operation (none: what Ctrl+Z undoes). Putting back what Camera Raw did only when `sure`; else the
   * answer's `ask` says how many photos it would change. */
  undo: (id: number | null, sure: boolean) => undoing({ id, sure, redo: false }),
  /** Ctrl+Y: does again what the newest undo took back. */
  redo: () => undoing({ id: null, sure: true, redo: true }),
  onDownload: (handler: (e: DownloadEvent) => void) => listen<DownloadEvent>("download", (e) => handler(e.payload)),
  /** What Index shows, for Claude's tools (mcp.rs): their photos when Claude names none, and the Export and DNG settings. */
  mcpView: (view: McpView) => invoke<void>("mcp_view", { view }),
  /** Claude did something through Index's tools; `undo`: History has it. */
  onMcpDid: (handler: (e: { text: string; undo: boolean }) => void) => listen<{ text: string; undo: boolean }>("mcp-did", (e) => handler(e.payload)),
  /** Claude asks Index to open a folder with these photos selected. */
  onMcpShow: (handler: (e: { folder: string; paths: string[] }) => void) => listen<{ folder: string; paths: string[] }>("mcp-show", (e) => handler(e.payload)),
  /** Index changed these DNGs' Camera Raw settings: [path, before, after], the settings as a number. */
  onSettingsChanged: (handler: (changes: SettingsChange[]) => void) => listen<SettingsChange[]>("settings-changed", (e) => handler(e.payload)),
  /** Files and folders went elsewhere or got another name (undo too): [from, to] each; `stems`: names without
   * extension, for every file of that name. */
  onPathsMoved: (handler: (pairs: [string, string][], stems: boolean) => void) => listen<[[string, string][], boolean]>("paths-moved", (e) => handler(...e.payload)),
  /** Camera Raw rendered a photo as its settings are now: [path, when]. */
  onPreviewsUpdated: (handler: (path: string, at: number) => void) => listen<[string, number]>("previews-updated", (e) => handler(...e.payload)),
  /** Fires when the open folder's files change (an edit elsewhere, a conversion, a download). */
  onFolderChanged: (handler: () => void) => listen("folder-changed", handler),
  /** Photos of `folder` read after its listing came back (it had them `pending`). */
  onFilesRead: (handler: (e: FilesRead) => void) => listen<FilesRead>("files-read", (e) => handler(e.payload)),
};

export type Job = "import" | "convert" | "export" | "style";

export type SettingsChange = [path: string, was: string, now: string];

/** The open tabs' folders and the index of the one in front, kept between runs (tabs.json). */
export interface SavedTabs {
  folders: string[];
  active: number;
}

/** What Index shows, as Claude's tools take it. Export rows have their sizes read (export_photos' rows); none when one
 * can't be read. */
export interface McpView {
  folder: string | null;
  selected: string[];
  outdated: string[];
  exportRows: unknown[];
  exportDest: string | null;
  dngCompression: Compression;
}

/** What the Diagnostics dialog shows (lib.rs, camera_raw.rs). Times are unix seconds. */
export interface Diagnostics {
  version: string;
  windows: string | null;
  webview: string | null;
  /** Index's folders: settings, its data on this PC (history, the helper), thumbnails. */
  settings: string;
  data: string;
  thumbs: string;
  cameraRaw: {
    helper: string;
    /** The helper's file time; null when it isn't there. */
    helperDate: number | null;
    plugin: string | null;
    pluginVersion: string | null;
    /** Helper and Camera Raw were both there when Index started, so photos render. */
    active: boolean;
    /** Photos waiting to render. */
    waiting: number;
    kept: number;
    renders: { done: number; failed: number; lastAt: number; lastSecs: number; lastError: string | null };
  };
  /** The apps whose Camera Raw starts without the GPU next time. */
  gpuOff: string[];
  /** Claude's MCP bridge: the port Index listens on (0: off), the bridges connected, and Index's program file. */
  mcpPort: number;
  mcpClients: number;
  exe: string;
}

/** One thing Index changed (history.rs). */
export interface HistoryEntry {
  /** Milliseconds since 1970. */
  id: number;
  label: string;
  /** How many photos (or `files`: files, folders or stacked photos). */
  photos: number;
  /** Undone already: nothing left to undo. */
  undone: boolean;
  /** Made by undoing that one: undoing this does it again. */
  undoes: number | null;
  /** What the photos held before they went to Camera Raw. */
  snapshot: boolean;
  /** The folder it was in; none in entries from before v0.6. */
  folder: string | null;
  /** It changed files or stacks, not what photos hold. */
  files: boolean;
  /** Undo can't take it back: what to do instead. */
  advice: string | null;
}

export interface UndoResult {
  id: number;
  /** What was undone, or (`redo`) done again. */
  label: string;
  redo: boolean;
  /** A Camera Raw snapshot asks first: how many photos it would put back. Nothing was done yet. */
  ask: number | null;
  /** It can't be undone here: what to do instead. Nothing was done. */
  advice: string | null;
  /** It was about files or stacks, not what photos hold. */
  files: boolean;
  /** How many were put back. */
  count: number;
  /** Photos whose settings, rating and label were put back. */
  restored: string[];
  /** Names of photos changed since, left as they are. */
  changed: string[];
  /** Names of those no longer where they were (deleted, renamed or moved since). */
  gone: string[];
  /** "name: reason" per photo that couldn't be put back. */
  failed: string[];
}

export interface DownloadEvent {
  path: string;
  state: "downloading" | "done" | "failed";
}

/** How far a My Style run is: `done` of `total`, or no count when `total` is 0. */
export interface StyleProgress {
  text: string;
  done: number;
  total: number;
}

/** How DNGs are compressed (convert.rs): rounded under the noise then lossless JPEG XL, lossless JPEG XL, or the
 * classic lossless JPEG older apps open. */
export type Compression = "rounded" | "lossless" | "classic";

/** The DNG compressions to pick from, on the Convert button and in Get photos. Sizes and times measured on D750 NEFs (convert.rs). */
export const COMPRESSIONS: { id: Compression; label: string; hint: string }[] = [
  {
    id: "rounded",
    label: "Smallest",
    hint: "Raw values rounded below the sensor's noise, then lossless JPEG XL: about a third of the raw file, with no visible change.",
  },
  { id: "lossless", label: "Lossless", hint: "Lossless JPEG XL: every raw value as the camera wrote it, about two thirds of the raw file." },
  {
    id: "classic",
    label: "Lossless, for older apps",
    hint: "Lossless JPEG, DNG's compression before JPEG XL: about three quarters of the raw file, five times faster to make, and apps without JPEG XL open it.",
  },
];

/** Where a conversion leaves the raw files, said under the compression choice. */
export const ORIGINALS_NOTE = "The raw files and their .xmp and .acr move to an Originals subfolder.";

export interface ImportProgress {
  total: number;
  done: number;
  bytes: number;
  totalBytes: number;
  /** Converting the copied raw files to DNG: [done, total]. */
  converting: [number, number] | null;
  /** "file name: reason" per file not copied or converted. */
  failed: string[];
  /** Once finished: the paths on the card that were copied. */
  copied: string[];
  finished: boolean;
}

export interface ConvertProgress {
  total: number;
  done: number;
  /** "file name: reason" per file not converted, or whose original stayed in place. */
  failed: string[];
  /** New DNGs whose raw file had AI edits (.acr): Camera Raw has to recompute them ("Update AI edits"). */
  ai: string[];
  finished: boolean;
}

export type ExportFormat = "jpg" | "png" | "webp" | "avif";
/** sRGB and Display P3 convert the colours (and tag the file); "keep" leaves the photo's own profile. */
export type ExportProfile = "srgb" | "p3" | "keep";

/** One export setting as the backend takes it (export.rs, Row). */
interface ExportRowJob {
  size: ExportSize;
  format: ExportFormat;
  suffix: string;
  /** 1 to 100 for JPEG, WebP and AVIF; PNG is lossless. */
  quality: number;
  /** sRGB when missing. */
  profile?: ExportProfile;
}

export interface FilesRead {
  folder: string;
  files: FileEntry[];
}

export interface ExportProgress {
  total: number;
  done: number;
  /** "file name: reason" per photo not exported. */
  failed: string[];
  finished: boolean;
  /** The folder the files went to. */
  dest: string;
}


/** URL of a photo's preview at a size ("thumb": grid tile, "full": for 100 %, "video": the video to play), if it has
 * one. */
export function previewUrl(file: FileEntry, size: Size): string | undefined {
  const p = file.preview;
  if (!p || (size === "full" && !p.full)) return undefined;
  const v = file.rendered && size !== "full" ? `r${file.rendered}` : p.date;
  return `http://preview.localhost/${size}/${encodeURIComponent(file.path)}?v=${v}`;
}
