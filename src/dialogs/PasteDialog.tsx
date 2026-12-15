// Which copied Camera Raw settings to paste: each as ticked last time, else its default (what belongs to one photo,
// like its crop or masks, stays off).
import { useState } from "react";
import { api, type FileEntry, type Part } from "../api";
import { plural } from "../format";
import { chosenNow, fail, useApp } from "../store";
import { useDialog } from "./useDialog";

/** The DNGs among `targets` that took the paste: a failure reads "name: why", so a name that merely starts another
 * one's (a.dng, a.dng.dng) doesn't count as failed. */
export const pastedOnto = (targets: FileEntry[], failed: string[]) => targets.filter((f) => f.dng && !failed.some((m) => m.startsWith(`${f.name}:`)));

/** Parts by panel group, in their order (the copy lists a group's settings together). */
export function byGroup(parts: Part[]) {
  const groups: [string, Part[]][] = [];
  for (const p of parts) {
    const last = groups.at(-1);
    if (last?.[0] === p[0]) last[1].push(p);
    else groups.push([p[0], [p]]);
  }
  return groups;
}

export function PasteDialog() {
  const clip = useApp((s) => s.clip);
  const { open, ref, close } = useDialog("paste");
  const [choice, setChoice] = useState(() => useApp.getState().pasteChoice); // ticked or unticked by hand
  const [busy, setBusy] = useState(false);

  if (!clip) return null;
  const targets = open ? chosenNow() : [];
  const ticked = ([, name, byDefault]: Part) => choice[name] ?? byDefault;
  const on = clip.parts.filter(ticked).map(([, name]) => name);
  // undefined: back to the default.
  const tick = (parts: Part[], value: boolean | undefined) => setChoice({ ...choice, ...Object.fromEntries(parts.map(([, name]) => [name, value])) });

  async function paste() {
    const s = useApp.getState();
    s.setPasteChoice(choice);
    setBusy(true);
    try {
      const failed = await api.pasteDevelop(targets.map((f) => f.path), on);
      // DNGs show their rendered preview, which Camera Raw only redoes when it saves the photo: mark them outdated.
      s.markPasted(pastedOnto(targets, failed).map((f) => f.path));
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

  const check = (parts: Part[], label: string) => {
    const n = parts.filter(ticked).length;
    return (
      <label>
        <input
          className="check"
          type="checkbox"
          checked={n === parts.length}
          ref={(el) => void (el && (el.indeterminate = n > 0 && n < parts.length))}
          onChange={(e) => tick(parts, e.target.checked)}
        />
        {label}
      </label>
    );
  };

  return (
    <dialog ref={ref} className="dialog wide" onClose={close} aria-labelledby="paste-title">
      <h2 id="paste-title">Paste Camera Raw settings</h2>
      <p className="dim">
        From {clip.from} onto {plural(targets.length, "photo")}. Ticked settings replace the photos' own; the rest stays as
        it is. Crop, spot removal, masks, lens blur and geometry belong to one photo, so they're off unless you tick them.
      </p>
      <div className="checks tree">
        {byGroup(clip.parts).map(([group, parts]) => (
          <div key={group} className="check-group">
            {check(parts, group)}
            {(parts.length > 1 || parts[0][1] !== group) && parts.map((p) => <div key={p[1]}>{check([p], p[1])}</div>)}
          </div>
        ))}
      </div>
      <div className="dialog-actions">
        <button className="btn link" onClick={() => tick(clip.parts, true)}>All</button>
        <button className="btn link" onClick={() => tick(clip.parts, false)}>None</button>
        <button className="btn link" onClick={() => tick(clip.parts, undefined)} title="Everything but what belongs to one photo">Default</button>
        <span className="grow" />
        <button className="btn" onClick={close}>Cancel</button>
        <button className="btn primary" disabled={busy || !on.length || !targets.length} onClick={paste}>
          {busy ? "Pasting…" : "Paste"}
        </button>
      </div>
    </dialog>
  );
}
