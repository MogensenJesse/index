// Stacks (Ctrl+G / Ctrl+Shift+G / auto-stack) and batch rename (Ctrl+Shift+R), as in Bridge.
import { useEffect, useMemo, useRef, useState } from "react";
import { api, type FileEntry } from "./api";
import { chosenNow, orderedNow, stemOf, taken, useApp } from "./store";

const stems = (files: FileEntry[]) => [...new Set(files.map((f) => stemOf(f.name)))];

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

/** Photos taken within `gap` seconds of the previous one share a stack (brackets, panorama rows). */
export function autoStacks(files: FileEntry[], gap: number): string[][] {
  const sorted = [...files].sort((a, b) => taken(a) - taken(b));
  const groups: FileEntry[][] = [];
  for (const f of sorted) {
    const last = groups[groups.length - 1];
    if (last && taken(f) - taken(last[last.length - 1]) <= gap) last.push(f);
    else groups.push([f]);
  }
  return groups.map(stems).filter((g) => g.length > 1);
}

/** Auto-stack: the chosen photos (or all) that aren't in a stack yet, grouped by the time between shots. */
export function StackDialog() {
  const open = useApp((s) => s.dialog === "stack");
  const [gap, setGap] = useState(5);
  const ref = useDialog(open);
  const files = useMemo(() => {
    if (!open) return [];
    const s = useApp.getState();
    const inStack = new Set(s.stacks.flat());
    return (chosenNow().length ? chosenNow() : orderedNow()).filter((f) => f.media && !inStack.has(stemOf(f.name)));
  }, [open]);
  const found = autoStacks(files, gap);
  const close = () => useApp.setState({ dialog: null });

  return (
    <dialog ref={ref} className="dialog" onClose={close} aria-labelledby="stack-title">
      <h2 id="stack-title">Auto-stack</h2>
      <p className="dim">Groups photos taken in quick succession, like HDR brackets and panorama rows, so they can be merged in Camera Raw together.</p>
      <label>
        Shots at most
        <input type="number" min={0} max={600} step={1} value={gap} onChange={(e) => setGap(Math.max(0, Number(e.target.value)))} style={{ width: 64 }} />
        seconds apart
      </label>
      <p className="dim" style={{ marginTop: 12 }}>
        {found.length
          ? `${found.length} stack${found.length > 1 ? "s" : ""} from ${found.flat().length} of ${files.length} photos.`
          : `No photos among these ${files.length} are that close together.`}
      </p>
      <div className="row">
        <span className="grow" />
        <button onClick={close}>Cancel</button>
        <button
          className="primary"
          disabled={!found.length}
          onClick={() => {
            useApp.getState().setStacks([...useApp.getState().stacks, ...found]);
            close();
          }}
        >
          Stack
        </button>
      </div>
    </dialog>
  );
}

/** Same rules as the Rust side (rename::invalid): a name Windows accepts. */
function invalid(name: string) {
  if (!name.trim()) return "empty";
  if (/[\\/:*?"<>|\u0000-\u001f]/.test(name)) return "has \\ / : * ? \" < > | in it";
  if (/[. ]$/.test(name) || name.startsWith(" ")) return "starts with a space or ends with a dot or space";
  if (/^(con|prn|aux|nul|com\d|lpt\d)$/i.test(name)) return "is reserved by Windows";
  return null;
}

const pad = (n: number, d = 2) => String(n).padStart(d, "0");

/** {name}, {date} (YYYYMMDD taken), {time} (HHMMSS) and {n} (the sequence number) filled in. */
export function fill(template: string, f: FileEntry, n: number, digits: number) {
  const t = new Date(taken(f) * 1000);
  const name = f.name.replace(/\.[^.]*$/, "");
  return template
    .split("{name}").join(name)
    .split("{date}").join(`${t.getFullYear()}${pad(t.getMonth() + 1)}${pad(t.getDate())}`)
    .split("{time}").join(`${pad(t.getHours())}${pad(t.getMinutes())}${pad(t.getSeconds())}`)
    .split("{n}").join(pad(n, digits));
}

const SHOWN = 12; // rows in the preview table

/** Batch rename: a template with a live preview, checked for clashes before anything is renamed. */
export function RenameDialog() {
  const open = useApp((s) => s.dialog === "rename");
  const folder = useApp((s) => s.folder);
  const [template, setTemplate] = useState("{date}_{n}");
  const [start, setStart] = useState(1);
  const [digits, setDigits] = useState(4);
  const [busy, setBusy] = useState(false);
  const ref = useDialog(open);

  // One entry per stem, in grid order: a NEF and its JPEG get one new name between them.
  const groups = useMemo(() => {
    if (!open) return [];
    const files = chosenNow().length ? chosenNow() : orderedNow();
    const byStem = new Map<string, FileEntry[]>();
    for (const f of files) byStem.set(stemOf(f.name), [...(byStem.get(stemOf(f.name)) ?? []), f]);
    return [...byStem.values()];
  }, [open]);

  const plan = groups.map((g, i) => ({ files: g, old: g[0].name.replace(/\.[^.]*$/, ""), next: fill(template, g[0], start + i, digits) }));
  const problem = (() => {
    const bad = plan.find((p) => invalid(p.next));
    if (bad) return `"${bad.next}" ${invalid(bad.next)}`;
    const seen = new Set<string>();
    for (const p of plan) {
      if (seen.has(p.next.toLowerCase())) return `Two photos would both be named "${p.next}": add {n}`;
      seen.add(p.next.toLowerCase());
    }
    // A file outside the rename that already has one of the new names.
    const leaving = new Set(plan.map((p) => p.old.toLowerCase()));
    const names = new Set(useApp.getState().files.filter((f) => !leaving.has(stemOf(f.name))).map((f) => f.name.toLowerCase()));
    for (const p of plan) {
      const clash = p.files.map((f) => p.next + f.name.slice(p.old.length)).find((n) => names.has(n.toLowerCase()));
      if (clash) return `${clash} already exists`;
    }
    return null;
  })();
  const changes = plan.filter((p) => p.next !== p.old);
  const close = () => useApp.setState({ dialog: null });

  async function apply() {
    if (!folder) return;
    setBusy(true);
    try {
      await api.renameFiles(folder, changes.map((p) => [p.old, p.next]));
      const s = useApp.getState();
      useApp.setState({ selected: new Set(), anchor: null, lead: null });
      s.notify(`Renamed ${changes.length} photo${changes.length > 1 ? "s" : ""}`);
      s.refresh();
      close();
    } catch (e) {
      useApp.getState().notify(String(e), true);
    } finally {
      setBusy(false);
    }
  }

  return (
    <dialog ref={ref} className="dialog wide" onClose={close} aria-labelledby="rename-title">
      <h2 id="rename-title">Batch rename</h2>
      <p className="dim">
        {groups.length} photo{groups.length === 1 ? "" : "s"} in grid order. Their .xmp sidecars and same-name files (RAW+JPEG)
        are renamed with them. Use {"{name}"}, {"{date}"}, {"{time}"} and {"{n}"}.
      </p>
      <div className="row">
        <input type="text" aria-label="New name" value={template} onChange={(e) => setTemplate(e.target.value)} className="grow" spellCheck={false} autoFocus />
        <label>
          {"{n}"} from
          <input type="number" min={0} value={start} onChange={(e) => setStart(Math.max(0, Number(e.target.value)))} style={{ width: 70 }} />
        </label>
        <label>
          digits
          <input type="number" min={1} max={8} value={digits} onChange={(e) => setDigits(Math.min(8, Math.max(1, Number(e.target.value))))} style={{ width: 52 }} />
        </label>
      </div>
      <table className="renames">
        <tbody>
          {plan.slice(0, SHOWN).map((p) => (
            <tr key={p.old}>
              <td>{p.files.map((f) => f.name).join(", ")}</td>
              <td className="dim">→</td>
              <td>{p.files.map((f) => p.next + f.name.slice(p.old.length)).join(", ")}</td>
            </tr>
          ))}
        </tbody>
      </table>
      {plan.length > SHOWN && <p className="dim">… and {plan.length - SHOWN} more</p>}
      {problem && <p className="error">{problem}</p>}
      <div className="row">
        <span className="grow" />
        <button onClick={close}>Cancel</button>
        <button className="primary" disabled={busy || !!problem || !changes.length} onClick={apply}>
          {busy ? "Renaming…" : `Rename ${changes.length}`}
        </button>
      </div>
    </dialog>
  );
}

/** A native modal <dialog> that follows `open`. */
function useDialog(open: boolean) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    if (open) ref.current?.showModal();
    else ref.current?.close();
  }, [open]);
  return ref;
}
