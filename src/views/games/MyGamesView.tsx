// ./src/views/games/MyGamesView.tsx
/** My Games: pictures or a list of everything on the selected card, with search, filters, favourites and a detail panel. */
import { useEffect, useMemo, useState } from "react";
import { Archive, Plus } from "lucide-react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { formatBytes } from "../../api/format";
import { useGamesApi } from "../../api/gamesApi";
import type { Game, NamesStatus, RemoveItem } from "../../api/types";
import { PageHeader } from "../../components/ui";
import { Disclosure, Drawer, EmptyState, ErrorPanel, FilterMenu, GameArt, GameGrid, LoadingStrip, SearchBox, SkeletonRows, SortSelect, StatusLegend, StorageChip, ViewToggle } from "../../components/kit";
import type { LoaderSnapshot } from "../../components/kit";
import type { GameStream } from "../../api/gameStream";
import { useGamesList } from "./useGamesList";
import { ActionFlow } from "./ActionFlow";
import { EveryId, GameParts } from "./GameParts";
import { RemoveFlow } from "./RemoveFlow";
import type { ActionRequest } from "./ActionFlow";
import { useGames, usePersistentSet } from "./GamesContext";
import { filterCounts, filterGames, sortGames } from "./gameFilters";
import type { FilterId, SortId } from "./gameFilters";

const VIEW_KEY = "ssm.gamesView";

/** The list is the default: it shows the most at a glance. The choice is remembered. */
function readMode(): "grid" | "list" {
  try {
    return window.localStorage.getItem(VIEW_KEY) === "grid" ? "grid" : "list";
  } catch {
    return "list";
  }
}

// "archived" is its own list (the chip beside the search), not one of the filters in the menu.
const FILTER_IDS: FilterId[] = ["console", "card", "update", "extra", "problem", "favourite"];

/** An archived game: the console remembers it, the files are gone. Two ways forward: install it again, or clear the leftover entry. */
function ArchivedDrawer({ game, writable, onClose, onInstallAgain, onRemove }: { game: Game; writable: boolean; onClose: () => void; onInstallAgain: () => void; onRemove: () => void }) {
  return (
    <Drawer label={game.name} onClose={onClose}>
      <div className="drawer-head">
        <GameArt url={game.iconUrl} name={game.name} size="lg" />
        <div>
          {game.publisher ? <p className="drawer-sub">{t("drawer.publisher", { name: game.publisher })}</p> : null}
          <p className="drawer-sub">
            <Archive size={14} aria-hidden="true" /> {t("drawer.archived.title")}
          </p>
        </div>
      </div>
      <p>{t("drawer.archived.what")}</p>
      {writable ? (
        <section className="drawer-section">
          <h3>{t("drawer.actions")}</h3>
          <div className="drawer-actions">
            <button type="button" className="btn-primary" onClick={onInstallAgain}>
              {t("drawer.archived.install")}
            </button>
            <button type="button" className="btn-danger" onClick={onRemove}>
              {t("drawer.archived.remove")}
            </button>
          </div>
          <p className="drawer-note">{t("drawer.archived.install.note")}</p>
          <p className="drawer-note">{t("drawer.archived.remove.note")}</p>
        </section>
      ) : null}
    </Drawer>
  );
}

function GameDrawer({ game, writable, names, onClose, onAction, onRemove, onInstallAgain }: { game: Game; writable: boolean; names: NamesStatus | null; onClose: () => void; onAction: (request: ActionRequest) => void; onRemove: (item: Pick<RemoveItem, "parts" | "titleIds">) => void; onInstallAgain: () => void }) {
  const hasUpdate = game.parts.some((p) => p.kind === "update" && !p.archived);
  const archivedUpdate = game.parts.find((p) => p.kind === "update" && p.archived);
  const archivedExtras = game.parts.filter((p) => p.kind === "extra" && p.archived);
  const onCard = game.storage === "card" || game.storage === "both";
  return (
    <Drawer label={game.name} onClose={onClose}>
      <div className="drawer-head">
        <GameArt url={game.iconUrl} name={game.name} size="lg" />
        <div>
          {game.publisher ? <p className="drawer-sub">{t("drawer.publisher", { name: game.publisher })}</p> : null}
          <p className="drawer-sub">{t("games.version", { version: game.displayVersion })}</p>
          <StorageChip storage={game.storage} />
        </div>
      </div>
      {game.problems.length > 0 ? (
        <div className="plan-notes" data-tone="warn">
          {game.problems.map((p) => (
            <span key={p.code}>{t(`problem.${p.code}` as StringKey)}</span>
          ))}
        </div>
      ) : null}
      {writable && game.update ? (
        <button type="button" className="btn-primary" onClick={() => onAction({ kind: "update", game })}>
          {t("drawer.action.update")} ({game.update.toVersion})
        </button>
      ) : null}
      {game.parts.length === 0 ? (
        <section className="drawer-section">
          <h3>{t("drawer.what")}</h3>
          <p>{t("drawer.size", { size: formatBytes(game.sizeBytes) })}</p>
        </section>
      ) : (
        <GameParts game={game} writable={writable} names={names} onRemoveExtras={(titleIds) => onRemove({ parts: "extras", titleIds })} />
      )}
      {archivedUpdate || archivedExtras.length > 0 ? (
        <section className="drawer-section" aria-label={t("drawer.archivedPart.title")}>
          <h3>{t("drawer.archivedPart.title")}</h3>
          {archivedUpdate ? <p>{archivedUpdate.displayVersion ? t("drawer.archivedPart.update", { version: archivedUpdate.displayVersion }) : t("drawer.archivedPart.update.plain")}</p> : null}
          {archivedExtras.length > 0 ? <p>{t("drawer.archivedPart.extra", { count: archivedExtras.length })}</p> : null}
          {writable ? (
            <div className="drawer-actions">
              <button type="button" className="btn-secondary" onClick={onInstallAgain}>
                {archivedUpdate ? t("drawer.archivedPart.install.update") : t("drawer.archivedPart.install.extra")}
              </button>
              <button type="button" className="btn-secondary" onClick={() => onRemove({ parts: archivedUpdate ? "archivedUpdate" : "archivedExtras" })}>
                {archivedUpdate ? t("drawer.archivedPart.remove.update") : t("drawer.archivedPart.remove.extra")}
              </button>
            </div>
          ) : null}
          {writable ? <p className="drawer-note">{t("drawer.archivedPart.note")}</p> : null}
        </section>
      ) : null}
      {writable ? (
        <section className="drawer-section">
          <h3>{t("drawer.actions")}</h3>
          <div className="drawer-actions">
            <button type="button" className="btn-secondary" onClick={() => onAction({ kind: "move", game, to: onCard ? "console" : "card" })}>
              {onCard ? t("drawer.action.moveToConsole") : t("drawer.action.moveToCard")}
            </button>
            {hasUpdate ? (
              <button type="button" className="btn-secondary" onClick={() => onRemove({ parts: "update" })}>
                {t("drawer.action.removeUpdate")}
              </button>
            ) : null}
            <button type="button" className="btn-danger" onClick={() => onRemove({ parts: "everything" })}>
              {t("drawer.action.removeAll")}
            </button>
          </div>
          <p className="drawer-note">{t("drawer.moveNote")}</p>
          <p className="drawer-note">{t("drawer.action.safe")}</p>
        </section>
      ) : null}
      {game.parts.length > 0 ? (
        <Disclosure label={t("parts.ids.show")}>
          <EveryId game={game} />
        </Disclosure>
      ) : null}
    </Drawer>
  );
}

const STAGE_WORDS = { idle: "games.reading.stage.list", list: "games.reading.stage.list", names: "games.reading.stage.names", remembered: "games.reading.stage.remembered", done: "games.reading.stage.names" } as const;

/** What the strip above the list says while the card's games are read: the stage in words and the engine's own counts (none until it has them). */
function readingSnapshot(stream: GameStream): LoaderSnapshot {
  return { stage: stream.stage, message: t(STAGE_WORDS[stream.stage]), done: stream.done, total: stream.total, found: { games: stream.games, archived: stream.archived }, discovered: [], steps: {} };
}

export function MyGamesView({ openAdd }: { openAdd: () => void }) {
  const api = useGamesApi();
  const { card } = useGames();
  const { games: data, final, loading, stream, error, reload } = useGamesList();
  // The strip says "Done" for a moment once a read that was streaming has finished.
  const [streamedBefore, setStreamedBefore] = useState(false);
  const [doneShown, setDoneShown] = useState(false);
  useEffect(() => {
    if (!final && (data?.length ?? 0) > 0) setStreamedBefore(true);
    if (final && streamedBefore) {
      setDoneShown(true);
      setStreamedBefore(false);
    }
  }, [final, data, streamedBefore]);
  const [query, setQuery] = useState("");
  const [filters, setFilters] = useState<ReadonlySet<FilterId>>(new Set());
  const [sort, setSort] = useState<SortId>("name");
  const [mode, setModeState] = useState<"grid" | "list">(readMode);
  const setMode = (next: "grid" | "list") => {
    setModeState(next);
    try {
      window.localStorage.setItem(VIEW_KEY, next);
    } catch {
      /* not remembered */
    }
  };
  const [favourites, toggleFavourite] = usePersistentSet("ssm.favourites");
  const [names, setNames] = useState<NamesStatus | null>(null);
  const [open, setOpen] = useState<Game | null>(null);
  const [action, setAction] = useState<ActionRequest | null>(null);
  const [removing, setRemoving] = useState<RemoveItem[] | null>(null);
  const [selecting, setSelecting] = useState(false);
  const [selected, setSelected] = useState<ReadonlySet<string>>(new Set());

  // Names of extras: the optional online list (only when the setting is on) is looked at in the background; when it brings new names the
  // games are read again. Offline, the stand-ins stay and a quiet hint says why.
  useEffect(() => {
    let live = true;
    api.namesStatus().then((status) => live && setNames(status), () => undefined);
    api.refreshNames().then(
      (status) => {
        if (!live) return;
        setNames(status);
        if (status.changed) reload();
      },
      () => undefined,
    );
    return () => {
      live = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [api, card?.id]);

  const games = useMemo(() => data ?? [], [data]);
  // The panel shows the freshest read of its game (names can arrive after it was opened).
  const openGame = open ? (games.find((g) => g.id === open.id) ?? open) : null;
  const archivedGames = useMemo(() => games.filter((g) => g.archived === true), [games]);
  const libraryCount = games.length - archivedGames.length;
  // While the read goes on, the header follows the engine's own counts (the archived games arrive with the final list).
  const headerGames = final ? libraryCount : stream.games || libraryCount;
  const headerArchived = final ? archivedGames.length : stream.archived || archivedGames.length;
  const showingArchived = filters.has("archived");
  const counts = useMemo(() => filterCounts(games, favourites), [games, favourites]);
  // While the card is still being read the rows keep the console's own order (so nothing jumps as names arrive); the chosen sort applies once it is read.
  const shown = useMemo(() => (final ? sortGames(filterGames(games, query, filters, favourites), sort, favourites) : filterGames(games, query, filters, favourites)), [final, games, query, filters, favourites, sort]);
  const toggleSelect = (game: Game) =>
    setSelected((current) => {
      const next = new Set(current);
      if (next.has(game.id)) next.delete(game.id);
      else next.add(game.id);
      return next;
    });
  const stopSelecting = () => {
    setSelecting(false);
    setSelected(new Set());
  };
  const allShownSelected = shown.length > 0 && shown.every((g) => selected.has(g.id));
  const writable = card?.writable ?? false;
  const toggleFilter = (id: FilterId) =>
    setFilters((current) => {
      const next = new Set(current);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });

  const sortOptions = [{ id: "name" as SortId, label: t("games.sort.name") }, { id: "size" as SortId, label: t("games.sort.size") }, { id: "recent" as SortId, label: t("games.sort.recent") }];
  const menuActive = useMemo(() => new Set([...filters].filter((f) => f !== "archived")), [filters]);
  const filtered = query.trim() !== "" || menuActive.size > 0;
  // Nothing is installed but the console remembers some games: say so instead of "nothing matches".
  const onlyArchived = !showingArchived && libraryCount === 0 && archivedGames.length > 0 && query.trim() === "";
  return (
    <div className="view view-fill games-view">
      <PageHeader
        title={t("games.title")}
        subtitle={headerArchived > 0 ? t("games.header.counts", { count: headerGames, archived: headerArchived }) : t("games.subtitle")}
        actions={
          <>
            {games.length > 0 ? (
              <button type="button" className="btn-secondary" aria-pressed={selecting} onClick={() => (selecting ? stopSelecting() : setSelecting(true))} disabled={!writable}>
                {t("select.toggle")}
              </button>
            ) : null}
            <button type="button" className="btn-primary" onClick={openAdd} disabled={!writable}>
              <Plus size={18} aria-hidden="true" /> {t("nav.add")}
            </button>
          </>
        }
      />
      {error ? <ErrorPanel error={error} onRetry={reload} /> : null}
      {!final && !error ? <LoadingStrip snapshot={readingSnapshot(stream)} title={t("games.reading.title")} slowNote={t("games.reading.slow")} /> : null}
      {final && doneShown ? <LoadingStrip snapshot={readingSnapshot(stream)} title="" finished={t("games.reading.done", { count: libraryCount })} onGone={() => setDoneShown(false)} /> : null}
      {loading && !data ? <SkeletonRows kind="games" count={5} /> : null}
      {data && games.length === 0 ? <EmptyState title={t("games.empty.title")} body={t("games.empty.body")} action={<button type="button" className="btn-primary" onClick={openAdd}>{t("games.empty.action")}</button>} /> : null}
      {games.length > 0 ? (
        <>
          <div className="toolbar">
              <SearchBox value={query} onChange={setQuery} />
              {showingArchived ? null : <FilterMenu<FilterId> label={t("games.filter.button")} active={menuActive} onToggle={toggleFilter} onClear={() => setFilters(new Set())} options={FILTER_IDS.filter((id) => counts[id] > 0 || filters.has(id)).map((id) => ({ id, label: t(`games.filter.${id}` as StringKey), count: counts[id] }))} />}
              {archivedGames.length > 0 ? (
                <button type="button" className="btn-secondary" aria-pressed={showingArchived} onClick={() => setFilters(showingArchived ? new Set() : new Set<FilterId>(["archived"]))}>
                  <Archive size={16} aria-hidden="true" /> {showingArchived ? t("games.archived.chip.hide") : t("games.archived.chip", { count: archivedGames.length })}
                </button>
              ) : null}
              <SortSelect<SortId> label={t("games.sort.label")} value={sort} onChange={setSort} options={sortOptions} />
              <span className="toolbar-end">
                <ViewToggle mode={mode} onChange={setMode} />
              </span>
            </div>
          {selecting ? (
            <div className="select-bar" role="group" aria-label={t("select.bar")}>
              <label className="switch-row">
                <input type="checkbox" checked={allShownSelected} onChange={() => setSelected(allShownSelected ? new Set() : new Set(shown.map((g) => g.id)))} /> {t("select.all")}
              </label>
              <span className="select-count" aria-live="polite">
                {t("select.count", { count: selected.size })}
              </span>
              <span className="toolbar-end">
                <button type="button" className="btn-danger" disabled={selected.size === 0} onClick={() => setRemoving([...selected].map((gameId) => ({ gameId, parts: "everything" as const })))}>
                  {t("select.remove")}
                </button>
                <button type="button" className="btn-ghost" onClick={stopSelecting}>
                  {t("common.cancel")}
                </button>
              </span>
            </div>
          ) : null}
          {showingArchived ? (
            <div className="archived-intro">
              <p>{t("games.archived.intro")}</p>
              {writable ? (
                <button type="button" className="btn-danger" onClick={() => setRemoving(archivedGames.map((g) => ({ gameId: g.id, parts: "everything" as const })))}>
                  {t("games.archived.cleanup")}
                </button>
              ) : null}
              <p className="drawer-note">{t("games.archived.cleanup.hint")}</p>
            </div>
          ) : null}
          <div className="toolbar-meta">
            <span aria-live="polite">{filtered ? t("games.count.filtered", { shown: shown.length, total: games.length }) : t("games.count", { count: shown.length })}</span>
            {mode === "grid" ? <StatusLegend archived={showingArchived} /> : null}
          </div>
          {shown.length === 0 && onlyArchived ? (
            <EmptyState icon={<Archive size={28} aria-hidden="true" />} title={t("games.archived.none.title")} body={t("games.archived.none.body", { count: archivedGames.length })} action={<button type="button" className="btn-secondary" onClick={() => setFilters(new Set<FilterId>(["archived"]))}>{t("games.archived.chip", { count: archivedGames.length })}</button>} />
          ) : shown.length === 0 ? (
            <EmptyState title={t("games.noMatch.title")} body={t("games.noMatch.body")} action={<button type="button" className="btn-secondary" onClick={() => { setQuery(""); setFilters(new Set()); }}>{t("games.noMatch.action")}</button>} />
          ) : (
            <GameGrid games={shown} mode={mode} favourites={favourites} onOpen={setOpen} onToggleFavourite={(g) => toggleFavourite(g.id)} selecting={selecting} selectedIds={selected} onToggleSelect={toggleSelect} />
          )}
        </>
      ) : null}
      {openGame && !action && !removing ? (
        openGame.archived ? (
          <ArchivedDrawer game={openGame} writable={writable} onClose={() => setOpen(null)} onInstallAgain={() => { setOpen(null); openAdd(); }} onRemove={() => setRemoving([{ gameId: openGame.id, parts: "everything" }])} />
        ) : (
          <GameDrawer game={openGame} writable={writable} names={names} onClose={() => setOpen(null)} onAction={setAction} onRemove={(item) => setRemoving([{ gameId: openGame.id, ...item }])} onInstallAgain={() => { setOpen(null); openAdd(); }} />
        )
      ) : null}
      {action ? <ActionFlow key={`${action.kind}-${action.kind === "move" ? action.to : ""}`} request={action} onClose={() => { setAction(null); setOpen(null); }} onFollowUp={setAction} /> : null}
      {removing ? (
        <RemoveFlow
          items={removing}
          onClose={() => {
            setRemoving(null);
            setOpen(null);
            stopSelecting();
          }}
        />
      ) : null}
    </div>
  );
}
