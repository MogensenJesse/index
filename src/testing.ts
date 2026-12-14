// Test helpers only (imported by *.test.ts files, never by the app).
import type { FileEntry } from "./api";

/** A plain local photo named `name`, with `extra` overriding any field. */
export function file(name: string, extra: Partial<FileEntry> = {}): FileEntry {
  return {
    name,
    path: `C:\\test\\${name}`,
    bytes: 1000,
    modified: 1_700_000_000,
    raw: /\.nef$/i.test(name),
    video: /\.(mp4|mov)$/i.test(name) || undefined,
    dng: /\.dng$/i.test(name) || undefined,
    media: true,
    online: false,
    pending: false,
    preview: { date: 1, full: true },
    rating: 0,
    label: null,
    rotation: 1,
    width: 6000,
    height: 4000,
    created: null,
    camera: null,
    lens: null,
    shutter: null,
    aperture: null,
    compensation: null,
    iso: null,
    focalLength: null,
    ...extra,
  };
}
