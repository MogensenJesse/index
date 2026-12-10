// The right-click menu, for what's selected: folders and photos get Open, Explorer and Copy path; photos also rating,
// label, Camera Raw settings, stacks, rename and My Style. On empty space it's about the open folder.
import { useEffect, useLayoutEffect, useRef, type ReactNode } from "react";
import { copySettings, openFiles, pasteSettings, rate, stackChosen, toggleLabel, unstackChosen } from "../actions";
import { api, type FileEntry } from "../api";
import { LABELS, LABEL_COLORS } from "../arrange";
import { plural } from "../format";
import { chosenNow, useApp } from "../store";
import { TIP, loadLearned, style, useStyle } from "../style";

export function ContextMenu() {
  const at = useApp((s) => s.menu);
  const clip = useApp((s) => s.clip);
  const folder = useApp((s) => s.folder);
  const folders = useApp((s) => s.folders);
  const selected = useApp((s) => s.selected);
  const ref = useRef<HTMLDivElement>(null);
  const { setMenu, setDialog, notify } = useApp.getState();
  const close = () => setMenu(null);

  useEffect(() => {
    if (!at) return;
    ref.current?.querySelector("button")?.focus();
    const away = (e: Event) => !ref.current?.contains(e.target as Node) && close();
    const esc = (e: KeyboardEvent) => e.key === "Escape" && close();
    window.addEventListener("mousedown", away);
    window.addEventListener("keydown", esc);
    window.addEventListener("blur", close);
    return () => {
      window.removeEventListener("mousedown", away);
      window.removeEventListener("keydown", esc);
      window.removeEventListener("blur", close);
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

  if (!at || !folder) return null;
  const photos = at.here ? [] : chosenNow();
  const subs = at.here ? [] : folders.filter((f) => selected.has(f.path));
  const paths = at.here ? [folder] : [...subs.map((f) => f.path), ...photos.map((f) => f.path)];
  if (!paths.length) return null;
  const fail = (e: unknown) => notify(String(e), true);
  const item = (label: ReactNode, keys: string, run: () => void, disabled = false) => (
    <button className="menu-item" role="menuitem" disabled={disabled} onClick={() => (close(), run())}>
      <span className="grow">{label}</span>
      <span className="kbd">{keys}</span>
    </button>
  );
  const copyPaths = () =>
    navigator.clipboard.writeText(paths.join("\r\n")).then(() => notify(paths.length > 1 ? `Copied ${paths.length} paths` : `Copied ${paths[0]}`), fail);
  return (
    <div ref={ref} className="menu context" role="menu" style={{ left: at.x, top: at.y }}>
      {subs.length === 1 && !photos.length && item("Open", "Enter", () => useApp.getState().open(subs[0].path))}
      {photos.length > 0 && item("Open in Camera Raw", "Double-click", () => openFiles(photos.map((f) => f.path)))}
      {item(at.here ? "Open in Explorer" : "Show in Explorer", "", () => api.reveal(paths[0], !!at.here).catch(fail))}
      {item(paths.length > 1 ? `Copy ${paths.length} paths` : "Copy path", "", copyPaths)}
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
          <hr className="menu-sep" />
          {item("Stack", "Ctrl+G", stackChosen)}
          {item("Unstack", "Ctrl+Shift+G", unstackChosen)}
          {item("Auto-stack…", "", () => setDialog("stack"))}
          <hr className="menu-sep" />
          {item("Batch rename…", "Ctrl+Shift+R", () => setDialog("rename"))}
        </>
      )}
      <StyleSection photos={photos} folders={at.here ? [folder] : subs.map((f) => f.path)} close={close} />
    </div>
  );
}

/** Apply My Style on the chosen raw files or folders: shown when the tool is installed (see style.ts). */
function StyleSection({ photos, folders, close }: { photos: FileEntry[]; folders: string[]; close: () => void }) {
  const learned = useStyle((s) => s.learned);
  const busy = useStyle((s) => s.busy);
  useEffect(loadLearned, []);
  if (learned == null) return null;
  const raws = photos.filter((f) => f.raw).map((f) => f.path);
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
          {item("Open AI-mask updates in Camera Raw", () => style.openAiMasks(raws))}
          {item("Remove style keywords", () => style.clean(raws), false, TIP.clean)}
        </>
      )}
      {folders.length > 0 &&
        item(folders.length > 1 ? `Learn from these ${folders.length} folders` : "Learn from this folder", () => style.learnFolders(folders), false, TIP.learnFolder)}
    </>
  );
}
