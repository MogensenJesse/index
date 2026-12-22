// The app-wide shortcuts, mouse buttons and right-click fallback, Bridge-style, in one place. The grid's arrows and the loupe's keys stay
// with their components (they need what's on screen); both step with arrange.ts's nextIndex.
import { copyFiles, copySettings, deleteChosen, newFolder, pasteFiles, pasteSettings, rate, stackChosen, startRename, toggleLabel, undo, unstackChosen } from "./actions";
import { api } from "./api";
import { LABELS, nextIndex } from "./arrange";
import { gridEl, showPanel } from "./layout";
import { chosenNow, gridNow, useApp, type MenuEntry } from "./store";

/** Where typing goes: text fields, not checkboxes, sliders or buttons. */
const TEXT_FIELD = "textarea, [contenteditable]:not([contenteditable=false]), input:not([type=checkbox], [type=radio], [type=range], [type=button], [type=submit], [type=color], [type=file])";

/** What uses the arrow keys itself. */
const OWN_ARROWS = "input, textarea, select, dialog, [contenteditable]:not([contenteditable=false]), [role=menu], [popover], [role=tab], .content .grid";
/** What Space and Enter press. */
const PRESSED = "button, a, [role=button], [role=checkbox]";

/** Hands a key that moves in the grid, or opens what's chosen there, to it: a click on a tab, a folder or the preview
 * takes the focus away, but not the keys. */
function toGrid(e: KeyboardEvent, target: Element | null) {
  const moves = nextIndex(e.key, 0, 1, 1) !== null;
  const opens = (e.key === " " || e.key === "Enter") && !target?.closest(PRESSED);
  if (e.ctrlKey || e.altKey || !(moves || opens) || target?.closest(OWN_ARROWS)) return false;
  const grid = gridEl();
  grid?.focus();
  grid?.dispatchEvent(new KeyboardEvent("keydown", { key: e.key, code: e.code, shiftKey: e.shiftKey, bubbles: true, cancelable: true }));
  return !!grid;
}

function onKey(e: KeyboardEvent) {
  const s = useApp.getState();
  const target = e.target instanceof Element ? e.target : null;
  const typing = target?.closest(`${TEXT_FIELD}, select, dialog`);
  // Letters by the letter, not the key's place (on AZERTY the A is where QWERTY has its Q); digits by place, since
  // AZERTY's need Shift.
  const letter = e.key.length === 1 ? e.key.toLowerCase() : "";
  const digit = /^(?:Digit|Numpad)([0-9])$/.exec(e.code)?.[1];
  // Navigation works everywhere; editing shortcuts not while typing or in a dialog. F5 and Ctrl+R do nothing (the
  // folder watcher keeps the grid current) but must never reload the page.
  if (e.altKey && e.key === "ArrowLeft" && !s.dialog) s.goBack();
  else if (e.altKey && e.key === "ArrowRight" && !s.dialog) s.goForward();
  else if (e.key === "F5" || (e.ctrlKey && e.key === "r")) {
    // swallowed
  } else if (e.ctrlKey && letter === "f") {
    if (s.loupe) s.setLoupe(false); // the box is behind it
    const box = document.querySelector<HTMLInputElement>(".search input");
    box?.focus();
    box?.select();
  }
  // Ctrl+A selects everything in the grid wherever the focus is (a slider, a checkbox, a panel), never the page's
  // text; a text field keeps its own, and an open dialog gets neither.
  else if (e.ctrlKey && !e.altKey && letter === "a" && !target?.closest(TEXT_FIELD)) {
    if (!target?.closest("dialog")) {
      s.selectAll(gridNow());
      gridEl()?.focus();
    }
  }
  // Tabs, as in browsers; not under a dialog.
  else if (e.ctrlKey && e.key === "Tab" && !s.dialog) s.stepTab(e.shiftKey ? -1 : 1);
  else if (e.ctrlKey && !e.altKey && !e.shiftKey && letter === "t" && !s.dialog) s.newTab();
  else if (e.ctrlKey && !e.altKey && !e.shiftKey && letter === "w" && !s.dialog) s.closeTab(s.tab);
  else if (e.ctrlKey && !e.altKey && !e.shiftKey && e.key === "," && !s.dialog) showPanel("settings");
  else if (!s.menu && toGrid(e, target)) {
    // the grid did it
  } else if (typing) return;
  else if (e.ctrlKey && !e.altKey && !e.shiftKey && letter === "z") undo();
  else if (e.ctrlKey && !e.altKey && (letter === "y" || (e.shiftKey && letter === "z"))) undo(null, true, true);
  else if (e.ctrlKey && e.altKey && letter === "c") copySettings();
  else if (e.ctrlKey && e.altKey && letter === "v") pasteSettings();
  else if (e.ctrlKey && e.shiftKey && letter === "r") s.setDialog("rename");
  else if (e.ctrlKey && e.shiftKey && letter === "g") unstackChosen();
  else if (e.ctrlKey && letter === "g") stackChosen();
  else if (e.ctrlKey && !e.altKey && digit !== undefined && Number(digit) <= 5) rate(Number(digit));
  else if (e.ctrlKey && !e.altKey && digit !== undefined) toggleLabel(LABELS[Number(digit) - 6]);
  else if (e.altKey && (e.key === "Delete" || e.key === "Backspace")) rate(-1);
  // Explorer's file keys. Ctrl+C with text selected on the page copies that text instead.
  else if (e.ctrlKey && !e.altKey && letter === "c" && !getSelection()?.toString()) copyFiles(false);
  else if (e.ctrlKey && !e.altKey && letter === "x") copyFiles(true);
  else if (e.ctrlKey && !e.altKey && letter === "v") pasteFiles();
  else if (e.key === "Delete" && !e.ctrlKey) deleteChosen(e.shiftKey);
  else if (e.key === "F2") startRename();
  else if (e.ctrlKey && e.shiftKey && letter === "n") newFolder();
  else return;
  e.preventDefault();
}

/** The webview's own keys (reload, print, find, caret browsing, downloads, page source) do nothing wherever the focus
 * is: a name being edited keeps its keys to itself, so this comes before anything else hears them. */
function noBrowserKeys(e: KeyboardEvent) {
  const own = e.ctrlKey && !e.altKey ? "rpfgju".includes(e.key.toLowerCase()) : ["F3", "F5", "F7"].includes(e.key);
  if (own) e.preventDefault();
}

/** A file dragged in from Explorer would replace the app with itself: not taken, and shown so. */
function noFileDrop(e: DragEvent) {
  if (e.defaultPrevented || !e.dataTransfer?.types.includes("Files")) return;
  e.preventDefault();
  e.dataTransfer.dropEffect = "none";
}

/** The mouse's back (3) and forward (4) buttons, like Alt+Left/Right; a middle-click on a folder (data-folder: the
 * tree, Favorites, a tile, a crumb) opens it in a new tab. */
function onMouse(e: MouseEvent) {
  const s = useApp.getState();
  const folder = e.button === 1 && e.target instanceof Element ? e.target.closest<HTMLElement>("[data-folder]")?.dataset.folder : undefined;
  if (e.button !== 3 && e.button !== 4 && !folder) return;
  e.preventDefault();
  if (s.dialog) return; // a dialog works on the folder under it
  if (e.button === 3) s.goBack();
  else if (e.button === 4) s.goForward();
  else if (folder) s.newTab(folder);
}

/** No autoscroll under a middle-click, as in Explorer: it would start under every click that opens a tab. */
const noAutoscroll = (e: MouseEvent) => e.button === 1 && e.preventDefault();

/** A text field's commands; execCommand keeps the field's own undo history and tells React. */
function fieldMenu(field: HTMLInputElement | HTMLTextAreaElement): MenuEntry[] {
  const run = (command: string) => () => (field.focus(), document.execCommand(command));
  const some = field.selectionStart !== field.selectionEnd; // null for number fields: no Cut or Copy there
  return [
    { label: "Undo", keys: "Ctrl+Z", run: run("undo") },
    { label: "Redo", keys: "Ctrl+Y", run: run("redo") },
    null,
    { label: "Cut", keys: "Ctrl+X", run: run("cut"), disabled: !some },
    { label: "Copy", keys: "Ctrl+C", run: run("copy"), disabled: !some },
    { label: "Paste", keys: "Ctrl+V", run: () => api.clipboardText().then((text) => text && (field.focus(), document.execCommand("insertText", false, text))) },
    null,
    { label: "Select all", keys: "Ctrl+A", run: run("selectAll") },
  ];
}

/** Right-click where no component showed a menu of its own: a text field gets its commands, selected text Copy, the
 * preview and loupe the photo menu, and anywhere else nothing (never the webview's menu with Back, Reload, Print). */
function onContextMenu(e: MouseEvent) {
  if (e.defaultPrevented) return;
  e.preventDefault();
  const s = useApp.getState();
  const at = { x: e.clientX, y: e.clientY };
  const target = e.target instanceof Element ? e.target : null;
  const text = getSelection()?.toString();
  if ((target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement) && !target.readOnly && !target.disabled)
    s.setMenu({ ...at, items: fieldMenu(target) });
  else if (text) s.setMenu({ ...at, items: [{ label: "Copy", keys: "Ctrl+C", run: () => navigator.clipboard.writeText(text) }] });
  else if (target?.closest(".preview, .loupe") && chosenNow().length) s.setMenu(at);
}

/** Listens for the shortcuts; returns the function that stops. */
export function installShortcuts() {
  window.addEventListener("keydown", noBrowserKeys, true);
  window.addEventListener("dragover", noFileDrop);
  window.addEventListener("drop", noFileDrop);
  window.addEventListener("keydown", onKey);
  window.addEventListener("mouseup", onMouse);
  window.addEventListener("mousedown", noAutoscroll);
  window.addEventListener("contextmenu", onContextMenu);
  return () => {
    window.removeEventListener("keydown", noBrowserKeys, true);
    window.removeEventListener("dragover", noFileDrop);
    window.removeEventListener("drop", noFileDrop);
    window.removeEventListener("keydown", onKey);
    window.removeEventListener("mouseup", onMouse);
    window.removeEventListener("mousedown", noAutoscroll);
    window.removeEventListener("contextmenu", onContextMenu);
  };
}
