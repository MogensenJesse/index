// Which drive or known folder a path is, for the coloured icons (PlaceIcon) in the folder tree, Favorites and the grid.
// A plain folder is none.
import type { DriveKind, KnownKind, Places } from "./api";

export type PlaceKind = DriveKind | KnownKind | "cloud";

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
