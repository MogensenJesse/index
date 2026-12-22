// Raw files to DNG with Adobe DNG Converter: the toolbar's convert button, with live progress and failures.
import { useEffect, useState } from "react";
import { openFiles } from "../actions";
import { COMPRESSIONS, ORIGINALS_NOTE, api, type ConvertProgress } from "../api";
import { basename, plural } from "../format";
import { useEvent } from "../hooks";
import { GLYPH, Icon } from "../icons";
import { useApp, useArranged, useChosen } from "../store";
import { TickItem } from "./Menu";
import { FailedList, StopButton } from "./Progress";

const hide = (id: string) => document.getElementById(id)?.hidePopover();

/** A menu of the compressions, the chosen one ticked. */
function CompressionItems({ done }: { done?: () => void }) {
  const chosen = useApp((s) => s.dngCompression);
  return (
    <>
      <div className="menu-label">DNG compression</div>
      {COMPRESSIONS.map((c) => (
        <TickItem key={c.id} radio checked={chosen === c.id} title={c.hint} onClick={() => (useApp.getState().setDngCompression(c.id), done?.())}>
          {c.label}
        </TickItem>
      ))}
      <p className="note">{COMPRESSIONS.find((c) => c.id === chosen)?.hint} {ORIGINALS_NOTE}</p>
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

  useEvent(api.onConvertProgress, setProgress);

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
      <>
        <span className="status" role="status" title="Adobe DNG Converter runs in the background; new DNGs appear as each batch finishes.">
          <Icon glyph={GLYPH.sync} spin /> Converting to DNG · {progress.done} of {progress.total}
        </span>
        <StopButton job="convert" className="btn ghost" />
      </>
    );
  const problems = error ? [error] : (progress?.failed ?? []);
  const ai = progress?.finished ? progress.ai : [];
  const dismiss = () => (hide("convert-problem"), setProgress(null), setError(null));
  if (problems.length || ai.length)
    return (
      <>
        <button className="btn ghost warn" popoverTarget="convert-problem">
          <Icon glyph={GLYPH.warning} />{" "}
          {error ? "Couldn't convert" : problems.length ? `${problems.length} not converted` : `${ai.length} with AI edits to update`}
        </button>
        <div id="convert-problem" popover="auto" className="menu">
          {problems.length > 0 && <FailedList items={problems} />}
          {ai.length > 0 && (
            <>
              <p className="note">
                {plural(ai.length, "photo")} had AI edits (masks, Remove, Denoise), which DNG Converter doesn't
                carry over. In Camera Raw, select them all in the filmstrip, right-click, Update AI Settings, then Done. The
                Filter panel lists them under AI edits to update until you mark them as updated.
              </p>
              <FailedList items={ai.map(basename)} />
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
      <span className="status" role="status">
        <Icon glyph={GLYPH.check} /> Converted {progress.done} to DNG{progress.done < progress.total && `, stopped with ${progress.total - progress.done} left`}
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
      <div id="convert-options" popover="auto" className="menu" role="menu">
        <CompressionItems done={() => hide("convert-options")} />
      </div>
    </span>
  );
}
