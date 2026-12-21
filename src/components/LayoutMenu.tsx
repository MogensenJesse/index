// The title bar's ⋯ menu: which panels show (Settings among them), Reset layout, updates and Diagnostics.
import { useReducer } from "react";
import { GLYPH, Icon } from "../icons";
import { PANEL_LIST, isOpen, resetLayout, togglePanel } from "../layout";
import { useApp } from "../store";
import { checkForUpdate, useUpdates } from "../updates";
import { TickItem } from "./Menu";

export function LayoutMenu() {
  // Bumped when the menu opens: panel checkmarks live outside React.
  const [, rerender] = useReducer((n: number) => n + 1, 0);
  return (
    <>
      <button className="btn ghost icon" title="Panels, layout and settings" popoverTarget="layout-menu" onClick={rerender}><Icon glyph={GLYPH.more} /></button>
      <div id="layout-menu" popover="auto" className="menu" role="menu">
        {PANEL_LIST.map((p) => (
          <TickItem key={p.id} checked={isOpen(p.id)} onClick={() => (togglePanel(p.id), rerender())}>{p.title}</TickItem>
        ))}
        <hr className="menu-sep" />
        <button className="menu-item" onClick={() => (resetLayout(), rerender())}>Reset layout</button>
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
