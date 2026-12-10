// The app-wide shortcuts and mouse buttons, Bridge-style, in one place. The grid's arrows and the loupe's keys stay
// with their components (they need what's on screen); both step with arrange.ts's nextIndex.
import { copySettings, pasteSettings, rate, stackChosen, toggleLabel, unstackChosen } from "./actions";
import { LABELS } from "./arrange";
import { useApp } from "./store";

function onKey(e: KeyboardEvent) {
  const s = useApp.getState();
  const typing = e.target instanceof Element && e.target.closest("input, textarea, select, dialog");
  const digit = /^(?:Digit|Numpad)([0-9])$/.exec(e.code)?.[1];
  // Navigation works everywhere; editing shortcuts not while typing or in a dialog. F5 and Ctrl+R do nothing (the
  // folder watcher keeps the grid current) but must never reload the page.
  if (e.altKey && e.key === "ArrowLeft") s.goBack();
  else if (e.altKey && e.key === "ArrowRight") s.goForward();
  else if (e.key === "F5" || (e.ctrlKey && e.key === "r")) {
    // swallowed
  } else if (typing) return;
  else if (e.ctrlKey && e.altKey && e.code === "KeyC") copySettings();
  else if (e.ctrlKey && e.altKey && e.code === "KeyV") pasteSettings();
  else if (e.ctrlKey && e.shiftKey && e.code === "KeyR") s.setDialog("rename");
  else if (e.ctrlKey && e.shiftKey && e.code === "KeyG") unstackChosen();
  else if (e.ctrlKey && e.code === "KeyG") stackChosen();
  else if (e.ctrlKey && !e.altKey && digit !== undefined && Number(digit) <= 5) rate(Number(digit));
  else if (e.ctrlKey && !e.altKey && digit !== undefined) toggleLabel(LABELS[Number(digit) - 6]);
  else if (e.altKey && (e.key === "Delete" || e.key === "Backspace")) rate(-1);
  else return;
  e.preventDefault();
}

/** The mouse's back (3) and forward (4) buttons, like Alt+Left/Right. */
function onMouse(e: MouseEvent) {
  if (e.button === 3) useApp.getState().goBack();
  else if (e.button === 4) useApp.getState().goForward();
  else return;
  e.preventDefault();
}

/** Listens for the shortcuts; returns the function that stops. */
export function installShortcuts() {
  window.addEventListener("keydown", onKey);
  window.addEventListener("mouseup", onMouse);
  return () => {
    window.removeEventListener("keydown", onKey);
    window.removeEventListener("mouseup", onMouse);
  };
}
