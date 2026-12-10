// The folder tree, lazily loaded from the drives down; the open folder's ancestors open automatically.
import { useEffect, useRef, useState } from "react";
import { api, type Folder } from "../api";
import { crumbs } from "../format";
import { GLYPH, Icon } from "../icons";
import { useApp } from "../store";

export default function Folders() {
  const folder = useApp((s) => s.folder);
  const open = useApp((s) => s.open);
  const [roots, setRoots] = useState<Folder[]>([]);
  const [children, setChildren] = useState<Record<string, Folder[]>>({});
  const [expanded, setExpanded] = useState<Set<string>>(new Set());
  const requested = useRef(new Set<string>());
  const current = useRef<HTMLDivElement>(null);

  const load = (path: string) => {
    if (requested.current.has(path)) return;
    requested.current.add(path);
    api.subfolders(path)
      .catch(() => [] as Folder[]) // no access, disconnected drive, ...
      .then((list) => setChildren((c) => ({ ...c, [path]: list })));
  };
  const toggle = (path: string) => {
    load(path);
    setExpanded((e) => {
      const next = new Set(e);
      if (!next.delete(path)) next.add(path);
      return next;
    });
  };

  useEffect(() => {
    api.drives().then((d) => setRoots(d.map((p) => ({ name: p.slice(0, 2), path: p, hasChildren: true }))));
  }, []);

  useEffect(() => {
    if (!folder) return;
    const parents = crumbs(folder).slice(0, -1).map((c) => c.path);
    parents.forEach(load);
    setExpanded((e) => new Set([...e, ...parents]));
  }, [folder]);

  useEffect(() => {
    current.current?.scrollIntoView({ block: "nearest" }); // returns a Promise in new Chromium: not a cleanup
  }, [folder, children]);

  const node = (f: Folder, depth: number): React.ReactNode => {
    const isOpen = expanded.has(f.path);
    const kids = children[f.path];
    const isCurrent = f.path === folder;
    return (
      <div key={f.path} role="none">
        <div ref={isCurrent ? current : undefined} role="treeitem" aria-expanded={isOpen} aria-selected={isCurrent}
          className={"list-item tree-row" + (isCurrent ? " current" : "")} style={{ paddingLeft: 6 + depth * 14 }}>
          <button className="twisty" tabIndex={-1} aria-label={isOpen ? "Collapse" : "Expand"}
            style={{ visibility: !f.hasChildren || (kids && !kids.length) ? "hidden" : undefined }} onClick={() => toggle(f.path)}>
            <Icon glyph={isOpen ? GLYPH.chevronDown : GLYPH.chevronRight} />
          </button>
          <button className="tree-name" onClick={() => open(f.path)} onDoubleClick={() => toggle(f.path)}>
            {f.name}
          </button>
        </div>
        {isOpen && kids?.map((k) => node(k, depth + 1))}
      </div>
    );
  };

  return <div className="panel tree" role="tree" aria-label="Folders">{roots.map((r) => node(r, 0))}</div>;
}
