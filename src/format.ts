// Text the UI shows: counts, sizes, file names, paths and dates. Pure functions, tested in format.test.ts.

/** "1 photo", "3 photos"; `many` for words whose plural isn't word + "s". */
export const plural = (n: number, word: string, many = `${word}s`) => `${n} ${n === 1 ? word : many}`;

/** 1024-based like Explorer: 51.4 MB. */
export function formatBytes(n: number) {
  const units = ["B", "KB", "MB", "GB", "TB"];
  const i = n > 0 ? Math.min(units.length - 1, Math.floor(Math.log(n) / Math.log(1024))) : 0;
  return `${(n / 1024 ** i).toFixed(i ? 1 : 0)} ${units[i]}`;
}

/** A video's length as players show it, whole seconds cut off: "0:07", "12:30", "1:02:03". */
export function clock(seconds: number) {
  const s = Math.floor(seconds);
  const [h, m] = [Math.floor(s / 3600), Math.floor(s / 60) % 60];
  return h ? `${h}:${pad(m)}:${pad(s % 60)}` : `${m}:${pad(s % 60)}`;
}

/** 7 → "07"; 7, 4 → "0007". */
export const pad = (n: number, digits = 2) => String(n).padStart(digits, "0");

/** "14:05" today, else "12 Dec 14:05". */
export function when(ms: number) {
  const d = new Date(ms);
  const time = `${pad(d.getHours())}:${pad(d.getMinutes())}`;
  if (d.toDateString() === new Date().toDateString()) return time;
  return `${d.getDate()} ${d.toLocaleString("en", { month: "short" })} ${time}`;
}

/** "C:\Photos\a.NEF" → "a.NEF". */
export const basename = (path: string) => path.slice(path.lastIndexOf("\\") + 1);

/** Where `path` is after `pairs` ([from, to]) moved: itself, or along with a folder it's in. `stems`: the pairs are
 * without extension and stand for every file of that name. */
export function movedPath(path: string, pairs: [string, string][], stems = false) {
  const lower = path.toLowerCase();
  for (const [from, to] of pairs) {
    const rest = path.slice(from.length);
    if (lower.startsWith(from.toLowerCase()) && (stems ? /^\.[^.\\]*$/ : /^(\\|$)/).test(rest)) return to + rest;
  }
  return path;
}

/** "C:\Photos\a.NEF" → "C:\Photos". */
export const dirname = (path: string) => path.slice(0, path.lastIndexOf("\\"));

/** "a.b.NEF" → "a.b". */
export const withoutExt = (name: string) => name.replace(/\.[^.]*$/, "");

/** "20260420_0139.NEF" → "20260420_0139": stacks and renames work on lower-case stems, so RAW+JPEG pairs stay together. */
export const stemOf = (name: string) => withoutExt(name).toLowerCase();

/** "a.jpg" → "JPG"; "FILE" for a name without an extension. */
export const typeOf = (name: string) => (name.includes(".") ? name.slice(name.lastIndexOf(".") + 1).toUpperCase() : "FILE");

/** EXIF's "YYYY-MM-DD HH:MM:SS" (camera's local time) as a Date. */
export const exifDate = (text: string) => new Date(text.replace(" ", "T"));

/** C:\Users\me → [C:\, C:\Users, C:\Users\me] with display names; a network path starts at \\server\share. */
export function crumbs(path: string) {
  const parts = path.split("\\").filter(Boolean);
  const unc = path.startsWith("\\\\");
  const root = unc ? `\\\\${parts.slice(0, 2).join("\\")}` : `${parts[0]}\\`;
  const rest = unc ? parts.slice(2) : parts.slice(1);
  return [
    ...(parts.length ? [{ name: unc ? root : parts[0], path: root }] : []),
    ...rest.map((name, i) => ({ name, path: [root.replace(/\\$/, ""), ...rest.slice(0, i + 1)].join("\\") })),
  ];
}

/** `"C:/Photos/"` → `C:\Photos`: Explorer's "Copy as path" quotes, forward slashes, a bare drive letter. */
export function cleanPath(raw: string) {
  let p = raw.trim().replace(/^"(.*)"$/, "$1").replace(/\//g, "\\");
  if (/^[a-z]:$/i.test(p)) p += "\\";
  return p.length > 3 ? p.replace(/\\+$/, "") : p;
}
