// The grid's tiles: a subfolder, or a photo with its stack badge, place in an open stack, and outdated marker.
import { memo } from "react";
import type { FileEntry, Folder } from "../api";
import { LabelDot, Photo, Stars } from "../components/Photo";
import { GLYPH, Icon } from "../icons";
import { useApp } from "../store";

/** Grid geometry in px: padding around the grid, the gap between tiles, and tile height minus tile width (6 px top
 * padding + 24 px caption - 2 × 6 px side padding; see .tile and .caption in styles.css). */
export const PAD = 12;
export const GAP = 8;
export const EXTRA = 18;

const STACK_ICON = "⧉"; // two joined squares

export const FolderTile = memo(function FolderTile({ folder, index, selected, lead }: { folder: Folder; index: number; selected: boolean; lead: boolean }) {
  return (
    <div className={`tile${selected ? " selected" : ""}${lead ? " lead" : ""}`} data-index={index} title={`${folder.name} (double-click to open)`}>
      <div className="fit frame">
        <Icon glyph={GLYPH.folder} className="folder-icon" />
      </div>
      <div className="caption">
        <span className="name">{folder.name}</span>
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
}

export const Tile = memo(function Tile({ file, index, selected, lead, big, stackKey, stackSize, stackPos, stackOpen, outdated }: TileProps) {
  const stacked = stackSize > 0 ? (stackOpen ? " stacked" : " stack") : "";
  return (
    <div className={`tile${selected ? " selected" : ""}${lead ? " lead" : ""}${stacked}`} data-index={index} title={file.name}>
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
        {outdated && (
          <span className="pill solid warn outdated" title="Pasted settings don't show yet: open it in Camera Raw, change anything and click Done to update the preview">
            {"↻"}
          </span>
        )}
      </div>
      <div className="caption">
        <LabelDot label={file.label} />
        <span className="name">{file.name}</span>
        <Stars rating={file.rating} />
      </div>
    </div>
  );
});
