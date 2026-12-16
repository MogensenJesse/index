// The right-click menu. For what's selected in the grid: folders get Open and Open in new tab, photos Camera Raw, Image
// Processor, Export and Convert to DNG; both Explorer, Copy path, Undo and Redo and the file commands; photos also
// rating, label, Camera Raw settings, stacks, rename and My Style. On empty space it's about the open folder.
// Elsewhere (folder tabs, panel tabs, the tree, Favorites, the path, text fields) it shows the list it was given.
import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { copyFiles, copySettings, copyText, deleteChosen, newFolder, imageProcessor, openFiles, pasteFiles, pasteSettings, markAiUpdated, rate, resetSettings, stackChosen, startRename, toggleLabel, undo, unstackChosen, updateAiEdits } from "../actions";
import { api, type FileEntry, type HistoryEntry } from "../api";
import { LABELS, LABEL_COLORS } from "../arrange";
import { plural } from "../format";
import { showPanel } from "../layout";
import { chosenNow, fail, useApp } from "../store";
import { TIP, loadLearned, style, styleable, useStyle } from "../myStyle";

export function ContextMenu() {
  const at = useApp((s) => s.menu);
  const clip = useApp((s) => s.clip);
  const folder = useApp((s) => s.folder);
  const folders = useApp((s) => s.folders);
  const selected = useApp((s) => s.selected);
  const ref = useRef<HTMLDivElement>(null);
  const returnTo = useRef<HTMLElement | null>(null); // what had the focus before the menu opened
  const { setMenu, setDialog } = useApp.getState();
  const close = () => setMenu(null);

  useEffect(() => {
    if (!at) return;
    if (!ref.current?.contains(document.activeElement)) returnTo.current = document.activeElement as HTMLElement | null;
    if (!at.items) ref.current?.querySelector("button")?.focus(); // a list of items leaves the focus: Paste needs the field
    const away = (e: Event) => !ref.current?.contains(e.target as Node) && close();
    const esc = (e: KeyboardEvent) => e.key === "Escape" && close();
    window.addEventListener("mousedown", away);
    window.addEventListener("keydown", esc);
    window.addEventListener("blur", close);
    return () => {
      window.removeEventListener("mousedown", away);
      window.removeEventListener("keydown", esc);
      window.removeEventListener("blur", close);
      // Gone with its button: back to where it was (the grid's arrows work again), unless an action put it elsewhere.
      if (document.activeElement === document.body) returnTo.current?.focus();
    };
  }, [at]);

  // Opens at the pointer, moved up or left as far as needed to stay in the window, also when it grows (the My style
  // section arrives a moment later).
  useLayoutEffect(() => {
    const el = ref.current;
    if (!at || !el) return;
    const place = () => {
      el.style.left = `${Math.max(4, Math.min(at.x, innerWidth - el.offsetWidth - 4))}px`;
      el.style.top = `${Math.max(4, Math.min(at.y, innerHeight - el.offsetHeight - 4))}px`;
    };
    place();
    const observer = new ResizeObserver(place);
    observer.observe(el);
    return () => observer.disconnect();
  }, [at]);

  if (!at) return null;
  // In a modal dialog the rest of the window takes no clicks: the menu goes into the dialog.
  const host = document.querySelector("dialog[open]") ?? document.body;
  if (at.items)
    return createPortal(
      <div ref={ref} className="menu context" role="menu" style={{ left: at.x, top: at.y }}>
        {at.items.map((e, i) =>
          e ? (
            <button key={i} className="menu-item" role="menuitem" disabled={e.disabled} onMouseDown={(ev) => ev.preventDefault()} onClick={() => (close(), e.run())}>
              <span className="grow">{e.label}</span>
              {e.keys && <span className="kbd">{e.keys}</span>}
            </button>
          ) : (
            <hr key={i} className="menu-sep" />
          ),
        )}
      </div>,
      host,
    );
  if (!folder) return null;
  const photos = at.here ? [] : chosenNow();
  const subs = at.here ? [] : folders.filter((f) => selected.has(f.path));
  const paths = at.here ? [folder] : [...subs.map((f) => f.path), ...photos.map((f) => f.path)];
  if (!paths.length) return null;
  const item = (label: ReactNode, keys: string, run: () => void, disabled = false) => (
    <button className="menu-item" role="menuitem" disabled={disabled} onClick={() => (close(), run())}>
      <span className="grow">{label}</span>
      <span className="kbd">{keys}</span>
    </button>
  );
  const copyPaths = () => copyText(paths.join("\r\n"), paths.length > 1 ? `Copied ${paths.length} paths` : `Copied ${paths[0]}`);
  const pinnable = at.here || (subs.length === 1 && !photos.length);
  const raws = photos.filter((f) => f.raw).map((f) => f.path);
  const { newTab, dngCompression } = useApp.getState();
  const pinned = useApp.getState().pinned.includes(paths[0]);
  return createPortal(
    <div ref={ref} className="menu context" role="menu" style={{ left: at.x, top: at.y }}>
      {subs.length === 1 && !photos.length && item("Open", "Enter", () => useApp.getState().open(subs[0].path))}
      {subs.length === 1 && !photos.length && item("Open in new tab", "Middle-click", () => newTab(subs[0].path))}
      {subs.length > 1 && !photos.length && item(`Open ${subs.length} in new tabs`, "", () => subs.reduce((p, f) => p.then(() => newTab(f.path)), Promise.resolve()))}
      {at.here && item("Open in new tab", "Ctrl+T", () => newTab())}
      {photos.length > 0 && item("Open in Camera Raw", "Enter", () => openFiles(photos.map((f) => f.path)))}
      {photos.length > 0 && item("Open in Image Processor…", "", () => imageProcessor(photos.map((f) => f.path)))}
      {photos.length > 0 && item("Export…", "", () => showPanel("export"))}
      {raws.length > 0 && item("Convert to DNG", "", () => api.convertToDng(raws, dngCompression).catch(fail))}
      {item(at.here ? "Open in Explorer" : "Show in Explorer", "", () => api.reveal(paths[0], !!at.here).catch(fail))}
      {item(paths.length > 1 ? `Copy ${paths.length} paths` : "Copy path", "", copyPaths)}
      {pinnable && item(pinned ? "Unpin from Favorites" : "Pin to Favorites", "", () => useApp.getState().togglePin(paths[0]))}
      <hr className="menu-sep" />
      <UndoItems close={close} />
      {at.here ? (
        <>
          {item("Paste", "Ctrl+V", () => pasteFiles(folder))}
          {item("New folder", "Ctrl+Shift+N", newFolder)}
        </>
      ) : (
        <>
          {item("Cut", "Ctrl+X", () => copyFiles(true))}
          {item("Copy", "Ctrl+C", () => copyFiles(false))}
          {subs.length === 1 && !photos.length && item("Paste into folder", "", () => pasteFiles(subs[0].path))}
          {item("Rename", "F2", startRename)}
          {item("Delete", "Del", () => deleteChosen(false))}
        </>
      )}
      {photos.length > 0 && (
        <>
          <hr className="menu-sep" />
          <div className="stars-row" role="group" aria-label="Rating">
            {[0, 1, 2, 3, 4, 5].map((n) => (
              <button key={n} title={n ? `${plural(n, "star")} (Ctrl+${n})` : "No rating (Ctrl+0)"} onClick={() => (close(), rate(n))}>
                {n ? "★".repeat(n) : "–"}
              </button>
            ))}
          </div>
          {item("Reject", "Alt+Del", () => rate(-1))}
          <hr className="menu-sep" />
          {LABELS.map((l, i) => (
            <button key={l} className="menu-item" role="menuitem" onClick={() => (close(), toggleLabel(l))}>
              <span className="dot" style={{ background: LABEL_COLORS[l] }} />
              <span className="grow">{l}</span>
              <span className="kbd">{i < 4 ? `Ctrl+${i + 6}` : ""}</span>
            </button>
          ))}
          <hr className="menu-sep" />
          {item("Copy Camera Raw settings", "Ctrl+Alt+C", copySettings)}
          {item("Paste Camera Raw settings…", "Ctrl+Alt+V", pasteSettings, !clip)}
          {item("Reset settings to default", "", resetSettings)}
          {photos.some((f) => f.aiUpdate) && (
            <>
              {item("Update AI edits in Camera Raw", "", () => updateAiEdits(photos))}
              {item("Mark AI edits as updated", "", markAiUpdated)}
            </>
          )}
          <hr className="menu-sep" />
          {item("Stack", "Ctrl+G", stackChosen)}
          {item("Unstack", "Ctrl+Shift+G", unstackChosen)}
          {item("Auto-stack…", "", () => setDialog("stack"))}
          <hr className="menu-sep" />
          {item("Batch rename…", "Ctrl+Shift+R", () => setDialog("rename"))}
        </>
      )}
      <StyleSection photos={photos} folders={at.here ? [folder] : subs.map((f) => f.path)} close={close} />
    </div>,
    host,
  );
}

/** Undo and Redo, named after what they'd do once that's known (there from the start, so nothing below them moves). */
function UndoItems({ close }: { close: () => void }) {
  const [[back, again], setTargets] = useState<(HistoryEntry | null)[]>([null, null]);
  useEffect(() => void Promise.all([api.undoTarget(), api.redoTarget()]).then(setTargets, () => {}), []);
  return (
    <>
      <button className="menu-item" role="menuitem" disabled={!back} onClick={() => (close(), undo())}>
        <span className="grow">{back ? `Undo ${back.label}` : "Undo"}</span>
        <span className="kbd">Ctrl+Z</span>
      </button>
      <button className="menu-item" role="menuitem" disabled={!again} onClick={() => (close(), undo(null, true, true))}>
        <span className="grow">{again ? `Redo ${again.label.replace(/^Undo /, "")}` : "Redo"}</span>
        <span className="kbd">Ctrl+Y</span>
      </button>
    </>
  );
}

/** My Style on the chosen DNGs, raw files or folders (see style.ts). */
function StyleSection({ photos, folders, close }: { photos: FileEntry[]; folders: string[]; close: () => void }) {
  const learned = useStyle((s) => s.learned);
  const busy = useStyle((s) => s.busy);
  useEffect(loadLearned, []);
  if (learned === undefined) return null;
  const raws = photos.filter(styleable).map((f) => f.path);
  if (!raws.length && !folders.length) return null;
  const item = (label: string, run: () => void, disabled = false, title?: string) => (
    <button className="menu-item" role="menuitem" disabled={busy || disabled} title={title} onClick={() => (close(), run())}>
      <span className="grow">{label}</span>
    </button>
  );
  return (
    <>
      <hr className="menu-sep" />
      <div className="menu-label">My style · {learned} learned</div>
      {raws.length > 0 && (
        <>
          {item(`Apply my style to ${plural(raws.length, "photo")}`, () => style.apply(raws), !learned, learned ? TIP.apply : TIP.unlearned)}
          {item("Learn from these", () => style.learn(raws))}
          {item("Remove style keywords", () => style.clean(raws), false, TIP.clean)}
        </>
      )}
      {folders.length > 0 &&
        item(folders.length > 1 ? `Learn from these ${folders.length} folders` : "Learn from this folder", () => style.learnFolders(folders), false, TIP.learnFolder)}
    </>
  );
}
