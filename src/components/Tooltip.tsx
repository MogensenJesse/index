// Tooltips in the kit's style for every element with a title, instead of Windows' own. On the first hover the title
// moves to data-tip (an empty title is left, so the native tip never starts) and stays the element's accessible name
// or description.
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";

const WAIT = 400; // ms of hovering before a tip shows; moving straight on to the next one shows that at once
const WARM = 300; // ms after a tip hides that the next one still shows at once
const GAP = 6; // px between the element and its tip, and the tip and the window's edge

type Box = { left: number; top: number; right: number; bottom: number };

/** Where a tip of `size` goes for an element at `rect`: centred below it, above when there's no room below, and
 * always inside the window. */
export function place(rect: Box, size: { width: number; height: number }, view: { width: number; height: number }) {
  const centre = (rect.left + rect.right) / 2 - size.width / 2;
  const x = Math.max(GAP, Math.min(centre, view.width - size.width - GAP));
  const below = rect.bottom + GAP;
  const y = below + size.height + GAP <= view.height ? below : Math.max(GAP, rect.top - GAP - size.height);
  return { x, y };
}

/** Whether `el` shows text of its own (an icon's glyph is aria-hidden, so doesn't count). */
function hasText(el: Element): boolean {
  return [...el.childNodes].some((n) => (n instanceof Element ? !n.hasAttribute("aria-hidden") && hasText(n) : !!n.textContent?.trim()));
}

/** Moves `el`'s title to data-tip; screen readers keep it as its name (icon-only) or description. A title React has
 * taken away since (the empty one left is gone) takes its tip along. */
function adopt(el: Element) {
  const title = el.getAttribute("title");
  if (title === "") return;
  if (title === null) {
    for (const a of ["data-tip", el.getAttribute("data-tip-aria") ?? "data-tip"]) el.removeAttribute(a);
    return;
  }
  el.setAttribute("title", "");
  el.setAttribute("data-tip", title);
  const aria = el.getAttribute("data-tip-aria") ?? (el.hasAttribute("aria-label") ? null : hasText(el) ? "aria-description" : "aria-label");
  if (aria) el.setAttribute("data-tip-aria", aria), el.setAttribute(aria, title);
}

export function Tooltip() {
  const [tip, setTip] = useState<{ text: string; rect: Box } | null>(null);
  const box = useRef<HTMLDivElement>(null);

  useLayoutEffect(() => {
    const el = box.current;
    if (!tip || !el) return;
    el.showPopover(); // over an open dialog or menu
    const { x, y } = place(tip.rect, el.getBoundingClientRect(), { width: innerWidth, height: innerHeight });
    el.style.translate = `${x}px ${y}px`;
  }, [tip]);

  useEffect(() => {
    let anchor: Element | null = null;
    let timer = 0;
    let shown = false;
    let hiddenAt = 0;
    const show = (el: Element) => {
      const text = el.getAttribute("data-tip");
      if (!text || !el.isConnected) return;
      shown = true;
      setTip({ text, rect: el.getBoundingClientRect() });
    };
    const hide = () => {
      clearTimeout(timer);
      if (shown) hiddenAt = Date.now();
      shown = false;
      anchor = null;
      setTip(null);
    };
    const tipped = (t: EventTarget | null) => (t instanceof Element ? t.closest("[title], [data-tip]") : null);
    const over = (e: PointerEvent) => {
      const el = tipped(e.target);
      if (el === anchor) return;
      const warm = shown || Date.now() - hiddenAt < WARM;
      hide();
      if (!el) return;
      anchor = el;
      adopt(el);
      timer = window.setTimeout(() => show(el), warm ? 0 : WAIT);
    };
    const out = (e: PointerEvent) => {
      if (anchor && !(e.relatedTarget instanceof Node && anchor.contains(e.relatedTarget))) hide();
    };
    const focus = (e: FocusEvent) => {
      const el = tipped(e.target);
      if (!el || el !== e.target || !el.matches(":focus-visible")) return;
      hide();
      anchor = el;
      adopt(el);
      show(el);
    };
    const blur = (e: FocusEvent) => e.target === anchor && hide();
    const listen = [
      ["pointerover", over],
      ["pointerout", out],
      ["pointerdown", hide],
      ["wheel", hide],
      ["keydown", hide],
      ["focusin", focus],
      ["focusout", blur],
    ] as const;
    for (const [name, fn] of listen) document.addEventListener(name, fn as EventListener, true);
    window.addEventListener("blur", hide);
    return () => {
      clearTimeout(timer);
      for (const [name, fn] of listen) document.removeEventListener(name, fn as EventListener, true);
      window.removeEventListener("blur", hide);
    };
  }, []);

  return tip && createPortal(<div ref={box} popover="manual" className="tooltip" role="tooltip">{tip.text}</div>, document.body);
}
