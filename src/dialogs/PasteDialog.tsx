// Which copied Camera Raw setting groups to paste: all ticked at first, then whatever was ticked last time.
import { useState } from "react";
import { api } from "../api";
import { plural } from "../format";
import { chosenNow, fail, useApp } from "../store";
import { useDialog } from "./useDialog";

const PASTE_KEY = "paste-groups-off"; // groups unticked last time

export function PasteDialog() {
  const clip = useApp((s) => s.clip);
  const { open, ref, close } = useDialog("paste");
  const [off, setOff] = useState<string[]>(() => JSON.parse(localStorage.getItem(PASTE_KEY) ?? "[]"));
  const [busy, setBusy] = useState(false);

  if (!clip) return null;
  const targets = open ? chosenNow() : [];
  const on = clip.groups.map(([g]) => g).filter((g) => !off.includes(g));

  async function paste() {
    localStorage.setItem(PASTE_KEY, JSON.stringify(off));
    setBusy(true);
    const s = useApp.getState();
    try {
      const failed = await api.pasteDevelop(targets.map((f) => f.path), on);
      // DNGs show their rendered preview, which Camera Raw only redoes when it saves the photo: mark them outdated.
      // A failure reads "name: why".
      s.markPasted(targets.filter((f) => /\.dng$/i.test(f.name) && !failed.some((m) => m.startsWith(`${f.name}:`))).map((f) => f.path));
      if (failed.length) s.notify(`${failed.length} not changed. ${failed[0]}`, true);
      else s.notify(`Pasted settings onto ${plural(targets.length, "photo")}. Previews update once Camera Raw saves them (open, change anything, Done)`);
      s.refresh();
      close();
    } catch (e) {
      fail(e);
    } finally {
      setBusy(false);
    }
  }

  return (
    <dialog ref={ref} className="dialog" onClose={close} aria-labelledby="paste-title">
      <h2 id="paste-title">Paste Camera Raw settings</h2>
      <p className="dim">
        From {clip.from} onto {plural(targets.length, "photo")}. Ticked groups replace the photos' own; the rest stays as it is.
      </p>
      <div className="checks">
        {clip.groups.map(([g, n]) => (
          <label key={g}>
            <input className="check" type="checkbox" checked={!off.includes(g)} onChange={(e) => setOff(e.target.checked ? off.filter((x) => x !== g) : [...off, g])} />
            {g} <span className="dim">({n})</span>
          </label>
        ))}
      </div>
      <div className="dialog-actions">
        <button className="btn link" onClick={() => setOff([])}>All</button>
        <button className="btn link" onClick={() => setOff(clip.groups.map(([g]) => g))}>None</button>
        <span className="grow" />
        <button className="btn" onClick={close}>Cancel</button>
        <button className="btn primary" disabled={busy || !on.length || !targets.length} onClick={paste}>
          {busy ? "Pasting…" : "Paste"}
        </button>
      </div>
    </dialog>
  );
}
