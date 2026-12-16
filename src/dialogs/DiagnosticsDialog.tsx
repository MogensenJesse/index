// Diagnostics: versions, Camera Raw and its fresh previews, and the folders Index keeps its data in. Opening it starts a
// Camera Raw helper to see that it answers. Copy puts it all on the clipboard, for a bug report.
import { Fragment, useEffect, useState } from "react";
import { copyText } from "../actions";
import { api, type Diagnostics } from "../api";
import { plural, when } from "../format";
import { fail } from "../store";
import { useDialog } from "./useDialog";

/** The helper check: null while it runs. */
type Check = { secs: number } | { error: string } | null;
/** A label, its value, and the folder it opens. */
type Fact = [string, string, string?];

export function DiagnosticsDialog() {
  const { open, ref, close } = useDialog("diagnostics");
  const [info, setInfo] = useState<Diagnostics | null>(null);
  const [check, setCheck] = useState<Check>(null);
  const load = () => {
    setCheck(null);
    api.diagnostics().then(setInfo, fail);
    api.checkHelper().then((secs) => setCheck({ secs }), (error) => setCheck({ error: String(error) }));
  };
  useEffect(() => void (open && load()), [open]);
  const [tone, status, detail] = helper(info, check);
  const rows = info ? facts(info) : [];
  const text = [`Preview helper: ${status}${detail ? ` (${detail})` : ""}`, ...rows.map(([k, v]) => `${k}: ${v}`)].join("\n");

  return (
    <dialog ref={ref} className="dialog wide" onClose={close} aria-labelledby="diagnostics-title">
      <h2 id="diagnostics-title">Diagnostics</h2>
      <div className="row">
        <span className={`pill ${tone}`}>{status}</span>
        <span className="dim">{detail}</span>
      </div>
      <dl className="facts">
        {rows.map(([label, value, folder]) => (
          <Fragment key={label}>
            <dt>{label}</dt>
            <dd>
              {folder ? (
                <button className="btn link" title="Open in Explorer" onClick={() => api.reveal(folder, true).catch(fail)}>{value}</button>
              ) : value}
            </dd>
          </Fragment>
        ))}
      </dl>
      <div className="dialog-actions">
        <button className="btn" onClick={load} disabled={!check}>Check again</button>
        <button className="btn" onClick={() => copyText(text, "Copied the diagnostics")} disabled={!info}>Copy</button>
        <span className="grow" />
        <button className="btn" onClick={close} autoFocus>Close</button>
      </div>
    </dialog>
  );
}

/** The helper's state: [pill tone, status, detail]. */
function helper(info: Diagnostics | null, check: Check): [string, string, string] {
  if (!check) return ["", "Checking…", "starting a Camera Raw helper"];
  if ("error" in check) return ["danger", "Not connected", check.error];
  const answered = `answered in ${secs(check.secs)}`;
  if (info && !info.cameraRaw.active) return ["warn", "Connected", `${answered}; it came after Index started: restart Index to render previews`];
  return ["success", "Connected", answered];
}

/** "40 ms", "1.4 s". */
const secs = (s: number) => (s < 1 ? `${Math.round(s * 1000)} ms` : `${s.toFixed(1)} s`);

function facts(d: Diagnostics): Fact[] {
  const c = d.cameraRaw;
  const r = c.renders;
  const rendered = r.done + r.failed
    ? `${r.done} since Index started${r.failed ? `, ${r.failed} failed` : ""}; the last at ${when(r.lastAt * 1000)}, in ${secs(r.lastSecs)}`
    : "none since Index started";
  return [
    ["Index", d.version],
    ["Windows", d.windows ?? "unknown"],
    ["WebView2", d.webview ?? "unknown"],
    ["Camera Raw", c.plugin ? (c.pluginVersion ?? "installed") : "not installed"],
    ["Camera Raw's GPU", d.gpuOff.length ? `off next time in ${d.gpuOff.join(", ")}` : "on"],
    ["Helper", c.helperDate ? `${c.helper}, ${when(c.helperDate * 1000)}` : `${c.helper} (not there)`],
    ["Previews rendered", rendered],
    ...(r.lastError ? [["Last one failed", r.lastError] as Fact] : []),
    ...(c.waiting ? [["Waiting to render", String(c.waiting)] as Fact] : []),
    ["Previews kept", String(c.kept)],
    ["Claude (MCP)", d.mcpPort ? `on, ${plural(d.mcpClients, "connection")}` : "off"],
    ["Add to Claude Code", `claude mcp add index --scope user -- "${d.exe}" --mcp`],
    ["Settings", d.settings, d.settings],
    ["Data", d.data, d.data],
    ["Thumbnails", d.thumbs, d.thumbs],
  ];
}
