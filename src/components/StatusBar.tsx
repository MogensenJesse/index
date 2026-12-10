// The bar under the panels: "45 items, 3 hidden, 2 selected – 51.4 MB" as in Bridge, or the latest notice (done, or
// what went wrong). App-wide, so notices show whichever panels are open.
import { formatBytes, plural } from "../format";
import { useApp, useArranged, useChosen } from "../store";

export function StatusBar() {
  const folder = useApp((s) => s.folder);
  const folders = useApp((s) => s.folders.length);
  const folderPicks = useApp((s) => s.folders.filter((f) => s.selected.has(f.path)).length);
  const total = useApp((s) => s.files.length);
  const notice = useApp((s) => s.notice);
  // Photos tucked in a collapsed stack still count as items; "hidden" means hidden by the filters.
  const { ordered } = useArranged();
  const chosen = useChosen();
  const hidden = total - ordered.length;
  const picked = folderPicks + chosen.length;
  return (
    <footer className="statusbar" role="status">
      {notice ? (
        <span className={notice.error ? "error" : undefined}>{notice.text}</span>
      ) : (
        folder && (
          <span>
            {plural(folders + ordered.length, "item")}
            {hidden > 0 && `, ${hidden} hidden`}
            {picked > 0 && `, ${picked} selected`}
            {chosen.length > 0 && ` – ${formatBytes(chosen.reduce((n, f) => n + f.bytes, 0))}`}
          </span>
        )
      )}
    </footer>
  );
}
