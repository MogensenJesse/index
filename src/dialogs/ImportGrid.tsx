// Get photos' grid: the card's photos by day, a tick box on each photo and each day; days fold to their heading.
import { useVirtualizer } from "@tanstack/react-virtual";
import { useEffect, useMemo, useRef, useState } from "react";
import type { FileEntry } from "../api";
import { Photo } from "../components/Photo";
import { plural } from "../format";
import { useSize } from "../hooks";
import { GLYPH, Icon } from "../icons";
import type { Day } from "./importPlan";

const TILE = 128; // px, a tile with its name
const GAP = 8;
const HEAD = 36; // px, a day's heading

type Row = { day: Day } | { files: FileEntry[] };

/** The photos by day, a tick box on each and on each day; only the rows in view are drawn. */
export function ImportGrid({ days, picked, toggle }: { days: Day[]; picked: Set<string>; toggle: (paths: string[], on: boolean) => void }) {
  const scroller = useRef<HTMLDivElement>(null);
  const [folded, setFolded] = useState<Set<string>>(new Set()); // days shown as their heading only
  const fold = (key: string) =>
    setFolded((f) => {
      const next = new Set(f);
      if (!next.delete(key)) next.add(key);
      return next;
    });
  const { width } = useSize(scroller);
  const cols = Math.max(1, Math.floor((width - 16 + GAP) / (TILE + GAP)));
  const rows = useMemo<Row[]>(
    () =>
      days.flatMap((day) => [
        { day },
        ...(folded.has(day.key) ? [] : Array.from({ length: Math.ceil(day.files.length / cols) }, (_, i) => ({ files: day.files.slice(i * cols, (i + 1) * cols) }))),
      ]),
    [days, cols, folded],
  );
  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => scroller.current,
    estimateSize: (i) => ("day" in rows[i] ? HEAD : TILE + GAP),
    overscan: 3,
  });
  useEffect(() => virtualizer.measure(), [virtualizer, rows]);
  return (
    <div className="import-grid" ref={scroller} data-scrollbar>
      <div style={{ height: virtualizer.getTotalSize(), position: "relative" }}>
        {virtualizer.getVirtualItems().map((v) => {
          const row = rows[v.index];
          return (
            <div key={v.key} className="import-row" style={{ transform: `translateY(${v.start}px)`, height: v.size }}>
              {"day" in row ? <DayHead day={row.day} picked={picked} toggle={toggle} open={!folded.has(row.day.key)} fold={() => fold(row.day.key)} /> : row.files.map((f) => (
                <label key={f.path} className="pick" title={f.name}>
                  <span className="fit"><Photo file={f} sizes={["thumb"]} /></span>
                  <span className="pick-name">
                    <input type="checkbox" className="check" checked={picked.has(f.path)} onChange={(e) => toggle([f.path], e.target.checked)} />
                    <span>{f.name}</span>
                  </span>
                </label>
              ))}
            </div>
          );
        })}
      </div>
    </div>
  );
}

function DayHead({ day, picked, toggle, open, fold }: { day: Day; picked: Set<string>; toggle: (paths: string[], on: boolean) => void; open: boolean; fold: () => void }) {
  const on = day.files.filter((f) => picked.has(f.path)).length;
  return (
    <div className="day">
      <button className="btn ghost icon sm" aria-expanded={open} title={open ? "Hide this day's photos" : "Show this day's photos"} onClick={fold}>
        <Icon glyph={open ? GLYPH.chevronDown : GLYPH.chevronRight} />
      </button>
      <label>
        <input
          type="checkbox"
          className="check"
          checked={on === day.files.length}
          ref={(el) => void (el && (el.indeterminate = on > 0 && on < day.files.length))}
          onChange={(e) => toggle(day.files.map((f) => f.path), e.target.checked)}
        />
        <span>{day.label}</span>
        <span className="dim">{on === day.files.length ? plural(on, "photo") : `${on} of ${day.files.length}`}</span>
      </label>
    </div>
  );
}
