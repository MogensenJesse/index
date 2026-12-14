// Get photos' Save options, as Bridge's: where the photos go, subfolders, file names and DNG, a dropdown each.
import { useState } from "react";
import { COMPRESSIONS, ORIGINALS_NOTE, type Compression } from "../api";
import { useApp } from "../store";
import { FOLDER_CHOICES, NAME_CHOICES, type Choice, type ImportOptions } from "./importPlan";

/** Where the photos go and what they're called, as Bridge's Save options: one dropdown per choice, and under it a field
 * only for what that choice needs. */
export function SaveOptions({ options: o, example, change, chooseDest, disabled }: { options: ImportOptions; example?: string; change: (o: Partial<ImportOptions>) => void; chooseDest: () => void; disabled: boolean }) {
  const compression = useApp((s) => s.dngCompression);
  const custom = <input type="text" aria-label="Custom name" placeholder="Custom name" className="field name" value={o.name} spellCheck={false} onChange={(e) => change({ name: e.target.value })} />;
  const named = o.rename && o.template.includes("{shoot}");
  const numbered = o.rename && o.template.includes("{n}");
  return (
    <fieldset className="import-options" disabled={disabled}>
      <h3>Save options</h3>
      <span className="label">Location</span>
      <div className="row">
        <span className="grow path" title={o.dest}>{o.dest.replace(/\\/g, "\\\u200b") || "Not chosen"}</span>
        <button className="btn" onClick={chooseDest}>Choose…</button>
      </div>
      <span className="label">Create subfolders</span>
      <Templates label="Create subfolders" none="None" choices={FOLDER_CHOICES} on={o.subfolders} template={o.folderTemplate} tokens="{yyyy} {mm} {dd} {shoot}" set={(on, t) => change({ subfolders: on, folderTemplate: t ?? o.folderTemplate })} />
      {o.subfolders && o.folderTemplate.includes("{shoot}") && custom}
      <span className="label">Rename files</span>
      <Templates label="Rename files" none="Do not rename" choices={NAME_CHOICES} on={o.rename} template={o.template} tokens="{name} {date} {time} {n} {shoot}" set={(on, t) => change({ rename: on, template: t ?? o.template })} />
      {(named || numbered) && (
        <div className="row">
          {named && !(o.subfolders && o.folderTemplate.includes("{shoot}")) && custom}
          {named && o.subfolders && o.folderTemplate.includes("{shoot}") && <span className="grow note">The subfolder's custom name</span>}
          {named && numbered && <span>+</span>}
          {numbered && (
            <input
              type="text"
              inputMode="numeric"
              aria-label="First number"
              title="The first number; as many digits as you type here"
              className="field number"
              value={String(o.start).padStart(o.digits, "0")}
              onChange={(e) => /^\d{1,8}$/.test(e.target.value) && change({ start: Number(e.target.value), digits: e.target.value.length })}
            />
          )}
        </div>
      )}
      {example && <span className="note">Example: {example}</span>}
      <span className="label">Convert raw files to DNG</span>
      <select
        className="field select"
        aria-label="Convert raw files to DNG"
        value={o.dng ? compression : "none"}
        onChange={(e) => (e.target.value === "none" ? change({ dng: false }) : (change({ dng: true }), useApp.getState().setDngCompression(e.target.value as Compression)))}
      >
        <option value="none">Don't convert</option>
        {COMPRESSIONS.map((c) => <option key={c.id} value={c.id}>{c.label}</option>)}
      </select>
      <span className="note">{o.dng ? `${COMPRESSIONS.find((c) => c.id === compression)?.hint} ${ORIGINALS_NOTE}` : "Raw files are copied as they are."}</span>
      <label className="label">
        <input type="checkbox" className="check" checked={o.openWhenDone} onChange={(e) => change({ openWhenDone: e.target.checked })} /> Open the photos' folder when done
      </label>
    </fieldset>
  );
}

/** A dropdown of named templates; Advanced… shows the template itself to edit. */
function Templates({ label, none, choices, on, template, tokens, set }: { label: string; none: string; choices: Choice[]; on: boolean; template: string; tokens: string; set: (on: boolean, template?: string) => void }) {
  const [own, setOwn] = useState(() => !choices.some((c) => c.template === template));
  const value = !on ? "none" : own || !choices.some((c) => c.template === template) ? "advanced" : template;
  return (
    <>
      <select
        className="field select"
        aria-label={label}
        value={value}
        onChange={(e) => {
          const v = e.target.value;
          setOwn(v === "advanced");
          set(v !== "none", v === "none" || v === "advanced" ? undefined : v);
        }}
      >
        <option value="none">{none}</option>
        {choices.map((c) => <option key={c.template} value={c.template}>{c.label}</option>)}
        <option value="advanced">Advanced…</option>
      </select>
      {value === "advanced" && <input type="text" aria-label={`${label}: template`} placeholder={tokens} className="field" value={template} spellCheck={false} onChange={(e) => set(true, e.target.value)} />}
    </>
  );
}
