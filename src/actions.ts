// What shortcuts, menus and buttons do to the chosen photos: rate, label, copy and paste Camera Raw settings, stack,
// open; and the file tools: copy, cut, paste, delete, new folder, rename, drag onto a folder. Each one acts through
// the store and reports in the status bar.
import type React from "react";
import { api } from "./api";
import { stems } from "./arrange";
import { basename } from "./format";
import { chosenNow, useApp, type MenuEntry } from "./store";

/** Bridge's toggle: a label every chosen photo already has comes off, otherwise it goes on. */
export function toggleLabel(label: string) {
  const files = chosenNow();
  if (!files.length) return;
  const all = files.every((f) => f.label === label);
  useApp.getState().setMeta(files.map((f) => f.path), { label: all ? null : label });
}

/** 0 to 5 stars, or -1 to reject. */
export function rate(rating: number) {
  const files = chosenNow();
  if (files.length) useApp.getState().setMeta(files.map((f) => f.path), { rating });
}

export async function copySettings() {
  const s = useApp.getState();
  const { lead, files } = s;
  if (!lead || !files.some((f) => f.path === lead)) return; // a folder has no settings
  try {
    s.setClip({ from: basename(lead), groups: await api.copyDevelop(lead) });
    s.notify(`Copied Camera Raw settings from ${basename(lead)}`);
  } catch (e) {
    s.notify(String(e), true);
  }
}

/** Opens the paste dialog for the chosen photos. */
export function pasteSettings() {
  const s = useApp.getState();
  if (!s.clip) return s.notify("Copy settings from a photo first (Ctrl+Alt+C)", true);
  if (chosenNow().length) s.setDialog("paste");
}

/** Ctrl+G: the chosen photos become one stack (taken out of any stack they were in). */
export function stackChosen() {
  const s = useApp.getState();
  const mine = stems(chosenNow());
  if (mine.length < 2) return s.notify("Select two or more photos to stack", true);
  const rest = s.stacks.map((st) => st.filter((x) => !mine.includes(x))).filter((st) => st.length > 1);
  s.setStacks([...rest, mine]);
}

/** Ctrl+Shift+G: the stacks the chosen photos are in come apart. */
export function unstackChosen() {
  const s = useApp.getState();
  const mine = new Set(stems(chosenNow()));
  s.setStacks(s.stacks.filter((st) => !st.some((x) => mine.has(x))));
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

/** Opens Photoshop's Image Processor with the photos (Bridge's Tools > Photoshop > Image Processor). */
export function imageProcessor(paths: string[]) {
  const s = useApp.getState();
  s.notify("Opening Image Processor in Photoshop…");
  api.imageProcessor(paths).catch((e) => s.notify(String(e), true));
}

/** Copies text to the clipboard and says so. */
export function copyText(text: string, said = `Copied ${text}`) {
  const { notify } = useApp.getState();
  navigator.clipboard.writeText(text).then(() => notify(said), (e) => notify(String(e), true));
}

/** The right-click menu of a folder in the tree or Favorites. */
export function folderMenu(path: string): MenuEntry[] {
  const s = useApp.getState();
  return [
    { label: "Open", run: () => s.open(path) },
    { label: "Open in Explorer", run: () => api.reveal(path, true).catch((e) => s.notify(String(e), true)) },
    { label: "Copy path", run: () => copyText(path) },
    { label: "Paste into folder", run: () => pasteFiles(path) },
    null,
    { label: s.pinned.includes(path) ? "Unpin from Favorites" : "Pin to Favorites", run: () => s.togglePin(path) },
  ];
}

// --- File tools ---------------------------------------------------------------------------------------------------

/** What the file tools act on: the selected folders, then the chosen photos (a collapsed stack's hidden ones too). */
export function chosenPaths() {
  const s = useApp.getState();
  return [...s.folders.filter((f) => s.selected.has(f.path)).map((f) => f.path), ...chosenNow().map((f) => f.path)];
}

/** Reports what a file job did, then shows the folder as it is now (the watcher would, a moment later). */
function report(job: Promise<string>) {
  const s = useApp.getState();
  return job.then((text) => s.notify(text), (e) => s.notify(String(e), true)).finally(() => s.refresh());
}

/** Ctrl+C / Ctrl+X: the chosen items onto the Windows clipboard, to paste here or in Explorer. */
export function copyFiles(cut: boolean) {
  const s = useApp.getState();
  const paths = chosenPaths();
  if (!paths.length) return;
  const what = paths.length === 1 ? basename(paths[0]) : `${paths.length} items`;
  api.copyFiles(paths, cut).then(
    () => s.notify(`${cut ? "Cut" : "Copied"} ${what}: paste with Ctrl+V, here or in Explorer`),
    (e) => s.notify(String(e), true),
  );
}

/** Ctrl+V: the clipboard's files into `dest` (the open folder), moved when they were cut. */
export function pasteFiles(dest = useApp.getState().folder) {
  if (dest) report(api.pasteFiles(dest));
}

/** Del: the chosen items to the Recycle Bin; Shift+Del: deleted for good once Windows has asked. */
export function deleteChosen(permanent: boolean) {
  const paths = chosenPaths();
  if (paths.length) report(api.deleteFiles(paths, permanent));
}

/** Ctrl+Shift+N: a new folder in the open folder, selected, its name ready to type over. */
export async function newFolder() {
  const s = useApp.getState();
  if (!s.folder) return;
  try {
    const path = await api.newFolder(s.folder);
    await s.refresh();
    s.selectPaths([path], path);
    s.setRenaming(path);
  } catch (e) {
    s.notify(String(e), true);
  }
}

/** F2: the chosen item's name becomes editable in the grid; several chosen photos get Batch rename. */
export function startRename() {
  const s = useApp.getState();
  const paths = chosenPaths();
  if (paths.length === 1) s.setRenaming(paths[0]);
  else if (chosenNow().length) s.setDialog("rename");
}

/** Gives the item `name` (a photo's without its extension), then selects it under its new name. */
export async function renameTo(path: string, name: string) {
  const s = useApp.getState();
  s.setRenaming(null);
  try {
    const to = await api.renameItem(path, name);
    await s.refresh();
    if (useApp.getState().selected.has(path)) s.selectPaths([to], to);
  } catch (e) {
    s.notify(String(e), true);
  }
}

// Dragging items onto a folder moves them there; with Ctrl held, copies. The dragged paths stay here: a drag's own
// data can't be read until the drop.
let dragged: string[] = [];
const parentOf = (path: string) => path.slice(0, path.lastIndexOf("\\"));
const DRAG_TYPE = "application/x-index-paths";

export function startDrag(e: React.DragEvent, paths: string[]) {
  dragged = paths;
  e.dataTransfer.setData(DRAG_TYPE, paths.join("\n"));
  e.dataTransfer.effectAllowed = "copyMove";
}

export function endDrag() {
  dragged = [];
  document.querySelectorAll(".drop-target").forEach((el) => el.classList.remove("drop-target"));
}

/** Whether what's being dragged can go into `dest`: not into itself or its own subfolder, and a move not where it is. */
function droppable(dest: string, copy: boolean) {
  const d = dest.toLowerCase();
  const inside = dragged.some((p) => d === p.toLowerCase() || d.startsWith(p.toLowerCase() + "\\"));
  const home = dragged.every((p) => parentOf(p).toLowerCase() === d);
  return dragged.length > 0 && !inside && (copy || !home);
}

/** Over a folder (`el` shows it): says move or copy, and marks it. */
export function dragOver(e: React.DragEvent, dest: string, el: Element) {
  if (!droppable(dest, e.ctrlKey)) return;
  e.preventDefault();
  e.dataTransfer.dropEffect = e.ctrlKey ? "copy" : "move";
  el.classList.add("drop-target");
}

export function dropOn(e: React.DragEvent, dest: string) {
  const copy = e.ctrlKey;
  if (droppable(dest, copy)) {
    e.preventDefault();
    report(api.moveFiles(dragged, dest, copy));
  }
  endDrag();
}

/** A tree row or Favorite as a drop target. */
export const dropProps = (dest: string) => ({
  onDragOver: (e: React.DragEvent) => dragOver(e, dest, e.currentTarget),
  onDragLeave: (e: React.DragEvent) => e.currentTarget.classList.remove("drop-target"),
  onDrop: (e: React.DragEvent) => dropOn(e, dest),
});
