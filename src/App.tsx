import { Component, useEffect, type ReactNode } from "react";
import { DockviewReact, themeDark, type IDockviewPanelProps } from "dockview-react";
import "dockview-react/dist/styles/dockview.css";
import { api } from "./api";
import { ContextMenu, PasteDialog, editKey } from "./Edit";
import { RenameDialog, StackDialog } from "./Organize";
import { initLayout } from "./layout";
import { chosenNow, useApp } from "./store";
import Toolbar from "./Toolbar";
import Loupe from "./Loupe";
import Folders from "./panels/Folders";
import Content from "./panels/Content";
import Preview from "./panels/Preview";
import Filter from "./panels/Filter";
import Metadata from "./panels/Metadata";
import Style from "./panels/Style";

/** A crash in one panel shows in that panel, instead of blanking the whole window. */
class PanelBoundary extends Component<{ children: ReactNode }, { error: Error | null }> {
  state = { error: null as Error | null };
  static getDerivedStateFromError(error: Error) {
    return { error };
  }
  render() {
    if (!this.state.error) return this.props.children;
    return (
      <div className="panel empty">
        <p>
          This panel hit an error: {this.state.error.message}{" "}
          <button className="link" onClick={() => this.setState({ error: null })}>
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

const theme = { ...themeDark, gap: 6 }; // spaced panels over the Mica background; colours in styles.css

export default function App() {
  const loupe = useApp((s) => s.loupe);
  useEffect(() => {
    // The folder from last time, else Pictures; a folder an older version kept here only counts as a hint.
    const saved = useApp.getState().folder;
    useApp.setState({ folder: null });
    api.startFolder(saved).then((f) => {
      if (f) useApp.getState().open(f);
    });
    const off = api.onCacheChanged(() => useApp.getState().refresh());
    const offDownload = api.onDownload((e) => useApp.getState().onDownload(e));
    const keys = (e: KeyboardEvent) => {
      const s = useApp.getState();
      if (editKey(e)) return;
      if (e.altKey && e.key === "ArrowLeft") s.goBack();
      else if (e.altKey && e.key === "ArrowRight") s.goForward();
      else if (e.key === "F5" || (e.ctrlKey && e.key === "r")) s.refresh(); // instead of reloading the page
      else return;
      e.preventDefault();
    };
    // The mouse's back (3) and forward (4) buttons, like the arrows and Alt+Left/Right.
    const mouse = (e: MouseEvent) => {
      if (e.button === 3) useApp.getState().goBack();
      else if (e.button === 4) useApp.getState().goForward();
      else return;
      e.preventDefault();
    };
    window.addEventListener("keydown", keys);
    window.addEventListener("mouseup", mouse);
    // "Download selected": the chosen online-only photos download, instead of whatever was still waiting.
    const offSelect = useApp.subscribe((s, prev) => {
      if (s.downloadMode === "selected" && s.selected !== prev.selected)
        s.queueDownloads(chosenNow().filter((f) => f.online && f.media).map((f) => f.path));
    });
    return () => {
      window.removeEventListener("keydown", keys);
      window.removeEventListener("mouseup", mouse);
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
      {loupe && <Loupe />}
      <ContextMenu />
      <PasteDialog />
      <RenameDialog />
      <StackDialog />
    </div>
  );
}
