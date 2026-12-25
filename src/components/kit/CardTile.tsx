// ./src/components/kit/CardTile.tsx
/**
 * The card as an object: a small memory card picture inside a capacity ring, its name, how much room is left in plain words and one health chip.
 * `CardTile` is only the look; the sidebar's `CardSwitcher` brings the data (the list of cards, the chosen one) and the picker.
 */
import { useId } from "react";
import type { ReactNode } from "react";
import { t } from "../../i18n";

/** A microSD card, drawn with the theme's colours (the body is the accent, the contacts are gold). Decorative: the card's name is always written beside it. */
export function CardArt({ size = 28 }: { size?: number }) {
  return (
    <svg className="card-art" width={size} height={size} viewBox="0 0 32 32" aria-hidden="true" focusable="false">
      <path className="card-art-body" d="M9 3h11.5L26 8.5V27a2 2 0 0 1-2 2H9a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2Z" />
      <rect className="card-art-label" x="11" y="8" width="11" height="8" rx="1.5" />
      <path className="card-art-contacts" d="M10.5 22h2v5h-2zM14 22h2v5h-2zM17.5 22h2v5h-2zM21 22h2v5h-2z" />
    </svg>
  );
}

/** A ring that fills as the card does. `percent` is how much is used (0 to 100); null (the card is not open) draws only the track. */
export function CapacityRing({ percent, children }: { percent: number | null; children?: ReactNode }) {
  const used = percent === null ? 0 : Math.max(0, Math.min(100, percent));
  const gradient = `ring-grad-${useId().replace(/:/g, "")}`;
  return (
    <span className="capacity-ring" data-full={used >= 90 ? "true" : undefined} role="img" aria-label={percent === null ? t("card.ring.unknown") : t("card.ring.used", { percent: Math.round(used) })}>
      <svg viewBox="0 0 44 44" focusable="false" aria-hidden="true">
        <defs>
          <linearGradient id={gradient} gradientUnits="userSpaceOnUse" x1="3" y1="3" x2="41" y2="41">
            <stop offset="0" className="ring-stop-a" />
            <stop offset="1" className="ring-stop-b" />
          </linearGradient>
        </defs>
        <circle className="ring-track" cx="22" cy="22" r="19" />
        {percent !== null && used > 0 ? <circle className="ring-fill" cx="22" cy="22" r="19" pathLength="100" strokeDasharray={`${used} ${100 - used}`} stroke={`url(#${gradient})`} /> : null}
      </svg>
      <span className="ring-center" aria-hidden="true">
        {children}
      </span>
    </span>
  );
}

export interface CardTileProps {
  /** The picker (a select whose chosen option is the card's name) and the refresh button. */
  picker: ReactNode;
  /** The card's role in words ("Test card"). */
  kind?: string;
  /** 0 to 100, or null when the card is not open. */
  usedPercent: number | null;
  /** "41.2 GB free of 62.5 GB" (a text, or a counting number built into one). */
  space: ReactNode;
  /** The health chip. */
  health?: ReactNode;
  /** A quiet extra chip ("Look only"). */
  extra?: ReactNode;
}

export function CardTile({ picker, kind, usedPercent, space, health, extra }: CardTileProps) {
  return (
    <section className="card-tile" aria-label={t("card.tile.label")}>
      <div className="card-tile-top">
        <CapacityRing percent={usedPercent}>
          <CardArt />
        </CapacityRing>
        <div className="card-tile-id">
          {kind ? <span className="card-tile-role">{kind}</span> : null}
          {picker}
        </div>
      </div>
      <p className="card-tile-space">{space}</p>
      {health || extra ? (
        <div className="card-tile-chips">
          {health}
          {extra}
        </div>
      ) : null}
    </section>
  );
}
