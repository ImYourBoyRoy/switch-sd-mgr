/**
 * The game library: a list (name, version, where, size, status) or a grid of pictures, both hand-windowed so only what is on
 * screen is drawn (1000+ games stay smooth). Status is a small mark and a word, never colour alone, at most two per tile.
 */
import { useEffect, useMemo, useRef, useState } from "react";
import { AlertTriangle, Archive, ArrowUpCircle, Package, Star } from "lucide-react";
import { Button } from "./Button";
import { StatusPill } from "./StatusPill";
import type { PillTone } from "./StatusPill";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { formatBytes, relativeTime } from "../../api/format";
import type { Game } from "../../api/types";
import { GameArt, StorageChip } from "./basics";
import { useListSelection } from "../native/useListSelection";
import type { ListSelectionOptions, RowNative } from "../native/useListSelection";

export type StatusKind = "problem" | "update" | "extra" | "archived" | "archivedUpdate" | "archivedExtra";

/** What is worth saying about a game, most important first. An archived game is only that: calm, not a problem. */
export function gameStatuses(game: Game): StatusKind[] {
  if (game.archived) return ["archived"];
  const out: StatusKind[] = [];
  if (game.problems.length > 0) out.push("problem");
  if (game.update) out.push("update");
  if (game.extraMissing > 0 || game.parts.some((p) => p.kind === "extra" && !p.archived)) out.push("extra");
  // An archived update or extra (the console would download it again) is calm, and the game itself is fine.
  if (game.parts.some((p) => p.kind === "update" && p.archived)) out.push("archivedUpdate");
  else if (game.parts.some((p) => p.kind === "extra" && p.archived)) out.push("archivedExtra");
  return out;
}

const STATUS_KEY: Record<StatusKind, StringKey> = { problem: "games.badge.problem", update: "games.badge.update", extra: "games.badge.extra", archived: "games.badge.archived", archivedUpdate: "games.badge.archivedUpdate", archivedExtra: "games.badge.archivedExtra" };

export function StatusIcon({ kind, size = 14 }: { kind: StatusKind; size?: number }) {
  if (kind === "problem") return <AlertTriangle size={size} aria-hidden="true" />;
  if (kind === "update") return <ArrowUpCircle size={size} aria-hidden="true" />;
  if (kind === "archived" || kind === "archivedUpdate" || kind === "archivedExtra") return <Archive size={size} aria-hidden="true" />;
  return <Package size={size} aria-hidden="true" />;
}

/** How each status is said: the tone of its pill. "Update ready" is the accent (something to do, nothing wrong), a problem is amber, everything else is information. */
export const STATUS_TONE: Record<StatusKind, PillTone> = { problem: "warn", update: "accent", extra: "neutral", archived: "neutral", archivedUpdate: "neutral", archivedExtra: "neutral" };

/** Status as pills (the list and the pictures): a mark and two or three words, never colour alone, at most two per game. */
export function GameStatus({ game, max = 2, id }: { game: Game; max?: number; id?: string }) {
  const kinds = gameStatuses(game).slice(0, max);
  if (kinds.length === 0) return null;
  return (
    <span className="status-list" id={id}>
      {kinds.map((kind) => (
        <StatusPill key={kind} tone={STATUS_TONE[kind]} icon={<StatusIcon kind={kind} size={13} />}>
          {t(STATUS_KEY[kind])}
        </StatusPill>
      ))}
    </span>
  );
}

/** What the symbols on the pictures mean (the archived list has its one symbol). */
export function StatusLegend({ archived }: { archived?: boolean }) {
  const kinds: StatusKind[] = archived ? ["archived"] : ["update", "problem", "extra"];
  return (
    <p className="status-legend" aria-label={t("games.legend.label")}>
      {kinds.map((kind) => (
        <span key={kind}>
          <span className="tile-mark" data-kind={kind}>
            <StatusIcon kind={kind} size={13} />
          </span>
          {t(STATUS_KEY[kind])}
        </span>
      ))}
    </p>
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
  /** The one action of a game with an update waiting: opens the same plan as the details panel. Left out on a card this app may not change. */
  onUpdate?: (game: Game) => void;
  /** The list's keyboard, click and menu behaviour for this row (`useListSelection`); without it the row works as it always did. */
  native?: RowNative;
}

/** "Update" for a game with an update ready: a small outlined button (the filled one is the page's, never a row's). */
function UpdateButton({ game, onUpdate }: { game: Game; onUpdate?: (game: Game) => void }) {
  if (!onUpdate || !game.update || game.archived) return null;
  return (
    <Button size="sm" aria-label={t("games.row.updateNamed", { name: game.name })} onClick={() => onUpdate(game)}>
      {t("games.row.update")}
    </Button>
  );
}

function SelectBox({ game, selected, onToggleSelect }: Pick<ItemProps, "game" | "selected" | "onToggleSelect">) {
  return <input type="checkbox" className="select-box" checked={Boolean(selected)} onChange={() => onToggleSelect?.(game)} aria-label={t("select.one", { name: game.name })} />;
}

function FavButton({ game, favourite, onToggleFavourite }: Pick<ItemProps, "game" | "favourite" | "onToggleFavourite">) {
  return (
    <button type="button" className="fav-button" aria-pressed={favourite} aria-label={t(favourite ? "games.favourite.remove" : "games.favourite.add", { name: game.name })} title={t(favourite ? "games.favourite.remove" : "games.favourite.add", { name: game.name })} onClick={() => onToggleFavourite(game)}>
      <Star size={17} fill={favourite ? "currentColor" : "none"} aria-hidden="true" />
    </button>
  );
}

/** A picture card: the art (its own, or a coloured tile with initials), the name, where it lives and size, and one status pill; the whole card opens the game. */
export function GameCard({ game, favourite, onOpen, onToggleFavourite, selecting, selected, onToggleSelect, native }: ItemProps) {
  const kinds = gameStatuses(game).slice(0, 1);
  const noteId = `note-${game.id}`;
  return (
    <div className="game-tile" role="listitem" {...native?.rowProps(game.id)} data-selected={selected ? "true" : undefined} data-archived={game.archived ? "true" : undefined}>
      <div className="game-tile-art">
        {game.pending ? <span className="kit-art sk-bar" data-size="fill" aria-hidden="true" /> : <GameArt url={game.iconUrl} name={game.name} size="fill" />}
        {selecting ? (
          <span className="tile-corner top-left">
            <SelectBox game={game} selected={selected} onToggleSelect={onToggleSelect} />
          </span>
        ) : null}
        <span className="tile-corner top-right">
          <FavButton game={game} favourite={favourite} onToggleFavourite={onToggleFavourite} />
        </span>
      </div>
      <button type="button" className="game-tile-open" aria-label={t("games.open", { name: game.name })} aria-describedby={kinds.length > 0 ? noteId : undefined} tabIndex={native ? -1 : undefined} onClick={(event) => (native ? native.pointer(game.id, event, () => onOpen(game)) : selecting ? onToggleSelect?.(game) : onOpen(game))}>
        <span className="game-tile-text">
          <span className="game-tile-name">{game.name}</span>
          <span className="game-tile-meta">
            {game.archived ? t("games.archived.tileMeta") : game.partial ? t(`games.storage.${game.storage}` as StringKey) : `${formatBytes(game.sizeBytes)} · ${t(`games.storage.${game.storage}` as StringKey)}`}
          </span>
        </span>
      </button>
      <span className="game-tile-status">{game.partial ? null : <GameStatus game={game} max={1} />}</span>
      {kinds.length > 0 ? (
        <span className="sr-only" id={noteId}>
          {kinds.map((k) => t(STATUS_KEY[k])).join(", ")}
        </span>
      ) : null}
    </div>
  );
}

/** A bar where a cell's words will be (the same bars as the loading rows), for the part of a row that has not been read yet. */
function Waiting({ short = false }: { short?: boolean }) {
  return <span className="sk-bar sk-line" data-waiting="true" style={{ width: short ? "3rem" : "5rem" }} aria-hidden="true" />;
}

/** A list row: icon, name, version, where it lives, size, status. The whole row opens the game. A row that is still being read says so cell by cell. */
export function GameRow({ game, favourite, onOpen, onToggleFavourite, selecting, selected, onToggleSelect, onUpdate, native }: ItemProps) {
  const sub = [game.publisher, game.lastPlayed ? t("games.lastPlayed", { when: relativeTime(game.lastPlayed) }) : ""].filter(Boolean).join(" · ");
  return (
    <div className="game-row" role="listitem" {...native?.rowProps(game.id)} data-selected={selected ? "true" : undefined} data-selecting={selecting ? "true" : undefined} data-archived={game.archived ? "true" : undefined} data-pending={game.pending ? "true" : undefined} data-settled={game.partial && !game.pending ? "true" : undefined}>
      {selecting ? <SelectBox game={game} selected={selected} onToggleSelect={onToggleSelect} /> : null}
      {game.pending ? <span className="kit-art sk-bar" data-size="sm" aria-hidden="true" /> : <GameArt url={game.iconUrl} name={game.name} size="sm" />}
      <button type="button" className="game-row-main" aria-label={t("games.open", { name: game.name })} tabIndex={native ? -1 : undefined} onClick={(event) => (native ? native.pointer(game.id, event, () => onOpen(game)) : selecting ? onToggleSelect?.(game) : onOpen(game))}>
        <span className="game-name">{game.name}</span>
        <span className="game-sub">
          <span className="game-where">{t(`games.storage.${game.storage}` as StringKey)} · </span>
          {game.displayVersion ? <span className="game-ver">{t("games.version", { version: game.displayVersion })} · </span> : null}
          {sub}
        </span>
      </button>
      <span className="game-cell game-col-version">{game.pending ? <Waiting short /> : game.displayVersion}</span>
      <span className="game-cell game-col-storage">
        <StorageChip storage={game.storage} />
      </span>
      <span className="game-cell num">{game.partial ? <Waiting short /> : game.archived ? t("games.archived.size") : formatBytes(game.sizeBytes)}</span>
      <span className="game-cell game-col-status">{game.partial ? <Waiting /> : <GameStatus game={game} />}</span>
      <span className="game-cell game-col-action">{game.partial ? null : <UpdateButton game={game} onUpdate={onUpdate} />}</span>
      <FavButton game={game} favourite={favourite} onToggleFavourite={onToggleFavourite} />
    </div>
  );
}

const GRID_MIN_REM = 10.5;
const GAP_PX = 16;
const TILE_TEXT_REM = 6.25;
const TILE_GAP_PX = 8;
const ROW_REM = 4;

export interface GameGridProps {
  games: Game[];
  mode: "grid" | "list";
  favourites: ReadonlySet<string>;
  onOpen: (game: Game) => void;
  onToggleFavourite: (game: Game) => void;
  selecting?: boolean;
  selectedIds?: ReadonlySet<string>;
  onToggleSelect?: (game: Game) => void;
  onUpdate?: (game: Game) => void;
  /** Keyboard, Ctrl- and Shift-click, Delete and the context menu on the rows: what the screen does with them. Without it the list is as it was. */
  nav?: Omit<ListSelectionOptions, "ids" | "rendered" | "columns" | "reveal" | "selected" | "onOpen">;
}

/** Pure windowing math, exported for tests. */
export function windowRange(count: number, perRow: number, rowHeight: number, scrollTop: number, viewport: number, overscan = 1) {
  const rows = Math.ceil(count / Math.max(1, perRow));
  const first = Math.max(0, Math.floor(scrollTop / rowHeight) - overscan);
  const last = Math.min(rows, Math.ceil((scrollTop + viewport) / rowHeight) + overscan);
  return { rows, first, last, start: first * perRow, end: Math.min(count, last * perRow), offset: first * rowHeight, total: rows * rowHeight };
}

function rootFontPx(): number {
  if (typeof window === "undefined") return 16;
  const value = parseFloat(window.getComputedStyle(document.documentElement).fontSize);
  return Number.isFinite(value) && value > 0 ? value : 16;
}

export function GameGrid({ games, mode, favourites, onOpen, onToggleFavourite, selecting, selectedIds, onToggleSelect, onUpdate, nav }: GameGridProps) {
  const ref = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState({ width: 1000, height: 640, rem: 16 });
  const [scrollTop, setScrollTop] = useState(0);

  useEffect(() => {
    const node = ref.current;
    if (!node || typeof ResizeObserver === "undefined") return;
    const measure = () => {
      if (node.clientWidth > 0) setSize({ width: node.clientWidth, height: node.clientHeight || 640, rem: rootFontPx() });
    };
    const observer = new ResizeObserver(measure);
    observer.observe(node);
    return () => observer.disconnect();
  }, []);

  // Everything is measured in rem, so the rows still fit when the person makes the text larger.
  const minTile = GRID_MIN_REM * size.rem;
  const perRow = mode === "grid" ? Math.max(1, Math.floor((size.width + GAP_PX) / (minTile + GAP_PX))) : 1;
  const tileWidth = (size.width - GAP_PX * (perRow - 1)) / perRow;
  const rowHeight = mode === "grid" ? tileWidth + TILE_GAP_PX + TILE_TEXT_REM * size.rem + GAP_PX : ROW_REM * size.rem;
  const range = useMemo(() => windowRange(games.length, perRow, rowHeight, scrollTop, size.height), [games.length, perRow, rowHeight, scrollTop, size.height]);
  const slice = games.slice(range.start, range.end);

  // The native list behaviours: the rows are named by id in reading order, and an arrow key that lands on a row that is not drawn scrolls it in first.
  const ids = useMemo(() => games.map((g) => g.id), [games]);
  const rendered = useMemo(() => slice.map((g) => g.id), [slice]);
  const reveal = (id: string) => {
    const at = ids.indexOf(id);
    const node = ref.current;
    if (at < 0 || !node || (at >= range.start && at < range.end)) return;
    const top = Math.floor(at / perRow) * rowHeight;
    node.scrollTop = Math.max(0, top - (node.clientHeight - rowHeight) / 2);
  };
  const list = useListSelection({
    ...nav,
    multi: nav !== undefined,
    ids,
    rendered,
    columns: perRow,
    reveal,
    selected: selectedIds,
    onOpen: (id) => {
      const game = games.find((g) => g.id === id);
      if (game) onOpen(game);
    },
  });
  const native: RowNative | undefined = nav ? list : undefined;

  return (
    <div ref={ref} className="game-scroll" data-mode={mode} onScroll={(e) => setScrollTop(e.currentTarget.scrollTop)} tabIndex={-1} data-testid="game-scroll">
      {mode === "list" ? (
        <div className="game-head" aria-hidden="true" data-selecting={selecting ? "true" : undefined}>
          {selecting ? <span /> : null}
          <span />
          <span>{t("games.col.name")}</span>
          <span className="game-col-version">{t("games.col.version")}</span>
          <span className="game-col-storage">{t("games.col.where")}</span>
          <span className="num">{t("games.col.size")}</span>
          <span className="game-col-status">{t("games.col.status")}</span>
          <span />
          <span />
        </div>
      ) : null}
      <div style={{ height: range.total, position: "relative" }}>
        <div role="list" aria-label={t("games.listLabel")} className={mode === "grid" ? "game-grid" : "game-list"} style={{ position: "absolute", top: range.offset, left: 0, right: 0, gridTemplateColumns: mode === "grid" ? `repeat(${perRow}, minmax(0, 1fr))` : undefined }}>
          {slice.map((game) =>
            mode === "grid" ? (
              <GameCard key={game.id} game={game} favourite={favourites.has(game.id)} onOpen={onOpen} onToggleFavourite={onToggleFavourite} selecting={selecting} selected={selectedIds?.has(game.id)} onToggleSelect={onToggleSelect} native={native} />
            ) : (
              <GameRow key={game.id} game={game} favourite={favourites.has(game.id)} onOpen={onOpen} onToggleFavourite={onToggleFavourite} selecting={selecting} selected={selectedIds?.has(game.id)} onToggleSelect={onToggleSelect} onUpdate={onUpdate} native={native} />
            ),
          )}
        </div>
      </div>
    </div>
  );
}
