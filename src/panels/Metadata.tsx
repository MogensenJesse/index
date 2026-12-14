// Basic metadata the photo itself records (EXIF, XMP) for the selected photo, or a summary of several.
import type { ReactNode } from "react";
import type { FileEntry } from "../api";
import { displaySize } from "../arrange";
import { LabelDot, Stars } from "../components/Photo";
import { clock, exifDate, formatBytes, plural } from "../format";
import { useChosen } from "../store";

function date(text: string) {
  const d = exifDate(text);
  return isNaN(d.getTime()) ? text : d.toLocaleString();
}

/** 0.004 → "1/250 s", 2.5 → "2.5 s", as cameras show it. */
const seconds = (s: number) => (s >= 0.3 ? `${+s.toFixed(1)} s` : `1/${Math.round(1 / s)} s`);
const round = (n: number) => +n.toFixed(1);

/** "1/250 s at f/2.8", whichever halves the photo records. */
function exposure(f: FileEntry) {
  const parts = [f.shutter ? seconds(f.shutter) : null, f.aperture ? `f/${round(f.aperture)}` : null].filter(Boolean);
  return parts.length ? parts.join(" at ") : null;
}

function rows(f: FileEntry): [string, ReactNode][] {
  const size = displaySize(f);
  const comp = f.compensation ? `${f.compensation > 0 ? "+" : ""}${+f.compensation.toFixed(2)} EV` : null;
  return [
    ["Name", f.name],
    ["Taken", f.created ? date(f.created) : null],
    ["Camera", f.camera],
    ["Lens", f.lens],
    ["Exposure", exposure(f)],
    ["Compensation", comp],
    ["ISO", f.iso ? String(f.iso) : null],
    ["Focal length", f.focalLength ? `${round(f.focalLength)} mm` : null],
    ["Dimensions", size ? `${size[0]} × ${size[1]}` : null],
    ["Duration", f.duration !== undefined ? clock(f.duration) : null],
    ["Frame rate", f.fps ? `${+f.fps.toFixed(2)} fps` : null],
    ["File size", formatBytes(f.bytes)],
    ["Label", f.label ? <><LabelDot label={f.label} />{f.label}</> : null],
    ["Rating", f.rating ? <Stars rating={f.rating} /> : null],
    ["Modified", new Date(f.modified * 1000).toLocaleString()],
  ];
}

export default function Metadata() {
  const chosen = useChosen();
  if (!chosen.length) return <div className="panel empty-state">Select a photo</div>;
  const list: [string, ReactNode][] =
    chosen.length === 1
      ? rows(chosen[0])
      : [
          ["Selected", plural(chosen.length, "photo")],
          ["Total size", formatBytes(chosen.reduce((sum, f) => sum + f.bytes, 0))],
        ];
  return (
    <div className="panel" data-scrollbar>
      <dl className="meta">
        {list
          .filter(([, value]) => value != null && value !== "")
          .map(([key, value]) => (
            <div key={key} className="meta-row">
              <dt>{key}</dt>
              <dd>{value}</dd>
            </div>
          ))}
      </dl>
    </div>
  );
}
