// A photo's preview as the grid, Preview panel and loupe show it, with its label dot and stars.
import { useEffect, useRef, useState } from "react";
import { previewUrl, type FileEntry, type Size } from "../api";
import { LABEL_COLORS } from "../arrange";
import { typeOf } from "../format";
import { GLYPH, Icon } from "../icons";
import { useApp } from "../store";

export const LabelDot = ({ label }: { label: string | null }) =>
  label ? <span className="dot" style={{ background: LABEL_COLORS[label] ?? "var(--text-3)" }} title={label} /> : null;

export const Stars = ({ rating }: { rating: number }) =>
  rating === -1 ? <span className="pill danger">Rejected</span> : rating ? <span className="stars">{"★".repeat(rating)}</span> : null;

const [SMALL, LARGE]: Size[][] = [["thumb", "medium"], ["medium", "thumb"]];
/** The preview sizes to show a photo `px` wide with: the 512 px thumbnail would look soft on a larger tile. */
export const sizesFor = (px: number) => (px * devicePixelRatio > 512 ? LARGE : SMALL);

const Note = ({ glyph, text, title, busy }: { glyph: string; text: string; title: string; busy?: boolean }) => (
  <span className={`none${busy ? " busy" : ""}`} title={title}>
    <Icon glyph={glyph} pulse={busy} /> {text}
  </span>
);

const still = () => matchMedia("(prefers-reduced-motion: reduce)").matches;

/** A first picture that isn't loaded yet fades in once it is, instead of popping in. Loaded ones just show. */
function appear(img: HTMLImageElement | null) {
  if (!img || img.complete || still()) return;
  img.style.opacity = "0";
  const show = () => (img.style.opacity = "");
  img.addEventListener("load", () => img.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 120, easing: "ease-out" }), { once: true });
  img.addEventListener("load", show, { once: true });
  img.addEventListener("error", show, { once: true });
}

/**
 * An image that, when its src changes (an edit re-rendered, a sharper size), keeps the old picture until the new one
 * is decoded, then fades the new one in over it. With a `placeholder` (a thumbnail already loaded), that shows first.
 * The picture shown meanwhile stands in at the size the photo's own pixels (`px`, when known) fit the box at, so a
 * thumbnail smaller than the box doesn't grow when the sharp one takes over.
 */
function Fade({ src, placeholder, className, alt, px }: { src: string; placeholder?: string; className: string; alt: string; px?: [number, number] }) {
  const [shown, setShown] = useState(placeholder ?? src);
  const size = px && ({ "--w": `${px[0] / devicePixelRatio}px`, "--h": `${px[1] / devicePixelRatio}px` } as React.CSSProperties);
  // Keyed by URL, so the arriving image stays the same element once it becomes the shown one.
  return (shown === src ? [src] : [shown, src]).map((s) => (
    <img
      key={s}
      ref={s === shown ? appear : undefined}
      src={s}
      style={s === shown && shown !== src ? size || undefined : undefined}
      className={s !== shown ? `${className} arriving` : shown !== src ? `${className} stand-in` : className}
      alt={s === src ? alt : ""}
      draggable={false}
      decoding="async"
      onLoad={s === shown ? undefined : (e) => {
        const img = e.currentTarget;
        // An animation rather than a CSS transition: a cached image can load within one frame, and a transition
        // then never starts, so its end (the swap) never comes.
        const ms = still() ? 0 : 150;
        img.decode().catch(() => {}).then(() =>
          img.animate([{ opacity: 0 }, { opacity: 1 }], { duration: ms, easing: "ease-out", fill: "forwards" })
            .finished.then(() => setShown(s), () => {}), // rejected: the image was replaced or removed first
        );
      }}
    />
  ));
}

/** A preview turned upright, or a note when there is none (yet). `sizes` in order of preference; a bigger size shows
 * the thumbnail (likely loaded for the grid already) until it arrives. */
export function Photo({ file, sizes }: { file: FileEntry; sizes: Size[] }) {
  const fetch = useApp((s) => s.fetching[file.path]);
  const src = sizes.map((s) => previewUrl(file, s)).find(Boolean);
  const thumb = sizes.includes("thumb") ? previewUrl(file, "thumb") : undefined;
  // A video's size may be its turned one; its pictures are never swapped for sharper ones anyway.
  const px: [number, number] | undefined = file.width && file.height && !file.video ? [file.width, file.height] : undefined;
  if (src) return <Fade src={src} placeholder={thumb} className={`o${file.rotation}`} alt={file.name} px={px} />;
  if (!file.media)
    return (
      <span className="type" title={file.name}>
        <Icon glyph={GLYPH.file} />
        {typeOf(file.name)}
      </span>
    );
  if (file.pending) return <span className="reading" title="Reading this photo" />;
  // "done" but still listed online-only: the reload that shows the downloaded file hasn't arrived yet.
  if (fetch === "downloading" || (fetch === "done" && file.online))
    return <Note glyph={GLYPH.cloudDownload} text="Downloading…" title="Downloading from your cloud or NAS" busy />;
  if (fetch === "queued") return <Note glyph={GLYPH.cloud} text="Waiting to download" title="Downloads three photos at a time, in grid order" />;
  if (fetch === "failed")
    return <Note glyph={GLYPH.warning} text="Download failed" title="Your sync app (QSync, OneDrive...) couldn't fetch it. Is it running and connected? Click the folder again to retry." />;
  if (file.online) return <Note glyph={GLYPH.cloud} text="Online-only" title="Not on this PC yet. It downloads when you select it, or by itself with Downloads: all." />;
  return <span className="none">No preview</span>;
}

/** Loads these photos' `size` pictures ahead (the backend makes and caches them), so the arrow keys find them ready. */
export function usePrefetch(files: (FileEntry | undefined)[], size: Size) {
  const ahead = useRef<HTMLImageElement[]>([]); // held until the next ones, so the loads aren't dropped
  const urls = files.map((f) => f && previewUrl(f, size)).filter(Boolean).join("\n");
  useEffect(() => {
    ahead.current = urls ? urls.split("\n").map((u) => Object.assign(new Image(), { decoding: "async", src: u })) : [];
  }, [urls]);
}
