// The window's title bar: the app icon, back/forward, the folder path (crumbs, or typed), the search box, convert,
// download mode, the panels menu and the window buttons. Windows draws no frame (decorations off); the bar's empty space moves the window.
import { useEffect, useMemo, useReducer, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import logo from "../../src-tauri/icons/128x128.png?no-inline"; // the CSP blocks the data: URL Vite would inline
import { api } from "../api";
import { awaitsDownload, matches, nextMatch } from "../arrange";
import { cleanPath, crumbs } from "../format";
import { GLYPH, Icon } from "../icons";
import { PANEL_LIST, isOpen, resetLayout, togglePanel } from "../layout";
import { useApp, useArranged } from "../store";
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

/** Searches the open folder by name, like Explorer's box beside the path (Ctrl+F): matching tiles stand out in
 * Content, the rest fade; Enter selects the next match, Shift+Enter the one before, Esc clears. */
function Search() {
  const search = useApp((s) => s.search);
  const folders = useApp((s) => s.folders);
  const { visible } = useArranged();
  const items = useMemo(() => [...folders, ...visible], [folders, visible]);
  const query = search.trim();
  const found = query ? items.filter((f) => matches(f.name, query)).length : 0;
  const step = (back: boolean) => {
    const s = useApp.getState();
    const i = nextMatch(items.map((f) => f.name), query, items.findIndex((f) => f.path === s.lead), back);
    if (i >= 0) s.select(items, i, "single");
  };
  return (
    <label className="search">
      <Icon glyph={GLYPH.search} />
      <input value={search} placeholder="Search this folder" aria-label="Search this folder (Ctrl+F)" spellCheck={false}
        onChange={(e) => useApp.getState().setSearch(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter" && query) step(e.shiftKey);
          else if (e.key === "Escape") search ? useApp.getState().setSearch("") : e.currentTarget.blur();
        }} />
      {query && <span className="kbd">{found ? `${found} found` : "None"}</span>}
    </label>
  );
}

/** Minimize, maximize or restore, close: Windows' own caption buttons, drawn by the app. */
function WindowButtons() {
  const win = getCurrentWindow();
  const [maximized, setMaximized] = useState(false);
  useEffect(() => {
    const sync = () => void win.isMaximized().then(setMaximized);
    sync();
    const off = win.onResized(sync);
    return () => void off.then((unlisten) => unlisten());
  }, []);
  return (
    <div className="window-buttons">
      <button title="Minimize" onClick={() => win.minimize()}><Icon glyph={GLYPH.minimize} /></button>
      <button title={maximized ? "Restore" : "Maximize"} onClick={() => win.toggleMaximize()}>
        <Icon glyph={maximized ? GLYPH.restore : GLYPH.maximize} />
      </button>
      <button className="close" title="Close" onClick={() => win.close()}><Icon glyph={GLYPH.close} /></button>
    </div>
  );
}

export default function Toolbar() {
  const folder = useApp((s) => s.folder);
  const canBack = useApp((s) => s.back.length > 0);
  const canForward = useApp((s) => s.forward.length > 0);
  const { open, goBack, goForward } = useApp.getState();
  // Bumped when the menu opens: panel checkmarks live outside React.
  const [, rerender] = useReducer((n: number) => n + 1, 0);
  const [typing, setTyping] = useState(false);

  return (
    // data-tauri-drag-region drags only from the element itself: the bar's gaps, the logo (it lets clicks through) and
    // the empty .drag; a double-click there maximizes.
    <header className="toolbar" data-tauri-drag-region>
      <img className="logo" src={logo} alt="" />
      <button className="btn ghost icon" title="Back (Alt+Left)" disabled={!canBack} onClick={goBack}><Icon glyph={GLYPH.back} /></button>
      <button className="btn ghost icon" title="Forward (Alt+Right)" disabled={!canForward} onClick={goForward}><Icon glyph={GLYPH.forward} /></button>

      {typing ? (
        <PathInput folder={folder} done={() => setTyping(false)} />
      ) : (
        // Like Explorer: a folder name opens that folder, the empty part of the box turns into a typeable path.
        <nav className="crumbs" aria-label="Folder path" onClick={(e) => e.target === e.currentTarget && setTyping(true)}>
          {folder && crumbs(folder).map((c, i, all) => (
            <span key={c.path} className="crumb">
              {i > 0 && <Icon glyph={GLYPH.chevronRight} />}
              <button aria-current={i === all.length - 1 ? "page" : undefined} onClick={() => open(c.path)}>{c.name}</button>
            </span>
          ))}
        </nav>
      )}
      <Search />
      <div className="drag" data-tauri-drag-region />

      <ConvertButton />
      <DownloadToggle />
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
      <WindowButtons />
    </header>
  );
}
