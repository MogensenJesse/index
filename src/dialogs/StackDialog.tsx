// Auto-stack: the chosen photos (or all) that aren't in a stack yet, grouped by the time between shots.
import { useMemo, useState } from "react";
import { autoStacks } from "../arrange";
import { plural, stemOf } from "../format";
import { chosenOrAll, useApp } from "../store";
import { useDialog } from "./useDialog";

export function StackDialog() {
  const { open, ref, close } = useDialog("stack");
  const [gap, setGap] = useState(5);
  const files = useMemo(() => {
    if (!open) return [];
    const inStack = new Set(useApp.getState().stacks.flat());
    return chosenOrAll().filter((f) => f.media && !inStack.has(stemOf(f.name)));
  }, [open]);
  const found = autoStacks(files, gap);

  return (
    <dialog ref={ref} className="dialog" onClose={close} aria-labelledby="stack-title">
      <h2 id="stack-title">Auto-stack</h2>
      <p className="dim">Groups photos taken in quick succession, like HDR brackets and panorama rows, so they can be merged in Camera Raw together.</p>
      <label>
        Shots at most
        <input type="number" min={0} max={600} step={1} value={gap} onChange={(e) => setGap(Math.max(0, Number(e.target.value)))} className="field" />
        seconds apart
      </label>
      <p className="dim" style={{ marginTop: 12 }}>
        {found.length
          ? `${plural(found.length, "stack")} from ${found.flat().length} of ${plural(files.length, "photo")}.`
          : `No photos among these ${files.length} are that close together.`}
      </p>
      <div className="dialog-actions">
        <span className="grow" />
        <button className="btn" onClick={close}>Cancel</button>
        <button
          className="btn primary"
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
