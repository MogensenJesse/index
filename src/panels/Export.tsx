// Export, after Figma's: one row per output (size, format, and under ⋯ a name suffix, quality and color profile); one
// click writes every selected photo once per row into the Export folder next to them, or a folder you pick. Raw files
// go through DNG Converter first so the export has your Camera Raw edits; files are never overwritten (export.rs).
import { useState, type CSSProperties } from "react";
import { create } from "zustand";
import { api, type ExportFormat, type ExportProfile, type ExportProgress } from "../api";
import { SIZE_PRESETS, parseSize } from "../exportSize";
import { basename, plural } from "../format";
import { GLYPH, Icon } from "../icons";
import { fail, useApp, useChosen, type ExportRow } from "../store";

const NEW_ROW: ExportRow = { size: "2048px", format: "jpg", suffix: "", quality: 90 };
const FORMATS: Record<ExportFormat, string> = { jpg: "JPG", png: "PNG", webp: "WebP", avif: "AVIF" };
/** Each profile's name and what it does. */
const PROFILES: Record<ExportProfile, [string, string]> = {
  srgb: ["sRGB", "Converted to sRGB: what browsers and most apps expect"],
  p3: ["Display P3", "Converted to Display P3, the wider gamut of phone and Mac screens"],
  keep: ["Same as file", "The photo's own colors and profile, unconverted"],
};

/** The running or last export, outside the panel: closing the panel mid-run doesn't lose it. */
const useExport = create(() => ({ progress: null as ExportProgress | null }));
api.onExportProgress((progress) => useExport.setState({ progress }));

/** A menu under the clicked button. */
function menuAt(e: React.MouseEvent, items: { label: string; run: () => void }[]) {
  const r = e.currentTarget.getBoundingClientRect();
  useApp.getState().setMenu({ x: r.left, y: r.bottom + 4, items });
}

function Row({ row, i, only }: { row: ExportRow; i: number; only: boolean }) {
  const rows = useApp((s) => s.exportRows);
  const change = (patch: Partial<ExportRow>) => useApp.setState({ exportRows: rows.map((r, k) => (k === i ? { ...r, ...patch } : r)) });
  const options = `export-options-${i}`;
  const profile = row.profile ?? "srgb";
  return (
    <div className="export-row">
      <span className="export-size">
        <input className={`field${parseSize(row.size) ? "" : " invalid"}`} value={row.size} aria-label="Size"
          title="1x full size, 0.5x half, 1600w a width, 1200h a height, 2048px the long edge. Never larger than the photo."
          spellCheck={false} onChange={(e) => change({ size: e.target.value })} />
        <button className="btn ghost icon sm" aria-label="Size presets"
          onClick={(e) => menuAt(e, SIZE_PRESETS.map((size) => ({ label: size, run: () => change({ size }) })))}>
          <Icon glyph={GLYPH.chevronDown} />
        </button>
      </span>
      <button className="btn sm export-format" aria-label="Format"
        onClick={(e) => menuAt(e, (Object.keys(FORMATS) as ExportFormat[]).map((format) => ({ label: FORMATS[format], run: () => change({ format }) })))}>
        {FORMATS[row.format]} <Icon glyph={GLYPH.chevronDown} />
      </button>
      <button className="btn ghost icon sm" title="Suffix, quality and color profile" aria-pressed={!!row.suffix || profile !== "srgb"}
        popoverTarget={options}>
        <Icon glyph={GLYPH.more} />
      </button>
      <button className="btn ghost icon sm" title="Remove this row" disabled={only}
        onClick={() => useApp.setState({ exportRows: rows.filter((_, k) => k !== i) })}>
        <Icon glyph={GLYPH.remove} />
      </button>
      <div id={options} popover="auto" className="menu export-options">
        <label>
          <span>Suffix</span>
          <input className="field" placeholder="None" value={row.suffix} spellCheck={false} onChange={(e) => change({ suffix: e.target.value })} />
        </label>
        {row.format !== "png" && (
          <label>
            <span>Quality</span>
            <input className="slider" type="range" min={1} max={100} value={row.quality} aria-label="Quality"
              style={{ "--fill": `${((row.quality - 1) / 99) * 100}%` } as CSSProperties}
              onChange={(e) => change({ quality: Number(e.target.value) })} />
            <span className="kbd">{row.quality}</span>
          </label>
        )}
        <hr className="menu-sep" />
        <div className="menu-label" id={`${options}-profile`}>Color profile</div>
        <div role="radiogroup" aria-labelledby={`${options}-profile`}>
          {(Object.keys(PROFILES) as ExportProfile[]).map((p) => (
            <button key={p} className="menu-item" role="radio" aria-checked={profile === p} title={PROFILES[p][1]}
              onClick={() => change({ profile: p })}>
              <span className="tick">{profile === p ? "\u2713" : ""}</span>{PROFILES[p][0]}
            </button>
          ))}
        </div>
      </div>
    </div>
  );
}

export default function Export() {
  const rows = useApp((s) => s.exportRows);
  const dest = useApp((s) => s.exportDest);
  const folder = useApp((s) => s.folder);
  const pasted = useApp((s) => s.pasted);
  const chosen = useChosen();
  const progress = useExport((s) => s.progress);
  const [error, setError] = useState<string | null>(null);

  const to = dest ?? (folder ? `${folder}\\Export` : null);
  const sizes = rows.map((r) => parseSize(r.size));
  const outdated = chosen.filter((f) => pasted[f.path] && (f.preview?.date ?? 0) < pasted[f.path]).length;
  const running = progress && !progress.finished;

  async function start() {
    if (!to || sizes.some((s) => !s)) return;
    setError(null);
    useExport.setState({ progress: null });
    try {
      await api.exportPhotos(chosen.map((f) => f.path), rows.map((r, i) => ({ ...r, size: sizes[i]! })), to);
    } catch (e) {
      setError(String(e));
    }
  }

  return (
    <div className="panel export" data-scrollbar>
      <div className="export-head">
        <span className="t-caption">Settings</span>
        <button className="btn ghost icon sm" title="Add a row" onClick={() => useApp.setState({ exportRows: [...rows, NEW_ROW] })}>
          <Icon glyph={GLYPH.add} />
        </button>
      </div>
      {rows.map((row, i) => (
        <Row key={i} row={row} i={i} only={rows.length === 1} />
      ))}

      <div className="export-head">
        <span className="t-caption">To</span>
      </div>
      <div className="export-dest">
        <span className="value" title={to ?? undefined}>{dest ? basename(dest) || dest : "Export, next to the photos"}</span>
        <button className="btn sm" onClick={async () => {
          const picked = await api.pickFolder(to ?? undefined).catch(fail);
          if (picked) useApp.setState({ exportDest: picked });
        }}>Change…</button>
        {dest && (
          <button className="btn ghost icon sm" title="Back to Export, next to the photos" onClick={() => useApp.setState({ exportDest: null })}>
            <Icon glyph={GLYPH.close} />
          </button>
        )}
      </div>

      {outdated > 0 && (
        <p className="export-note warn">
          <Icon glyph={GLYPH.warning} /> {plural(outdated, "preview")} out of date: open {outdated === 1 ? "it" : "them"} in Camera Raw and click Done first, or the export misses the pasted settings.
        </p>
      )}
      <button className="btn primary export-go" disabled={!chosen.length || !!running || sizes.some((s) => !s)} onClick={start}>
        {running ? <><Icon glyph={GLYPH.sync} spin /> Exporting · {progress.done} of {progress.total}</>
          : chosen.length ? `Export ${plural(chosen.length, "photo")}` : "Select photos to export"}
      </button>
      {error && <p className="export-note warn">{error}</p>}
      {progress?.finished && (
        <div className="export-note">
          {progress.total - progress.failed.length > 0 && (
            <span>
              Exported {progress.total - progress.failed.length} ·{" "}
              <button className="btn link" onClick={() => api.reveal(progress.dest, true).catch(fail)}>Show in Explorer</button>
            </span>
          )}
          {progress.failed.length > 0 && (
            <ul className="failed">
              {progress.failed.map((f) => <li key={f}>{f}</li>)}
            </ul>
          )}
        </div>
      )}
    </div>
  );
}
