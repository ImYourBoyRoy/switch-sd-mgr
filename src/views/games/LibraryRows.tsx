// ./src/views/games/LibraryRows.tsx
/**
 * The game library's rows and the windowed list that draws them. One row per GAME: cover (the package's own icon when there is one, a
 * neutral tile otherwise), name with its maker, the game's version, the update's version, extras have of known, size and state tags. Rows and
 * group headers sit in one hand-windowed list (only what is on screen is drawn, so 2,000 games stay inside a few dozen elements) with a
 * sticky bar that names the group at the top. The same list serves the Game library screen and the Add games step (`mode`).
 */
import { memo, useEffect, useMemo, useRef, useState } from "react";
import { SlidersHorizontal } from "lucide-react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { formatBytes } from "../../api/format";
import { useGamesApi } from "../../api/gamesApi";
import type { LibraryGame, LibraryGroup, LibraryList } from "../../api/types";
import { Badge, GameArt } from "../../components/kit";
import { useListSelection } from "../../components/native/useListSelection";
import type { ListSelectionOptions, RowNative } from "../../components/native/useListSelection";
import { LIBRARY_HEADER_REM, LIBRARY_ROW_REM, TAG_TONE, baseText, buildEntries, cardVersionText, extrasText, groupTitle, summaryText, layoutOf, stickyHeader, updateText, visibleRange, visibleTags } from "./libraryModel";
import type { ListEntry } from "./libraryModel";

/** The picture of a game: the adapter's own (the mock) or the file in the engine's icon cache, loaded when its row is on screen. */
export function useLibraryIcon(game: Pick<LibraryGame, "iconUrl" | "iconPath">): string | undefined {
  const api = useGamesApi();
  const [url, setUrl] = useState<string | undefined>(game.iconUrl);
  useEffect(() => {
    if (game.iconUrl) {
      setUrl(game.iconUrl);
      return;
    }
    if (!game.iconPath) {
      setUrl(undefined);
      return;
    }
    let live = true;
    api.libraryIcon(game.iconPath).then(
      (found) => live && setUrl(found),
      () => live && setUrl(undefined),
    );
    return () => {
      live = false;
    };
  }, [api, game.iconUrl, game.iconPath]);
  return url;
}

export function LibraryCover({ game, size = "md" }: { game: LibraryGame; size?: "sm" | "md" | "lg" }) {
  return <GameArt url={useLibraryIcon(game)} name={game.label} size={size} />;
}

/** "On SWITCHTEST" and friends: the tag in words, with the card's name where it needs one. */
export function tagText(tag: LibraryGame["tags"][number], cardLabel: string | undefined): string {
  return t(`library.tag.${tag}` as StringKey, { card: cardLabel ?? "" });
}

interface RowProps {
  game: LibraryGame;
  mode: "library" | "add";
  cardLabel?: string;
  /** A checkbox in front of the row (choosing games). */
  selectable?: boolean;
  selected?: boolean;
  /** Why the checkbox is off (a game that cannot be added). */
  disabled?: boolean;
  onOpen: (game: LibraryGame) => void;
  onToggle?: (game: LibraryGame) => void;
  /** Add mode: open the parts of this game. */
  onParts?: (game: LibraryGame) => void;
  /** The list's keyboard, click and menu behaviour for this row (`useListSelection`); without it the row works as it always did. */
  native?: RowNative;
}

/** What the card holds, as a quiet second line under a column in the Add games step. */
function cardLine(game: LibraryGame, kind: "base" | "update"): string {
  const card = game.card;
  if (!card || !card.onCard) return kind === "base" ? t("library.drawer.notOnCard") : "";
  return t("library.drawer.cardLabel", { version: cardVersionText(kind, kind === "base" ? card.baseVersion : card.updateVersion) });
}

export const LibraryRow = memo(function LibraryRow({ game, mode, cardLabel, selectable, selected, disabled, onOpen, onToggle, onParts, native }: RowProps) {
  const tags = visibleTags(game, mode);
  const sub = [game.publisher].filter(Boolean).join(" · ");
  const card = game.card;
  const adds = card?.addBytes ?? 0;
  const badges = tags.map((tag) => (
    <Badge key={tag} tone={TAG_TONE[tag]}>
      {tagText(tag, cardLabel)}
    </Badge>
  ));
  return (
    <div className="lib-row" role="listitem" {...native?.rowProps(game.id)} data-mode={mode} data-selectable={selectable ? "true" : undefined} data-selected={selected ? "true" : undefined} data-damaged={game.tags.includes("damaged") ? "true" : undefined} style={{ height: `${LIBRARY_ROW_REM}rem` }}>
      {selectable ? <input type="checkbox" className="select-box lib-check" checked={Boolean(selected)} disabled={disabled} onChange={() => onToggle?.(game)} aria-label={t(mode === "add" ? "add.pick.select" : "select.one", { name: game.label })} /> : null}
      <LibraryCover game={game} />
      <button type="button" className="lib-main" aria-label={t("library.row.open", { name: game.label })} title={game.label} tabIndex={native ? -1 : undefined} onClick={(event) => (native ? native.pointer(game.id, event, () => onOpen(game)) : onOpen(game))}>
        <span className="lib-name">{game.label}</span>
        <span className="lib-sub">{sub || t("library.none")}</span>
        <span className="lib-summary">{summaryText(game)}</span>
      </button>
      {mode === "add" ? (
        <>
          <span className="lib-cell lib-col-base">
            <span className="lib-value">{baseText(game.base)}</span>
            <span className="lib-note">{cardLine(game, "base")}</span>
          </span>
          <span className="lib-cell lib-col-update">
            <span className="lib-value">{updateText(game.update)}</span>
            <span className="lib-note">{cardLine(game, "update")}</span>
          </span>
          <span className="lib-cell lib-col-extras">
            <span className="lib-value">{extrasText(game)}</span>
            {card && card.extrasToAdd > 0 ? <span className="lib-note">{t("library.extras.adds", { count: card.extrasToAdd })}</span> : null}
          </span>
          <span className="lib-cell lib-col-size num">
            <span className="lib-value">{formatBytes(adds)}</span>
            <span className="lib-note">{t("add.pick.adds.label")}</span>
          </span>
          <span className="lib-cell lib-col-tags">
            {badges}
            {game.card?.cantAdd ? <span className="lib-note">{t(game.card.cantAdd === "damaged" ? "library.cant.damaged" : "library.cant.no_game")}</span> : null}
          </span>
        </>
      ) : (
        <>
          <span className="lib-cell lib-col-size num">
            <span className="lib-value">{formatBytes(game.sizeBytes)}</span>
          </span>
          <span className="lib-cell lib-col-tags">{badges}</span>
        </>
      )}
      {mode === "add" && onParts ? (
        <button type="button" className="btn-ghost lib-parts" onClick={() => onParts(game)} aria-label={`${t("add.pick.parts")}: ${game.label}`} title={t("add.pick.parts")} disabled={Boolean(game.card?.cantAdd)}>
          <SlidersHorizontal size={16} aria-hidden="true" />
        </button>
      ) : null}
    </div>
  );
});

export function LibraryHeaderRow({ group, name, count }: { group: LibraryGroup; name: string; count: number }) {
  return (
    <div className="lib-group" role="presentation" style={{ height: `${LIBRARY_HEADER_REM}rem` }}>
      <h3>{groupTitle(group, name)}</h3>
      <span className="lib-group-count">{t("library.group.count", { count })}</span>
    </div>
  );
}

function rootFontPx(): number {
  if (typeof window === "undefined") return 16;
  const value = parseFloat(window.getComputedStyle(document.documentElement).fontSize);
  return Number.isFinite(value) && value > 0 ? value : 16;
}

export interface LibraryListViewProps extends Omit<RowProps, "game" | "native"> {
  list: Pick<LibraryList, "rows" | "groups">;
  group: LibraryGroup;
  selectedIds?: ReadonlySet<string>;
  /** Add mode: which games cannot be ticked. */
  isDisabled?: (game: LibraryGame) => boolean;
  label?: string;
  /** Keyboard, Ctrl- and Shift-click and the context menu on the rows: what the screen does with them. Without it the list is as it was (the Add games step). */
  nav?: Omit<ListSelectionOptions, "ids" | "rendered" | "columns" | "reveal" | "selected" | "onOpen">;
}

/** The windowed list of rows and group headers. */
export function LibraryListView({ list, group, mode, cardLabel, selectable, selectedIds, isDisabled, onOpen, onToggle, onParts, label, nav }: LibraryListViewProps) {
  const ref = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState({ height: 640, rem: 16 });
  const [scrollTop, setScrollTop] = useState(0);
  useEffect(() => {
    const node = ref.current;
    if (!node || typeof ResizeObserver === "undefined") return;
    const measure = () => setSize({ height: node.clientHeight || 640, rem: rootFontPx() });
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(node);
    return () => observer.disconnect();
  }, []);
  const entries = useMemo(() => buildEntries(list.rows, group, list.groups), [list.rows, group, list.groups]);
  const layout = useMemo(() => layoutOf(entries, LIBRARY_ROW_REM * size.rem, LIBRARY_HEADER_REM * size.rem), [entries, size.rem]);
  const range = visibleRange(layout, scrollTop, size.height);
  const slice = entries.slice(range.start, range.end);
  const sticky = group === "none" ? null : stickyHeader(entries, layout, scrollTop);
  // When the list shrinks (a search), the scroll position must not point past its end.
  useEffect(() => {
    const node = ref.current;
    if (node && node.scrollTop > Math.max(0, layout.total - size.height)) node.scrollTop = Math.max(0, layout.total - size.height);
  }, [layout.total, size.height]);
  // The native list behaviours: rows are named by id in reading order, and an arrow key that lands on a row that is not drawn scrolls it in first.
  const gameIds = useMemo(() => entries.flatMap((entry) => (entry.kind === "header" ? [] : [entry.game.id])), [entries]);
  const rendered = slice.flatMap((entry) => (entry.kind === "header" ? [] : [entry.game.id]));
  const reveal = (id: string) => {
    const at = entries.findIndex((entry) => entry.kind !== "header" && entry.game.id === id);
    const node = ref.current;
    if (at < 0 || !node || (at >= range.start && at < range.end)) return;
    node.scrollTop = Math.max(0, (layout.offsets[at] ?? 0) - (size.height - LIBRARY_ROW_REM * size.rem) / 2);
  };
  const sel = useListSelection({
    ...nav,
    multi: nav !== undefined,
    ids: gameIds,
    rendered,
    reveal,
    selected: selectedIds,
    onOpen: (id) => {
      const game = list.rows.find((g) => g.id === id);
      if (game) onOpen(game);
    },
  });
  const native: RowNative | undefined = nav ? sel : undefined;
  const render = (entry: ListEntry) =>
    entry.kind === "header" ? (
      <LibraryHeaderRow key={`h-${entry.key}`} group={group} name={entry.key} count={entry.count} />
    ) : (
      <LibraryRow key={entry.game.id} game={entry.game} mode={mode} cardLabel={cardLabel} selectable={selectable} selected={selectedIds?.has(entry.game.id)} disabled={isDisabled?.(entry.game)} onOpen={onOpen} onToggle={onToggle} onParts={onParts} native={native} />
    );
  return (
    <div ref={ref} className="lib-scroll" data-testid="library-scroll" onScroll={(e) => setScrollTop(e.currentTarget.scrollTop)} tabIndex={-1}>
      <div className="lib-head" aria-hidden="true" data-mode={mode} data-selectable={selectable ? "true" : undefined}>
        {selectable ? <span /> : null}
        <span />
        <span>{t("library.col.game")}</span>
        <span className="lib-col-base">{t("library.col.base")}</span>
        <span className="lib-col-update">{t("library.col.update")}</span>
        <span className="lib-col-extras">{t("library.col.extras")}</span>
        <span className="lib-col-size num">{t(mode === "add" ? "add.pick.adds.label" : "library.col.size")}</span>
        <span className="lib-col-tags">{t("library.col.state")}</span>
        {mode === "add" ? <span /> : null}
      </div>
      {sticky ? (
        <div className="lib-sticky" aria-hidden="true">
          <div className="lib-sticky-bar">
            <span className="lib-sticky-name">{groupTitle(group, sticky.key)}</span>
            <span className="lib-group-count">{t("library.group.count", { count: sticky.count })}</span>
          </div>
        </div>
      ) : null}
      <div className="lib-space" style={{ height: layout.total }}>
        <div role="list" aria-label={label ?? t("library.list")} className="lib-list" style={{ position: "absolute", top: layout.offsets[range.start] ?? 0, left: 0, right: 0 }}>
          {slice.map(render)}
        </div>
      </div>
    </div>
  );
}
