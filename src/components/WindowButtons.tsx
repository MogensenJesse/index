// Minimize, maximize and close, drawn by the app: Windows draws no frame (decorations off).
import { useEffect, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { GLYPH, Icon } from "../icons";

/** Minimize, maximize or restore, close: Windows' own caption buttons, drawn by the app. */
export function WindowButtons() {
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
