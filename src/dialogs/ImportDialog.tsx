// Get photos from a memory card, like Bridge's Photo Downloader: the card's photos by day, ticked to get them; where
// they go (dated subfolders), what they're called (as Batch rename) and DNG. Folders and names: importPlan.ts;
// the copying: import.rs.
import { useVirtualizer } from "@tanstack/react-virtual";
import { useEffect, useMemo, useRef, useState } from "react";
import { api, type Compression, type FileEntry, type ImportProgress } from "../api";
import { taken } from "../arrange";
import { COMPRESSIONS } from "../components/ConvertButton";
import { Photo } from "../components/Photo";
import { formatBytes, plural } from "../format";
import { GLYPH, Icon } from "../icons";
import { useApp } from "../store";
import { FOLDER_CHOICES, NAME_CHOICES, commonFolder, foldersOf, importProblem, planImport, type Choice, type ImportOptions } from "./importPlan";
import { useDialog } from "./useDialog";

const TILE = 128; // px, a tile with its name
const GAP = 8;
const HEAD = 36; // px, a day's heading
const SHOWN_FAILED = 6;

type Day = { key: string; label: string; files: FileEntry[] };
type Row = { day: Day } | { files: FileEntry[] };

function byDay(files: FileEntry[]): Day[] {
  const days = new Map<string, Day>();
  for (const f of [...files].sort((a, b) => taken(a) - taken(b))) {
    const t = new Date(taken(f) * 1000);
    const key = t.toDateString();
    if (!days.has(key)) days.set(key, { key, label: t.toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long", year: "numeric" }), files: [] });
    days.get(key)!.files.push(f);
  }
  return [...days.values()];
}

export function ImportDialog() {
  const { open, ref, close } = useDialog("import");
  const options = useApp((s) => s.importOptions);
  const change = (o: Partial<ImportOptions>) => useApp.setState({ importOptions: { ...useApp.getState().importOptions, ...o } });
  const [cards, setCards] = useState<string[]>([]);
  const [source, setSource] = useState<string | null>(null);
  const [files, setFiles] = useState<FileEntry[] | null>(null); // null while the card is read
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const [progress, setProgress] = useState<ImportProgress | null>(null);
  const goesTo = useRef<string | null>(null); // the folder that holds the photos, opened afterwards
  const running = !!progress && !progress.finished;

  // Opening: the cards that are in, the first one chosen.
  useEffect(() => {
    if (!open) return;
    if (!running) setProgress(null);
    api.cards().then((c) => {
      setCards(c);
      setSource((s) => c[0] ?? s); // a card that's in, else the folder chosen last time
    });
  }, [open]); // only on opening: a run in progress keeps its progress

  // The source's photos, all ticked.
  useEffect(() => {
    if (!open || !source) return;
    let live = true;
    setFiles(null);
    api.scanCard(source).then(
      (found) => {
        if (!live) return;
        setFiles(found);
        setPicked(new Set(found.map((f) => f.path)));
      },
      (e) => live && (setFiles([]), useApp.getState().notify(String(e), true)),
    );
    return () => void (live = false);
  }, [open, source]);

  useEffect(() => {
    const off = api.onImportProgress(setProgress);
    return () => void off.then((unlisten) => unlisten());
  }, []);

  // Done: the photos' folder opens as chosen, unless something needs reading first.
  useEffect(() => {
    if (!progress?.finished) return;
    const s = useApp.getState();
    const stopped = progress.done < progress.total ? `, stopped with ${progress.total - progress.done} still on the card` : "";
    if (progress.failed.length) return s.notify(`${plural(progress.failed.length, "problem")} getting photos${stopped}`, true);
    s.notify(`Got ${plural(progress.done, "file")}${stopped}`);
    close();
    const where = goesTo.current;
    if (where && s.importOptions.after === "index") s.open(where);
    if (where && s.importOptions.after === "explorer") api.reveal(where, true).catch((e) => s.notify(String(e), true));
  }, [progress?.finished]);

  const days = useMemo(() => byDay(files ?? []), [files]);
  const chosen = useMemo(() => (files ?? []).filter((f) => picked.has(f.path)), [files, picked]);
  const plan = useMemo(() => planImport(chosen, options), [chosen, options]);
  const why = !files?.length ? null : !chosen.length ? "Tick the photos to get" : importProblem(plan, options);
  const toggle = (paths: string[], on: boolean) =>
    setPicked((p) => {
      const next = new Set(p);
      for (const path of paths) on ? next.add(path) : next.delete(path);
      return next;
    });

  async function start() {
    const s = useApp.getState();
    try {
      // Names already in the folders, so numbers carry on past them instead of clashing.
      const folders = foldersOf(plan);
      const names = await api.namesIn(folders);
      const existing = new Map(folders.map((f, i) => [f.toLowerCase(), new Set(names[i].map((n) => n.toLowerCase()))]));
      const final = planImport(chosen, options, existing);
      goesTo.current = commonFolder(foldersOf(final));
      setProgress({ total: final.length, done: 0, bytes: 0, totalBytes: 0, converting: null, failed: [], finished: false });
      await api.importFiles(final.map((c) => [c.from.path, c.to]), options.dng ? s.dngCompression : null);
    } catch (e) {
      setProgress(null);
      s.notify(String(e), true);
    }
  }

  async function chooseFolder() {
    const folder = await api.pickFolder(source ?? undefined);
    if (folder) setSource(folder);
  }

  async function chooseDest() {
    const folder = await api.pickFolder(options.dest || undefined);
    if (folder) change({ dest: folder });
  }

  const size = chosen.reduce((n, f) => n + f.bytes, 0);
  return (
    <dialog ref={ref} className="dialog import" onClose={close} onCancel={(e) => running && e.preventDefault()} aria-labelledby="import-title">
      <div className="row import-head">
        <h2 id="import-title">Get photos</h2>
        <span className="grow" />
        <label>
          From
          <select className="field" value={source ?? ""} onChange={(e) => setSource(e.target.value || null)} disabled={running}>
            {!source && <option value="">No memory card found</option>}
            {cards.map((c) => (
              <option key={c} value={c}>{c} memory card</option>
            ))}
            {source && !cards.includes(source) && <option value={source}>{source}</option>}
          </select>
        </label>
        <button className="btn" onClick={chooseFolder} disabled={running}>Folder…</button>
      </div>
      <p className="dim">
        {files === null && source ? "Reading the card…" : files ? `${chosen.length} of ${plural(files.length, "photo")} ticked, ${formatBytes(size)}` : "Put a memory card in, or choose a folder."}
      </p>
      <div className="import-body">
        <Grid days={days} picked={picked} toggle={toggle} />
        <Options options={options} example={plan[0]?.to.slice(options.dest.replace(/[\\/]+$/, "").length + 1)} change={change} chooseDest={chooseDest} disabled={running} />
      </div>
      {progress && <Progress p={progress} />}
      {why && <p className="error">{why}</p>}
      <div className="dialog-actions">
        <span className="grow" />
        {running ? (
          <button className="btn" onClick={() => api.stopImport()}>Stop</button>
        ) : (
          <>
            <button className="btn" onClick={close}>Close</button>
            <button className="btn primary" disabled={!!why || !chosen.length} onClick={start}>
              Get {plural(chosen.length, "photo")}
            </button>
          </>
        )}
      </div>
    </dialog>
  );
}

/** The photos by day, a tick box on each and on each day; only the rows in view are drawn. */
function Grid({ days, picked, toggle }: { days: Day[]; picked: Set<string>; toggle: (paths: string[], on: boolean) => void }) {
  const scroller = useRef<HTMLDivElement>(null);
  const [folded, setFolded] = useState<Set<string>>(new Set()); // days shown as their heading only
  const fold = (key: string) =>
    setFolded((f) => {
      const next = new Set(f);
      if (!next.delete(key)) next.add(key);
      return next;
    });
  const [width, setWidth] = useState(0);
  useEffect(() => {
    const el = scroller.current;
    if (!el) return;
    const watch = new ResizeObserver(() => setWidth(el.clientWidth));
    watch.observe(el);
    return () => watch.disconnect();
  }, []);
  const cols = Math.max(1, Math.floor((width - 16 + GAP) / (TILE + GAP)));
  const rows = useMemo<Row[]>(
    () =>
      days.flatMap((day) => [
        { day },
        ...(folded.has(day.key) ? [] : Array.from({ length: Math.ceil(day.files.length / cols) }, (_, i) => ({ files: day.files.slice(i * cols, (i + 1) * cols) }))),
      ]),
    [days, cols, folded],
  );
  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => scroller.current,
    estimateSize: (i) => ("day" in rows[i] ? HEAD : TILE + GAP),
    overscan: 3,
  });
  useEffect(() => virtualizer.measure(), [virtualizer, rows]);
  return (
    <div className="import-grid" ref={scroller} data-scrollbar>
      <div style={{ height: virtualizer.getTotalSize(), position: "relative" }}>
        {virtualizer.getVirtualItems().map((v) => {
          const row = rows[v.index];
          return (
            <div key={v.key} className="import-row" style={{ transform: `translateY(${v.start}px)`, height: v.size }}>
              {"day" in row ? <DayHead day={row.day} picked={picked} toggle={toggle} open={!folded.has(row.day.key)} fold={() => fold(row.day.key)} /> : row.files.map((f) => (
                <label key={f.path} className="pick" title={f.name}>
                  <span className="fit"><Photo file={f} sizes={["thumb"]} /></span>
                  <span className="pick-name">
                    <input type="checkbox" className="check" checked={picked.has(f.path)} onChange={(e) => toggle([f.path], e.target.checked)} />
                    <span>{f.name}</span>
                  </span>
                </label>
              ))}
            </div>
          );
        })}
      </div>
    </div>
  );
}

function DayHead({ day, picked, toggle, open, fold }: { day: Day; picked: Set<string>; toggle: (paths: string[], on: boolean) => void; open: boolean; fold: () => void }) {
  const on = day.files.filter((f) => picked.has(f.path)).length;
  return (
    <div className="day">
      <button className="btn ghost icon sm" aria-expanded={open} title={open ? "Hide this day's photos" : "Show this day's photos"} onClick={fold}>
        <Icon glyph={open ? GLYPH.chevronDown : GLYPH.chevronRight} />
      </button>
      <label>
        <input
          type="checkbox"
          className="check"
          checked={on === day.files.length}
          ref={(el) => void (el && (el.indeterminate = on > 0 && on < day.files.length))}
          onChange={(e) => toggle(day.files.map((f) => f.path), e.target.checked)}
        />
        <span>{day.label}</span>
        <span className="dim">{on === day.files.length ? plural(on, "photo") : `${on} of ${day.files.length}`}</span>
      </label>
    </div>
  );
}

/** Where the photos go and what they're called, as Bridge's Save options: one dropdown per choice, and under it a field
 * only for what that choice needs. */
function Options({ options: o, example, change, chooseDest, disabled }: { options: ImportOptions; example?: string; change: (o: Partial<ImportOptions>) => void; chooseDest: () => void; disabled: boolean }) {
  const compression = useApp((s) => s.dngCompression);
  const custom = <input type="text" aria-label="Custom name" placeholder="Custom name" className="field name" value={o.name} spellCheck={false} onChange={(e) => change({ name: e.target.value })} />;
  const named = o.rename && o.template.includes("{shoot}");
  const numbered = o.rename && o.template.includes("{n}");
  return (
    <fieldset className="import-options" disabled={disabled}>
      <h3>Save options</h3>
      <span className="opt">Location</span>
      <div className="row">
        <span className="grow path" title={o.dest}>{o.dest.replace(/\\/g, "\\\u200b") || "Not chosen"}</span>
        <button className="btn" onClick={chooseDest}>Choose…</button>
      </div>
      <span className="opt">Create subfolders</span>
      <Templates label="Create subfolders" none="None" choices={FOLDER_CHOICES} on={o.subfolders} template={o.folderTemplate} tokens="{yyyy} {mm} {dd} {shoot}" set={(on, t) => change({ subfolders: on, folderTemplate: t ?? o.folderTemplate })} />
      {o.subfolders && o.folderTemplate.includes("{shoot}") && custom}
      <span className="opt">Rename files</span>
      <Templates label="Rename files" none="Do not rename" choices={NAME_CHOICES} on={o.rename} template={o.template} tokens="{name} {date} {time} {n} {shoot}" set={(on, t) => change({ rename: on, template: t ?? o.template })} />
      {(named || numbered) && (
        <div className="row">
          {named && !(o.subfolders && o.folderTemplate.includes("{shoot}")) && custom}
          {named && o.subfolders && o.folderTemplate.includes("{shoot}") && <span className="grow dim">The subfolder's custom name</span>}
          {named && numbered && <span>+</span>}
          {numbered && (
            <input
              type="text"
              inputMode="numeric"
              aria-label="First number"
              title="The first number; as many digits as you type here"
              className="field number"
              value={String(o.start).padStart(o.digits, "0")}
              onChange={(e) => /^\d{1,8}$/.test(e.target.value) && change({ start: Number(e.target.value), digits: e.target.value.length })}
            />
          )}
        </div>
      )}
      {example && <span className="dim">Example: {example}</span>}
      <span className="opt">Convert raw files to DNG</span>
      <select
        className="field"
        aria-label="Convert raw files to DNG"
        value={o.dng ? compression : "none"}
        onChange={(e) => (e.target.value === "none" ? change({ dng: false }) : (change({ dng: true }), useApp.setState({ dngCompression: e.target.value as Compression })))}
      >
        <option value="none">Don't convert</option>
        {COMPRESSIONS.map((c) => <option key={c.id} value={c.id}>{c.label}</option>)}
      </select>
      <span className="dim">{o.dng ? `${COMPRESSIONS.find((c) => c.id === compression)?.hint} The raw files go into an Originals subfolder.` : "Raw files are copied as they are."}</span>
      <span className="opt">When done</span>
      <select className="field" aria-label="When done" value={o.after} onChange={(e) => change({ after: e.target.value as ImportOptions["after"] })}>
        <option value="index">Open the photos' folder here</option>
        <option value="explorer">Open the photos' folder in Explorer</option>
        <option value="stay">Stay where I am</option>
      </select>
    </fieldset>
  );
}

/** A dropdown of named templates; Advanced… shows the template itself to edit. */
function Templates({ label, none, choices, on, template, tokens, set }: { label: string; none: string; choices: Choice[]; on: boolean; template: string; tokens: string; set: (on: boolean, template?: string) => void }) {
  const [own, setOwn] = useState(() => !choices.some((c) => c.template === template));
  const value = !on ? "none" : own || !choices.some((c) => c.template === template) ? "advanced" : template;
  return (
    <>
      <select
        className="field"
        aria-label={label}
        value={value}
        onChange={(e) => {
          const v = e.target.value;
          setOwn(v === "advanced");
          set(v !== "none", v === "none" || v === "advanced" ? undefined : v);
        }}
      >
        <option value="none">{none}</option>
        {choices.map((c) => <option key={c.template} value={c.template}>{c.label}</option>)}
        <option value="advanced">Advanced…</option>
      </select>
      {value === "advanced" && <input type="text" aria-label={`${label}: template`} placeholder={tokens} className="field" value={template} spellCheck={false} onChange={(e) => set(true, e.target.value)} />}
    </>
  );
}

function Progress({ p }: { p: ImportProgress }) {
  const [done, total] = p.converting ?? [p.totalBytes ? p.bytes : p.done, p.totalBytes || p.total];
  const pct = total ? `${Math.round((100 * done) / total)}%` : "0%";
  return (
    <div className="import-progress">
      <div className="progress" style={{ "--done": pct } as React.CSSProperties} />
      <span className="dim">
        {p.converting
          ? `Converting to DNG: ${p.converting[0]} of ${p.converting[1]}`
          : `${p.finished ? "Copied" : "Copying"} ${p.done} of ${plural(p.total, "file")}, ${formatBytes(p.bytes)} of ${formatBytes(p.totalBytes)}`}
      </span>
      {p.failed.slice(0, SHOWN_FAILED).map((f) => <span key={f} className="error">{f}</span>)}
      {p.failed.length > SHOWN_FAILED && <span className="dim">… and {p.failed.length - SHOWN_FAILED} more</span>}
    </div>
  );
}
