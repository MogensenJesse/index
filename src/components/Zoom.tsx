// A photo fitted to its box that zooms to 100 %: click zooms in on the clicked point, drag pans, a click without
// dragging (or Esc) goes back to fit. Used by the loupe and by the Preview panel.
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { isVideo, previewUrl, type FileEntry, type Size } from "../api";
import { useApp } from "../store";
import { Photo } from "./Photo";

const TURN: Record<number, number> = { 3: 180, 6: 90, 8: -90 }; // EXIF orientation → degrees

/** Where the fitted photo was clicked: as a fraction of the photo, and in pixels from the box's top-left. */
type Spot = { fx: number; fy: number; x: number; y: number };

interface Props {
  file: FileEntry;
  sizes: Size[];
  zoom: boolean;
  onZoom: (zoom: boolean) => void;
  /** Given, a single click waits a moment, so a double-click does this instead of zooming in and out. */
  onDoubleClick?: () => void;
}

export function Zoomable({ file, sizes, zoom, onZoom, onDoubleClick }: Props) {
  const full = previewUrl(file, "full");
  const spot = useRef<Spot | null>(null);
  const timer = useRef(0);
  useEffect(() => () => clearTimeout(timer.current), []);

  if (zoom && full) return <Actual key={file.path} file={file} src={full} spot={spot.current} onExit={() => onZoom(false)} />;
  if (isVideo(file) && file.preview) return <div className="fit"><Movie key={file.path} file={file} /></div>;
  return (
    <div
      className={full ? "fit zoomable" : "fit"}
      onClick={(e) => {
        if (!full) return;
        const box = e.currentTarget.getBoundingClientRect();
        // The newest image layer is the one on top (see Fade).
        const img = (e.target as HTMLElement).closest("img") ?? e.currentTarget.querySelector("img:last-of-type");
        const r = img?.getBoundingClientRect();
        spot.current = r?.width
          ? { fx: (e.clientX - r.left) / r.width, fy: (e.clientY - r.top) / r.height, x: e.clientX - box.left, y: e.clientY - box.top }
          : null;
        clearTimeout(timer.current);
        if (onDoubleClick) timer.current = window.setTimeout(() => onZoom(true), 250);
        else onZoom(true);
      }}
      onDoubleClick={() => {
        clearTimeout(timer.current);
        onDoubleClick?.();
      }}
    >
      <Photo key={file.path} file={file} sizes={sizes} />
    </div>
  );
}

/** A video to play, its first frame showing until it does. The grid keeps the keyboard: the arrow keys move between
 * photos, as they do for a photo, rather than seek. */
function Movie({ file }: { file: FileEntry }) {
  const [failed, setFailed] = useState(false);
  if (failed) return <span className="none">Can't play this here. Enter opens it in its app.</span>;
  return (
    <video
      src={previewUrl(file, "video")}
      poster={previewUrl(file, "large")}
      controls
      preload="metadata"
      onFocus={() => document.querySelector<HTMLElement>(".content .grid")?.focus()}
      onError={() => setFailed(true)}
    />
  );
}

/** The full-size preview at 100 % (one image pixel per screen pixel): the clicked point stays under the pointer. */
function Actual({ file, src, spot, onExit }: { file: FileEntry; src: string; spot: Spot | null; onExit: () => void }) {
  const scroller = useRef<HTMLDivElement>(null);
  const [natural, setNatural] = useState<[number, number] | null>(null);
  const drag = useRef<{ x: number; y: number; left: number; top: number; moved: boolean } | null>(null);
  const turn = TURN[file.rotation] ?? 0;
  const [w, h] = natural ? [natural[0] / devicePixelRatio, natural[1] / devicePixelRatio] : [0, 0];
  const [boxW, boxH] = Math.abs(turn) === 90 ? [h, w] : [w, h]; // the space the turned image takes

  useLayoutEffect(() => {
    const el = scroller.current;
    if (!el || !natural) return;
    el.scrollLeft = spot ? spot.fx * boxW - spot.x : (el.scrollWidth - el.clientWidth) / 2;
    el.scrollTop = spot ? spot.fy * boxH - spot.y : (el.scrollHeight - el.clientHeight) / 2;
  }, [natural]); // only once the image's size is known; spot and box are fixed by then

  useEffect(() => {
    const esc = (e: KeyboardEvent) => {
      // Not the Esc of a dialog, a menu or a text field.
      const s = useApp.getState();
      if (e.key !== "Escape" || s.dialog || s.menu || (e.target instanceof Element && e.target.closest("input, textarea, select"))) return;
      e.preventDefault();
      onExit();
    };
    window.addEventListener("keydown", esc, true);
    return () => window.removeEventListener("keydown", esc, true);
  }, [onExit]);

  return (
    <div
      className="actual"
      ref={scroller}
      onPointerDown={(e) => {
        const el = scroller.current!;
        drag.current = { x: e.clientX, y: e.clientY, left: el.scrollLeft, top: el.scrollTop, moved: false };
        el.setPointerCapture(e.pointerId);
      }}
      onPointerMove={(e) => {
        const d = drag.current;
        if (!d) return;
        if (!d.moved && Math.hypot(e.clientX - d.x, e.clientY - d.y) < 4) return;
        d.moved = true;
        scroller.current!.classList.add("panning");
        scroller.current!.scrollLeft = d.left - (e.clientX - d.x);
        scroller.current!.scrollTop = d.top - (e.clientY - d.y);
      }}
      onPointerUp={() => {
        const d = drag.current;
        drag.current = null;
        scroller.current?.classList.remove("panning");
        if (d && !d.moved) onExit();
      }}
      onPointerCancel={() => (drag.current = null)}
    >
      <div className="canvas" style={{ width: boxW, height: boxH }}>
        <img
          src={src}
          alt={file.name}
          draggable={false}
          onLoad={(e) => setNatural([e.currentTarget.naturalWidth, e.currentTarget.naturalHeight])}
          style={natural ? { width: w, height: h, transform: `translate(-50%, -50%) rotate(${turn}deg)` } : { visibility: "hidden" }}
        />
      </div>
    </div>
  );
}
