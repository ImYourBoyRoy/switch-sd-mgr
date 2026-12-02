// ./src/views/games/MyGamesView.tsx
/** My Games: pictures or a list of everything on the selected card, with search, filters, favourites and a detail panel. */
import { useEffect, useMemo, useRef, useState } from "react";
import { Archive, Gamepad2, ListChecks, Plus, SearchX } from "lucide-react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { formatBytes } from "../../api/format";
import { useGamesApi } from "../../api/gamesApi";
import type { Game, NamesDb, RemoveItem } from "../../api/types";
import { Button, Disclosure, Drawer, EmptyState, ErrorPanel, FilterChips, GameArt, GameGrid, LoadingStrip, SearchBox, SkeletonRows, SortSelect, StorageChip, SummaryPanel, ViewToggle } from "../../components/kit";
import type { LoaderSnapshot } from "../../components/kit";
import type { GameStream } from "../../api/gameStream";
import { useGamesList } from "./useGamesList";
import { ActionFlow } from "./ActionFlow";
import { EveryId, GameParts } from "./GameParts";
import { RemoveFlow } from "./RemoveFlow";
import { SysnandNote } from "./SysnandNote";
import { EmummcSection } from "./EmummcGames";
import { NamesDbLine } from "./NamesDbPanel";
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

// One row of chips narrows the list (one at a time); archived games are the last chip, their own list.
const FILTER_IDS: FilterId[] = ["update", "problem", "extra", "console", "card", "favourite", "archived"];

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

/** The big picture, its source in a few words, and the facts about the game that are known: maker, version, size and where it lives. */
function DrawerHead({ game }: { game: Game }) {
  return (
    <div className="drawer-head">
      <div className="drawer-art">
        <GameArt url={game.iconUrl} name={game.name} size="lg" />
        {game.iconUrl && game.iconSource ? <p className="icon-source">{t(game.iconSource === "database" ? "drawer.icon.database" : "drawer.icon.card")}</p> : null}
      </div>
      <div>
        {game.publisher ? <p className="drawer-sub">{t("drawer.publisher", { name: game.publisher })}</p> : null}
        {game.displayVersion ? <p className="drawer-sub">{t("games.version", { version: game.displayVersion })}</p> : null}
        {game.sizeBytes > 0 ? <p className="drawer-sub num">{formatBytes(game.sizeBytes)}</p> : null}
        <StorageChip storage={game.storage} />
      </div>
    </div>
  );
}

function GameDrawer({ game, writable, names, onClose, onAction, onRemove, onInstallAgain }: { game: Game; writable: boolean; names: NamesDb | null; onClose: () => void; onAction: (request: ActionRequest) => void; onRemove: (item: Pick<RemoveItem, "parts" | "titleIds">) => void; onInstallAgain: () => void }) {
  const hasUpdate = game.parts.some((p) => p.kind === "update" && !p.archived);
  const archivedUpdate = game.parts.find((p) => p.kind === "update" && p.archived);
  const archivedExtras = game.parts.filter((p) => p.kind === "extra" && p.archived);
  const onCard = game.storage === "card" || game.storage === "both";
  return (
    <Drawer label={game.name} onClose={onClose}>
      <DrawerHead game={game} />
      {game.nameKnown === false ? (
        <div className="plan-notes" role="note">
          <span>{game.nameReason ?? t("games.nameUnknown.what")}</span>
        </div>
      ) : null}
      {game.nameSource === "online" || game.nameSource === "library" ? (
        <div className="plan-notes" role="note">
          <span>{t(game.nameSource === "online" ? "drawer.name.database" : "drawer.name.library")}</span>
        </div>
      ) : null}
      {game.baseReason ? (
        <div className="plan-notes" role="note">
          <span>{game.baseReason}</span>
        </div>
      ) : null}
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

export function MyGamesView({ openAdd, openUpdates }: { openAdd: () => void; openUpdates?: () => void }) {
  const api = useGamesApi();
  const { card, cardGames, namesDb: names, bumpNames } = useGames();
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
  const [open, setOpen] = useState<Game | null>(null);
  const [action, setAction] = useState<ActionRequest | null>(null);
  const [removing, setRemoving] = useState<RemoveItem[] | null>(null);
  const [selecting, setSelecting] = useState(false);
  const [selected, setSelected] = useState<ReadonlySet<string>>(new Set());

  // Pictures for games the card could not show: only when "Also fetch pictures" is on, once per game; the games are read again when some arrive.
  const fetchPictures = names?.fetchPictures === true;
  const triedPictures = useRef(new Set<string>());
  useEffect(() => {
    if (!final || !fetchPictures || !data) return;
    const wanted = data.filter((g) => !g.archived && !g.pending && !g.iconUrl && !triedPictures.current.has(g.id)).map((g) => g.id);
    if (wanted.length === 0) return;
    wanted.forEach((id) => triedPictures.current.add(id));
    let live = true;
    api.namesDbPictures(wanted).then(
      (fetched) => live && fetched > 0 && bumpNames(),
      () => undefined,
    );
    return () => {
      live = false;
    };
  }, [api, final, fetchPictures, data, bumpNames]);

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
  // Changing a game needs a card the app may write AND games it can reach: games in the console's own storage are shown, never changed.
  const canChange = cardGames?.canChange ?? true;
  const cardWritable = card?.writable ?? false;
  const writable = cardWritable && canChange;
  const canAdd = cardWritable && (cardGames?.canInstall ?? true);

  const sortOptions = [{ id: "name" as SortId, label: t("games.sort.name") }, { id: "size" as SortId, label: t("games.sort.size") }, { id: "recent" as SortId, label: t("games.sort.recent") }];
  const menuActive = useMemo(() => new Set([...filters].filter((f) => f !== "archived")), [filters]);
  const filtered = query.trim() !== "" || menuActive.size > 0;
  // Nothing is installed but the console remembers some games: say so instead of "nothing matches".
  const onlyArchived = !showingArchived && libraryCount === 0 && archivedGames.length > 0 && query.trim() === "";
  const setChip = (id: FilterId | "all") => setFilters(id === "all" ? new Set() : new Set<FilterId>([id]));
  const chipValue: FilterId | "all" = [...filters][0] ?? "all";
  const chipChoices = [{ id: "all" as const, label: t("games.chip.all"), count: libraryCount }, ...FILTER_IDS.filter((id) => counts[id] > 0 || filters.has(id)).map((id) => ({ id, label: t(`games.chip.${id}` as StringKey), count: counts[id] }))];
  const usedBytes = games.reduce((sum, g) => (g.archived ? sum : sum + g.sizeBytes), 0);
  const updateCount = counts.update;
  const problemCount = counts.problem;
  const summaryLine = [
    t("games.summary.used", { size: formatBytes(usedBytes) }),
    updateCount > 0 ? t("games.summary.updates", { count: updateCount }) : null,
    problemCount > 0 ? t("games.summary.problems", { count: problemCount }) : null,
    headerArchived > 0 ? t("games.summary.archived", { count: headerArchived }) : null,
  ]
    .filter(Boolean)
    .join(" · ");
  const addButton = (
    <Button variant={updateCount > 0 ? "secondary" : "primary"} size="lg" icon={<Plus size={18} aria-hidden="true" />} onClick={openAdd} disabled={!canAdd}>
      {t("nav.add")}
    </Button>
  );
  return (
    <div className="view view-fill games-view">
      {cardGames && !cardGames.canChange ? <SysnandNote games={cardGames} /> : null}
      <NamesDbLine unnamed={games.filter((g) => g.nameKnown === false).length} />
      {data && games.length > 0 ? (
        <SummaryPanel
          id="games-summary-title"
          compact
          mood={updateCount > 0 ? "behind" : problemCount > 0 ? "attention" : "current"}
          icon={updateCount === 0 && problemCount === 0 ? Gamepad2 : undefined}
          title={t("games.summary.title", { count: headerGames, name: card?.label ?? "" })}
          action={
            <>
              {updateCount > 0 && writable && openUpdates ? (
                <Button variant="primary" size="lg" onClick={openUpdates}>
                  {t("games.summary.updateAll", { count: updateCount })}
                </Button>
              ) : null}
              {addButton}
            </>
          }
        >
          <p>{summaryLine}</p>
        </SummaryPanel>
      ) : null}
      {error ? <ErrorPanel error={error} onRetry={reload} /> : null}
      {!final && !error ? <LoadingStrip snapshot={readingSnapshot(stream)} title={t("games.reading.title")} slowNote={t("games.reading.slow")} /> : null}
      {final && doneShown ? <LoadingStrip snapshot={readingSnapshot(stream)} title="" finished={t("games.reading.done", { count: libraryCount })} onGone={() => setDoneShown(false)} /> : null}
      {loading && !data ? <SkeletonRows kind="games" count={6} /> : null}
      {data && games.length === 0 ? <EmptyState icon={<Gamepad2 size={28} aria-hidden="true" />} title={t("games.empty.title")} body={t("games.empty.body")} action={<Button variant="primary" size="lg" onClick={openAdd} disabled={!canAdd}>{t("games.empty.action")}</Button>} /> : null}
      {games.length > 0 ? (
        <>
          <div className="toolbar games-toolbar">
            <SearchBox value={query} onChange={setQuery} />
            <SortSelect<SortId> label={t("games.sort.label")} value={sort} onChange={setSort} options={sortOptions} />
            <ViewToggle mode={mode} onChange={setMode} />
            {canChange ? (
              <Button icon={<ListChecks size={16} aria-hidden="true" />} aria-pressed={selecting} onClick={() => (selecting ? stopSelecting() : setSelecting(true))} disabled={!writable}>
                {t("select.toggle")}
              </Button>
            ) : null}
          </div>
          <FilterChips<FilterId | "all"> label={t("games.chips.label")} value={chipValue} onChange={setChip} choices={chipChoices} />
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
          </div>
          {shown.length === 0 && onlyArchived ? (
            <EmptyState icon={<Archive size={28} aria-hidden="true" />} title={t("games.archived.none.title")} body={t("games.archived.none.body", { count: archivedGames.length })} action={<Button onClick={() => setFilters(new Set<FilterId>(["archived"]))}>{t("games.chip.archived")}</Button>} />
          ) : shown.length === 0 ? (
            <EmptyState icon={<SearchX size={28} aria-hidden="true" />} title={t("games.noMatch.title")} body={t("games.noMatch.body")} action={<button type="button" className="btn-secondary" onClick={() => { setQuery(""); setFilters(new Set()); }}>{t("games.noMatch.action")}</button>} />
          ) : (
            <GameGrid games={shown} mode={mode} favourites={favourites} onOpen={setOpen} onToggleFavourite={(g) => toggleFavourite(g.id)} selecting={selecting} selectedIds={selected} onToggleSelect={toggleSelect} onUpdate={writable ? (g) => setAction({ kind: "update", game: g }) : undefined} />
          )}
        </>
      ) : null}
      <EmummcSection onOpen={setOpen} favourites={favourites} onToggleFavourite={(g) => toggleFavourite(g.id)} />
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
          names={Object.fromEntries(games.map((g) => [g.id, g.name]))}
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
