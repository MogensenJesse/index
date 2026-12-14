// The My Style panel: how many photos My Style learned from, Apply, learning and the Camera Raw helpers, then the
// report of the last run.
import { useEffect, useState, type CSSProperties } from "react";
import { plural } from "../format";
import { useApp, useArranged, useChosen } from "../store";
import { TIP, loadLearned, style, styleable, useStyle } from "../style";

export default function Style() {
  const { learned, model, busy, progress, report } = useStyle();
  const folder = useApp((s) => s.folder);
  const { ordered } = useArranged();
  const raws = useChosen().filter(styleable).map((f) => f.path);
  const [reset, setReset] = useState(false); // reset asks for a second click
  useEffect(loadLearned, []);
  useEffect(() => {
    if (!reset) return;
    const t = setTimeout(() => setReset(false), 4000);
    return () => clearTimeout(t);
  }, [reset]);

  if (learned === undefined) return <div className="panel" />;
  // Nothing selected: AI-mask updates look through the whole folder.
  const maskTargets = raws.length ? raws : ordered.filter(styleable).map((f) => f.path);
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
        {!model && <p className="dim">Learn and Apply first download the image model (605 MB).</p>}
      </div>
      <button className="btn primary" disabled={busy || !raws.length || !learned} title={learned ? TIP.apply : TIP.unlearned} onClick={() => style.apply(raws)}>
        Apply to {raws.length ? plural(raws.length, "photo") : "selected photos"}
      </button>
      {progress && (
        <div className="style-progress">
          {/* Without a count (loading the model, starting), the bar keeps moving. */}
          <div className={progress.total ? "progress" : "progress busy"} role="progressbar" aria-label={progress.text}
            aria-valuemax={progress.total || undefined} aria-valuenow={progress.total ? progress.done : undefined}
            style={{ "--done": `${progress.total ? (100 * progress.done) / progress.total : 0}%` } as CSSProperties} />
          <span className="dim">{progress.text}</span>
        </div>
      )}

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

      <pre className="log" aria-live="polite" data-scrollbar>{report || "Select DNGs or raw photos, then click a button."}</pre>
    </div>
  );
}
