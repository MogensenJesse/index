// The latest notice (done, or what went wrong) as a toast over the window, so it shows whichever panels are open.
import { GLYPH, Icon } from "../icons";
import { useApp } from "../store";

/** The store clears the notice after a few seconds. The live region stays mounted so screen readers announce it. */
export function Notice() {
  const notice = useApp((s) => s.notice);
  return (
    <div role="status">
      {notice && (
        <div className={notice.error ? "toast error" : "toast"}>
          {notice.error && <Icon glyph={GLYPH.warning} />}
          {notice.text}
          {notice.action && (
            <button className="btn sm" onClick={() => (useApp.getState().dismissNotice(), notice.action!.run())}>
              {notice.action.label}
            </button>
          )}
        </div>
      )}
    </div>
  );
}
