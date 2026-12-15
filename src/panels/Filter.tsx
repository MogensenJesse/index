// Bridge-style filters: tick values to narrow the grid. Counts are for the whole folder.
import { useMemo } from "react";
import { AI_UPDATE, FACETS, LABEL_COLORS, LABELS, type Facet } from "../arrange";
import { plural } from "../format";
import { useApp, useVisible } from "../store";

/** hide: values not listed (the rest of the folder, when only some photos are worth finding). */
const SECTIONS: { facet: Facet; title: string; order: string[]; hide?: string[] }[] = [
  { facet: "label", title: "Labels", order: [...LABELS, "No label"] },
  { facet: "rating", title: "Ratings", order: ["★★★★★", "★★★★", "★★★", "★★", "★", "No rating", "Rejected"] },
  { facet: "type", title: "File type", order: [] },
  { facet: "orientation", title: "Orientation", order: ["Landscape", "Portrait", "Square", "Unknown"] },
  { facet: "ai", title: "Camera Raw", order: [AI_UPDATE], hide: ["Up to date"] },
];

const rank = (order: string[], value: string) => (order.includes(value) ? order.indexOf(value) : order.length);

export default function Filter() {
  const files = useApp((s) => s.files);
  const filters = useApp((s) => s.filters);
  const shown = useVisible().length;
  const counts = useMemo(() => {
    const out = {} as Record<Facet, Map<string, number>>;
    for (const { facet } of SECTIONS) {
      const m = new Map<string, number>();
      for (const f of files) m.set(FACETS[facet](f), (m.get(FACETS[facet](f)) ?? 0) + 1);
      out[facet] = m;
    }
    return out;
  }, [files]);

  if (!files.length) return <div className="panel empty-state">No photos to filter</div>;
  const { toggleFilter, clearFilters } = useApp.getState();
  const active = Object.values(filters).some((v) => v.length);
  return (
    <div className="panel filters" data-scrollbar>
      <div className="section-head note">
        <span>{active ? `${shown} of ${files.length} shown` : plural(files.length, "file")}</span>
        {active && (
          <button className="btn link" onClick={clearFilters}>
            Clear
          </button>
        )}
      </div>
      {SECTIONS.map(({ facet, title, order, hide = [] }) => {
        // Ticked values show even when no file has them (a remembered filter), so they can be unticked.
        const values = [...new Set([...counts[facet].keys(), ...filters[facet]])].filter((v) => !hide.includes(v));
        return values.length > 0 && (
        <section key={facet}>
          <h3 className="t-caption">{title}</h3>
          {values
            .sort((a, b) => rank(order, a) - rank(order, b) || a.localeCompare(b))
            .map((value) => {
              const on = filters[facet].includes(value);
              return (
                <button
                  key={value}
                  className="list-item filter-row"
                  role="checkbox"
                  aria-checked={on}
                  onClick={() => toggleFilter(facet, value)}
                >
                  <span className="check" />
                  {facet === "label" && LABEL_COLORS[value] && <span className="dot" style={{ background: LABEL_COLORS[value] }} />}
                  <span className="value">{value}</span>
                  <span className="count">{counts[facet].get(value) ?? 0}</span>
                </button>
              );
            })}
        </section>
        );
      })}
    </div>
  );
}
