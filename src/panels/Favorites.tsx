// Favorites: pinned folders, in the order you put them. Pin a folder from its right-click menu (tree, grid, or the grid's
// empty space for the open folder), or with the button here.
import { dropProps, folderMenu } from "../actions";
import { crumbs } from "../format";
import { GLYPH, Icon, PlaceIcon } from "../icons";
import { useApp } from "../store";

export default function Favorites() {
  const pinned = useApp((s) => s.pinned);
  const folder = useApp((s) => s.folder);
  const { open, setMenu, togglePin, movePin } = useApp.getState();
  const pin = folder && !pinned.includes(folder) && (
    <button className="btn ghost sm pin" onClick={() => togglePin(folder)}>
      <Icon glyph={GLYPH.pin} /> Pin this folder
    </button>
  );

  if (!pinned.length)
    return (
      <div className="panel empty-state">
        <Icon glyph={GLYPH.star} />
        <strong>No favorites yet</strong>
        <span>Right-click a folder and choose Pin to Favorites.</span>
        {pin}
      </div>
    );
  return (
    <div className="panel favorites" data-scrollbar>
      {pinned.map((path, i) => {
        const [name, parent] = crumbs(path).slice(-2).reverse();
        return (
          <button key={path} className={"list-item" + (path === folder ? " current" : "")} title={path} data-folder={path} onClick={() => open(path)} {...dropProps(path)}
            onContextMenu={(e) => {
              e.preventDefault();
              setMenu({ x: e.clientX, y: e.clientY, items: [
                ...folderMenu(path),
                { label: "Move up", run: () => movePin(path, -1), disabled: i === 0 },
                { label: "Move down", run: () => movePin(path, 1), disabled: i === pinned.length - 1 },
              ] });
            }}>
            <PlaceIcon path={path} />
            <span className="value">{name.name}</span>
            {parent && <span className="count">{parent.name}</span>}
          </button>
        );
      })}
      {pin}
    </div>
  );
}
