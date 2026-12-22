// History: what Index changed, newest first, each with Undo (Redo for an undo, Put back for what photos held before
// Camera Raw), or what to do instead where Index can't. Undo leaves a photo changed since as it is.
import { useEffect, useState } from "react";
import { undo } from "../actions";
import { api, type HistoryEntry } from "../api";
import { basename, plural, when } from "../format";
import { fail } from "../store";
import { useDialog } from "./useDialog";

export function HistoryDialog() {
  const { open, ref, close } = useDialog("history");
  const [entries, setEntries] = useState<HistoryEntry[]>([]);
  const load = () => api.history().then(setEntries, fail);
  useEffect(() => void (open && load()), [open]);

  return (
    <dialog ref={ref} className="dialog" onClose={close} aria-labelledby="history-title">
      <h2 id="history-title">History</h2>
      <p className="dim">
        What Index changed, newest first. Undo puts each photo or file back as it was, unless it changed since. Camera
        Raw: what photos held when Index opened them there.
      </p>
      <ul className="history-list" data-scrollbar>
        {entries.map((e) => (
          <li key={e.id} className={e.undone ? "undone" : undefined}>
            <span className="dim">{when(e.id)}</span>
            <span className="grow" title={e.folder ?? undefined}>
              {e.label}
              {e.folder && <span className="dim"> in {basename(e.folder)}</span>}
            </span>
            <span className="dim">{plural(e.photos, e.files ? "item" : "photo")}</span>
            {e.undone ? (
              <span className="dim">Undone</span>
            ) : e.advice ? (
              <span className="dim" title={e.advice}>
                Can't be undone
              </span>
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
