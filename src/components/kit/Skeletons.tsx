// ./src/components/kit/Skeletons.tsx
/**
 * Small loaders: the inline ring for buttons and panels, and skeleton rows that are built from the real rows' own grid and classes, so what
 * loads in is exactly where the placeholder was and nothing jumps. The soft sheen is a CSS band (transform only); with reduced motion the
 * bars are still. Every skeleton says what it is loading in words (an accessible name and a visible caption where there is room).
 */
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { useLoaderAttrs } from "./loaderModel";

/** A small ring with a travelling arc, and words. `hideLabel` keeps the words for screen readers only (inside a button that already says what it does). */
export function InlineLoader({ label, hideLabel = false, size = "md" }: { label?: string; hideLabel?: boolean; size?: "sm" | "md" }) {
  const attrs = useLoaderAttrs();
  return (
    <span className="inline-loader" data-size={size} role="status" {...attrs}>
      <svg className="il-ring" viewBox="0 0 24 24" focusable="false" aria-hidden="true">
        <circle className="il-track" cx="12" cy="12" r="9" />
        <circle className="il-arc" cx="12" cy="12" r="9" pathLength="100" />
      </svg>
      <span className={hideLabel ? "sr-only" : "il-label"}>{label ?? t("loader.working")}</span>
    </span>
  );
}

export type SkeletonKind = "games" | "found" | "sources" | "plain" | "care" | "areas";

const LABEL: Record<SkeletonKind, StringKey> = { games: "loader.skeleton.games", found: "loader.skeleton.found", sources: "loader.skeleton.sources", plain: "loader.skeleton.plain", care: "loader.skeleton.care", areas: "loader.skeleton.care" };

/** Each row's bars get a different width so the list looks like text, not a ruler; the same widths every time (no random flicker). */
const WIDTHS = [62, 48, 71, 55, 66, 44, 58, 69];
const bar = (row: number, shift = 0) => ({ width: `${WIDTHS[(row + shift) % WIDTHS.length]}%` });

function GamesRow({ row }: { row: number }) {
  // The same elements, in the same order, with the same grid and column classes as GameRow, so every width rule of the real list applies.
  return (
    <div className="game-row sk-row" aria-hidden="true" style={{ ["--sk-i" as string]: row }}>
      <span className="kit-art sk-bar" data-size="sm" />
      <span className="game-row-main">
        <span className="sk-bar sk-line" style={bar(row)} />
        <span className="sk-bar sk-line sk-line-sub" style={bar(row, 3)} />
      </span>
      <span className="game-cell game-col-version">
        <span className="sk-bar sk-line sk-short" />
      </span>
      <span className="game-cell game-col-storage">
        <span className="sk-bar sk-line sk-mid" />
      </span>
      <span className="game-cell num">
        <span className="sk-bar sk-line sk-short" />
      </span>
      <span className="game-cell game-col-status">
        <span className="sk-bar sk-line sk-mid" />
      </span>
      <span className="sk-fav" />
    </div>
  );
}

function FoundRow({ row }: { row: number }) {
  return (
    <li className="found-item sk-row" aria-hidden="true" style={{ ["--sk-i" as string]: row }}>
      <div className="found-label">
        <span className="sk-box sk-bar" />
        <span className="kit-art sk-bar" data-size="sm" />
        <span className="found-text">
          <span className="sk-bar sk-line" style={bar(row)} />
          <span className="sk-bar sk-line sk-line-sub" style={bar(row, 4)} />
        </span>
      </div>
      <span className="sk-bar sk-pill" />
      <span className="found-size">
        <span className="sk-bar sk-line sk-short" />
      </span>
    </li>
  );
}

function SourceRow({ row }: { row: number }) {
  return (
    <li className="source-item sk-row" aria-hidden="true" style={{ ["--sk-i" as string]: row }}>
      <div className="source-label">
        <span className="sk-box sk-bar" />
        <span className="found-text">
          <span className="sk-bar sk-line" style={bar(row)} />
          <span className="sk-bar sk-line sk-line-sub" style={bar(row, 2)} />
        </span>
      </div>
    </li>
  );
}

/** A My SD row: the same grid as `.care-row` (picture, two lines, version, status, action), so the real row lands exactly where the bars were. */
function CareRow({ row }: { row: number }) {
  return (
    <li className="care-row sk-row" aria-hidden="true" style={{ ["--sk-i" as string]: row }}>
      <span className="care-icon sk-bar" />
      <span className="care-main">
        <span className="sk-bar sk-line" style={bar(row)} />
        <span className="sk-bar sk-line sk-line-sub" style={bar(row, 3)} />
      </span>
      <span className="care-version">
        <span className="sk-bar sk-line sk-short" />
      </span>
      <span className="care-status">
        <span className="sk-bar sk-line sk-mid" />
      </span>
      <span className="care-action" />
    </li>
  );
}

/** A My SD status row: the same grid as `.care-area-head` (name, one line, verdict, button), so the real row lands exactly where the bars were. */
function AreaSkeleton({ row }: { row: number }) {
  return (
    <li className="care-area sk-row" aria-hidden="true" style={{ ["--sk-i" as string]: row }}>
      <div className="care-area-head">
        <span className="care-area-name">
          <span className="sk-bar sk-line sk-mid" />
        </span>
        <span className="care-area-state">
          <span className="sk-bar sk-line sk-mid" />
        </span>
        <span className="care-area-sum">
          <span className="sk-bar sk-line" style={bar(row)} />
        </span>
        <span className="care-area-act" />
      </div>
    </li>
  );
}

function PlainRow({ row }: { row: number }) {
  return (
    <div className="sk-plain sk-row" aria-hidden="true" style={{ ["--sk-i" as string]: row }}>
      <span className="sk-bar sk-line" style={bar(row)} />
      <span className="sk-bar sk-line sk-line-sub" style={bar(row, 5)} />
    </div>
  );
}

/** Placeholder rows shaped like the real list they stand in for. `count` is small on purpose (the real list is windowed, so the placeholder is too). */
export function SkeletonRows({ kind = "plain", count = 6, label }: { kind?: SkeletonKind; count?: number; label?: string }) {
  const attrs = useLoaderAttrs();
  const rows = Array.from({ length: count }, (_, i) => i);
  const name = label ?? t(LABEL[kind]);
  if (kind === "games") {
    return (
      <div className="game-scroll sk-list" data-kind="games" role="status" aria-label={name} aria-busy="true" {...attrs}>
        <div className="game-list">
          {rows.map((row) => (
            <GamesRow key={row} row={row} />
          ))}
        </div>
      </div>
    );
  }
  if (kind === "care") {
    return (
      <ul className="care-list sk-list" data-kind="care" role="status" aria-label={name} aria-busy="true" {...attrs}>
        {rows.map((row) => (
          <CareRow key={row} row={row} />
        ))}
      </ul>
    );
  }
  if (kind === "areas") {
    return (
      <ul className="care-areas sk-list" data-kind="areas" role="status" aria-label={name} aria-busy="true" {...attrs}>
        {rows.map((row) => (
          <AreaSkeleton key={row} row={row} />
        ))}
      </ul>
    );
  }
  if (kind === "found" || kind === "sources") {
    return (
      <ul className={kind === "found" ? "found-list sk-list" : "source-list sk-list"} data-kind={kind} role="status" aria-label={name} aria-busy="true" {...attrs}>
        {rows.map((row) => (kind === "found" ? <FoundRow key={row} row={row} /> : <SourceRow key={row} row={row} />))}
      </ul>
    );
  }
  return (
    <div className="sk-list sk-plain-list" data-kind="plain" role="status" aria-label={name} aria-busy="true" {...attrs}>
      {rows.map((row) => (
        <PlainRow key={row} row={row} />
      ))}
    </div>
  );
}

/** The old one-block placeholder, kept as a name so existing screens keep working: it is now a few plain rows (about 3.5 rem each). */
export function Skeleton({ height = 120, label }: { height?: number; label?: string }) {
  return <SkeletonRows kind="plain" count={Math.max(2, Math.min(8, Math.round(height / 56)))} label={label} />;
}
