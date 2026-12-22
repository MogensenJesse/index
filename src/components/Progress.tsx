// How far a run is, and what failed: shared by Get photos, My Style, Convert and Export.
import { useState, type CSSProperties } from "react";
import { api, type Job } from "../api";
import { fail } from "../store";

/** A progress bar; without a total (starting, loading a model) a stripe that keeps moving. */
export function ProgressBar({ done, total, label }: { done: number; total: number; label: string }) {
  return (
    <div className={total ? "progress" : "progress busy"} role="progressbar" aria-label={label}
      aria-valuemax={total || undefined} aria-valuenow={total ? done : undefined}
      style={{ "--done": `${total ? (100 * done) / total : 0}%` } as CSSProperties} />
  );
}

/** Stops the running job; shown only while it runs. It finishes the photos it's on first. */
export function StopButton({ job, className = "btn sm" }: { job: Job; className?: string }) {
  const [asked, setAsked] = useState(false);
  return (
    <button className={className} disabled={asked} title="Stops after the photos it's on; what's done stays" onClick={() => (setAsked(true), api.stop(job).catch(fail))}>
      {asked ? "Stopping…" : "Stop"}
    </button>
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
