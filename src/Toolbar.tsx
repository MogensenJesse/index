import { useReducer, useState } from "react";
import { api } from "./api";
import { ConvertButton } from "./Convert";
import { PANEL_LIST, isOpen, resetLayout, togglePanel } from "./layout";
import { crumbs, useApp, type SortKey } from "./store";

// Segoe Fluent Icons glyphs (built into Windows 11).
const ICON = { back: "", forward: "", refresh: "", more: "", build: "", next: "" };
const Icon = ({ glyph }: { glyph: string }) => <span className="icon" aria-hidden>{glyph}</span>;
const CLOUD = "";

/** `"C:/Photos/"` → `C:\Photos`: Explorer's "Copy as path" quotes, forward slashes, a bare drive letter. */
export function cleanPath(raw: string) {
  let p = raw.trim().replace(/^"(.*)"$/, "$1").replace(/\//g, "\\");
  if (/^[a-z]:$/i.test(p)) p += "\\";
  return p.length > 3 ? p.replace(/\\+$/, "") : p;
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
      className={`path${error ? " bad" : ""}`}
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
  const any = useApp((s) => s.files.some((f) => f.online && f.media));
  if (!any) return null;
  const all = mode === "all";
  return (
    <button
      className="tool text"
      aria-pressed={all}
      title={all
        ? "Downloading every online-only photo in this folder. Click to download only the photos you select."
        : "Downloading only the online-only photos you select. Click to download every one in this folder."}
      onClick={() => useApp.getState().setDownloadMode(all ? "selected" : "all")}
    >
      <Icon glyph={CLOUD} /> {all ? "Download all" : "Download selected"}
    </button>
  );
}

export default function Toolbar() {
  const { folder, back, forward, sort, thumbSize, open, goBack, goForward, refresh, setSort, setThumbSize } = useApp();
  // Bumped when the menu opens: panel checkmarks live outside React.
  const [, rerender] = useReducer((n: number) => n + 1, 0);
  const [typing, setTyping] = useState(false);

  return (
    <header className="toolbar">
      <button className="tool" title="Back (Alt+Left)" disabled={!back.length} onClick={goBack}><Icon glyph={ICON.back} /></button>
      <button className="tool" title="Forward (Alt+Right)" disabled={!forward.length} onClick={goForward}><Icon glyph={ICON.forward} /></button>

      {typing ? (
        <PathInput folder={folder} done={() => setTyping(false)} />
      ) : (
        // Like Explorer: a folder name opens that folder, the empty part of the bar turns into a typeable path.
        <nav className="crumbs" aria-label="Folder path" onClick={(e) => e.target === e.currentTarget && setTyping(true)}>
          {folder && crumbs(folder).map((c, i, all) => (
            <span key={c.path} className="crumb">
              {i > 0 && <Icon glyph={ICON.next} />}
              <button aria-current={i === all.length - 1 ? "page" : undefined} onClick={() => open(c.path)}>{c.name}</button>
            </span>
          ))}
        </nav>
      )}

      <ConvertButton />
      <DownloadToggle />
      <select className="tool" aria-label="Sort by" value={sort} onChange={(e) => setSort(e.target.value as SortKey)}>
        <option value="name">Name</option>
        <option value="date">Date</option>
        <option value="rating">Rating</option>
      </select>
      <input className="size" type="range" min={96} max={320} step={8} value={thumbSize} aria-label="Thumbnail size"
        onChange={(e) => setThumbSize(Number(e.target.value))} />
      <button className="tool" title="Refresh (F5)" disabled={!folder} onClick={refresh}><Icon glyph={ICON.refresh} /></button>

      <button className="tool" title="Panels and layout" popoverTarget="layout-menu" onClick={rerender}><Icon glyph={ICON.more} /></button>
      <div id="layout-menu" popover="auto" className="menu">
        {PANEL_LIST.map((p) => (
          <button key={p.id} role="menuitemcheckbox" aria-checked={isOpen(p.id)} onClick={() => { togglePanel(p.id); rerender(); }}>
            <span className="check">{isOpen(p.id) ? "\u2713" : ""}</span>{p.title}
          </button>
        ))}
        <hr />
        <button onClick={() => { resetLayout(); rerender(); }}>Reset layout</button>
      </div>
    </header>
  );
}
