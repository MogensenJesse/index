import type { AddPanelOptions, DockviewApi, DockviewPanelApi } from "dockview-react";
import type { MenuEntry } from "./store";

const KEY = "index-layout-v1";

/** Default spot of each panel, matching Bridge's Essentials workspace. Order matters: later ones refer to earlier. */
const PANELS: AddPanelOptions[] = [
  { id: "content", component: "content", title: "Content" },
  { id: "folders", component: "folders", title: "Folders", position: { referencePanel: "content", direction: "left" }, initialWidth: 280 },
  { id: "favorites", component: "favorites", title: "Favorites", position: { referencePanel: "folders", direction: "above" }, initialHeight: 170 },
  { id: "filter", component: "filter", title: "Filter", position: { referencePanel: "folders", direction: "below" }, initialHeight: 320 },
  { id: "preview", component: "preview", title: "Preview", position: { referencePanel: "content", direction: "right" }, initialWidth: 560 },
  { id: "metadata", component: "metadata", title: "Metadata", position: { referencePanel: "preview", direction: "below" }, initialHeight: 220 },
  { id: "style", component: "style", title: "My Style", position: { referencePanel: "metadata", direction: "within" } },
  { id: "export", component: "export", title: "Export", position: { referencePanel: "style", direction: "within" } },
  { id: "settings", component: "settings", title: "Settings", position: { direction: "right" }, initialWidth: 300 },
];
/** Panels that aren't in the default layout: they open where they belong when asked for. */
const ON_DEMAND = new Set(["settings"]);
const KNOWN = "index-layout-panels"; // panel ids a saved layout already had the chance to show

export const PANEL_LIST = PANELS.map((p) => ({ id: p.id, title: p.title! }));

let dock: DockviewApi | null = null;

function addPanel(api: DockviewApi, options: AddPanelOptions) {
  const ref = options.position && "referencePanel" in options.position ? options.position.referencePanel : undefined;
  // A closed reference panel can't anchor the position; dockview then picks a spot itself.
  api.addPanel(ref && !api.getPanel(ref as string) ? { ...options, position: undefined } : options);
}

function setDefault(api: DockviewApi) {
  api.clear();
  PANELS.filter((p) => !ON_DEMAND.has(p.id)).forEach((p) => addPanel(api, p));
}

/** Restores the saved layout (or the default) and saves every change. */
export function initLayout(api: DockviewApi) {
  dock = api;
  try {
    const saved = localStorage.getItem(KEY);
    if (saved) api.fromJSON(JSON.parse(saved));
    else setDefault(api);
  } catch {
    setDefault(api); // a layout saved by an older version
  }
  // A panel added in a newer version shows up once in a saved layout; closed after that, it stays closed.
  let known: string[] | null = null;
  try {
    known = JSON.parse(localStorage.getItem(KNOWN) ?? "null");
  } catch {} // damaged: as if never saved
  known ??= PANELS.map((p) => p.id).filter((id) => api.getPanel(id));
  PANELS.filter((p) => !known.includes(p.id) && !ON_DEMAND.has(p.id) && !api.getPanel(p.id)).forEach((p) => addPanel(api, p));
  localStorage.setItem(KNOWN, JSON.stringify(PANELS.map((p) => p.id)));
  api.onDidLayoutChange(() => localStorage.setItem(KEY, JSON.stringify(api.toJSON())));
}

export function resetLayout() {
  if (dock) setDefault(dock);
}

export function isOpen(id: string) {
  return !!dock?.getPanel(id);
}

/** A panel tab's right-click menu. */
export function tabMenu(panel: DockviewPanelApi): MenuEntry[] {
  const others = panel.group.panels.filter((p) => p.id !== panel.id);
  const max = panel.isMaximized();
  return [
    { label: "Close", run: () => panel.close() },
    { label: "Close other tabs", run: () => others.forEach((p) => p.api.close()), disabled: !others.length },
    null,
    { label: max ? "Restore" : "Maximize", keys: "Double-click", run: () => toggleMaximize(panel) },
    null,
    { label: "Reset layout", run: resetLayout },
  ];
}

export const toggleMaximize = (panel: DockviewPanelApi) => (panel.isMaximized() ? panel.exitMaximized() : panel.maximize());

/** Brings a panel to the front of its group, or adds it back where it belongs. */
export function showPanel(id: string) {
  const panel = dock?.getPanel(id);
  if (panel) panel.api.setActive();
  else if (dock) addPanel(dock, PANELS.find((p) => p.id === id)!);
}

/** The grid in Content, which takes the arrow keys; null when Content is closed. */
export const gridEl = () => document.querySelector<HTMLElement>(".content .grid");

export function togglePanel(id: string) {
  const panel = dock?.getPanel(id);
  if (panel) panel.api.close();
  else if (dock) addPanel(dock, PANELS.find((p) => p.id === id)!);
}
