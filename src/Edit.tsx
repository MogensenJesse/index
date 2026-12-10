// Editing the chosen photos, with Bridge-style shortcuts and a right-click menu: rating, label, Camera Raw settings.
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { api, type FileEntry } from "./api";
import { LABEL_COLORS } from "./bits";
import { stackChosen, unstackChosen } from "./Organize";
import { chosenNow, openFiles, useApp } from "./store";
import { loadLearned, openAiMasks, photos, runStyle, useStyle } from "./style";

const LABELS = Object.keys(LABEL_COLORS); // Select, Second, Approved, Review, To Do: Ctrl+6 to Ctrl+9 for the first four
const PASTE_KEY = "paste-groups-off"; // groups unticked last time

/** Bridge's toggle: a label every chosen photo already has comes off, otherwise it goes on. */
export function toggleLabel(label: string) {
  const files = chosenNow();
  if (!files.length) return;
  const all = files.every((f) => f.label === label);
  useApp.getState().setMeta(files.map((f) => f.path), { label: all ? null : label });
}

export function rate(rating: number) {
  const files = chosenNow();
  if (files.length) useApp.getState().setMeta(files.map((f) => f.path), { rating });
}

export async function copySettings() {
  const { lead, files } = useApp.getState();
  if (!lead || !files.some((f) => f.path === lead)) return; // a folder has no settings
  try {
    const groups = await api.copyDevelop(lead);
    useApp.setState({ clip: { from: lead.split("\\").pop()!, groups } });
    useApp.getState().notify(`Copied Camera Raw settings from ${lead.split("\\").pop()}`);
  } catch (e) {
    useApp.getState().notify(String(e), true);
  }
}

export function pasteSettings() {
  const s = useApp.getState();
  if (!s.clip) return s.notify("Copy settings from a photo first (Ctrl+Alt+C)", true);
  if (chosenNow().length) useApp.setState({ dialog: "paste" });
}

/** Bridge's shortcuts on the chosen photos; returns whether it handled the key. */
export function editKey(e: KeyboardEvent): boolean {
  if (e.target instanceof Element && e.target.closest("input, textarea, select, dialog")) return false;
  const digit = /^(?:Digit|Numpad)([0-9])$/.exec(e.code)?.[1];
  if (e.ctrlKey && e.altKey && e.code === "KeyC") copySettings();
  else if (e.ctrlKey && e.altKey && e.code === "KeyV") pasteSettings();
  else if (e.ctrlKey && e.shiftKey && e.code === "KeyR") useApp.setState({ dialog: "rename" });
  else if (e.ctrlKey && e.shiftKey && e.code === "KeyG") unstackChosen();
  else if (e.ctrlKey && e.code === "KeyG") stackChosen();
  else if (e.ctrlKey && !e.altKey && digit !== undefined && Number(digit) <= 5) rate(Number(digit));
  else if (e.ctrlKey && !e.altKey && digit !== undefined) toggleLabel(LABELS[Number(digit) - 6]);
  else if (e.altKey && (e.key === "Delete" || e.key === "Backspace")) rate(-1);
  else return false;
  e.preventDefault();
  return true;
}

/** The right-click menu, for what's selected: folders and photos get Open, Explorer and Copy path; photos also the
 * editing sections. On empty space it's about the open folder. */
export function ContextMenu() {
  const at = useApp((s) => s.menu);
  const clip = useApp((s) => s.clip);
  const folder = useApp((s) => s.folder);
  const folders = useApp((s) => s.folders);
  const selected = useApp((s) => s.selected);
  const ref = useRef<HTMLDivElement>(null);
  const close = () => useApp.setState({ menu: null });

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
  const fail = (e: unknown) => useApp.getState().notify(String(e), true);
  const item = (label: string, keys: string, run: () => void, disabled = false) => (
    <button role="menuitem" disabled={disabled} onClick={() => (close(), run())}>
      <span className="grow">{label}</span>
      <span className="keys">{keys}</span>
    </button>
  );
  const copyPaths = () =>
    navigator.clipboard.writeText(paths.join("\r\n")).then(
      () => useApp.getState().notify(paths.length > 1 ? `Copied ${paths.length} paths` : `Copied ${paths[0]}`),
      fail,
    );
  return (
    <div ref={ref} className="menu context" role="menu" style={{ left: at.x, top: at.y }}>
      {subs.length === 1 && !photos.length && item("Open", "Enter", () => useApp.getState().open(subs[0].path))}
      {photos.length > 0 && item("Open in Camera Raw", "Double-click", () => openFiles(photos.map((f) => f.path)))}
      {item(at.here ? "Open in Explorer" : "Show in Explorer", "", () => api.reveal(paths[0], at.here).catch(fail))}
      {item(paths.length > 1 ? `Copy ${paths.length} paths` : "Copy path", "", copyPaths)}
      {photos.length > 0 && (
        <>
          <hr />
          <div className="stars-row" role="group" aria-label="Rating">
            {[0, 1, 2, 3, 4, 5].map((n) => (
              <button key={n} title={n ? `${n} star${n > 1 ? "s" : ""} (Ctrl+${n})` : "No rating (Ctrl+0)"} onClick={() => (close(), rate(n))}>
                {n ? "★".repeat(n) : "–"}
              </button>
            ))}
          </div>
          {item("Reject", "Alt+Del", () => rate(-1))}
          <hr />
          {LABELS.map((l, i) => (
            <button key={l} role="menuitem" onClick={() => (close(), toggleLabel(l))}>
              <span className="dot" style={{ background: LABEL_COLORS[l] }} />
              <span className="grow">{l}</span>
              <span className="keys">{i < 4 ? `Ctrl+${i + 6}` : ""}</span>
            </button>
          ))}
          <hr />
          {item("Copy Camera Raw settings", "Ctrl+Alt+C", copySettings)}
          {item("Paste Camera Raw settings…", "Ctrl+Alt+V", pasteSettings, !clip)}
          <hr />
          {item("Stack", "Ctrl+G", stackChosen)}
          {item("Unstack", "Ctrl+Shift+G", unstackChosen)}
          {item("Auto-stack…", "", () => useApp.setState({ dialog: "stack" }))}
          <hr />
          {item("Batch rename…", "Ctrl+Shift+R", () => useApp.setState({ dialog: "rename" }))}
        </>
      )}
      <StyleSection photos={photos} folders={at.here ? [folder] : subs.map((f) => f.path)} close={close} />
    </div>
  );
}

/** Apply My Style on the chosen raw files or folders: shown when the tool is installed (see style.ts). */
function StyleSection({ photos: chosen, folders, close }: { photos: FileEntry[]; folders: string[]; close: () => void }) {
  const learned = useStyle((s) => s.learned);
  const busy = useStyle((s) => s.busy);
  useEffect(loadLearned, []);
  if (learned == null) return null;
  const raws = chosen.filter((f) => f.raw).map((f) => f.path);
  if (!raws.length && !folders.length) return null;
  const item = (label: string, run: () => void, disabled = false, title?: string) => (
    <button role="menuitem" disabled={busy || disabled} title={title} onClick={() => (close(), run())}>
      <span className="grow">{label}</span>
    </button>
  );
  return (
    <>
      <hr />
      <div className="menu-head">My style · {learned} learned</div>
      {raws.length > 0 && (
        <>
          {item(`Apply my style to ${photos(raws.length)}`, () => runStyle("apply", raws, `Applying your style to ${photos(raws.length)}…`), !learned,
            learned ? "Writes the predicted settings into unedited raw files' sidecars" : "Learn from edited photos first")}
          {item("Learn from these", () => runStyle("learn", raws, `Learning from ${photos(raws.length)}…`))}
          {item("Open AI-mask updates in Camera Raw", () => openAiMasks(raws))}
          {item("Remove style keywords", () => runStyle("clean", raws, "Removing style keywords…"))}
        </>
      )}
      {folders.length > 0 &&
        item(folders.length > 1 ? `Learn from these ${folders.length} folders` : "Learn from this folder",
          () => runStyle("learn", folders, "Learning from the edited raw files in the folder…"), false,
          "Remembers every edited raw file in the folder and its subfolders")}
    </>
  );
}

/** Which copied setting groups to paste: all ticked at first, then whatever was ticked last time. */
export function PasteDialog() {
  const open = useApp((s) => s.dialog === "paste");
  const clip = useApp((s) => s.clip);
  const ref = useRef<HTMLDialogElement>(null);
  const [off, setOff] = useState<string[]>(() => JSON.parse(localStorage.getItem(PASTE_KEY) ?? "[]"));
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (open) ref.current?.showModal();
    else ref.current?.close();
  }, [open]);

  if (!clip) return null;
  const targets = open ? chosenNow() : [];
  const on = clip.groups.map(([g]) => g).filter((g) => !off.includes(g));
  const close = () => useApp.setState({ dialog: null });

  async function paste() {
    localStorage.setItem(PASTE_KEY, JSON.stringify(off));
    setBusy(true);
    try {
      const failed = await api.pasteDevelop(targets.map((f) => f.path), on);
      const s = useApp.getState();
      // DNGs show their rendered preview, which Camera Raw only redoes when it saves the photo: mark them outdated.
      const now = Math.floor(Date.now() / 1000);
      const dngs = targets.filter((f) => /\.dng$/i.test(f.name) && !failed.some((m) => m.includes(f.name)));
      useApp.setState({ pasted: { ...s.pasted, ...Object.fromEntries(dngs.map((f) => [f.path, now])) } });
      s.notify(failed.length ? `${failed.length} not changed. ${failed[0]}` : `Pasted settings onto ${targets.length} photo${targets.length > 1 ? "s" : ""}. Previews update once Camera Raw saves them (open, change anything, Done)`, failed.length > 0);
      s.refresh();
      close();
    } catch (e) {
      useApp.getState().notify(String(e), true);
    } finally {
      setBusy(false);
    }
  }

  return (
    <dialog ref={ref} className="dialog" onClose={close} aria-labelledby="paste-title">
      <h2 id="paste-title">Paste Camera Raw settings</h2>
      <p className="dim">
        From {clip.from} onto {targets.length} photo{targets.length === 1 ? "" : "s"}. Ticked groups replace the photos' own;
        the rest stays as it is.
      </p>
      <div className="checks">
        {clip.groups.map(([g, n]) => (
          <label key={g}>
            <input type="checkbox" checked={!off.includes(g)} onChange={(e) => setOff(e.target.checked ? off.filter((x) => x !== g) : [...off, g])} />
            {g} <span className="dim">({n})</span>
          </label>
        ))}
      </div>
      <div className="row">
        <button className="link" onClick={() => setOff([])}>All</button>
        <button className="link" onClick={() => setOff(clip.groups.map(([g]) => g))}>None</button>
        <span className="grow" />
        <button onClick={close}>Cancel</button>
        <button className="primary" disabled={busy || !on.length || !targets.length} onClick={paste}>
          {busy ? "Pasting…" : "Paste"}
        </button>
      </div>
    </dialog>
  );
}
