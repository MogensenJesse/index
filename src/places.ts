// Which drive or known folder a path is, for the coloured icons in the folder tree and Favorites. A plain folder is none.
import type { DriveKind, KnownKind, Places } from "./api";

export type PlaceKind = DriveKind | KnownKind | "cloud";

/** Each kind's Segoe Fluent glyph and colour token (tokens.css, Places). */
export const PLACE: Record<PlaceKind, { glyph: string; color: string }> = {
  fixed: { glyph: "", color: "var(--place-drive)" },
  removable: { glyph: "", color: "var(--place-removable)" },
  cd: { glyph: "", color: "var(--place-removable)" },
  network: { glyph: "", color: "var(--place-network)" },
  home: { glyph: "", color: "var(--place-home)" },
  desktop: { glyph: "", color: "var(--place-desktop)" },
  documents: { glyph: "", color: "var(--place-documents)" },
  downloads: { glyph: "", color: "var(--place-downloads)" },
  pictures: { glyph: "", color: "var(--place-pictures)" },
  music: { glyph: "", color: "var(--place-music)" },
  videos: { glyph: "", color: "var(--place-videos)" },
  cloud: { glyph: "", color: "var(--place-cloud)" },
};

/** Sync clients' folders in the home folder. */
const CLOUD = /^(QSync|OneDrive( - .+)?|Dropbox|Google Drive|iCloud ?Drive|Box)$/i;
const key = (p: string) => p.replace(/[\\/]+$/, "").toLowerCase();

export function placeKind(path: string, places: Places | null): PlaceKind | null {
  if (!places) return null;
  const p = key(path);
  const drive = places.drives.find((d) => key(d.path) === p);
  if (drive) return drive.kind;
  const known = places.known.find(([k]) => key(k) === p);
  if (known) return known[1];
  const home = places.known.find(([, kind]) => kind === "home");
  const cut = p.lastIndexOf("\\");
  return home && p.slice(0, cut) === key(home[0]) && CLOUD.test(path.replace(/[\\/]+$/, "").slice(cut + 1)) ? "cloud" : null;
}
