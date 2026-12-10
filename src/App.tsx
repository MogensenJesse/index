// The window: toolbar, the dockview panels, the status bar, and what floats over them (loupe, menu, dialogs).
import { Component, useEffect, type ReactNode } from "react";
import { DockviewReact, themeDark, type IDockviewPanelProps } from "dockview-react";
import "dockview-react/dist/styles/dockview.css";
import { api } from "./api";
import { awaitsDownload } from "./arrange";
import { ContextMenu } from "./components/ContextMenu";
import Loupe from "./components/Loupe";
import { StatusBar } from "./components/StatusBar";
import Toolbar from "./components/Toolbar";
import { PasteDialog } from "./dialogs/PasteDialog";
import { RenameDialog } from "./dialogs/RenameDialog";
import { StackDialog } from "./dialogs/StackDialog";
import { installShortcuts } from "./keys";
import { initLayout } from "./layout";
import Content from "./panels/Content";
import Filter from "./panels/Filter";
import Folders from "./panels/Folders";
import Metadata from "./panels/Metadata";
import Preview from "./panels/Preview";
import Style from "./panels/Style";
import { chosenNow, useApp } from "./store";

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
  folders: guard(Folders),
  content: guard(Content),
  preview: guard(Preview),
  filter: guard(Filter),
  metadata: guard(Metadata),
  style: guard(Style),
};

const theme = { ...themeDark, gap: 6 }; // spaced cards on the window background; colours in styles.css

export default function App() {
  const loupe = useApp((s) => s.loupe);
  useEffect(() => {
    // The folder from last time, else Pictures.
    api.startFolder().then((f) => {
      if (f) useApp.getState().open(f);
    });
    const off = api.onFolderChanged(() => useApp.getState().refresh());
    const offDownload = api.onDownload((e) => useApp.getState().onDownload(e));
    const offKeys = installShortcuts();
    // "Download selected": the chosen online-only photos download, instead of whatever was still waiting.
    const offSelect = useApp.subscribe((s, prev) => {
      if (s.downloadMode === "selected" && s.selected !== prev.selected) s.queueDownloads(chosenNow().filter(awaitsDownload).map((f) => f.path));
    });
    return () => {
      offKeys();
      offSelect();
      off.then((unlisten) => unlisten());
      offDownload.then((unlisten) => unlisten());
    };
  }, []);

  return (
    <div className="app">
      <Toolbar />
      <div className="dock">
        <DockviewReact
          components={components}
          theme={theme}
          // Keep hidden tabs mounted, so a panel behind another tab keeps its scroll position and state.
          defaultRenderer="always"
          onReady={(e) => initLayout(e.api)}
        />
      </div>
      <StatusBar />
      {loupe && <Loupe />}
      <ContextMenu />
      <PasteDialog />
      <RenameDialog />
      <StackDialog />
    </div>
  );
}
