// ./src/components/kit/GameViews.tsx
/** GameCard, GameRow and the hand-windowed GameGrid (renders only what is on screen, so 1000+ games stay smooth). */
import { useEffect, useMemo, useRef, useState } from "react";
import { AlertTriangle, ArrowUpCircle, Package, Star } from "lucide-react";
import { t } from "../../i18n";
import { formatBytes, relativeTime } from "../../api/format";
import type { Game } from "../../api/types";
import { Badge, GameArt, StorageChip } from "./basics";

export function GameBadges({ game }: { game: Game }) {
  return (
    <>
      {game.update ? (
        <Badge tone="info" icon={<ArrowUpCircle size={13} aria-hidden="true" />}>
          {t("games.badge.update")}
        </Badge>
      ) : null}
      {game.extraMissing > 0 || game.parts.some((p) => p.kind === "extra") ? (
        <Badge tone="neutral" icon={<Package size={13} aria-hidden="true" />}>
          {t("games.badge.extra")}
        </Badge>
      ) : null}
      {game.problems.length > 0 ? (
        <Badge tone="warn" icon={<AlertTriangle size={13} aria-hidden="true" />}>
          {t("games.badge.problem")}
        </Badge>
      ) : null}
    </>
  );
}

interface ItemProps {
  game: Game;
  favourite: boolean;
  onOpen: (game: Game) => void;
  onToggleFavourite: (game: Game) => void;
  /** Multi-select mode: a checkbox per game, and a click picks instead of opening. */
  selecting?: boolean;
  selected?: boolean;
  onToggleSelect?: (game: Game) => void;
}

function SelectBox({ game, selected, onToggleSelect }: Pick<ItemProps, "game" | "selected" | "onToggleSelect">) {
  return <input type="checkbox" className="select-box" checked={Boolean(selected)} onChange={() => onToggleSelect?.(game)} aria-label={t("select.one", { name: game.name })} />;
}

function FavButton({ game, favourite, onToggleFavourite }: Pick<ItemProps, "game" | "favourite" | "onToggleFavourite">) {
  return (
    <button type="button" className="fav-button" aria-pressed={favourite} aria-label={t(favourite ? "games.favourite.remove" : "games.favourite.add", { name: game.name })} onClick={() => onToggleFavourite(game)}>
      <Star size={17} fill={favourite ? "currentColor" : "none"} aria-hidden="true" />
    </button>
  );
}

export function GameCard({ game, favourite, onOpen, onToggleFavourite, selecting, selected, onToggleSelect }: ItemProps) {
  return (
    <div className="game-card" role="listitem" data-selected={selected ? "true" : undefined}>
      {selecting ? <SelectBox game={game} selected={selected} onToggleSelect={onToggleSelect} /> : null}
      <button type="button" className="game-card-open" aria-label={t("games.open", { name: game.name })} onClick={() => (selecting ? onToggleSelect?.(game) : onOpen(game))}>
        <GameArt url={game.iconUrl} name={game.name} />
        <span className="game-card-name">{game.name}</span>
        <span className="game-card-meta">
          {formatBytes(game.sizeBytes)}
          {game.displayVersion ? ` · ${t("games.version", { version: game.displayVersion })}` : ""}
        </span>
        <span className="game-card-badges">
          <StorageChip storage={game.storage} />
          <GameBadges game={game} />
        </span>
      </button>
      <FavButton game={game} favourite={favourite} onToggleFavourite={onToggleFavourite} />
    </div>
  );
}

export function GameRow({ game, favourite, onOpen, onToggleFavourite, selecting, selected, onToggleSelect }: ItemProps) {
  return (
    <div className="game-row-wrap" role="listitem" data-selected={selected ? "true" : undefined}>
      {selecting ? <SelectBox game={game} selected={selected} onToggleSelect={onToggleSelect} /> : null}
      <div className="game-row" data-selecting={selecting ? "true" : undefined}>
        <GameArt url={game.iconUrl} name={game.name} size="sm" />
        <button type="button" className="game-row-open" aria-label={t("games.open", { name: game.name })} onClick={() => (selecting ? onToggleSelect?.(game) : onOpen(game))}>
          <span className="game-row-name">{game.name}</span>
          <span className="game-row-sub">{game.lastPlayed ? t("games.lastPlayed", { when: relativeTime(game.lastPlayed) }) : t("games.neverPlayed")}</span>
        </button>
        <span className="game-row-badges">
          <StorageChip storage={game.storage} />
          <GameBadges game={game} />
        </span>
        <span className="game-row-size">{formatBytes(game.sizeBytes)}</span>
        <FavButton game={game} favourite={favourite} onToggleFavourite={onToggleFavourite} />
      </div>
    </div>
  );
}

const GRID_MIN = 184;
const GAP = 16;
const CARD_H = 268;
const ROW_H = 76;

export interface GameGridProps {
  games: Game[];
  mode: "grid" | "list";
  favourites: ReadonlySet<string>;
  onOpen: (game: Game) => void;
  onToggleFavourite: (game: Game) => void;
  selecting?: boolean;
  selectedIds?: ReadonlySet<string>;
  onToggleSelect?: (game: Game) => void;
}

/** Pure windowing math, exported for tests. */
export function windowRange(count: number, perRow: number, rowHeight: number, scrollTop: number, viewport: number, overscan = 1) {
  const rows = Math.ceil(count / Math.max(1, perRow));
  const first = Math.max(0, Math.floor(scrollTop / rowHeight) - overscan);
  const last = Math.min(rows, Math.ceil((scrollTop + viewport) / rowHeight) + overscan);
  return { rows, first, last, start: first * perRow, end: Math.min(count, last * perRow), offset: first * rowHeight, total: rows * rowHeight };
}

export function GameGrid({ games, mode, favourites, onOpen, onToggleFavourite, selecting, selectedIds, onToggleSelect }: GameGridProps) {
  const ref = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState({ width: 1000, height: 640 });
  const [scrollTop, setScrollTop] = useState(0);

  useEffect(() => {
    const node = ref.current;
    if (!node || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => {
      if (node.clientWidth > 0) setSize({ width: node.clientWidth, height: node.clientHeight || 640 });
    });
    observer.observe(node);
    return () => observer.disconnect();
  }, []);

  const perRow = mode === "grid" ? Math.max(1, Math.floor((size.width + GAP) / (GRID_MIN + GAP))) : 1;
  const rowHeight = mode === "grid" ? CARD_H + GAP : ROW_H;
  const range = useMemo(() => windowRange(games.length, perRow, rowHeight, scrollTop, size.height), [games.length, perRow, rowHeight, scrollTop, size.height]);
  const slice = games.slice(range.start, range.end);

  return (
    <div ref={ref} className="game-scroll" onScroll={(e) => setScrollTop(e.currentTarget.scrollTop)} tabIndex={-1} data-testid="game-scroll">
      <div style={{ height: range.total, position: "relative" }}>
        <div role="list" aria-label={t("games.listLabel")} className={mode === "grid" ? "game-grid" : "game-list"} style={{ position: "absolute", top: range.offset, left: 0, right: 0, gridTemplateColumns: mode === "grid" ? `repeat(${perRow}, minmax(0, 1fr))` : undefined }}>
          {slice.map((game) =>
            mode === "grid" ? (
              <GameCard key={game.id} game={game} favourite={favourites.has(game.id)} onOpen={onOpen} onToggleFavourite={onToggleFavourite} selecting={selecting} selected={selectedIds?.has(game.id)} onToggleSelect={onToggleSelect} />
            ) : (
              <GameRow key={game.id} game={game} favourite={favourites.has(game.id)} onOpen={onOpen} onToggleFavourite={onToggleFavourite} selecting={selecting} selected={selectedIds?.has(game.id)} onToggleSelect={onToggleSelect} />
            ),
          )}
        </div>
      </div>
    </div>
  );
}
