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

/** The space map needs to tell games apart, so it uses eight quiet series colours from the tokens (never the status colours). */
export function colourFor(index: number): string {
  return `var(--series-${(index % 8) + 1})`;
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
          const background = seg.kind === "free" ? "transparent" : seg.kind === "other" ? "var(--control-border)" : colourFor(index);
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
            <span className="space-bar-dot" style={{ background: seg.kind === "other" ? "var(--control-border)" : colourFor(index) }} />
            {seg.label} · {formatBytes(seg.bytes)}
          </span>
        ))}
        {segments.filter((s) => s.kind === "free").map((seg) => (
          <span className="space-bar-key" key={seg.id}>
            <span className="space-bar-dot" style={{ background: "var(--sunken)", border: "1px solid var(--control-border)" }} />
            {t("room.space.free")} · {formatBytes(seg.bytes)}
          </span>
        ))}
      </div>
    </div>
  );
}
