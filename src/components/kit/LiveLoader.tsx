// ./src/components/kit/LiveLoader.tsx
/**
 * The one loading component for work that has something to show: a picture that reacts to real progress and discoveries (a card, a game
 * library, update checks, a staged job or a quiet orbit), a slim meter, a live counter and plain words. Nothing here is decoration only:
 * the title, the message, the counts and the legend say everything the picture shows, and a throttled polite live region speaks it.
 */
import { useId } from "react";
import type { ReactNode } from "react";
import { Check, ArrowUp, Minus, CircleAlert, CirclePause } from "lucide-react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import type { DiscoveryResult } from "../../api/types";
import { BarScene, CardScene, LibraryScene, StagesScene, UpdatesScene } from "./LoaderScenes";
import { CARD_KINDS, LIBRARY_KEYS, announcement, counterText, fractionOf, hasRealNumbers, percentOf, updateCounts, useLoaderAttrs, useThrottledText } from "./loaderModel";
import { LoadingStrip } from "./LoadingStrip";
import type { LoaderScene, LoaderSnapshot } from "./loaderModel";

export interface LiveLoaderProps {
  scene: LoaderScene;
  snapshot: LoaderSnapshot;
  /** What is being done, in a few plain words ("Reading your card"). */
  title: string;
  /** A reassuring line under everything ("Please keep the card plugged in."). */
  note?: string;
  /** `sm` is for panels and modals: a shorter picture and no legend. */
  size?: "md" | "sm";
  /** Step names for the staged scene (otherwise the numbered steps seen so far, or plan, prepare, apply, check). */
  stages?: string[];
  /** Buttons (Stop) shown under the loader; the loader never traps focus. */
  actions?: ReactNode;
  /** How often the screen-reader line may change, in milliseconds. */
  announceMs?: number;
  className?: string;
  /**
   * Where the work stands. `working` (default) is the live picture; `done`, `error` and `cancelled` are calm, still endings that keep the last
   * picture, say in words what happened (`stateText`, or the default sentence) and stop moving. A done loader is a check and the result;
   * an error says nothing was changed; a cancelled one says it is safe.
   */
  state?: "working" | "done" | "error" | "cancelled";
  stateText?: string;
}

const RESULT_KEY: Record<DiscoveryResult, StringKey> = { current: "loader.updates.current", update: "loader.updates.update", missing: "loader.updates.missing" };

function Legend({ scene, snapshot }: { scene: LoaderScene; snapshot: LoaderSnapshot }) {
  if (scene === "card") {
    return (
      <ul className="ll-legend" data-scene="card">
        {CARD_KINDS.map((kind) => {
          const count = snapshot.found[kind] ?? 0;
          return (
            <li key={kind} className="ll-key" data-empty={count === 0 ? "true" : undefined}>
              <span className="ll-dot" data-kind={kind} aria-hidden="true" />
              {t(`loader.card.${kind}` as StringKey)}
              <b className="num">{count}</b>
            </li>
          );
        })}
      </ul>
    );
  }
  if (scene === "library") {
    return (
      <ul className="ll-legend ll-stats" data-scene="library">
        {LIBRARY_KEYS.map((key) => (
          <li key={key} className="ll-stat">
            <b className="num">{snapshot.found[key] ?? 0}</b>
            <span>{t(`loader.library.${key}` as StringKey)}</span>
          </li>
        ))}
      </ul>
    );
  }
  if (scene === "updates") {
    const counts = updateCounts(snapshot);
    const sorted = counts.upToDate + counts.updates + counts.missing;
    // Without a breakdown from the engine only "checked" is honest; with one, the three outcomes are shown.
    const rows: Array<{ state: DiscoveryResult | "pending" | "checked"; count: number | null }> =
      sorted === 0 && counts.checked > 0
        ? [
            { state: "checked", count: counts.checked },
            { state: "pending", count: counts.pending },
          ]
        : [
            { state: "current", count: counts.upToDate },
            { state: "update", count: counts.updates },
            { state: "missing", count: counts.missing },
            { state: "pending", count: counts.pending },
          ];
    return (
      <ul className="ll-legend" data-scene="updates">
        {rows
          .filter((row) => row.count !== null)
          .map((row) => (
            <li key={row.state} className="ll-key" data-empty={row.count === 0 ? "true" : undefined}>
              <span className="ll-mark" data-state={row.state} aria-hidden="true">
                {row.state === "current" || row.state === "checked" ? <Check size={12} strokeWidth={3} /> : row.state === "update" ? <ArrowUp size={12} strokeWidth={3} /> : row.state === "missing" ? <Minus size={12} strokeWidth={3} /> : <i className="ll-cell-dot" />}
              </span>
              {t(row.state === "pending" ? "loader.updates.pending" : row.state === "checked" ? "loader.updates.checked" : RESULT_KEY[row.state])}
              <b className="num">{row.count}</b>
            </li>
          ))}
      </ul>
    );
  }
  return null;
}

/** The newest things found, as quiet chips; a chip appears (and is read) once, in the order found. */
function Chips({ scene, snapshot }: { scene: LoaderScene; snapshot: LoaderSnapshot }) {
  if (scene === "stages" || scene === "bar") return null;
  const recent = snapshot.discovered.slice(-3);
  return (
    <ul className="ll-chips" aria-label={t("loader.justFound")}>
      {recent.map((item) => (
        <li className="ll-chip" key={item.id} data-result={item.result}>
          {item.result ? t("loader.chip.result", { name: item.label, result: t(RESULT_KEY[item.result]) }) : item.label}
        </li>
      ))}
    </ul>
  );
}

export function LiveLoader({ scene, snapshot, title, note, size = "md", stages, actions, announceMs = 4000, className, state = "working", stateText }: LiveLoaderProps) {
  const titleId = useId();
  const attrs = useLoaderAttrs();
  const fraction = fractionOf(snapshot);
  const percent = percentOf(snapshot);
  const counter = counterText(snapshot, scene);
  const spoken = useThrottledText(announcement(snapshot, scene), announceMs);
  const settled = state !== "working";
  const message = settled ? (stateText ?? t(`loader.state.${state}` as StringKey)) : snapshot.message || t("common.loading");
  // A scene that draws counts waits for the first real number: before that (or when the engine never sends any) the slim strip says what is
  // happening in words, instead of a block of empty tiles and zeros.
  if (!settled && (scene === "card" || scene === "library" || scene === "updates") && !hasRealNumbers(snapshot)) {
    return <LoadingStrip className={className} snapshot={snapshot} title={title} slowNote={note} actions={actions} />;
  }
  return (
    <section className={className ? `live-loader ${className}` : "live-loader"} data-scene={scene} data-size={size} data-state={state} data-badge={attrs["data-motion"]} aria-busy={!settled} aria-labelledby={titleId} {...attrs} data-motion={settled ? "still" : attrs["data-motion"]}>
      <div className="ll-aurora" aria-hidden="true" />
      <header className="ll-head">
        <h3 className="ll-title" id={titleId}>
          {settled ? (
            <span className="ll-state-badge" data-state={state} aria-hidden="true">
              {state === "done" ? <Check size={15} strokeWidth={2.5} /> : state === "error" ? <CircleAlert size={15} strokeWidth={2.25} /> : <CirclePause size={15} strokeWidth={2.25} />}
            </span>
          ) : null}
          {title}
        </h3>
        {counter ? <span className="ll-count num">{counter}</span> : null}
      </header>
      {scene === "stages" ? (
        <StagesScene snapshot={snapshot} labels={stages} />
      ) : (
        <div className="ll-scene" aria-hidden="true">
          {scene === "card" ? <CardScene snapshot={snapshot} /> : null}
          {scene === "library" ? <LibraryScene snapshot={snapshot} /> : null}
          {scene === "updates" ? <UpdatesScene snapshot={snapshot} /> : null}
          {scene === "bar" ? <BarScene /> : null}
        </div>
      )}
      <div
        className="ll-meter"
        role="progressbar"
        aria-labelledby={titleId}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={percent ?? undefined}
        aria-valuetext={percent !== null ? t("a11y.progress", { percent }) : message}
        data-determinate={fraction !== null || state === "done" ? "true" : "false"}
      >
        <span className="ll-meter-fill" style={fraction !== null || state === "done" ? { transform: `scaleX(${state === "done" ? 1 : fraction})` } : undefined} />
      </div>
      <p className="ll-message">{message}</p>
      {size === "md" ? <Legend scene={scene} snapshot={snapshot} /> : null}
      {size === "md" ? <Chips scene={scene} snapshot={snapshot} /> : null}
      <p className="sr-only" role="status" aria-live="polite">
        {spoken}
      </p>
      {note ? <p className="ll-note">{note}</p> : null}
      {actions ? <div className="ll-actions">{actions}</div> : null}
    </section>
  );
}
