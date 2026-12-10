// Batch rename (Ctrl+Shift+R): a template with a live preview, checked for clashes before anything is renamed. The
// rules are in rename.ts.
import { useMemo, useState } from "react";
import { api } from "../api";
import { plural } from "../format";
import { chosenOrAll, useApp } from "../store";
import { planRenames, problem, renamed } from "./rename";
import { useDialog } from "./useDialog";

const SHOWN = 12; // rows in the preview table

export function RenameDialog() {
  const folder = useApp((s) => s.folder);
  const { open, ref, close } = useDialog("rename");
  const [template, setTemplate] = useState("{date}_{n}");
  const [start, setStart] = useState(1);
  const [digits, setDigits] = useState(4);
  const [busy, setBusy] = useState(false);

  // The files when the dialog opened, in grid order.
  const files = useMemo(() => (open ? chosenOrAll() : []), [open]);
  const plan = planRenames(files, template, start, digits);
  const why = open ? problem(plan, useApp.getState().files) : null;
  const changes = plan.filter((r) => r.next !== r.old);

  async function apply() {
    if (!folder) return;
    setBusy(true);
    const s = useApp.getState();
    try {
      await api.renameFiles(folder, changes.map((r) => [r.old, r.next]));
      s.clearSelection();
      s.notify(`Renamed ${plural(changes.length, "photo")}`);
      s.refresh();
      close();
    } catch (e) {
      s.notify(String(e), true);
    } finally {
      setBusy(false);
    }
  }

  return (
    <dialog ref={ref} className="dialog wide" onClose={close} aria-labelledby="rename-title">
      <h2 id="rename-title">Batch rename</h2>
      <p className="dim">
        {plural(plan.length, "photo")} in grid order. Their .xmp sidecars and same-name files (RAW+JPEG) are renamed with them. Use{" "}
        {"{name}"}, {"{date}"}, {"{time}"} and {"{n}"}.
      </p>
      <div className="row">
        <input type="text" aria-label="New name" value={template} onChange={(e) => setTemplate(e.target.value)} className="field grow" spellCheck={false} autoFocus />
        <label>
          {"{n}"} from
          <input type="number" min={0} value={start} onChange={(e) => setStart(Math.max(0, Number(e.target.value)))} className="field" />
        </label>
        <label>
          digits
          <input type="number" min={1} max={8} value={digits} onChange={(e) => setDigits(Math.min(8, Math.max(1, Number(e.target.value))))} className="field" />
        </label>
      </div>
      <table className="table renames">
        <tbody>
          {plan.slice(0, SHOWN).map((r) => (
            <tr key={r.old}>
              <td>{r.files.map((f) => f.name).join(", ")}</td>
              <td className="dim">→</td>
              <td>{r.files.map((f) => renamed(r, f)).join(", ")}</td>
            </tr>
          ))}
        </tbody>
      </table>
      {plan.length > SHOWN && <p className="dim">… and {plan.length - SHOWN} more</p>}
      {why && <p className="error">{why}</p>}
      <div className="dialog-actions">
        <span className="grow" />
        <button className="btn" onClick={close}>Cancel</button>
        <button className="btn primary" disabled={busy || !!why || !changes.length} onClick={apply}>
          {busy ? "Renaming…" : `Rename ${changes.length}`}
        </button>
      </div>
    </dialog>
  );
}
