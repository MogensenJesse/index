// The title bar's ⋯ menu: which panels show, Reset layout, the theme, the preview cache, updates and Diagnostics.
import { useReducer } from "react";
import { GLYPH, Icon } from "../icons";
import { PANEL_LIST, isOpen, resetLayout, togglePanel } from "../layout";
import { useApp, type Theme } from "../store";
import { checkForUpdate, useUpdates } from "../updates";
import { TickItem } from "./Menu";

export function LayoutMenu() {
  // Bumped when the menu opens: panel checkmarks live outside React.
  const [, rerender] = useReducer((n: number) => n + 1, 0);
  return (
    <>
      <button className="btn ghost icon" title="Panels, layout, theme and preview cache" popoverTarget="layout-menu" onClick={rerender}><Icon glyph={GLYPH.more} /></button>
      <div id="layout-menu" popover="auto" className="menu" role="menu">
        {PANEL_LIST.map((p) => (
          <TickItem key={p.id} checked={isOpen(p.id)} onClick={() => (togglePanel(p.id), rerender())}>{p.title}</TickItem>
        ))}
        <hr className="menu-sep" />
        <button className="menu-item" onClick={() => (resetLayout(), rerender())}>Reset layout</button>
        <hr className="menu-sep" />
        <ThemeItems />
        <hr className="menu-sep" />
        <CacheItems />
        <hr className="menu-sep" />
        <UpdateItems />
      </div>
    </>
  );
}

/** This copy's version, and a check for a newer one (or the newer one, once found). */
function UpdateItems() {
  const { version, update, checking } = useUpdates();
  return (
    <>
      <div className="menu-label">Index {version}</div>
      {update ? (
        <button className="menu-item" onClick={() => useApp.getState().setDialog("update")}>Update to {update.version}…</button>
      ) : (
        <button className="menu-item" disabled={checking} onClick={() => checkForUpdate(false)}>{checking ? "Looking for updates…" : "Check for updates"}</button>
      )}
      <button className="menu-item" onClick={() => useApp.getState().setDialog("diagnostics")}>Diagnostics…</button>
    </>
  );
}

/** How much room the previews Index keeps may take. */
function CacheItems() {
  const gb = useApp((s) => s.previewCache);
  return (
    <>
      <div className="menu-label" title="Previews Index keeps, so photos show at once; past this, those you looked at longest ago are deleted">Preview cache</div>
      {[2, 5, 10, 20].map((n) => (
        <TickItem key={n} radio checked={gb === n} onClick={() => useApp.getState().setPreviewCache(n)}>{n} GB</TickItem>
      ))}
    </>
  );
}

const THEMES: [Theme, string][] = [["dark", "Dark"], ["neutral", "Neutral grey"], ["light", "Light"]];

/** The layout menu's theme choices: Dark, Neutral or Light, and the accent grey instead of lime. */
function ThemeItems() {
  const theme = useApp((s) => s.theme);
  const grey = useApp((s) => s.greyAccent);
  const { setTheme, setGreyAccent } = useApp.getState();
  return (
    <>
      <div className="menu-label">Theme</div>
      {THEMES.map(([id, label]) => (
        <TickItem key={id} radio checked={theme === id} onClick={() => setTheme(id)}>{label}</TickItem>
      ))}
      <TickItem checked={grey} onClick={() => setGreyAccent(!grey)}>Grey accent</TickItem>
    </>
  );
}
