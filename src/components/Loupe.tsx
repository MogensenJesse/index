// Full-screen loupe on the lead photo: ← → browse the grid's order, click or Z toggles 100 % (Space plays a video), Esc
// closes. Rating, label, Delete and the menu act on the photo shown (store.ts, chosenNow), which its bar describes.
import { useEffect } from "react";
import { previewUrl } from "../api";
import { nextIndex } from "../arrange";
import { GLYPH, Icon } from "../icons";
import { useApp, useArranged, useLead } from "../store";
import { LabelDot, Stars, usePrefetch } from "./Photo";
import { togglePlay } from "./Player";
import { Zoomable } from "./Zoom";

export default function Loupe() {
  const { visible, stackOf } = useArranged();
  const lead = useLead();
  const zoom = useApp((s) => s.zoom);
  const index = visible.findIndex((f) => f.path === lead?.path);
  const full = lead ? previewUrl(lead, "full") : undefined;
  usePrefetch(index < 0 ? [] : [visible[index + 1], visible[index - 1]], "large");

  useEffect(() => {
    // Capture phase, so the grid and the app's shortcuts don't also act on these keys.
    const keys = (e: KeyboardEvent) => {
      const s = useApp.getState();
      if (s.dialog || s.menu) return; // a dialog or menu over the loupe keeps its own keys
      const video = document.querySelector<HTMLVideoElement>(".loupe video");
      if (e.key === "Escape" && s.zoom) s.setZoom(false); // Esc first goes back to fit
      else if (e.key === " " && video) togglePlay(video);
      else if (e.key === "Escape" || e.key === " " || e.key === "Enter") s.setLoupe(false);
      else if (e.ctrlKey || e.altKey || e.metaKey) return; // the app's shortcuts
      else if (nextIndex(e.key, 0, 1, 1) !== null) {
        // Read the lead from the store: with key repeat, presses come faster than React re-renders.
        const i = visible.findIndex((f) => f.path === s.lead);
        s.select(visible, nextIndex(e.key, i, visible.length, visible.length)!, "single");
      } else if (e.key === "z" || e.key === "Z") {
        if (full) s.setZoom(!s.zoom);
      } else if (e.key.length > 1) return; // a letter would type-to-select in the grid behind
      e.preventDefault();
      e.stopPropagation();
    };
    window.addEventListener("keydown", keys, true);
    return () => window.removeEventListener("keydown", keys, true);
  }, [visible, full]);

  const close = () => useApp.getState().setLoupe(false);
  // No photo left to show (the last one deleted): not left open unseen, taking the keys.
  useEffect(() => {
    if (!lead) close();
  }, [!lead]);
  if (!lead) return null;
  const stack = stackOf.get(lead.path);
  return (
    <div className="loupe" role="dialog" aria-label={lead.name}>
      <header className="loupe-bar">
        <span>{lead.name}</span>
        <span className="dim">
          {index + 1} / {visible.length}
        </span>
        {stack && <span className="dim">{stack.files.indexOf(lead) + 1} of a stack of {stack.files.length}</span>}
        <LabelDot label={lead.label} />
        <Stars rating={lead.rating} />
        <span className="grow" />
        <span className="dim">
          ← → browse · {lead.video ? "Space: play or pause" : full ? (zoom ? "click or Z: fit · drag to pan" : "click or Z: 100 %") : "no full-size preview"} · Esc close
        </span>
        <button className="btn ghost icon" title="Close (Esc)" onClick={close}>
          <Icon glyph={GLYPH.close} />
        </button>
      </header>
      <Zoomable
        file={lead}
        sizes={["large", "thumb"]}
        zoom={zoom}
        onZoom={(z) => useApp.getState().setZoom(z)}
      />
    </div>
  );
}
