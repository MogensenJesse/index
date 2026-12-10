// What shortcuts, menus and buttons do to the chosen photos: rate, label, copy and paste Camera Raw settings, stack,
// open. Each one acts through the store and reports in the status bar.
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
    null,
    { label: s.pinned.includes(path) ? "Unpin from Favorites" : "Pin to Favorites", run: () => s.togglePin(path) },
  ];
}
