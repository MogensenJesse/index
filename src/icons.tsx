// Every icon the app shows: Segoe Fluent Icons glyphs, built into Windows 11 (Segoe MDL2 Assets on Windows 10).
import { PLACE, placeKind } from "./places";
import { useApp } from "./store";

export const GLYPH = {
  back: "",
  forward: "",
  more: "",
  close: "",
  chevronRight: "",
  chevronDown: "",
  folder: "",
  file: "",
  cloud: "",
  cloudDownload: "",
  warning: "",
  convert: "",
  sync: "",
  check: "",
  minimize: "\uE921",
  maximize: "\uE922",
  restore: "\uE923",
  pin: "\uE718",
  star: "\uE734",
  search: "\uE721",
  add: "\uE710",
  remove: "\uE738",
  camera: "\uE722",
};

export function Icon({ glyph, spin, pulse, className = "" }: { glyph: string; spin?: boolean; pulse?: boolean; className?: string }) {
  const cls = ["icon", spin && "spin", pulse && "pulse", className].filter(Boolean).join(" ");
  return (
    <span className={cls} aria-hidden>
      {glyph}
    </span>
  );
}

/** A drive's or known folder's icon in its colour; a plain folder gets the folder glyph, dimmed. */
export function PlaceIcon({ path }: { path: string }) {
  const kind = placeKind(path, useApp((s) => s.places));
  return (
    <span className="icon place" aria-hidden style={{ color: kind ? PLACE[kind].color : "var(--text-3)" }}>
      {kind ? PLACE[kind].glyph : GLYPH.folder}
    </span>
  );
}
