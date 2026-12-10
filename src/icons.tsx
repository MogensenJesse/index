// Every icon the app shows: Segoe Fluent Icons glyphs, built into Windows 11 (Segoe MDL2 Assets on Windows 10).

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
};

export function Icon({ glyph, spin, pulse, className = "" }: { glyph: string; spin?: boolean; pulse?: boolean; className?: string }) {
  const cls = ["icon", spin && "spin", pulse && "pulse", className].filter(Boolean).join(" ");
  return (
    <span className={cls} aria-hidden>
      {glyph}
    </span>
  );
}
