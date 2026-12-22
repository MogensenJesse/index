// The folder tree, lazily loaded from the drives down; the open folder's ancestors open automatically. Drives and the
// known folders (home, Desktop, Pictures, ...) carry a coloured icon; right-click for Open, Explorer, Copy path, Pin.
import { useEffect, useMemo, useRef, useState } from "react";
import { dropProps, folderMenu } from "../actions";
import { api, type Folder } from "../api";
import { crumbs } from "../format";
import { GLYPH, Icon, PlaceIcon } from "../icons";
import { useApp } from "../store";

export default function Folders() {
  const folder = useApp((s) => s.folder);
  const open = useApp((s) => s.open);
  const drives = useApp((s) => s.places?.drives);
  const roots = useMemo<Folder[]>(() => (drives ?? []).map((d) => ({ name: d.path.slice(0, 2), path: d.path, hasChildren: true })), [drives]);
  const [children, setChildren] = useState<Record<string, Folder[]>>({});
  const [expanded, setExpanded] = useState<Set<string>>(new Set());
  const current = useRef<HTMLDivElement>(null);
  const scrolledTo = useRef<string | null>(null);
  const listed = useApp((s) => s.folders);
  const loading = useApp((s) => s.loading);
  const error = useApp((s) => s.error);
  const fileJobs = useApp((s) => s.fileJobs);

  // The open folder's subfolders as the grid has them, so one made, renamed or deleted shows here too.
  useEffect(() => {
    if (folder && !loading && !error) setChildren((c) => ({ ...c, [folder]: listed }));
  }, [listed, loading]);

  // Listed again each time a branch opens, what it had shown meanwhile. One that can't be read (no access, a drive that's
  // off) keeps what it had, and is asked again the next time.
  const load = (path: string) => void api.subfolders(path).then((list) => setChildren((c) => ({ ...c, [path]: list })), () => {});
  // Index moved, renamed, made or deleted something, maybe in a branch that isn't the open folder.
  useEffect(() => {
    if (fileJobs) expanded.forEach(load);
  }, [fileJobs]);
  const toggle = (path: string) => {
    if (!expanded.has(path)) load(path);
    setExpanded((e) => {
      const next = new Set(e);
      if (!next.delete(path)) next.add(path);
      return next;
    });
  };

  useEffect(() => {
    if (!folder) return;
    const parents = crumbs(folder).slice(0, -1).map((c) => c.path);
    parents.filter((p) => !children[p]).forEach(load);
    setExpanded((e) => new Set([...e, ...parents]));
  }, [folder]);

  // Once per folder opened, as soon as its row is there (its parents may still be loading); opening another branch of
  // the tree doesn't scroll back.
  useEffect(() => {
    if (!current.current || scrolledTo.current === folder) return;
    current.current.scrollIntoView({ block: "nearest" }); // returns a Promise in new Chromium: not a cleanup
    scrolledTo.current = folder;
  }, [folder, children]);

  const node = (f: Folder, depth: number): React.ReactNode => {
    const isOpen = expanded.has(f.path);
    const kids = children[f.path];
    const isCurrent = f.path === folder;
    return (
      <div key={f.path} role="none">
        <div ref={isCurrent ? current : undefined} role="treeitem" aria-expanded={isOpen} aria-selected={isCurrent}
          className={"list-item tree-row" + (isCurrent ? " current" : "")} data-folder={f.path} style={{ "--depth": depth } as React.CSSProperties} {...dropProps(f.path)}
          onContextMenu={(e) => (e.preventDefault(), useApp.getState().setMenu({ x: e.clientX, y: e.clientY, items: folderMenu(f.path) }))}>
          <button className={`twisty${!f.hasChildren || (kids && !kids.length) ? " leaf" : ""}`} tabIndex={-1} aria-label={isOpen ? "Collapse" : "Expand"}
            onClick={() => toggle(f.path)}>
            <Icon glyph={isOpen ? GLYPH.chevronDown : GLYPH.chevronRight} />
          </button>
          <button className="tree-name" onClick={() => open(f.path)} onDoubleClick={() => toggle(f.path)}>
            <PlaceIcon path={f.path} />
            {f.name}
          </button>
        </div>
        {isOpen && kids?.map((k) => node(k, depth + 1))}
      </div>
    );
  };

  return <div className="panel tree" role="tree" aria-label="Folders" data-scrollbar>{roots.map((r) => node(r, 0))}</div>;
}
