// Every icon the app shows: Segoe Fluent Icons glyphs, built into Windows 11 (Segoe MDL2 Assets on Windows 10).
import { placeKind, type PlaceKind } from "./places";
import { useApp } from "./store";

export const GLYPH = {
  back: "\uE72B",
  forward: "\uE72A",
  more: "\uE712",
  close: "\uE8BB",
  chevronRight: "\uE76C",
  chevronDown: "\uE70D",
  folder: "\uE8B7",
  file: "\uE8A5",
  cloud: "\uE753",
  cloudDownload: "\uEBD3",
  warning: "\uE7BA",
  convert: "\uE8AB",
  sync: "\uE895",
  refresh: "\uE72C",
  stack: "\uE8C8",
  check: "\uE73E",
  minimize: "\uE921",
  maximize: "\uE922",
  restore: "\uE923",
  pin: "\uE718",
  star: "\uE734",
  search: "\uE721",
  add: "\uE710",
  remove: "\uE738",
  delete: "\uE74D",
  camera: "\uE722",
  history: "\uE81C",
  drive: "\uEDA2",
  usb: "\uE88E",
  disc: "\uE958",
  network: "\uE8CE",
  home: "\uE80F",
  desktop: "\uE7F4",
  downloads: "\uE896",
  pictures: "\uE8B9",
  music: "\uE8D6",
  videos: "\uE714",
  play: "\uE768",
  pause: "\uE769",
  volume: "\uE767",
  muted: "\uE74F",
};

/** Each kind of drive or known folder's glyph and colour token (tokens.css, Places). */
const PLACE: Record<PlaceKind, { glyph: string; color: string }> = {
  fixed: { glyph: GLYPH.drive, color: "var(--place-drive)" },
  removable: { glyph: GLYPH.usb, color: "var(--place-removable)" },
  cd: { glyph: GLYPH.disc, color: "var(--place-removable)" },
  network: { glyph: GLYPH.network, color: "var(--place-network)" },
  home: { glyph: GLYPH.home, color: "var(--place-home)" },
  desktop: { glyph: GLYPH.desktop, color: "var(--place-desktop)" },
  documents: { glyph: GLYPH.file, color: "var(--place-documents)" },
  downloads: { glyph: GLYPH.downloads, color: "var(--place-downloads)" },
  pictures: { glyph: GLYPH.pictures, color: "var(--place-pictures)" },
  music: { glyph: GLYPH.music, color: "var(--place-music)" },
  videos: { glyph: GLYPH.videos, color: "var(--place-videos)" },
  cloud: { glyph: GLYPH.cloud, color: "var(--place-cloud)" },
};

export function Icon({ glyph, spin, pulse, className = "" }: { glyph: string; spin?: boolean; pulse?: boolean; className?: string }) {
  const cls = ["icon", spin && "spin", pulse && "pulse", className].filter(Boolean).join(" ");
  return (
    <span className={cls} aria-hidden>
      {glyph}
    </span>
  );
}

/** A drive's or known folder's icon in its colour; a plain folder gets the folder glyph in its class's colour. `place`
 * sizes it for a row (tree, Favorites), `folder-icon` for a grid tile. */
export function PlaceIcon({ path, className = "place" }: { path: string; className?: string }) {
  const kind = placeKind(path, useApp((s) => s.places));
  return (
    <span className={`icon ${className}`} aria-hidden style={kind ? { color: PLACE[kind].color } : undefined}>
      {kind ? PLACE[kind].glyph : GLYPH.folder}
    </span>
  );
}
