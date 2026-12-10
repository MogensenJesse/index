// The My Style panel: how many photos Apply My Style learned from, Apply, learning and the Camera Raw helpers, then the
// tool's report.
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
    <div className="panel style-panel" data-scrollbar>
      <div className="style-stat">
        {learned ? (
          <>
            <strong className="t-display num">{learned}</strong>
            <span className="dim">edited {learned === 1 ? "photo" : "photos"} learned</span>
          </>
        ) : (
          <p className="dim">Nothing learned yet: open a folder of edited photos and click This folder.</p>
        )}
      </div>
      <button className="btn primary" disabled={busy || !raws.length || !learned} title={learned ? TIP.apply : TIP.unlearned} onClick={() => style.apply(raws)}>
        Apply to {raws.length ? plural(raws.length, "photo") : "selected photos"}
      </button>

      <section>
        <div className="section-head">
          <h3 className="t-caption">Learn from</h3>
          <button className={reset ? "btn sm danger" : "btn sm ghost"} disabled={busy || !learned}
            onClick={() => (reset ? (setReset(false), style.reset()) : setReset(true))}>
            {reset ? `Forget all ${learned}? Click again` : "Reset"}
          </button>
        </div>
        <div className="btn-row">
          <button className="btn" disabled={busy || !folder} title={TIP.learnFolder} onClick={() => style.learnFolders([folder!])}>This folder</button>
          <button className="btn" disabled={busy || !raws.length} onClick={() => style.learn(raws)}>Selected photos</button>
        </div>
      </section>

      <section>
        <h3 className="t-caption">Camera Raw</h3>
        <div className="btn-row">
          <button className="btn" disabled={busy || !maskTargets.length} title="Opens the photos whose AI masks need updating in Camera Raw"
            onClick={() => style.openAiMasks(maskTargets)}>AI-mask updates</button>
          <button className="btn" disabled={busy || !raws.length} title={TIP.clean} onClick={() => style.clean(raws)}>Remove keywords</button>
        </div>
      </section>

      <pre className="log" aria-live="polite" data-scrollbar>{report || "Select raw photos, then click a button."}</pre>
    </div>
  );
}
