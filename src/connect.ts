// What the backend tells the app and the app tells it back, from start to close: places and drives, the tabs from
// last time (and saving them as they change), folder changes, downloads and reads, previews, memory cards, Camera Raw
// left without its GPU, and "Download selected".
import { api } from "./api";
import { awaitsDownload } from "./arrange";
import { chosenNow, fail, tabFolder, useApp } from "./store";

/** Wires the store to the backend: the places and start folder, then the events that change what's shown. Returns
 * what undoes it. */
export function connect() {
  const places = () => api.places().then((places) => useApp.setState({ places }), fail);
  places();
  api.prunePreviews(useApp.getState().previewCache).catch(() => {});
  // The tabs from last time whose folders weren't deleted, else Pictures; saved as they change.
  let started = false;
  api
    .startTabs()
    .then(({ folders, active }) => {
      if (!folders.length) return;
      useApp.setState({ tabs: folders.map((folder, id) => ({ id, folder })), tab: active });
      useApp.getState().open(folders[active]);
    }, fail)
    .finally(() => (started = true));
  let saveSoon: ReturnType<typeof setTimeout> | undefined;
  const saveTabs = () => {
    const s = useApp.getState();
    const open = s.tabs.filter((t) => tabFolder(s, t));
    api.saveTabs({ folders: open.map((t) => tabFolder(s, t)!), active: Math.max(0, open.findIndex((t) => t.id === s.tab)) }).catch(() => {});
  };
  const offTabs = useApp.subscribe((s, p) => {
    if (!started || (s.tabs === p.tabs && s.tab === p.tab && s.folder === p.folder)) return;
    clearTimeout(saveSoon);
    saveSoon = setTimeout(saveTabs, 300);
  });
  const offs = [
    api.onFolderChanged(() => useApp.getState().refresh()),
    api.onDownload((e) => useApp.getState().onDownload(e)),
    api.onFilesRead((e) => useApp.getState().onFilesRead(e)),
    api.onSettingsChanged((changes) => useApp.getState().settingsChanged(changes)),
    api.onPathsMoved((pairs, stems) => useApp.getState().pathsMoved(pairs, stems)),
    api.onPreviewsUpdated((path, rendered) => useApp.setState({ files: useApp.getState().files.map((f) => (f.path === path ? { ...f, rendered } : f)) })),
    api.onClosing(() => useApp.getState().notify("Closing once the photos being worked on are done…", false, undefined, { keep: true })),
    api.onDrivesChanged(places),
    api.onCardInserted((drive) =>
      useApp.getState().notify(`Memory card in ${drive.slice(0, 2)}`, false, { label: "Get photos", run: () => useApp.getState().setDialog("import") }),
    ),
  ];
  // Camera Raw cut off while starting on the GPU (Photoshop killed, crashed) starts without it from then on, slower and
  // without saying why. Looked for at start and whenever Index comes back to the front; said once per finding.
  let gpuSaid = "";
  const checkGpu = () =>
    api.gpuOff().then((apps) => {
      const said = apps.join(" and ");
      if (said && said !== gpuSaid) {
        const s = useApp.getState();
        s.notify(`Camera Raw in ${said} will start without the GPU next time: it was cut off while starting on it`, false, {
          label: "Turn the GPU back on",
          run: () => api.gpuOn().then(() => s.notify("Camera Raw will use the GPU again"), fail),
        });
      }
      gpuSaid = said;
    }, () => {});
  checkGpu();
  window.addEventListener("focus", checkGpu);
  // "Download selected": the chosen online-only photos download, instead of whatever was still waiting.
  const offSelect = useApp.subscribe((s, prev) => {
    if (s.downloadMode !== "selected" || s.selected === prev.selected) return;
    const paths = chosenNow().filter(awaitsDownload).map((f) => f.path);
    // Selecting among photos on this PC, with nothing waiting to download, has nothing to ask the backend.
    if (paths.length || Object.values(s.fetching).includes("queued")) s.queueDownloads(paths);
  });
  return () => {
    window.removeEventListener("focus", checkGpu);
    clearTimeout(saveSoon);
    offTabs();
    offSelect();
    offs.forEach((off) => off.then((unlisten) => unlisten()));
  };
}
