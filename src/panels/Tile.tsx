// The grid's tiles: a subfolder, or a photo with its stack badge, place in an open stack, and outdated marker. Both
// can be dragged onto a folder, and their name edited in place (F2).
import { memo, useRef } from "react";
import { renameTo } from "../actions";
import { matches } from "../arrange";
import type { FileEntry, Folder } from "../api";
import { LabelDot, Photo, Stars } from "../components/Photo";
import { clock } from "../format";
import { GLYPH } from "../icons";
import { PLACE, placeKind } from "../places";
import { useApp } from "../store";

/** Grid geometry in px: padding around the grid, the gap between tiles, and tile height minus tile width (6 px top
 * padding + 24 px caption - 2 × 6 px side padding; see .tile and .caption in styles.css). */
export const PAD = 12;
export const GAP = 8;
export const EXTRA = 18;

const STACK_ICON = "⧉"; // two joined squares

/** The tile's name with the searched text marked. */
function Name({ name, query }: { name: string; query: string }) {
  const i = query ? name.toLowerCase().indexOf(query.toLowerCase()) : -1;
  if (i < 0) return <span className="name">{name}</span>;
  return (
    <span className="name">
      {name.slice(0, i)}
      <mark>{name.slice(i, i + query.length)}</mark>
      {name.slice(i + query.length)}
    </span>
  );
}

/** The name being edited (F2, New folder): Enter or clicking away renames, Esc keeps the old name. A photo keeps its
 * extension, shown after the field. */
function RenameField({ path, name, folder }: { path: string; name: string; folder: boolean }) {
  const dot = folder ? -1 : name.lastIndexOf(".");
  const [stem, ext] = dot > 0 ? [name.slice(0, dot), name.slice(dot)] : [name, ""];
  const done = useRef(false);
  const finish = (value: string | null) => {
    if (done.current) return;
    done.current = true;
    if (value === null || value.trim() === stem) useApp.getState().setRenaming(null);
    else renameTo(path, value);
  };
  const stop = (e: React.SyntheticEvent) => e.stopPropagation(); // the grid's keys, clicks and drags stay out of it
  return (
    <span className="rename">
      <input className="field" defaultValue={stem} aria-label="New name" autoFocus spellCheck={false}
        onFocus={(e) => e.currentTarget.select()} onBlur={(e) => finish(e.currentTarget.value)}
        onKeyDown={(e) => (stop(e), e.key === "Enter" ? finish(e.currentTarget.value) : e.key === "Escape" && finish(null))}
        onClick={stop} onDoubleClick={stop} onPointerDown={stop} onContextMenu={stop} />
      {ext && <span className="ext">{ext}</span>}
    </span>
  );
}

/** "miss" fades a tile whose name doesn't hold the search. */
const missed = (name: string, query: string) => (query && !matches(name, query) ? " miss" : "");

export const FolderTile = memo(function FolderTile({ folder, index, selected, lead, query, renaming }: { folder: Folder; index: number; selected: boolean; lead: boolean; query: string; renaming: boolean }) {
  const kind = placeKind(folder.path, useApp((s) => s.places)); // Desktop, Pictures, QSync, ... get the tree's coloured icon
  return (
    <div className={`tile${selected ? " selected" : ""}${lead ? " lead" : ""}${missed(folder.name, query)}`} data-index={index} title={`${folder.name} (double-click to open)`} draggable={!renaming}>
      <div className="fit frame">
        <span className="icon folder-icon" aria-hidden style={kind ? { color: PLACE[kind].color } : undefined}>
          {kind ? PLACE[kind].glyph : GLYPH.folder}
        </span>
      </div>
      <div className="caption">
        {renaming ? <RenameField path={folder.path} name={folder.name} folder /> : <Name name={folder.name} query={query} />}
      </div>
    </div>
  );
});

interface TileProps {
  file: FileEntry;
  index: number;
  selected: boolean;
  lead: boolean;
  /** The tile is large enough on screen that the thumbnail would look soft. */
  big: boolean;
  /** Set on a stack's top photo, which carries the count badge. */
  stackKey?: string;
  /** Photos in this photo's stack (0: not stacked), its place in it (1-based), and whether the stack is expanded. */
  stackSize: number;
  stackPos: number;
  stackOpen: boolean;
  /** Settings were pasted after the preview was rendered. */
  outdated: boolean;
  /** The search box's text, trimmed. */
  query: string;
  /** Its name is being edited. */
  renaming: boolean;
}

export const Tile = memo(function Tile({ file, index, selected, lead, big, stackKey, stackSize, stackPos, stackOpen, outdated, query, renaming }: TileProps) {
  const stacked = stackSize > 0 ? (stackOpen ? " stacked" : " stack") : "";
  return (
    <div className={`tile${selected ? " selected" : ""}${lead ? " lead" : ""}${stacked}${missed(file.name, query)}`} data-index={index} title={file.name} draggable={!renaming}>
      <div className="fit frame">
        <Photo file={file} sizes={big ? ["medium", "thumb"] : ["thumb", "medium"]} />
        {stackKey ? (
          <button
            className="pill solid accent badge"
            title={stackOpen ? "Collapse stack" : `Stack of ${stackSize}: expand`}
            onClick={(e) => (e.stopPropagation(), useApp.getState().toggleStack(stackKey))}
            onDoubleClick={(e) => e.stopPropagation()}
          >
            {STACK_ICON} {stackOpen ? `1/${stackSize}` : stackSize}
          </button>
        ) : (
          stackOpen && <span className="pill solid stack chip" title={`Photo ${stackPos} of a stack of ${stackSize}`}>{stackPos}/{stackSize}</span>
        )}
        {file.duration !== undefined && <span className="pill solid length" title="Video">{clock(file.duration)}</span>}
        {outdated && (
          <span className="pill solid warn outdated" title="Pasted settings don't show yet: open it in Camera Raw, change anything and click Done to update the preview">
            {"↻"}
          </span>
        )}
      </div>
      <div className="caption">
        <LabelDot label={file.label} />
        {renaming ? <RenameField path={file.path} name={file.name} folder={false} /> : <Name name={file.name} query={query} />}
        <Stars rating={file.rating} />
      </div>
    </div>
  );
});
