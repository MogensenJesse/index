// Get photos from a memory card, like Bridge's Photo Downloader: the card's photos by day, ticked to get them; where
// they go (dated subfolders), what they're called (as Batch rename) and DNG. The grid: ImportGrid.tsx; the choices:
// SaveOptions.tsx; folders and names: importPlan.ts; the copying: import.rs.
import { useEffect, useMemo, useRef, useState } from "react";
import { api, type FileEntry, type ImportProgress } from "../api";
import { ProgressBar } from "../components/Progress";
import { formatBytes, plural } from "../format";
import { useEvent } from "../hooks";
import { fail, useApp } from "../store";
import { ImportGrid } from "./ImportGrid";
import { byDay, commonFolder, exampleOf, existingNames, foldersOf, importProblem, planImport } from "./importPlan";
import { SaveOptions } from "./SaveOptions";
import { useDialog } from "./useDialog";

const SHOWN_FAILED = 6;

export function ImportDialog() {
  const { open, ref, close } = useDialog("import");
  const options = useApp((s) => s.importOptions);
  const change = useApp((s) => s.setImportOptions);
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
    }, fail);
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
      (e) => live && (setFiles([]), fail(e)),
    );
    return () => void (live = false);
  }, [open, source]);

  useEvent(api.onImportProgress, setProgress);

  // Done: the photos' folder opens if you asked, unless something needs reading first.
  useEffect(() => {
    if (!progress?.finished) return;
    const s = useApp.getState();
    const stopped = progress.done < progress.total ? `, stopped with ${progress.total - progress.done} still on the card` : "";
    if (progress.failed.length) return s.notify(`${plural(progress.failed.length, "problem")} getting photos${stopped}`, true);
    s.notify(`Got ${plural(progress.done, "file")}${stopped}`);
    close();
    if (goesTo.current && s.importOptions.openWhenDone) s.open(goesTo.current);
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
    // Running from the click on: a second click can't start it again while the names are read.
    setProgress({ total: plan.length, done: 0, bytes: 0, totalBytes: 0, converting: null, failed: [], finished: false });
    try {
      // Names already in the folders, so numbers carry on past them instead of clashing.
      const folders = foldersOf(plan);
      const names = await api.namesIn(folders);
      const final = planImport(chosen, options, existingNames(folders, names));
      goesTo.current = commonFolder(foldersOf(final));
      await api.importFiles(final.map((c) => [c.from.path, c.to]), options.dng ? s.dngCompression : null);
    } catch (e) {
      setProgress(null);
      fail(e);
    }
  }

  async function chooseFolder() {
    const folder = await api.pickFolder(source ?? undefined).catch(fail);
    if (folder) setSource(folder);
  }

  async function chooseDest() {
    const folder = await api.pickFolder(options.dest || undefined).catch(fail);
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
          <select className="field select" value={source ?? ""} onChange={(e) => setSource(e.target.value || null)} disabled={running}>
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
        <ImportGrid days={days} picked={picked} toggle={toggle} />
        <SaveOptions options={options} example={exampleOf(plan, options)} change={change} chooseDest={chooseDest} disabled={running} />
      </div>
      {progress && <Progress p={progress} />}
      {why && <p className="note error">{why}</p>}
      <div className="dialog-actions">
        <span className="grow" />
        {running ? (
          <button className="btn" onClick={() => api.stopImport().catch(fail)}>Stop</button>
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

function Progress({ p }: { p: ImportProgress }) {
  const [done, total] = p.converting ?? [p.totalBytes ? p.bytes : p.done, p.totalBytes || p.total];
  const text = p.converting
    ? `Converting to DNG: ${p.converting[0]} of ${p.converting[1]}`
    : `${p.finished ? "Copied" : "Copying"} ${p.done} of ${plural(p.total, "file")}, ${formatBytes(p.bytes)} of ${formatBytes(p.totalBytes)}`;
  return (
    <div className="progress-group">
      <ProgressBar done={done} total={total} label={text} />
      <span className="dim">{text}</span>
      {p.failed.slice(0, SHOWN_FAILED).map((f) => <span key={f} className="note error">{f}</span>)}
      {p.failed.length > SHOWN_FAILED && <span className="dim">… and {p.failed.length - SHOWN_FAILED} more</span>}
    </div>
  );
}
