import { useEffect, useRef } from "react";
import { useApp, type Dialog } from "../store";

/** A native modal <dialog> shown while the store's dialog is `which`. */
export function useDialog(which: Dialog) {
  const open = useApp((s) => s.dialog === which);
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    if (open) ref.current?.showModal();
    else ref.current?.close();
  }, [open]);
  return { open, ref, close: () => useApp.getState().setDialog(null) };
}
