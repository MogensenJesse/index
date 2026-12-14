// Pieces of the app's menus: a choice with a tick, and a right-click style menu under a button.
import type { ReactNode } from "react";
import { useApp, type MenuEntry } from "../store";

/** A menu choice ticked while `checked` (kit.css draws the tick from aria-checked): one of several (radio) or on/off.
 * `role` for one in a radiogroup outside a menu. */
export function TickItem({ checked, radio, role, title, onClick, children }: { checked: boolean; radio?: boolean; role?: "radio"; title?: string; onClick: () => void; children: ReactNode }) {
  return (
    <button className="menu-item" role={role ?? (radio ? "menuitemradio" : "menuitemcheckbox")} aria-checked={checked} title={title} onClick={onClick}>
      <span className="tick" />
      {children}
    </button>
  );
}

/** Opens the app's menu under the clicked button. */
export function menuBelow(e: React.MouseEvent, items: MenuEntry[]) {
  const r = e.currentTarget.getBoundingClientRect();
  useApp.getState().setMenu({ x: r.left, y: r.bottom + 4, items });
}
