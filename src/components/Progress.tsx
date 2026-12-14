// How far a run is, and what failed: shared by Get photos, My Style, Convert and Export.
import type { CSSProperties } from "react";

/** A progress bar; without a total (starting, loading a model) a stripe that keeps moving. */
export function ProgressBar({ done, total, label }: { done: number; total: number; label: string }) {
  return (
    <div className={total ? "progress" : "progress busy"} role="progressbar" aria-label={label}
      aria-valuemax={total || undefined} aria-valuenow={total ? done : undefined}
      style={{ "--done": `${total ? (100 * done) / total : 0}%` } as CSSProperties} />
  );
}

/** The things that failed, as a list. */
export function FailedList({ items }: { items: string[] }) {
  return (
    <ul className="failed">
      {items.map((f) => <li key={f}>{f}</li>)}
    </ul>
  );
}
