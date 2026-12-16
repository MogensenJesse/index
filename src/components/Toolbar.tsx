// The window's title bar, laid out like Explorer's: the app icon, back/forward, the folder path (crumbs, or typed), then
// on the right the search box, convert, download mode, the panels menu and the window buttons. Windows draws no frame (decorations off); the bar's empty space moves the window.
import logo from "../../src-tauri/icons/128x128.png?no-inline"; // the CSP blocks the data: URL Vite would inline
import { awaitsDownload, matches, nextMatch } from "../arrange";
import { GLYPH, Icon } from "../icons";
import { useApp, useGridItems } from "../store";
import { useUpdates } from "../updates";
import { ConvertButton } from "./ConvertButton";
import { LayoutMenu } from "./LayoutMenu";
import { PathBar } from "./PathBar";
import { WindowButtons } from "./WindowButtons";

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
  const items = useGridItems();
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

/** Shows once a newer version is found; opens the update dialog. */
function UpdateButton() {
  const update = useUpdates((s) => s.update);
  if (!update) return null;
  return (
    <button className="btn ghost accent" title={`Index ${update.version} is out: see what's new`} onClick={() => useApp.getState().setDialog("update")}>
      <Icon glyph={GLYPH.sync} /> Update
    </button>
  );
}

export default function Toolbar() {
  const canBack = useApp((s) => s.back.length > 0);
  const canForward = useApp((s) => s.forward.length > 0);
  const { goBack, goForward } = useApp.getState();

  return (
    // data-tauri-drag-region drags only from the element itself: the bar's gaps, the logo (it lets clicks through) and
    // the empty .drag; a double-click there maximizes.
    <header className="toolbar" data-tauri-drag-region>
      <img className="logo" src={logo} alt="" />
      <button className="btn ghost icon sm" title="Back (Alt+Left)" disabled={!canBack} onClick={goBack}><Icon glyph={GLYPH.back} /></button>
      <button className="btn ghost icon sm" title="Forward (Alt+Right)" disabled={!canForward} onClick={goForward}><Icon glyph={GLYPH.forward} /></button>

      <PathBar />
      <div className="drag" data-tauri-drag-region />
      <Search />

      <button className="btn ghost icon" title="Get photos from a memory card" onClick={() => useApp.getState().setDialog("import")}>
        <Icon glyph={GLYPH.camera} />
      </button>
      <button className="btn ghost icon" title="History: undo what Index wrote into photos (Ctrl+Z undoes the last, Ctrl+Y redoes it)" onClick={() => useApp.getState().setDialog("history")}>
        <Icon glyph={GLYPH.history} />
      </button>
      <ConvertButton />
      <DownloadToggle />
      <UpdateButton />
      <LayoutMenu />
      <WindowButtons />
    </header>
  );
}
