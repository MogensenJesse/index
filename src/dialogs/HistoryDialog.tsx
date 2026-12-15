// History: what Index wrote into photos, newest first, each with Undo (Redo for an undo, Put back for what photos held
// before Camera Raw). Undo leaves a photo changed since as it is.
import { useEffect, useState } from "react";
import { undo } from "../actions";
import { api, type HistoryEntry } from "../api";
import { pad, plural } from "../format";
import { fail } from "../store";
import { useDialog } from "./useDialog";

export function HistoryDialog() {
  const { open, ref, close } = useDialog("history");
  const [entries, setEntries] = useState<HistoryEntry[]>([]);
  const load = () => api.history().then(setEntries, fail);
  useEffect(() => void (open && load()), [open]);

  return (
    <dialog ref={ref} className="dialog history" onClose={close} aria-labelledby="history-title">
      <h2 id="history-title">History</h2>
      <p className="dim">
        What Index wrote into photos, newest first. Undo puts back what each photo held before, unless it changed since.
        Camera Raw: what photos held when Index opened them there.
      </p>
      <ul className="history-list" data-scrollbar>
        {entries.map((e) => (
          <li key={e.id} className={e.undone ? "undone" : undefined}>
            <span className="dim">{when(e.id)}</span>
            <span className="grow">{e.label}</span>
            <span className="dim">{plural(e.photos, "photo")}</span>
            {e.undone ? (
              <span className="dim">Undone</span>
            ) : (
              <button className="btn sm" onClick={() => undo(e.id, true).then(load)}>
                {e.undoes ? "Redo" : e.snapshot ? "Put back" : "Undo"}
              </button>
            )}
          </li>
        ))}
        {!entries.length && <li className="dim">Nothing yet.</li>}
      </ul>
      <div className="dialog-actions">
        <span className="grow" />
        <button className="btn" onClick={close} autoFocus>
          Close
        </button>
      </div>
    </dialog>
  );
}

/** "14:05" today, else "12 Dec 14:05". */
function when(ms: number) {
  const d = new Date(ms);
  const time = `${pad(d.getHours())}:${pad(d.getMinutes())}`;
  if (d.toDateString() === new Date().toDateString()) return time;
  return `${d.getDate()} ${d.toLocaleString("en", { month: "short" })} ${time}`;
}
