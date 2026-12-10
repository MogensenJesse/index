// The My Style panel: Apply My Style on the selected raw files or the open folder, with the tool's report below.
import { useEffect, useState } from "react";
import { useApp, useArranged, useChosen } from "../store";
import { loadLearned, openAiMasks, photos, runStyle, useStyle } from "../style";

export default function Style() {
  const { learned, busy, report } = useStyle();
  const folder = useApp((s) => s.folder);
  const { ordered } = useArranged();
  const raws = useChosen().filter((f) => f.raw).map((f) => f.path);
  const [reset, setReset] = useState(false); // reset asks for a second click
  useEffect(loadLearned, []);
  useEffect(() => {
    if (!reset) return;
    const t = setTimeout(() => setReset(false), 4000);
    return () => clearTimeout(t);
  }, [reset]);

  if (learned === undefined) return <div className="panel" />;
  if (learned === null)
    return <div className="panel empty">Apply My Style wasn't found in Documents\Tools\ApplyMyStyle.</div>;
  // Nothing selected: AI-mask updates look through the whole folder, as in the Bridge panel.
  const maskTargets = raws.length ? raws : ordered.filter((f) => f.raw).map((f) => f.path);
  return (
    <div className="panel style-panel">
      <p className="dim">
        {learned ? `${learned} edited photos learned` : "Nothing learned yet: open a folder of edited photos and click Learn from this folder."}
      </p>
      <button disabled={busy || !folder} title="Remembers every edited raw file in the folder and its subfolders"
        onClick={() => runStyle("learn", [folder!], "Learning from the edited raw files in this folder…")}>
        Learn from this folder
      </button>
      <button disabled={busy || !raws.length} onClick={() => runStyle("learn", raws, `Learning from ${photos(raws.length)}…`)}>
        Learn from selected photos
      </button>
      <button className="primary" disabled={busy || !raws.length || !learned}
        title="Writes the predicted settings into unedited raw files' sidecars"
        onClick={() => runStyle("apply", raws, `Applying your style to ${photos(raws.length)}…`)}>
        Apply to {raws.length ? photos(raws.length) : "selected photos"}
      </button>
      <button disabled={busy || !maskTargets.length} onClick={() => openAiMasks(maskTargets)}>
        Open photos with AI masks to update
      </button>
      <button disabled={busy || !raws.length} onClick={() => runStyle("clean", raws, "Removing style keywords…")}>
        Remove helper keywords from selected
      </button>
      <button disabled={busy || !learned}
        onClick={() => (reset ? (setReset(false), runStyle("reset", [], "Forgetting what was learned…")) : setReset(true))}>
        {reset ? `Forget all ${learned}? Click again` : "Reset learning"}
      </button>
      <pre className="log" aria-live="polite">{report || "Select raw photos, then click a button."}</pre>
    </div>
  );
}
