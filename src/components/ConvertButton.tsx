// Raw files to DNG with Adobe DNG Converter: the toolbar's convert button, with live progress and failures.
import { useEffect, useState } from "react";
import { openFiles } from "../actions";
import { api, type Compression, type ConvertProgress } from "../api";
import { basename, plural } from "../format";
import { GLYPH, Icon } from "../icons";
import { useApp, useArranged, useChosen } from "../store";

const hide = (id: string) => document.getElementById(id)?.hidePopover();

/** The DNG compressions to pick from, here and in Get photos. Sizes and times measured on D750 NEFs (convert.rs). */
export const COMPRESSIONS: { id: Compression; label: string; hint: string }[] = [
  {
    id: "rounded",
    label: "Smallest",
    hint: "Raw values rounded below the sensor's noise, then lossless JPEG XL: about a third of the raw file, with no visible change.",
  },
  { id: "lossless", label: "Lossless", hint: "Lossless JPEG XL: every raw value as the camera wrote it, about two thirds of the raw file." },
  {
    id: "classic",
    label: "Lossless, for older apps",
    hint: "Lossless JPEG, DNG's compression before JPEG XL: about three quarters of the raw file, five times faster to make, and apps without JPEG XL open it.",
  },
];

/** A menu of the compressions, the chosen one ticked. */
export function CompressionItems({ done }: { done?: () => void }) {
  const chosen = useApp((s) => s.dngCompression);
  return (
    <>
      <div className="menu-label">DNG compression</div>
      {COMPRESSIONS.map((c) => (
        <button key={c.id} className="menu-item" role="menuitemradio" aria-checked={chosen === c.id} title={c.hint} onClick={() => (useApp.setState({ dngCompression: c.id }), done?.())}>
          <span className="tick">{chosen === c.id ? "\u2713" : ""}</span>
          {c.label}
        </button>
      ))}
      <p className="menu-note">{COMPRESSIONS.find((c) => c.id === chosen)?.hint} Originals and their .xmp and .acr move to an Originals subfolder.</p>
    </>
  );
}

export function ConvertButton() {
  const folder = useApp((s) => s.folder);
  const { ordered } = useArranged(); // collapsed stacks' hidden photos too
  const chosen = useChosen();
  // The selection if there is one, else everything the grid shows.
  const targets = (chosen.length ? chosen : ordered).filter((f) => f.raw);
  const [progress, setProgress] = useState<ConvertProgress | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    const off = api.onConvertProgress(setProgress);
    return () => void off.then((f) => f());
  }, []);

  const clean = progress?.finished && !progress.failed.length && !progress.ai.length;
  useEffect(() => {
    if (!clean) return;
    const t = setTimeout(() => setProgress(null), 3000);
    return () => clearTimeout(t);
  }, [clean]);

  async function start() {
    setError(null);
    try {
      await api.convertToDng(targets.map((f) => f.path), useApp.getState().dngCompression);
    } catch (e) {
      setError(String(e));
    }
  }

  if (!folder) return null;
  if (progress && !progress.finished)
    return (
      <span className="btn ghost accent" role="status" title="Adobe DNG Converter runs in the background; new DNGs appear as each batch finishes.">
        <Icon glyph={GLYPH.sync} spin /> Converting to DNG · {progress.done} of {progress.total}
      </span>
    );
  const problems = error ? [error] : (progress?.failed ?? []);
  const ai = progress?.finished ? progress.ai : [];
  const dismiss = () => (hide("convert-problem"), setProgress(null), setError(null));
  if (problems.length || ai.length)
    return (
      <>
        <button className="btn ghost warn" popoverTarget="convert-problem">
          <Icon glyph={GLYPH.warning} />{" "}
          {error ? "Couldn't convert" : problems.length ? `${problems.length} not converted` : `${ai.length} need AI edits updated`}
        </button>
        <div id="convert-problem" popover="auto" className="menu">
          {problems.length > 0 && (
            <ul className="failed">
              {problems.map((p) => (
                <li key={p}>{p}</li>
              ))}
            </ul>
          )}
          {ai.length > 0 && (
            <>
              <p className="menu-note">
                {plural(ai.length, "photo")} had AI edits (masks, Remove, Denoise), which DNG Converter doesn't
                carry over. In Camera Raw, click Update AI edits on each, then Done.
              </p>
              <ul className="failed">
                {ai.map((p) => (
                  <li key={p}>{basename(p)}</li>
                ))}
              </ul>
            </>
          )}
          <div className="menu-actions">
            {ai.length > 0 && (
              <button
                className="btn primary"
                onClick={() => (dismiss(), openFiles(ai))}
              >
                Open {ai.length} in Camera Raw
              </button>
            )}
            <button className="btn" onClick={dismiss}>Dismiss</button>
          </div>
        </div>
      </>
    );
  if (clean)
    return (
      <span className="btn ghost accent" role="status">
        <Icon glyph={GLYPH.check} /> Converted {progress.total} to DNG
      </span>
    );
  if (!targets.length) return null;
  return (
    <span className="split">
      <button
        className="btn ghost accent"
        onClick={start}
        title="Converts with Adobe DNG Converter. Each DNG gets a full-size preview with your Camera Raw edits; the originals and their .xmp and .acr move to an Originals subfolder. ▾ picks the compression."
      >
        <Icon glyph={GLYPH.convert} /> Convert {targets.length} to DNG
      </button>
      <button className="btn ghost accent icon" popoverTarget="convert-options" title="DNG compression" aria-label="DNG compression">
        <Icon glyph={GLYPH.chevronDown} />
      </button>
      <div id="convert-options" popover="auto" className="menu">
        <CompressionItems done={() => hide("convert-options")} />
      </div>
    </span>
  );
}
