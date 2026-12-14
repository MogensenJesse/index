// Small React hooks shared by panels and dialogs.
import { useEffect, useState, type RefObject } from "react";
import type { UnlistenFn } from "@tauri-apps/api/event";

/** Listens to a backend event while the component is mounted. */
export function useEvent<T>(listen: (handler: (payload: T) => void) => Promise<UnlistenFn>, handler: (payload: T) => void) {
  useEffect(() => {
    const off = listen(handler);
    return () => void off.then((unlisten) => unlisten());
  }, []);
}

/** An element's inner size (clientWidth, clientHeight), kept up to date. */
export function useSize(ref: RefObject<HTMLElement | null>) {
  const [size, setSize] = useState({ width: 0, height: 0 });
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const watch = new ResizeObserver(() => setSize({ width: el.clientWidth, height: el.clientHeight }));
    watch.observe(el);
    return () => watch.disconnect();
  }, []);
  return size;
}
