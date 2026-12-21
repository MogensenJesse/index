// The tab row at the top of the window, as in Explorer: a tab per open folder (dragged sideways to reorder), + for
// another, then empty space that moves the window (data-tauri-drag-region drags only from the element itself) and the
// window buttons.
import { useEffect, useLayoutEffect, useRef } from "react";
import logo from "../../src-tauri/icons/128x128.png?no-inline"; // the CSP blocks the data: URL Vite would inline
import { dropProps, folderMenu } from "../actions";
import { crumbs } from "../format";
import { GLYPH, Icon, PlaceIcon } from "../icons";
import { tabFolder, useApp } from "../store";
import { WindowButtons } from "./WindowButtons";

/** How a tab glides: into the place it makes for the dragged one, or into its own place when dropped. */
const glide = () => ({ duration: matchMedia("(prefers-reduced-motion: reduce)").matches ? 0 : 160, easing: "cubic-bezier(0.2, 0, 0, 1)" });

/** A tab being dragged: its id, the pointer's x at the press and now, the tab's place in the row at the press, and
 * where each tab was on screen before the last reorder (by id), for the slide to its new place. */
type Drag = { id: string; from: number; x: number; home: number; was: Map<string, number> };

export function Tabs() {
  const tabs = useApp((s) => s.tabs);
  const front = useApp((s) => s.tab);
  const folder = useApp((s) => s.folder);
  const strip = useRef<HTMLDivElement>(null);
  const drag = useRef<Drag | null>(null);
  const { switchTab, closeTab, newTab } = useApp.getState();
  const tabEls = () => [...strip.current!.querySelectorAll<HTMLElement>("[role=tab]")];

  /** The dragged tab under the pointer, kept within the row; tabs it just passed slide from where they were. */
  function follow() {
    const d = drag.current;
    if (!d) return;
    const els = tabEls();
    const me = els.find((t) => t.dataset.tab === d.id);
    if (!me) return;
    for (const t of els) {
      const was = d.was.get(t.dataset.tab!);
      if (t === me || was === undefined) continue;
      t.getAnimations().forEach((a) => a.cancel()); // a slide still running starts over from where it is now
      const by = was - t.getBoundingClientRect().left;
      if (by) t.animate([{ transform: `translateX(${by}px)` }, { transform: "none" }], glide());
    }
    d.was.clear();
    const [first, last] = [els[0], els.at(-1)!];
    const left = Math.min(Math.max(d.home + d.x - d.from, first.offsetLeft), last.offsetLeft + last.offsetWidth - me.offsetWidth);
    me.style.transform = `translateX(${left - me.offsetLeft}px)`;
  }
  useLayoutEffect(follow, [tabs]); // after a reorder, before it's painted

  /** A tab's menu: duplicate it, close it or others, and what a folder's menu has but Open. */
  function menu(e: React.MouseEvent, id: number, path: string | null) {
    e.preventDefault();
    if (!path) return;
    const s = useApp.getState();
    const i = s.tabs.findIndex((t) => t.id === id);
    const [others, right] = [s.tabs.filter((t) => t.id !== id), s.tabs.slice(i + 1)].map((ts) => ts.map((t) => t.id));
    s.setMenu({ x: e.clientX, y: e.clientY, items: [
      { label: "Duplicate tab", run: () => s.newTab(path, id) },
      null,
      { label: "Close tab", keys: id === s.tab ? "Ctrl+W" : "Middle-click", run: () => s.closeTab(id), disabled: !others.length },
      { label: "Close other tabs", run: () => s.closeTabs(others), disabled: !others.length },
      { label: "Close tabs to the right", run: () => s.closeTabs(right), disabled: !right.length },
      null,
      ...folderMenu(path).slice(2), // not Open, nor Open in new tab (Duplicate tab)
    ] });
  }

  /** A press shows the tab; moved sideways, the tab follows the pointer and takes a neighbour's place once its leading
   * edge passes the middle of it, the neighbour sliding over; let go, it glides into its place. */
  function press(e: React.PointerEvent, id: number) {
    if (e.button !== 0) return;
    switchTab(id);
    const from = e.clientX;
    const home = (e.currentTarget as HTMLElement).offsetLeft;
    // On the window, not captured: React moves the tab's element as it reorders, and a moved element loses capture.
    const move = (m: PointerEvent) => {
      if (!drag.current && Math.abs(m.clientX - from) < 5) return;
      const d = (drag.current ??= { id: String(id), from, x: from, home, was: new Map() });
      d.x = m.clientX;
      const els = tabEls();
      const me = els.find((t) => t.dataset.tab === d.id)!;
      const slot = els.indexOf(me);
      const left = d.home + d.x - d.from;
      const others = els.filter((t) => t !== me);
      // A tab before it stays before while its left edge is past that tab's middle; one after it comes before once
      // its right edge passes that tab's middle.
      const to = others.filter((t, k) => t.offsetLeft + t.offsetWidth / 2 < (k < slot ? left : left + me.offsetWidth)).length;
      if (to === slot) return follow();
      els.forEach((t) => d.was.set(t.dataset.tab!, t.getBoundingClientRect().left));
      useApp.getState().moveTab(id, to); // follow() runs once React has moved it
    };
    const up = () => {
      const me = drag.current && tabEls().find((t) => t.dataset.tab === drag.current!.id);
      drag.current = null;
      if (me) {
        const by = new DOMMatrixReadOnly(me.style.transform).m41;
        me.style.transform = "";
        me.animate([{ transform: `translateX(${by}px)` }, { transform: "none" }], glide());
      }
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", up);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", up);
  }

  // In a block: scrollIntoView returns a promise in this WebView, which React would take for the effect's cleanup.
  useEffect(() => {
    strip.current?.querySelector("[aria-selected=true]")?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [front, tabs.length]);
  return (
    <div className="tab-row" data-tauri-drag-region>
      <img className="logo" src={logo} alt="" />
      <div ref={strip} className="folder-tabs" role="tablist" onWheel={(e) => (e.currentTarget.scrollLeft += e.deltaY)}>
        {tabs.map((t) => {
          const path = tabFolder({ tab: front, folder }, t);
          return (
            // A middle-click closes the tab, as in browsers; a drop moves or copies photos into its folder.
            <div key={t.id} role="tab" aria-selected={t.id === front} data-tab={t.id} className="folder-tab"
              title={path ?? undefined}
              onPointerDown={(e) => press(e, t.id)}
              onContextMenu={(e) => menu(e, t.id, path)}
              onMouseUp={(e) => e.button === 1 && closeTab(t.id)}
              {...(path ? dropProps(path) : {})}>
              {path && <PlaceIcon path={path} />}
              <span className="name">{path ? crumbs(path).at(-1)?.name : ""}</span>
              {tabs.length > 1 && (
                <button className="close" title="Close tab (Ctrl+W)" aria-label="Close tab" onPointerDown={(e) => e.stopPropagation()} onClick={() => closeTab(t.id)}>
                  <Icon glyph={GLYPH.close} />
                </button>
              )}
            </div>
          );
        })}
      </div>
      <button className="btn ghost icon sm new-tab" title="New tab (Ctrl+T)" onClick={() => newTab()}>
        <Icon glyph={GLYPH.add} />
      </button>
      <div className="drag" data-tauri-drag-region />
      <WindowButtons />
    </div>
  );
}
