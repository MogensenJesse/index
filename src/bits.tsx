// Small pieces shared by the grid, filters and metadata.
import { useState } from "react";
import { previewUrl, type FileEntry, type Size } from "./api";
import { useApp } from "./store";

/** Bridge's default label colours. */
export const LABEL_COLORS: Record<string, string> = {
  Select: "#e5484d",
  Second: "#f5c33b",
  Approved: "#46a758",
  Review: "#3e8ce6",
  "To Do": "#8e4ec6",
};

export const LabelDot = ({ label }: { label?: string | null }) =>
  label ? <span className="dot" style={{ background: LABEL_COLORS[label] ?? "#888" }} title={label} /> : null;

export const Stars = ({ rating }: { rating?: number }) =>
  rating === -1 ? <span className="rejected">Rejected</span> : rating ? <span className="stars">{"★".repeat(rating)}</span> : null;

// Segoe Fluent Icons: cloud, cloud download, warning.
const CLOUD = { idle: "", down: "", failed: "" };

const Note = ({ glyph, text, title, busy }: { glyph: string; text: string; title: string; busy?: boolean }) => (
  <span className={`none${busy ? " busy" : ""}`} title={title}>
    <span className={`icon${busy ? " pulse" : ""}`} aria-hidden>
      {glyph}
    </span>{" "}
    {text}
  </span>
);

/**
 * An image that, when its src changes (an edit re-rendered, a sharper size), keeps the old picture until the new one
 * is decoded, then fades the new one in over it.
 */
function Fade({ src, className, alt }: { src: string; className: string; alt: string }) {
  const [shown, setShown] = useState(src);
  // Keyed by URL, so the arriving image stays the same element once it becomes the shown one.
  return (shown === src ? [src] : [shown, src]).map((s) => (
    <img
      key={s}
      src={s}
      className={s === shown ? className : `${className} arriving`}
      alt={s === src ? alt : ""}
      draggable={false}
      decoding="async"
      onLoad={s === shown ? undefined : (e) => {
        const img = e.currentTarget;
        // An animation rather than a CSS transition: a cached image can load within one frame, and a transition
        // then never starts, so its end (the swap) never comes.
        const ms = matchMedia("(prefers-reduced-motion: reduce)").matches ? 0 : 400;
        img.decode().catch(() => {}).then(() =>
          img.animate([{ opacity: 0 }, { opacity: 1 }], { duration: ms, easing: "ease-out", fill: "forwards" })
            .finished.then(() => setShown(s), () => {}), // rejected: the image was replaced or removed first
        );
      }}
    />
  ));
}

/** A preview turned upright, or a note when there is none (yet). `sizes` in order of preference. */
export function Photo({ file, sizes }: { file: FileEntry; sizes: Size[] }) {
  const fetch = useApp((s) => s.fetching[file.path]);
  const src = sizes.map((s) => previewUrl(file, s)).find(Boolean);
  if (src) return <Fade src={src} className={`o${file.rotation ?? 1}`} alt={file.name} />;
  if (!file.media)
    return (
      <span className="type" title={file.name}>
        <span className="icon" aria-hidden>{""}</span>
        {file.name.includes(".") ? file.name.split(".").pop()!.toUpperCase() : "FILE"}
      </span>
    );
  // "done" but still listed online-only: the reload that shows the downloaded file hasn't arrived yet.
  if (fetch === "downloading" || (fetch === "done" && file.online))
    return <Note glyph={CLOUD.down} text="Downloading…" title="Downloading from your NAS" busy />;
  if (fetch === "queued") return <Note glyph={CLOUD.idle} text="Waiting to download" title="Downloads three photos at a time, in grid order" />;
  if (fetch === "failed")
    return <Note glyph={CLOUD.failed} text="Download failed" title="QSync couldn't fetch it. Is the NAS reachable? Click the folder again to retry." />;
  if (file.online) return <Note glyph={CLOUD.idle} text="On NAS" title="Only on your NAS. It downloads when you select it, or open the folder with Download all on." />;
  return <span className="none">No preview</span>;
}
