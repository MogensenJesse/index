// The Content panel's footer: "45 items, 3 hidden, 2 selected – 51.4 MB" as in Bridge, and the tile size slider.
import type { CSSProperties } from "react";
import { formatBytes, plural } from "../format";
import { useApp, useArranged, useChosen } from "../store";
import { TILE_MAX, TILE_MIN } from "./grid";

export function StatusBar() {
  const folder = useApp((s) => s.folder);
  const folders = useApp((s) => s.folders.length);
  const folderPicks = useApp((s) => s.folders.filter((f) => s.selected.has(f.path)).length);
  const total = useApp((s) => s.files.length);
  const thumbSize = useApp((s) => s.thumbSize);
  // Photos tucked in a collapsed stack still count as items; "hidden" means hidden by the filters.
  const { ordered } = useArranged();
  const chosen = useChosen();
  const hidden = total - ordered.length;
  const picked = folderPicks + chosen.length;
  return (
    <footer className="statusbar">
      <span>
        {folder && plural(folders + ordered.length, "item")}
        {hidden > 0 && <>, {hidden} hidden (<button className="btn link" title="Show the photos the filters hide" onClick={() => useApp.getState().clearFilters()}>Clear filters</button>)</>}
        {picked > 0 && `, ${picked} selected`}
        {chosen.length > 0 && ` – ${formatBytes(chosen.reduce((n, f) => n + f.bytes, 0))}`}
      </span>
      <input className="slider" type="range" min={TILE_MIN} max={TILE_MAX} step={8} value={thumbSize} aria-label="Thumbnail size"
        style={{ "--fill": `${((thumbSize - TILE_MIN) / (TILE_MAX - TILE_MIN)) * 100}%` } as CSSProperties}
        onChange={(e) => useApp.getState().setThumbSize(Number(e.target.value))} />
    </footer>
  );
}
