// Basic metadata the photo itself records (EXIF, XMP) for the selected photo, or a summary of several.
import type { ReactNode } from "react";
import type { FileEntry } from "../api";
import { LabelDot, Stars } from "../bits";
import { displaySize, useChosen } from "../store";

const fileSize = (bytes: number) => (bytes >= 1e9 ? `${(bytes / 1e9).toFixed(2)} GB` : `${(bytes / 1e6).toFixed(1)} MB`);

function date(text: string) {
  const d = new Date(text.replace(" ", "T"));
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
    ["File size", fileSize(f.bytes)],
    ["Label", f.label ? <><LabelDot label={f.label} />{f.label}</> : null],
    ["Rating", f.rating ? <Stars rating={f.rating} /> : null],
    ["Modified", new Date(f.modified * 1000).toLocaleString()],
  ];
}

export default function Metadata() {
  const chosen = useChosen();
  if (!chosen.length) return <div className="panel empty">Select a photo</div>;
  const list: [string, ReactNode][] =
    chosen.length === 1
      ? rows(chosen[0])
      : [
          ["Selected", `${chosen.length} photos`],
          ["Total size", fileSize(chosen.reduce((sum, f) => sum + f.bytes, 0))],
        ];
  return (
    <div className="panel">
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
