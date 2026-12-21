import { useEffect, useRef } from "react";
import { useApp, type Dialog } from "../store";

/** A native modal <dialog> shown while the store's dialog is `which`. `ofFolder`: it works on the folder on screen,
 * so it closes when another one comes up (Claude's `show`, say). */
export function useDialog(which: Dialog, ofFolder = false) {
  const open = useApp((s) => s.dialog === which);
  const folder = useApp((s) => s.folder);
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    if (open) ref.current?.showModal();
    else ref.current?.close();
  }, [open]);
  useEffect(() => {
    if (ofFolder && useApp.getState().dialog === which) useApp.getState().setDialog(null);
  }, [folder]);
  return { open, ref, close: () => useApp.getState().setDialog(null) };
}
