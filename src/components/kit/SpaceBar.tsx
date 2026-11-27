// ./src/components/kit/SpaceBar.tsx
/** Segmented space map: one coloured segment per game, "other" and free space, with a plain legend. */
import { t } from "../../i18n";
import { formatBytes } from "../../api/format";

export interface SpaceSegment {
  id: string;
  label: string;
  bytes: number;
  kind: "game" | "other" | "free";
}

const COLOURS = ["#4f8cff", "#8e5bff", "#ff7ad9", "#ff9f43", "#2fbf71", "#00b3a4", "#f9844a", "#577590"];

export function colourFor(index: number): string {
  return COLOURS[index % COLOURS.length];
}

export function SpaceBar({ segments, total, onSelect, maxLegend = 6 }: { segments: SpaceSegment[]; total: number; onSelect?: (id: string) => void; maxLegend?: number }) {
  const used = segments.filter((s) => s.kind !== "free");
  const legend = used.slice(0, maxLegend);
  return (
    <div className="space-bar">
      <div className="space-bar-track" role="img" aria-label={t("common.of", { part: formatBytes(used.reduce((s, x) => s + x.bytes, 0)), whole: formatBytes(total) })}>
        {segments.map((seg, index) => {
          const width = total > 0 ? (seg.bytes / total) * 100 : 0;
          if (width <= 0) return null;
          const background = seg.kind === "free" ? "transparent" : seg.kind === "other" ? "var(--muted)" : colourFor(index);
          const common = { className: "space-bar-seg", "data-free": seg.kind === "free", style: { width: `${width}%`, background }, title: `${seg.label}: ${formatBytes(seg.bytes)}` };
          return seg.kind === "game" && onSelect ? (
            <button key={seg.id} type="button" aria-label={`${seg.label}, ${formatBytes(seg.bytes)}`} onClick={() => onSelect(seg.id)} {...common} />
          ) : (
            <span key={seg.id} {...common} />
          );
        })}
      </div>
      <div className="space-bar-legend">
        {legend.map((seg, index) => (
          <span className="space-bar-key" key={seg.id}>
            <span className="space-bar-dot" style={{ background: seg.kind === "other" ? "var(--muted)" : colourFor(index) }} />
            {seg.label} · {formatBytes(seg.bytes)}
          </span>
        ))}
        {segments.filter((s) => s.kind === "free").map((seg) => (
          <span className="space-bar-key" key={seg.id}>
            <span className="space-bar-dot" style={{ background: "var(--input)", border: "1px solid var(--border)" }} />
            {t("room.space.free")} · {formatBytes(seg.bytes)}
          </span>
        ))}
      </div>
    </div>
  );
}
