// Update available: what changed in every version since this one, newest first, and Install and restart.
import type { ReactNode } from "react";
import { ProgressBar } from "../components/Progress";
import { installUpdate, useUpdates } from "../updates";
import { useDialog } from "./useDialog";

export function UpdateDialog() {
  const { ref, close } = useDialog("update");
  const { version, update, notes, progress, error } = useUpdates();
  const installing = progress !== null;
  return (
    // Closing mid-download would hide the progress, so Esc does nothing then
    <dialog ref={ref} className="dialog update" onClose={close} onCancel={(e) => installing && e.preventDefault()} aria-labelledby="update-title">
      <h2 id="update-title">Update available</h2>
      <p className="dim">
        You have Index {version}; the newest is {update?.version}.
      </p>
      <div className="release-notes" data-scrollbar>
        {notes.map((n) => (
          <section key={n.version}>
            <h3>{n.version}</h3>
            <Notes body={n.body} />
          </section>
        ))}
      </div>
      {installing && <ProgressBar done={Math.round(progress * 100)} total={100} label="Downloading the update" />}
      {error && <p className="note error">{error}</p>}
      <div className="dialog-actions">
        <span className="grow" />
        {/* The focus starts here: a stray Enter must not install and restart */}
        <button className="btn" onClick={close} disabled={installing} autoFocus>
          Later
        </button>
        <button
          className="btn primary"
          onClick={installUpdate}
          disabled={installing || import.meta.env.DEV}
          title={import.meta.env.DEV ? "Not in a development build" : "Index closes, updates and opens again"}
        >
          {installing ? "Installing…" : "Install and restart"}
        </button>
      </div>
    </dialog>
  );
}

/** Release notes as CHANGELOG.md writes them: "### Section" headings over "- **Feature** what changed" lines. */
function Notes({ body }: { body: string }) {
  const out: ReactNode[] = [];
  let items: ReactNode[] = [];
  const flush = () => {
    if (items.length) out.push(<ul key={out.length}>{items}</ul>);
    items = [];
  };
  for (const line of body.split(/\r?\n/).map((l) => l.trim()).filter(Boolean)) {
    if (line.startsWith("#")) {
      flush();
      out.push(<h4 key={out.length}>{line.replace(/^#+\s*/, "")}</h4>);
    } else items.push(<li key={items.length}>{bold(line.replace(/^[-*]\s+/, ""))}</li>);
  }
  flush();
  return out.length ? out : <p className="dim">No notes for this version.</p>;
}

const bold = (text: string) => text.split(/\*\*(.+?)\*\*/).map((t, i) => (i % 2 ? <strong key={i}>{t}</strong> : t));
