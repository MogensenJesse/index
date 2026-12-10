// The bar above the panels: back/forward, the folder path (crumbs, or typed), convert, download mode, sort, tile
// size, refresh, and the panels menu.
import { useReducer, useState, type CSSProperties } from "react";
import { api } from "../api";
import { awaitsDownload, type SortKey } from "../arrange";
import { cleanPath, crumbs } from "../format";
import { GLYPH, Icon } from "../icons";
import { PANEL_LIST, isOpen, resetLayout, togglePanel } from "../layout";
import { useApp } from "../store";
import { ConvertButton } from "./ConvertButton";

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

/** Online-only photos (QSync): download all of the folder's, or only the ones you select. */
function DownloadToggle() {
  const mode = useApp((s) => s.downloadMode);
  const any = useApp((s) => s.files.some(awaitsDownload));
  if (!any) return null;
  const all = mode === "all";
  return (
    <button
      className="btn ghost"
      aria-pressed={all}
      title={all
        ? "Downloading every online-only photo in this folder. Click to download only the photos you select."
        : "Downloading only the online-only photos you select. Click to download every one in this folder."}
      onClick={() => useApp.getState().setDownloadMode(all ? "selected" : "all")}
    >
      <Icon glyph={GLYPH.cloud} /> {all ? "Download all" : "Download selected"}
    </button>
  );
}

const SORTS: [SortKey, string][] = [["name", "Name"], ["date", "Date"], ["rating", "Rating"]];
const [MIN, MAX] = [96, 320]; // tile size range, px

export default function Toolbar() {
  const folder = useApp((s) => s.folder);
  const canBack = useApp((s) => s.back.length > 0);
  const canForward = useApp((s) => s.forward.length > 0);
  const sort = useApp((s) => s.sort);
  const thumbSize = useApp((s) => s.thumbSize);
  const { open, goBack, goForward, refresh, setSort, setThumbSize } = useApp.getState();
  // Bumped when the menu opens: panel checkmarks live outside React.
  const [, rerender] = useReducer((n: number) => n + 1, 0);
  const [typing, setTyping] = useState(false);

  return (
    <header className="toolbar">
      <button className="btn ghost icon" title="Back (Alt+Left)" disabled={!canBack} onClick={goBack}><Icon glyph={GLYPH.back} /></button>
      <button className="btn ghost icon" title="Forward (Alt+Right)" disabled={!canForward} onClick={goForward}><Icon glyph={GLYPH.forward} /></button>

      {typing ? (
        <PathInput folder={folder} done={() => setTyping(false)} />
      ) : (
        // Like Explorer: a folder name opens that folder, the empty part of the bar turns into a typeable path.
        <nav className="crumbs" aria-label="Folder path" onClick={(e) => e.target === e.currentTarget && setTyping(true)}>
          {folder && crumbs(folder).map((c, i, all) => (
            <span key={c.path} className="crumb">
              {i > 0 && <Icon glyph={GLYPH.chevronRight} />}
              <button aria-current={i === all.length - 1 ? "page" : undefined} onClick={() => open(c.path)}>{c.name}</button>
            </span>
          ))}
        </nav>
      )}

      <ConvertButton />
      <DownloadToggle />
      <div className="segmented" role="radiogroup" aria-label="Sort by">
        {SORTS.map(([key, label]) => (
          <button key={key} role="radio" aria-checked={sort === key} onClick={() => setSort(key)}>{label}</button>
        ))}
      </div>
      <input className="slider" type="range" min={MIN} max={MAX} step={8} value={thumbSize} aria-label="Thumbnail size"
        style={{ "--fill": `${((thumbSize - MIN) / (MAX - MIN)) * 100}%` } as CSSProperties}
        onChange={(e) => setThumbSize(Number(e.target.value))} />
      <button className="btn ghost icon" title="Refresh (F5)" disabled={!folder} onClick={refresh}><Icon glyph={GLYPH.refresh} /></button>

      <button className="btn ghost icon" title="Panels and layout" popoverTarget="layout-menu" onClick={rerender}><Icon glyph={GLYPH.more} /></button>
      <div id="layout-menu" popover="auto" className="menu">
        {PANEL_LIST.map((p) => (
          <button key={p.id} className="menu-item" role="menuitemcheckbox" aria-checked={isOpen(p.id)} onClick={() => { togglePanel(p.id); rerender(); }}>
            <span className="tick">{isOpen(p.id) ? "\u2713" : ""}</span>{p.title}
          </button>
        ))}
        <hr className="menu-sep" />
        <button className="menu-item" onClick={() => { resetLayout(); rerender(); }}>Reset layout</button>
      </div>
    </header>
  );
}
