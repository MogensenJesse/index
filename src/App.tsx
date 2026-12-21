// The window: the title bar, the dockview panels, and what floats over them (loupe, menu, dialogs, notices).
import { Component, useEffect, type ReactNode } from "react";
import { DockviewDefaultTab, DockviewReact, themeDark, type IDockviewPanelHeaderProps, type IDockviewPanelProps } from "dockview-react";
import "dockview-react/dist/styles/dockview.css";
import { ContextMenu } from "./components/ContextMenu";
import Loupe from "./components/Loupe";
import { Notice } from "./components/Notice";
import { Tooltip } from "./components/Tooltip";
import { Tabs } from "./components/Tabs";
import Toolbar from "./components/Toolbar";
import { PasteDialog } from "./dialogs/PasteDialog";
import { RenameDialog } from "./dialogs/RenameDialog";
import { ImportDialog } from "./dialogs/ImportDialog";
import { StackDialog } from "./dialogs/StackDialog";
import { UpdateDialog } from "./dialogs/UpdateDialog";
import { HistoryDialog } from "./dialogs/HistoryDialog";
import { DiagnosticsDialog } from "./dialogs/DiagnosticsDialog";
import { installShortcuts } from "./keys";
import { initLayout, tabMenu, toggleMaximize } from "./layout";
import Content from "./panels/Content";
import Export from "./panels/Export";
import Favorites from "./panels/Favorites";
import Filter from "./panels/Filter";
import Folders from "./panels/Folders";
import Metadata from "./panels/Metadata";
import Preview from "./panels/Preview";
import Settings from "./panels/Settings";
import Style from "./panels/Style";
import { connect } from "./connect";
import { connectClaude } from "./mcp";
import { useApp } from "./store";
import { checkForUpdate } from "./updates";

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
  settings: guard(Settings),
};

const theme = { ...themeDark, gap: 8 }; // spaced cards on the window background; colours in kit.css (Card)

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
}

export default function App() {
  const loupe = useApp((s) => s.loupe);
  useEffect(() => {
    const [offKeys, off, offClaude] = [installShortcuts(), connect(), connectClaude()];
    // A while after start, out of the way of the first folder; never in a dev build, which a release must not replace
    const later = import.meta.env.DEV ? undefined : setTimeout(() => checkForUpdate(true), 5000);
    return () => (offKeys(), off(), offClaude(), clearTimeout(later));
  }, []);

  return (
    <div className="app">
      <Tabs />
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
      <UpdateDialog />
      <HistoryDialog />
      <DiagnosticsDialog />
      <Notice />
      <Tooltip />
    </div>
  );
}
