// The window: the title bar, the dockview panels, and what floats over them (loupe, menu, dialogs, notices).
import { Component, useEffect, type ReactNode } from "react";
import { DockviewDefaultTab, DockviewReact, themeDark, type IDockviewPanelHeaderProps, type IDockviewPanelProps } from "dockview-react";
import "dockview-react/dist/styles/dockview.css";
import { api } from "./api";
import { awaitsDownload } from "./arrange";
import { ContextMenu } from "./components/ContextMenu";
import Loupe from "./components/Loupe";
import { Notice } from "./components/StatusBar";
import { Tooltip } from "./components/Tooltip";
import Toolbar from "./components/Toolbar";
import { PasteDialog } from "./dialogs/PasteDialog";
import { RenameDialog } from "./dialogs/RenameDialog";
import { ImportDialog } from "./dialogs/ImportDialog";
import { StackDialog } from "./dialogs/StackDialog";
import { installShortcuts } from "./keys";
import { initLayout, tabMenu, toggleMaximize } from "./layout";
import Content from "./panels/Content";
import Export from "./panels/Export";
import Favorites from "./panels/Favorites";
import Filter from "./panels/Filter";
import Folders from "./panels/Folders";
import Metadata from "./panels/Metadata";
import Preview from "./panels/Preview";
import Style from "./panels/Style";
import { chosenNow, fail, useApp } from "./store";

/** A crash in one panel shows in that panel, instead of blanking the whole window. */
class PanelBoundary extends Component<{ children: ReactNode }, { error: Error | null }> {
  state = { error: null as Error | null };
  static getDerivedStateFromError(error: Error) {
    return { error };
  }
  render() {
    if (!this.state.error) return this.props.children;
    return (
      <div className="panel empty-state">
        <p>
          This panel hit an error: {this.state.error.message}{" "}
          <button className="btn link" onClick={() => this.setState({ error: null })}>
            Try again
          </button>
        </p>
      </div>
    );
  }
}

const guard = (Panel: React.FunctionComponent<IDockviewPanelProps>) => (props: IDockviewPanelProps) => (
  <PanelBoundary>
    <Panel {...props} />
  </PanelBoundary>
);

const components: Record<string, React.FunctionComponent<IDockviewPanelProps>> = {
  export: guard(Export),
  favorites: guard(Favorites),
  folders: guard(Folders),
  content: guard(Content),
  preview: guard(Preview),
  filter: guard(Filter),
  metadata: guard(Metadata),
  style: guard(Style),
};

const theme = { ...themeDark, gap: 8 };

/** A panel's tab: no close button (right-click for Close and the rest); a double-click maximizes. */
function Tab(props: IDockviewPanelHeaderProps) {
  return (
    <DockviewDefaultTab
      {...props}
      hideClose
      onDoubleClick={() => toggleMaximize(props.api)}
      onContextMenu={(e) => {
        e.preventDefault();
        useApp.getState().setMenu({ x: e.clientX, y: e.clientY, items: tabMenu(props.api) });
      }}
    />
  );
} // spaced cards on the window background; colours in styles.css

export default function App() {
  const loupe = useApp((s) => s.loupe);
  useEffect(() => {
    api.places().then((places) => useApp.setState({ places }), fail);
    // The folder from last time, else Pictures.
    api.startFolder().then((f) => {
      if (f) useApp.getState().open(f);
    }, fail);
    const off = api.onFolderChanged(() => useApp.getState().refresh());
    const offDownload = api.onDownload((e) => useApp.getState().onDownload(e));
    const offRead = api.onFilesRead((e) => useApp.getState().onFilesRead(e));
    const offDrives = api.onDrivesChanged(() => api.places().then((places) => useApp.setState({ places }), fail));
    const offCard = api.onCardInserted((drive) =>
      useApp.getState().notify(`Memory card in ${drive.slice(0, 2)}`, false, { label: "Get photos", run: () => useApp.getState().setDialog("import") }),
    );
    const offKeys = installShortcuts();
    // "Download selected": the chosen online-only photos download, instead of whatever was still waiting.
    const offSelect = useApp.subscribe((s, prev) => {
      if (s.downloadMode !== "selected" || s.selected === prev.selected) return;
      const paths = chosenNow().filter(awaitsDownload).map((f) => f.path);
      // Selecting among photos on this PC, with nothing waiting to download, has nothing to ask the backend.
      if (paths.length || Object.values(s.fetching).includes("queued")) s.queueDownloads(paths);
    });
    return () => {
      offKeys();
      offSelect();
      off.then((unlisten) => unlisten());
      offDownload.then((unlisten) => unlisten());
      offRead.then((unlisten) => unlisten());
      offDrives.then((unlisten) => unlisten());
      offCard.then((unlisten) => unlisten());
    };
  }, []);

  return (
    <div className="app">
      <Toolbar />
      <div className="dock">
        <DockviewReact
          components={components}
          defaultTabComponent={Tab}
          theme={theme}
          // Keep hidden tabs mounted, so a panel behind another tab keeps its scroll position and state.
          defaultRenderer="always"
          onReady={(e) => initLayout(e.api)}
        />
      </div>
      {loupe && <Loupe />}
      <ContextMenu />
      <PasteDialog />
      <RenameDialog />
      <StackDialog />
      <ImportDialog />
      <Notice />
      <Tooltip />
    </div>
  );
}
