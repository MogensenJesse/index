// The Export panel's size field, Figma-style: "1x" is the full size, "0.5x" a scale, "1600w" a width, "1200h" a
// height, "2048px" (or "2048") the long edge. The backend never makes a photo larger than its source.

export type ExportSize = { kind: "full" } | { kind: "scale" | "width" | "height" | "edge"; value: number };

/** The size the text asks for; null when it can't be read. */
export function parseSize(text: string): ExportSize | null {
  const m = /^\s*(\d+(?:[.,]\d+)?)\s*(x|w|h|px)?\s*$/i.exec(text);
  if (!m) return null;
  const n = Number(m[1].replace(",", "."));
  const unit = (m[2] ?? "px").toLowerCase();
  if (unit === "x") return n === 1 ? { kind: "full" } : n > 0 ? { kind: "scale", value: n } : null;
  if (!Number.isInteger(n) || n < 1) return null;
  return { kind: unit === "w" ? "width" : unit === "h" ? "height" : "edge", value: n };
}

/** The size menu's choices. */
export const SIZE_PRESETS = ["1x", "0.5x", "0.25x", "4096px", "2048px", "1080px"];
