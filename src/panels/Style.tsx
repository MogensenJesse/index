// The My Style panel: Apply My Style on the selected raw files or the open folder, with the tool's report below.
import { useEffect, useState } from "react";
import { plural } from "../format";
import { useApp, useArranged, useChosen } from "../store";
import { TIP, loadLearned, style, useStyle } from "../style";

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
    return <div className="panel empty-state">Apply My Style wasn't found in Documents\Tools\ApplyMyStyle.</div>;
  // Nothing selected: AI-mask updates look through the whole folder.
  const maskTargets = raws.length ? raws : ordered.filter((f) => f.raw).map((f) => f.path);
  return (
    <div className="panel style-panel">
      <p className="dim">
        {learned ? `${plural(learned, "edited photo")} learned` : "Nothing learned yet: open a folder of edited photos and click Learn from this folder."}
      </p>
      <button className="btn" disabled={busy || !folder} title={TIP.learnFolder} onClick={() => style.learnFolders([folder!])}>
        Learn from this folder
      </button>
      <button className="btn" disabled={busy || !raws.length} onClick={() => style.learn(raws)}>
        Learn from selected photos
      </button>
      <button className="btn primary" disabled={busy || !raws.length || !learned} title={learned ? TIP.apply : TIP.unlearned} onClick={() => style.apply(raws)}>
        Apply to {raws.length ? plural(raws.length, "photo") : "selected photos"}
      </button>
      <button className="btn" disabled={busy || !maskTargets.length} onClick={() => style.openAiMasks(maskTargets)}>
        Open AI-mask updates in Camera Raw
      </button>
      <button className="btn" disabled={busy || !raws.length} title={TIP.clean} onClick={() => style.clean(raws)}>
        Remove style keywords
      </button>
      <button className={reset ? "btn danger" : "btn"} disabled={busy || !learned} onClick={() => (reset ? (setReset(false), style.reset()) : setReset(true))}>
        {reset ? `Forget all ${learned}? Click again` : "Reset learning"}
      </button>
      <pre className="log" aria-live="polite">{report || "Select raw photos, then click a button."}</pre>
    </div>
  );
}
