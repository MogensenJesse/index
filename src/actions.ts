// What shortcuts, menus and buttons do to the chosen photos: rate, label, copy and paste Camera Raw settings, stack,
// open; and the file tools: copy, cut, paste, delete, new folder, rename, drag onto a folder. Each one acts through
// the store and reports in the status bar.
import type React from "react";
import { api, type FileEntry } from "./api";
import { stems } from "./arrange";
import { basename, dirname, plural } from "./format";
import { chosenNow, fail, nextPhoto, notChanged, useApp, type MenuEntry } from "./store";

/** Bridge's toggle: a label every chosen photo already has comes off, otherwise it goes on. */
export function toggleLabel(label: string) {
  const files = chosenNow();
  if (!files.length) return;
  const all = files.every((f) => f.label === label);
  const next = nextPhoto(files);
  useApp.getState().setMeta(files.map((f) => f.path), { label: all ? null : label });
  next?.();
}

/** 0 to 5 stars, or -1 to reject. */
export function rate(rating: number) {
  const files = chosenNow();
  if (!files.length) return;
  const next = nextPhoto(files);
  useApp.getState().setMeta(files.map((f) => f.path), { rating });
  next?.();
}

export async function copySettings() {
  const s = useApp.getState();
  const { lead, files } = s;
  if (!lead || !files.some((f) => f.path === lead)) return; // a folder has no settings
  try {
    s.setClip({ from: basename(lead), parts: await api.copyDevelop(lead) });
    s.notify(`Copied Camera Raw settings from ${basename(lead)}`);
  } catch (e) {
    fail(e);
  }
}

/** Opens the paste dialog for the chosen photos. */
export function pasteSettings() {
  const s = useApp.getState();
  if (!s.clip) return s.notify("Copy settings from a photo first (Ctrl+Alt+C)", true);
  if (chosenNow().length) s.setDialog("paste");
}

/** The DNGs among `targets` that took a change: a failure reads "name: why", so a name that merely starts another
 * one's (a.dng, a.dng.dng) doesn't count as failed. */
export const pastedOnto = (targets: FileEntry[], failed: string[]) => targets.filter((f) => f.dng && !failed.some((m) => m.startsWith(`${f.name}:`)));

/** After new Camera Raw settings went into `files` (`failed` the ones they didn't): DNGs show their rendered preview,
 * which Camera Raw only redoes when it saves the photo, so those are marked outdated; then it says how it went. */
function developed(files: FileEntry[], failed: string[], done: string) {
  const s = useApp.getState();
  s.markPasted(pastedOnto(files, failed).map((f) => f.path));
  s.notify(failed.length ? notChanged(failed) : done, failed.length > 0);
  s.refresh();
}

/** Pastes the copied settings named in `chosen` onto these photos. */
export async function pasteOnto(files: FileEntry[], chosen: string[]) {
  const failed = await api.pasteDevelop(files.map((f) => f.path), chosen);
  developed(files, failed, `Pasted settings onto ${plural(files.length, "photo")}. Previews update once Camera Raw saves them (open, change anything, Done)`);
}

/** Camera Raw's defaults again on the chosen photos, crop too; Ctrl+Z undoes it. */
export async function resetSettings() {
  const files = chosenNow().filter((f) => f.media && !f.video);
  if (!files.length) return;
  try {
    const failed = await api.resetDevelop(files.map((f) => f.path));
    developed(files, failed, `Reset ${plural(files.length, "photo")} to Camera Raw's defaults. Ctrl+Z undoes it`);
  } catch (e) {
    fail(e);
  }
}

/** Opens the photos marked "AI edits to update" in Camera Raw, saying how to update them there. */
export async function updateAiEdits(files: FileEntry[]) {
  const s = useApp.getState();
  const marked = files.filter((f) => f.aiUpdate && !f.online).map((f) => f.path);
  if (!marked.length) return s.notify(`None of these ${plural(files.length, "photo")} have AI edits to update`);
  if (await openFiles(marked))
    s.notify(`Opened ${plural(marked.length, "photo")} in Camera Raw: select them all in the filmstrip, right-click, Update AI Settings, then Done. Back here, right-click them: Mark AI edits as updated.`);
}

/** Takes the chosen photos off "AI edits to update"; Ctrl+Z puts them back on. */
export async function markAiUpdated() {
  const s = useApp.getState();
  const files = chosenNow().filter((f) => f.aiUpdate);
  if (!files.length) return;
  try {
    const failed = await api.aiUpdated(files.map((f) => f.path));
    s.notify(failed.length ? notChanged(failed) : `${plural(files.length, "photo")} off AI edits to update`, failed.length > 0);
    s.refresh();
  } catch (e) {
    fail(e);
  }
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
      (e) => (fail(e), false),
    )
    .finally(() => clearTimeout(slow));
}

/** Ctrl+Z, the menu and History: undoes what Index did (none: the latest). Putting back what Camera Raw did asks first.
 * `redo` (Ctrl+Y): does again what the newest undo took back. */
export async function undo(id: number | null = null, sure = false, redo = false) {
  const s = useApp.getState();
  try {
    const u = await (redo ? api.redo() : api.undo(id, sure));
    if (u.ask !== null) {
      if (!u.ask) return s.notify("Camera Raw changed nothing in these photos since Index opened them");
      const them = u.ask === 1 ? "it" : "them";
      return s.notify(`Camera Raw changed ${plural(u.ask, "photo")} since Index opened ${them}. Put back the settings from before?`, false, {
        label: "Put back",
        run: () => undo(u.id, true),
      });
    }
    if (u.advice) return s.notify(`${u.label}: ${u.advice}. Older changes are in History.`, false, { label: "History", run: () => s.setDialog("history") });
    const thing = u.files ? "item" : "photo";
    const said = [`${u.redo ? "Redid" : "Undid"} ${u.label} on ${plural(u.count, thing)}`];
    if (u.changed.length) said.push(`${plural(u.changed.length, thing)} changed since, left as ${u.changed.length === 1 ? "it is" : "they are"}`);
    if (u.gone.length) said.push(`${u.gone.length === 1 ? `${u.gone[0]} is` : `${u.gone.length} are`} no longer there`);
    if (u.failed.length) said.push(`${u.failed.length} not ${u.redo ? "redone" : "undone"}. ${u.failed[0]}`);
    s.notify(said.join(". "), u.failed.length > 0);
    if (!u.redo) {
      // Their previews are as they were before the paste again.
      const pasted = { ...useApp.getState().pasted };
      u.restored.forEach((p) => delete pasted[p]);
      useApp.setState({ pasted });
    }
    s.refresh();
  } catch (e) {
    fail(e);
  }
}

/** Opens Photoshop's Image Processor with the photos (Bridge's Tools > Photoshop > Image Processor). */
export function imageProcessor(paths: string[]) {
  const s = useApp.getState();
  s.notify("Opening Image Processor in Photoshop…");
  api.imageProcessor(paths).catch(fail);
}

/** Copies text to the clipboard and says so. */
export function copyText(text: string, said = `Copied ${text}`) {
  const { notify } = useApp.getState();
  navigator.clipboard.writeText(text).then(() => notify(said), fail);
}

/** The right-click menu of a folder in the tree or Favorites. */
export function folderMenu(path: string): MenuEntry[] {
  const s = useApp.getState();
  return [
    { label: "Open", run: () => s.open(path) },
    { label: "Open in new tab", keys: "Middle-click", run: () => s.newTab(path) },
    { label: "Open in Explorer", run: () => api.reveal(path, true).catch(fail) },
    { label: "Copy path", run: () => copyText(path) },
    { label: "Paste into folder", run: () => pasteFiles(path) },
    null,
    { label: s.pinned.includes(path) ? "Unpin from Favorites" : "Pin to Favorites", run: () => s.togglePin(path) },
  ];
}

// --- File tools ---------------------------------------------------------------------------------------------------

/** What the file tools act on: the selected folders, then the chosen photos (a collapsed stack's hidden ones too); in
 * the loupe its photo. */
export function chosenPaths() {
  const s = useApp.getState();
  const folders = s.loupe ? [] : s.folders.filter((f) => s.selected.has(f.path));
  return [...folders, ...chosenNow()].map((f) => f.path);
}

/** Reports what a file job did, then shows the folder as it is now (the watcher would, a moment later). */
function report(job: Promise<string>) {
  const s = useApp.getState();
  return job.then((text) => s.notify(text), fail).finally(() => s.refresh());
}

/** Ctrl+C / Ctrl+X: the chosen items onto the Windows clipboard, to paste here or in Explorer. */
export function copyFiles(cut: boolean) {
  const s = useApp.getState();
  const paths = chosenPaths();
  if (!paths.length) return;
  const what = paths.length === 1 ? basename(paths[0]) : `${paths.length} items`;
  api.copyFiles(paths, cut).then(
    () => s.notify(`${cut ? "Cut" : "Copied"} ${what}: paste with Ctrl+V, here or in Explorer`),
    fail,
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
    s.setLoupe(false); // the new name is typed in the grid
    s.selectPaths([path], path);
    s.setRenaming(path);
  } catch (e) {
    fail(e);
  }
}

/** F2: the chosen item's name becomes editable in the grid; several chosen photos get Batch rename. */
export function startRename() {
  const s = useApp.getState();
  const paths = chosenPaths();
  if (paths.length === 1) {
    s.setLoupe(false); // the name is edited in the grid
    s.setRenaming(paths[0]);
  } else if (chosenNow().length) s.setDialog("rename");
}

/** Gives the item `name` (a photo's without its extension), then selects it under its new name. */
export async function renameTo(path: string, name: string) {
  const s = useApp.getState();
  s.setRenaming(null);
  try {
    const to = await api.renameItem(path, name);
    const chosen = useApp.getState().selected.has(path); // asked before the reload, which gives a gone item's place away
    await s.refresh();
    if (chosen) s.selectPaths([to], to);
  } catch (e) {
    fail(e);
  }
}

// Dragging items onto a folder moves them there; with Ctrl held, copies. The dragged paths stay here: a drag's own
// data can't be read until the drop.
let dragged: string[] = [];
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
  const home = dragged.every((p) => dirname(p).toLowerCase() === d);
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
