// Which copied Camera Raw settings to paste: each as ticked last time, else its default (what belongs to one photo,
// like its crop or masks, stays off). Groups fold; presets save a set of ticks by name.
import { useState } from "react";
import { api, type FileEntry, type Part } from "../api";
import { plural } from "../format";
import { GLYPH, Icon } from "../icons";
import { chosenNow, fail, useApp, type PasteChoice } from "../store";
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

/** Groups split over three columns in order, the first ones a group longer: unfolding a group moves only the groups
 * below it in its own column. */
export function columns<T>(groups: T[]) {
  const per = Math.ceil(groups.length / 3);
  return [0, 1, 2].map((i) => groups.slice(i * per, (i + 1) * per));
}

/** The preset whose ticks these are ("" if none): ticking anything else leaves it, ticking back returns to it. A
 * setting the preset doesn't name counts as its default, as when the preset is applied. */
export function presetOf(presets: Record<string, PasteChoice>, parts: Part[], choice: PasteChoice) {
  const names = Object.keys(presets).sort((a, b) => a.localeCompare(b));
  return names.find((n) => parts.every(([, name, byDefault]) => (presets[n][name] ?? byDefault) === (choice[name] ?? byDefault))) ?? "";
}

/** The choices to remember for next time: not masks, which belong to the photo they came from (another photo's
 * "Mask 1" is another mask), unless a preset ticks them. */
export const remembered = (choice: PasteChoice, parts: Part[]) =>
  Object.fromEntries(Object.entries(choice).filter(([name]) => !parts.some(([g, n]) => g === "Masks" && n === name)));

export function PasteDialog() {
  const clip = useApp((s) => s.clip);
  const presets = useApp((s) => s.pastePresets);
  const { open, ref, close } = useDialog("paste");
  const [choice, setChoice] = useState(() => useApp.getState().pasteChoice); // ticked or unticked by hand
  const [unfolded, setUnfolded] = useState<string[]>([]);
  const [naming, setNaming] = useState<string | null>(null); // the new preset's name, while typing it
  const [busy, setBusy] = useState(false);

  if (!clip) return null;
  const targets = open ? chosenNow() : [];
  const ticked = ([, name, byDefault]: Part) => choice[name] ?? byDefault;
  const names = Object.keys(presets).sort((a, b) => a.localeCompare(b));
  const preset = presetOf(presets, clip.parts, choice);
  const on = clip.parts.filter(ticked).map(([, name]) => name);
  // undefined: back to the default.
  const tick = (parts: Part[], value: (p: Part) => boolean | undefined) => setChoice({ ...choice, ...Object.fromEntries(parts.map((p) => [p[1], value(p)])) });
  const apply = (name: string) => tick(clip.parts, ([, n]) => presets[name]?.[n]);
  const savePreset = (name: string) => {
    const s = useApp.getState();
    s.setPastePresets({ ...presets, [name]: { ...presets[name], ...Object.fromEntries(clip.parts.map((p) => [p[1], ticked(p)])) } });
    setNaming(null);
  };
  const deletePreset = () => {
    const { [preset]: _, ...rest } = presets;
    useApp.getState().setPastePresets(rest);
  };

  async function paste() {
    const s = useApp.getState();
    s.setPasteChoice(remembered(choice, clip!.parts));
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
          onChange={(e) => tick(parts, () => e.target.checked)}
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
        it is, and pasted masks join the photos' own. Crop, spot removal, masks, lens blur, geometry and AI Denoise
        belong to one photo, so they're off unless you tick them.
      </p>
      <div className="row">
        {naming === null ? (
          <>
            <select className="field select" value={preset} onChange={(e) => apply(e.target.value)} disabled={!names.length} aria-label="Preset">
              <option value="" disabled>
                {names.length ? "Presets" : "No presets yet"}
              </option>
              {names.map((name) => (
                <option key={name}>{name}</option>
              ))}
            </select>
            {preset && (
              <button className="btn ghost icon" title={`Delete the preset “${preset}”`} onClick={deletePreset}>
                <Icon glyph={GLYPH.delete} />
              </button>
            )}
            <button className="btn" onClick={() => setNaming(preset)}>Save as preset…</button>
          </>
        ) : (
          <form
            className="row"
            onSubmit={(e) => (e.preventDefault(), naming.trim() && savePreset(naming.trim()))}
            onKeyDown={(e) => e.key === "Escape" && (e.preventDefault(), e.stopPropagation(), setNaming(null))}
          >
            <input className="field" autoFocus placeholder="Preset name" value={naming} onChange={(e) => setNaming(e.target.value)} aria-label="Preset name" />
            <button className="btn" type="submit" disabled={!naming.trim()} title={presets[naming.trim()] ? "Replaces the preset of that name" : undefined}>
              {presets[naming.trim()] ? "Replace" : "Save"}
            </button>
            <button className="btn ghost" type="button" onClick={() => setNaming(null)}>Cancel</button>
          </form>
        )}
      </div>
      <div className="checks tree" data-scrollbar>
        {columns(byGroup(clip.parts)).map((column, i) => (
          <div key={i} className="check-column">
            {column.map(([group, parts]) => {
              const single = parts.length === 1 && parts[0][1] === group;
              const isOpen = !single && unfolded.includes(group);
              return (
                <div key={group} className="check-group">
                  <div className="check-head">
                    <button
                      className={single ? "twisty leaf" : "twisty"}
                      tabIndex={-1}
                      aria-label={isOpen ? `Fold ${group}` : `Unfold ${group}`}
                      onClick={() => setUnfolded(isOpen ? unfolded.filter((g) => g !== group) : [...unfolded, group])}
                    >
                      <Icon glyph={isOpen ? GLYPH.chevronDown : GLYPH.chevronRight} />
                    </button>
                    {check(parts, single ? group : `${group} (${parts.filter(ticked).length}/${parts.length})`)}
                  </div>
                  {isOpen && parts.map((p) => <div key={p[1]}>{check([p], p[1])}</div>)}
                </div>
              );
            })}
          </div>
        ))}
      </div>
      <div className="dialog-actions">
        <button className="btn link" onClick={() => tick(clip.parts, () => true)}>All</button>
        <button className="btn link" onClick={() => tick(clip.parts, () => false)}>None</button>
        <button className="btn link" onClick={() => tick(clip.parts, () => undefined)} title="Everything but what belongs to one photo">Default</button>
        <span className="grow" />
        <button className="btn" onClick={close}>Cancel</button>
        <button className="btn primary" disabled={busy || !on.length || !targets.length} onClick={paste}>
          {busy ? "Pasting…" : "Paste"}
        </button>
      </div>
    </dialog>
  );
}
