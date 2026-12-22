// The latest notice (done, or what went wrong) as a toast over the window, so it shows whichever panels are open.
import { useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { GLYPH, Icon } from "../icons";
import { useApp } from "../store";
import { FailedList } from "./Progress";

/** The store clears a passing notice after a few seconds. The live region stays mounted so screen readers announce it. */
export function Notice() {
  const notice = useApp((s) => s.notice);
  const dialog = useApp((s) => s.dialog);
  // A modal dialog covers the rest of the window: the notice goes into it. Asked once the dialogs, mounted before this,
  // have opened or closed.
  const [host, setHost] = useState<Element>(document.body);
  useEffect(() => setHost(document.querySelector("dialog[open]") ?? document.body), [dialog]);
  return createPortal(
    <div role="status">
      {notice && (
        <div className={notice.error ? "toast error" : "toast"}>
          {notice.error && <Icon glyph={GLYPH.warning} />}
          <div className="grow">
            {notice.text}
            {!!notice.list?.length && <FailedList items={notice.list} />}
          </div>
          {notice.action && (
            <button className="btn sm" onClick={() => (useApp.getState().dismissNotice(), notice.action!.run())}>
              {notice.action.label}
            </button>
          )}
          <button className="btn ghost icon sm" title="Dismiss" onClick={() => useApp.getState().dismissNotice()}>
            <Icon glyph={GLYPH.close} />
          </button>
        </div>
      )}
    </div>,
    host,
  );
}
