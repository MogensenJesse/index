// The selected photo fitted to the panel (click zooms to 100 %), or a contact sheet of several.
import { useEffect, useRef, useState } from "react";
import { Photo, usePrefetch } from "../components/Photo";
import { Zoomable } from "../components/Zoom";
import { useApp, useChosen, useVisible } from "../store";

const SHEET_MAX = 60; // contact sheet size; more selected photos show as "+N more"
const SHEET_GAP = 6;
const SHEET_PAD = 12;

/** One selected photo fitted to the panel (click zooms to 100 %), or a contact sheet of several. Double-click opens
 * the loupe. */
export default function Preview() {
  const chosen = useChosen();
  const [zoom, setZoom] = useState(false);
  const one = chosen.length === 1 ? chosen[0] : null;
  const visible = useVisible();
  const at = one ? visible.findIndex((f) => f.path === one.path) : -1;
  usePrefetch(at < 0 ? [] : [visible[at + 1], visible[at - 1]], "large");
  useEffect(() => setZoom(false), [one?.path]); // another photo starts fitted
  if (!chosen.length) return <div className="panel empty-state">Select a photo</div>;
  if (one)
    return (
      <div className="panel preview">
        <Zoomable
          file={one}
          sizes={["large", "thumb"]}
          zoom={zoom}
          onZoom={setZoom}
          onDoubleClick={() => useApp.getState().setLoupe(true)}
        />
      </div>
    );
  return <Sheet />;
}

/** Several photos as large as the panel allows: the column count that gives the biggest square tiles for them all. */
function Sheet() {
  const chosen = useChosen();
  const ref = useRef<HTMLDivElement>(null);
  const [box, setBox] = useState<[number, number]>([0, 0]);
  useEffect(() => {
    const el = ref.current!;
    const observer = new ResizeObserver(() => setBox([el.clientWidth - SHEET_PAD * 2, el.clientHeight - SHEET_PAD * 2]));
    observer.observe(el);
    return () => observer.disconnect();
  }, []);
  const shown = chosen.slice(0, SHEET_MAX);
  const n = shown.length;
  let best = { cols: 1, size: 0 };
  for (let cols = 1; cols <= n; cols++) {
    const rows = Math.ceil(n / cols);
    const size = Math.min((box[0] - SHEET_GAP * (cols - 1)) / cols, (box[1] - SHEET_GAP * (rows - 1)) / rows);
    if (size > best.size) best = { cols, size };
  }
  // Too many to fit at 96 px: fall back to scrolling rows of 96 px tiles.
  const cols = best.size >= 96 ? best.cols : Math.max(1, Math.floor((box[0] + SHEET_GAP) / (96 + SHEET_GAP)));
  const big = best.size * devicePixelRatio > 512;
  return (
    <div ref={ref} className="panel sheet" data-scrollbar style={{ gridTemplateColumns: `repeat(${cols}, minmax(0, ${best.size >= 96 ? `${best.size}px` : "1fr"}))` }}>
      {shown.map((f) => (
        <div key={f.path} className="fit frame" title={f.name}>
          <Photo file={f} sizes={big ? ["medium", "thumb"] : ["thumb", "medium"]} />
        </div>
      ))}
      {chosen.length > SHEET_MAX && <div className="more">+{chosen.length - SHEET_MAX} more</div>}
    </div>
  );
}
