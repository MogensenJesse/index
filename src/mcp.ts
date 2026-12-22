// Claude's tools run in the backend (src-tauri/src/mcp.rs). This tells it what Index shows: the open folder, the
// selection (a tool's photos when Claude names none), the Export panel's rows and the DNG compression; and it shows
// what Claude did.
import { undo } from "./actions";
import { api } from "./api";
import { parseSize } from "./exportSize";
import { tabFolder, useApp } from "./store";

/** Starts telling the backend what Index shows and listening to Claude; returns what stops it. */
export function connectClaude() {
  let soon: ReturnType<typeof setTimeout> | undefined;
  const send = () => {
    const s = useApp.getState();
    const sizes = s.exportRows.map((r) => parseSize(r.size));
    const exportRows = sizes.every(Boolean) ? s.exportRows.map((r, i) => ({ ...r, size: sizes[i] })) : [];
    api.mcpView({ folder: s.folder, selected: [...s.selected], outdated: Object.keys(s.outdated), exportRows, exportDest: s.exportDest, dngCompression: s.dngCompression }).catch(() => {});
  };
  send();
  const offView = useApp.subscribe((s, p) => {
    if (s.folder === p.folder && s.selected === p.selected && s.outdated === p.outdated && s.exportRows === p.exportRows && s.exportDest === p.exportDest && s.dngCompression === p.dngCompression) return;
    clearTimeout(soon);
    soon = setTimeout(send, 200);
  });
  const offs = [
    api.onMcpDid(({ text, undo: undoable }) => {
      const s = useApp.getState();
      s.notify(`Claude: ${text}`, false, undoable ? { label: "Undo", run: () => undo() } : undefined, { keep: false }); // later, Undo would be about your own change
      s.refresh();
    }),
    // Shown in a tab of its own, or the one already on that folder: the folder you're in stays as it is.
    api.onMcpShow(async ({ folder, paths }) => {
      const s = useApp.getState();
      const tab = s.tabs.find((t) => tabFolder(s, t)?.toLowerCase() === folder.toLowerCase());
      await (!tab ? s.newTab(folder) : tab.id === s.tab ? s.refresh() : s.switchTab(tab.id));
      useApp.getState().selectPaths(paths, paths[0] ?? null);
    }),
  ];
  return () => {
    clearTimeout(soon);
    offView();
    offs.forEach((off) => off.then((unlisten) => unlisten()));
  };
}
