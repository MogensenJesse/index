// The folder path in the title bar: crumbs like Explorer's, or a field to type a path into.
import { useEffect, useLayoutEffect, useReducer, useRef, useState } from "react";
import { folderMenu } from "../actions";
import { api } from "../api";
import { cleanPath, crumbs } from "../format";
import { GLYPH, Icon } from "../icons";
import { useApp } from "../store";
import { menuBelow } from "./Menu";

/** The open folder's path: crumbs, or (after a click on their empty part or a chevron) a field to type a path. */
export function PathBar() {
  const folder = useApp((s) => s.folder);
  const [typing, setTyping] = useState(false);
  if (typing) return <PathInput folder={folder} done={() => setTyping(false)} />;
  if (folder) return <Crumbs key={folder} folder={folder} onType={() => setTyping(true)} />;
  return <nav className="crumbs" aria-label="Folder path" onClick={() => setTyping(true)} />;
}

/** The path bar while typing: Enter opens the folder if it exists, Esc or clicking away goes back to the crumbs. */
function PathInput({ folder, done }: { folder: string | null; done: () => void }) {
  const [value, setValue] = useState(folder ?? "");
  const [error, setError] = useState<string | null>(null);
  async function go() {
    const path = cleanPath(value);
    try {
      await api.subfolders(path); // fails for a path that isn't a folder
      done();
      useApp.getState().open(path);
    } catch {
      setError(`Can't find "${path}". Check the spelling and try again.`);
    }
  }
  return (
    <input
      className={`field path${error ? " invalid" : ""}`}
      aria-label="Folder path"
      title={error ?? undefined}
      value={value}
      autoFocus
      spellCheck={false}
      onFocus={(e) => e.target.select()}
      onChange={(e) => (setValue(e.target.value), setError(null))}
      onBlur={done}
      onKeyDown={(e) => {
        if (e.key === "Enter") go();
        else if (e.key === "Escape") done();
      }}
    />
  );
}

/** The folder path as crumbs. Like Explorer: a name opens that folder; a chevron or the empty part turns into a
 * typeable path; a path too long to fit folds its first folders into a … menu, so the open folder stays in view. */
function Crumbs({ folder, onType }: { folder: string; onType: () => void }) {
  const nav = useRef<HTMLElement>(null);
  const all = crumbs(folder);
  const [hidden, setHidden] = useState(0);
  const [, remeasure] = useReducer((n: number) => n + 1, 0); // a render even when hidden is already 0
  const open = useApp((s) => s.open);
  // Fold one more folder per render until the crumbs fit (before paint, so nothing flickers).
  useLayoutEffect(() => {
    const el = nav.current;
    if (el && el.scrollWidth > el.clientWidth && hidden < all.length - 1) setHidden(hidden + 1);
  });
  // The window got wider or narrower: unfold and fold again. Watching the bar, not the crumbs, whose width folding changes.
  useEffect(() => {
    const bar = nav.current!.parentElement!;
    let width = bar.clientWidth;
    const watch = new ResizeObserver(() => bar.clientWidth !== width && ((width = bar.clientWidth), setHidden(0), remeasure()));
    watch.observe(bar);
    return () => watch.disconnect();
  }, []);
  const more = (e: React.MouseEvent) => menuBelow(e, all.slice(0, hidden).map((c) => ({ label: c.name, run: () => open(c.path) })));
  return (
    <nav ref={nav} className={`crumbs${hidden && hidden === all.length - 1 ? " tight" : ""}`} aria-label="Folder path"
      onClick={(e) => !(e.target as Element).closest("button") && onType()}>
      {hidden > 0 && <span className="crumb"><button title="More folders" aria-label="More folders" onClick={more}><Icon glyph={GLYPH.more} /></button></span>}
      {all.slice(hidden).map((c, i) => (
        <span key={c.path} className="crumb">
          {(i > 0 || hidden > 0) && <Icon glyph={GLYPH.chevronRight} />}
          <button aria-current={hidden + i === all.length - 1 ? "page" : undefined} data-folder={c.path} onClick={() => open(c.path)}
            onContextMenu={(e) => (e.preventDefault(), useApp.getState().setMenu({ x: e.clientX, y: e.clientY, items: folderMenu(c.path) }))}>{c.name}</button>
        </span>
      ))}
    </nav>
  );
}
