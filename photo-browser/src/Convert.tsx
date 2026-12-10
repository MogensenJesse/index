// Raw files to DNG with Adobe DNG Converter: the toolbar's convert button, with live progress and failures.
import { useEffect, useState } from "react";
import { api, type ConvertProgress } from "./api";
import { openFiles, useApp, useArranged, useChosen } from "./store";

// Segoe Fluent Icons: switch (convert), sync (running), warning, check mark.
const ICON = { convert: "", running: "", warn: "", done: "" };
const Icon = ({ glyph, spin }: { glyph: string; spin?: boolean }) => (
  <span className={`icon${spin ? " spin" : ""}`} aria-hidden>
    {glyph}
  </span>
);
const hide = (id: string) => document.getElementById(id)?.hidePopover();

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
      await api.convertToDng(targets.map((f) => f.path));
    } catch (e) {
      setError(String(e));
    }
  }

  if (!folder) return null;
  if (progress && !progress.finished)
    return (
      <span className="tool text" role="status" title="Adobe DNG Converter runs in the background; new DNGs appear as each batch finishes.">
        <Icon glyph={ICON.running} spin /> Converting to DNG · {progress.done} of {progress.total}
      </span>
    );
  const problems = error ? [error] : (progress?.failed ?? []);
  const ai = progress?.finished ? progress.ai : [];
  const dismiss = () => (hide("convert-problem"), setProgress(null), setError(null));
  if (problems.length || ai.length)
    return (
      <>
        <button className="tool warn" popoverTarget="convert-problem">
          <Icon glyph={ICON.warn} />{" "}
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
              <p className="note">
                {ai.length} photo{ai.length > 1 ? "s" : ""} had AI edits (masks, Remove, Denoise), which DNG Converter doesn't
                carry over. In Camera Raw, click Update AI edits on each, then Done.
              </p>
              <ul className="failed">
                {ai.map((p) => (
                  <li key={p}>{p.split("\\").pop()}</li>
                ))}
              </ul>
            </>
          )}
          <div className="actions">
            {ai.length > 0 && (
              <button
                className="primary"
                onClick={() => (dismiss(), openFiles(ai))}
              >
                Open {ai.length} in Camera Raw
              </button>
            )}
            <button onClick={dismiss}>Dismiss</button>
          </div>
        </div>
      </>
    );
  if (clean)
    return (
      <span className="tool text" role="status">
        <Icon glyph={ICON.done} /> Converted {progress.total} to DNG
      </span>
    );
  if (!targets.length) return null;
  return (
    <button
      className="tool text"
      onClick={start}
      title="Converts with Adobe DNG Converter. Each DNG gets a full-size preview with your Camera Raw edits; the originals and their .xmp and .acr move to an Originals subfolder."
    >
      <Icon glyph={ICON.convert} /> Convert {targets.length} to DNG
    </button>
  );
}
