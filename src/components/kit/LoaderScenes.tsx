// ./src/components/kit/LoaderScenes.tsx
/**
 * The pictures of the loading system: a card that fills as things are found, a grid of game tiles that arrive and settle, package tiles that
 * resolve one by one, a staged stepper and a calm orbit. Pure CSS and SVG (no timers here): each scene is drawn from a `LoaderSnapshot`,
 * changes only transform and opacity, and is decorative: the words and numbers beside it (LiveLoader) carry the same information.
 */
import { useId } from "react";
import { ArrowUp, Check, Minus, Package, ArrowUpCircle } from "lucide-react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { CARD_PIPS, cardPips, packageTiles, shelfBooks, stageItems, updateCells } from "./loaderModel";
import type { LoaderSnapshot } from "./loaderModel";

// One pip is a small rectangle on the card: 6 columns by 8 rows.
const PIP_COLUMNS = 6;
const PIP_W = 14;
const PIP_H = 11;
const PIP_GAP = 2;
const PIP_X = 83;
const PIP_Y = 36;
const SPARKS: Array<[number, number]> = [
  [62, 66],
  [204, 74],
  [54, 124],
  [212, 134],
  [118, 8],
  [150, 186],
];

/** A stylised SD card. Its 48 segments fill, left to right, with a colour per category as things are found; a soft beam scans down it. */
export function CardScene({ snapshot }: { snapshot: LoaderSnapshot }) {
  const id = useId().replace(/:/g, "");
  const pips = cardPips(snapshot, CARD_PIPS);
  return (
    <svg className="ll-card-svg" viewBox="0 0 262 192" focusable="false" aria-hidden="true">
      <defs>
        <linearGradient id={`${id}-beam`} x1="0" x2="1" y1="0" y2="0">
          <stop offset="0" style={{ stopColor: "var(--accent)", stopOpacity: 0 }} />
          <stop offset="0.5" style={{ stopColor: "var(--accent)", stopOpacity: 0.85 }} />
          <stop offset="1" style={{ stopColor: "var(--accent)", stopOpacity: 0 }} />
        </linearGradient>
        <clipPath id={`${id}-clip`}>
          <rect x={PIP_X - 3} y={PIP_Y - 3} width={PIP_COLUMNS * (PIP_W + PIP_GAP) + 4} height={8 * (PIP_H + PIP_GAP) + 4} rx="3" />
        </clipPath>
      </defs>
      <g className="ll-orbit">
        <circle className="ll-orbit-ring" cx="131" cy="96" r="90" />
        <circle className="ll-orbit-dot" cx="131" cy="6" r="3.5" />
      </g>
      {SPARKS.map(([x, y], i) => (
        <circle className="ll-spark" key={i} cx={x} cy={y} r="2" style={{ animationDelay: `${i * 520}ms` }} />
      ))}
      <path className="ll-card-body" d="M76 10 H170 L192 32 V176 a6 6 0 0 1 -6 6 H76 a6 6 0 0 1 -6 -6 V16 a6 6 0 0 1 6 -6 Z" />
      <rect className="ll-card-notch" x="66" y="52" width="5" height="14" rx="2" />
      <rect className="ll-card-label" x="80" y="18" width="62" height="6" rx="3" />
      <g>
        {pips.map((kind, i) => (
          <rect
            key={i}
            className="ll-pip"
            data-kind={kind ?? "none"}
            data-on={kind === null ? "false" : "true"}
            x={PIP_X + (i % PIP_COLUMNS) * (PIP_W + PIP_GAP)}
            y={PIP_Y + Math.floor(i / PIP_COLUMNS) * (PIP_H + PIP_GAP)}
            width={PIP_W}
            height={PIP_H}
            rx="2.5"
          />
        ))}
      </g>
      <g clipPath={`url(#${id}-clip)`}>
        <rect className="ll-beam" x={PIP_X - 3} y={PIP_Y - 3} width={PIP_COLUMNS * (PIP_W + PIP_GAP) + 4} height="5" fill={`url(#${id}-beam)`} />
      </g>
      <g>
        {Array.from({ length: 8 }, (_, i) => (
          <rect className="ll-contact" key={i} x={84 + i * 12} y="152" width="7" height="22" rx="1.5" style={{ animationDelay: `${i * 140}ms` }} />
        ))}
      </g>
    </svg>
  );
}

/**
 * A shelf: every title found stands on it as a book (its own cover when the engine sends one, a neutral spine otherwise), arriving from the
 * right and settling, the oldest making room. An update or extra carries a small mark at its foot. Empty until the first title is found.
 */
export function LibraryScene({ snapshot }: { snapshot: LoaderSnapshot }) {
  const books = shelfBooks(snapshot);
  return (
    <div className="ll-shelf">
      <div className="ll-books">
        {books.map((book) => (
          <span className="ll-book" key={book.id} data-hue={book.hue} data-tall={book.tall} data-kind={book.kind}>
            {book.cover ? <img src={book.cover} alt="" draggable={false} /> : <i className="ll-book-band" />}
            {book.kind !== "game" ? <b className="ll-book-mark">{book.kind === "update" ? <ArrowUpCircle size={12} strokeWidth={2.25} /> : <Package size={12} strokeWidth={2.25} />}</b> : null}
          </span>
        ))}
      </div>
      <div className="ll-plank" />
    </div>
  );
}

const CELL_ICON = { current: Check, update: ArrowUp, missing: Minus, checked: Check } as const;

/**
 * Package tiles with their names: each package that has an answer appears as a tile that says which package it is and how it came out (a tick,
 * an arrow or a dash). Before any names are known (only counts), the anonymous cells stand in.
 */
export function UpdatesScene({ snapshot }: { snapshot: LoaderSnapshot }) {
  const tiles = packageTiles(snapshot);
  if (tiles.length === 0) {
    const cells = updateCells(snapshot);
    return (
      <div className="ll-cells">
        {cells.map((state, i) => {
          const Icon = state === "pending" ? null : CELL_ICON[state];
          return (
            <span className="ll-cell" key={i} data-state={state} style={{ ["--cell-delay" as string]: `${(i % 6) * 90}ms` }}>
              {Icon ? <Icon size={16} strokeWidth={2.25} /> : <i className="ll-cell-dot" />}
            </span>
          );
        })}
      </div>
    );
  }
  return (
    <ul className="ll-packs">
      {tiles.map((tile) => {
        const Icon = CELL_ICON[tile.state];
        return (
          <li className="ll-pack" key={tile.id} data-state={tile.state}>
            <span className="ll-pack-mark">
              <Icon size={14} strokeWidth={2.5} />
            </span>
            <span className="ll-pack-name">{tile.label}</span>
          </li>
        );
      })}
    </ul>
  );
}

/** A staged stepper: done, doing and waiting steps joined by a line that flows while the current step runs. */
export function StagesScene({ snapshot, labels }: { snapshot: LoaderSnapshot; labels?: string[] }) {
  const items = stageItems(snapshot, labels);
  const long = items.some((item) => item.label.length > 14) || items.length > 5;
  return (
    <ol className="ll-stages" data-layout={long ? "list" : "row"} style={{ ["--stages" as string]: items.length }}>
      {items.map((item, i) => (
        <li className="ll-stage" key={`${i}-${item.label}`} data-state={item.state} aria-current={item.state === "doing" ? "step" : undefined}>
          <span className="ll-node" aria-hidden="true">
            {item.state === "done" ? <Check size={15} strokeWidth={2.5} /> : <span className="ll-node-num">{i + 1}</span>}
          </span>
          {i < items.length - 1 ? (
            <span className="ll-link" aria-hidden="true">
              <i />
            </span>
          ) : null}
          <span className="ll-stage-label">
            {item.label}
            <span className="sr-only"> ({t(`loader.stage.${item.state}` as StringKey)})</span>
          </span>
        </li>
      ))}
    </ol>
  );
}

/** A single wait with no structure to show: two dots orbiting a soft glow. */
export function BarScene() {
  return (
    <svg className="ll-bar-svg" viewBox="0 0 120 72" focusable="false" aria-hidden="true">
      <circle className="ll-glow" cx="60" cy="36" r="13" />
      <circle className="ll-ring ll-ring-a" cx="60" cy="36" r="24" />
      <circle className="ll-ring ll-ring-b" cx="60" cy="36" r="33" />
      <g className="ll-orbit-a">
        <circle className="ll-orbit-dot" cx="60" cy="12" r="3.2" />
      </g>
      <g className="ll-orbit-b">
        <circle className="ll-orbit-dot ll-orbit-dot-soft" cx="60" cy="3" r="2.6" />
      </g>
    </svg>
  );
}
