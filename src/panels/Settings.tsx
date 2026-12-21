// The Settings panel: the theme, moving on after rating, and the previews Index keeps (their limit, the room they take
// now, and Empty). Choices that belong to one action stay with it: DNG compression on Convert, download mode on the
// toolbar, Export's and Get photos' own options.
import { useEffect, useState } from "react";
import { api } from "../api";
import { formatBytes } from "../format";
import { useApp, type Theme } from "../store";

const THEMES: [Theme, string][] = [["dark", "Dark"], ["neutral", "Neutral grey"], ["light", "Light"]];
const LIMITS = [2, 5, 10, 20];

export default function Settings() {
  const theme = useApp((s) => s.theme);
  const grey = useApp((s) => s.greyAccent);
  const next = useApp((s) => s.nextAfterRating);
  const gb = useApp((s) => s.previewCache);
  const s = useApp.getState();
  const [used, setUsed] = useState<number | null>(null);
  const [emptying, setEmptying] = useState(false);
  // Measured when the panel opens and when the pointer comes to it: the previews grow as you browse.
  const measure = () => void api.previewCacheSize().then(setUsed, () => setUsed(null));
  useEffect(measure, []);

  return (
    <div className="panel settings-panel" data-scrollbar onPointerEnter={measure}>
      <section>
        <h3 className="t-caption">Appearance</h3>
        <label className="label">
          <span>Theme</span>
          <select className="field select" value={theme} onChange={(e) => s.setTheme(e.target.value as Theme)}>
            {THEMES.map(([id, label]) => <option key={id} value={id}>{label}</option>)}
          </select>
        </label>
        <label className="label">
          <input type="checkbox" className="check" checked={grey} onChange={(e) => s.setGreyAccent(e.target.checked)} /> Grey accent
        </label>
      </section>

      <section>
        <h3 className="t-caption">Rating and labels</h3>
        <label className="label">
          <input type="checkbox" className="check" checked={next} onChange={(e) => s.setNextAfterRating(e.target.checked)} />
          Go to the next photo after rating or labelling
        </label>
        <p className="note">Only with one photo selected: with several, the selection stays.</p>
      </section>

      <section>
        <h3 className="t-caption">Preview cache</h3>
        <label className="label">
          <span>Limit</span>
          <select className="field select" value={gb} onChange={(e) => s.setPreviewCache(Number(e.target.value)).then(measure)}>
            {LIMITS.map((n) => <option key={n} value={n}>{n} GB</option>)}
          </select>
        </label>
        <p className="note">
          {used === null ? "Measuring…" : `Using ${formatBytes(used)}.`} Index keeps previews so photos show at once; past the
          limit, the ones you looked at longest ago are deleted.
        </p>
        <button className="btn" disabled={emptying || used === 0}
          title="Deletes every kept preview; Index makes them again from the photos as you browse"
          onClick={() => (setEmptying(true), api.prunePreviews(0).finally(() => (setEmptying(false), measure())))}>
          {emptying ? "Emptying…" : "Empty cache"}
        </button>
      </section>
    </div>
  );
}
