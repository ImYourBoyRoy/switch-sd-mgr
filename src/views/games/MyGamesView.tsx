// ./src/views/games/MyGamesView.tsx
/** My Games: pictures or a list of everything on the selected card, with search, filters, favourites and a detail panel. */
import { useEffect, useMemo, useRef, useState } from "react";
import { Archive, ArrowRightLeft, ArrowUpCircle, Copy, Gamepad2, ListChecks, PackageOpen, SearchX, ShieldCheck, Trash2 } from "lucide-react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { formatBytes } from "../../api/format";
import { useGamesApi } from "../../api/gamesApi";
import type { Game, RemoveItem } from "../../api/types";
import { Button, EmptyState, ErrorPanel, FilterChips, GameGrid, LoadingStrip, SearchBox, SkeletonRows, SortSelect, SummaryPanel, ViewToggle } from "../../components/kit";
import type { LoaderSnapshot } from "../../components/kit";
import type { GameStream } from "../../api/gameStream";
import { useCopy, usePageRefresh, useRememberedState } from "../../components/native";
import type { RowMenu } from "../../components/native";
import { oneOf } from "../../lib/nativeStorage";
import { shortcutText, withShortcut } from "../../lib/nativeKeys";
import { useGamesList } from "./useGamesList";
import { GamesCheck } from "./GamesCheck";
import { rememberedLine } from "./gamesCheckModel";
import { useCheckMemory } from "./useGamesCheck";
import { subscribeGamesCheck, takeGamesCheckRequest } from "../../lib/gamesCheckRequest";
import { subscribeGamesIntent, takeGamesIntent } from "../../lib/gamesIntent";
import { ActionFlow } from "./ActionFlow";
import { ArchivedDrawer } from "./ArchivedDrawer";
import { ArchivedReview } from "./ArchivedReview";
import { blank } from "./archivedModel";
import { ReinstallManyFlow } from "./ReinstallManyFlow";
import { useArchivedMatch } from "./useArchivedMatch";
import { GameDrawer } from "./GameDrawer";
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

const STAGE_WORDS = { idle: "games.reading.stage.list", list: "games.reading.stage.list", names: "games.reading.stage.names", remembered: "games.reading.stage.remembered", done: "games.reading.stage.names" } as const;

/** What the strip above the list says while the card's games are read: the stage in words and the engine's own counts (none until it has them). */
function readingSnapshot(stream: GameStream): LoaderSnapshot {
  return { stage: stream.stage, message: t(STAGE_WORDS[stream.stage]), done: stream.done, total: stream.total, found: { games: stream.games, archived: stream.archived }, discovered: [] };
}

export function MyGamesView({ openAdd, openUpdates, openFolders }: { openAdd: (ids?: unknown) => void; openUpdates?: () => void; /** Where "Install again" sends the person when none of the game folders has the file. */ openFolders?: () => void }) {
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
  // The chip and the sort are remembered for next time (a remembered chip that matches nothing today is simply not applied; see `filters`).
  const [chip, rememberChip] = useRememberedState<FilterId | "all">("gamesFilter", "all", oneOf<FilterId | "all">(["all", ...FILTER_IDS]));
  const [sort, setSort] = useRememberedState<SortId>("gamesSort", "name", oneOf<SortId>(["name", "size", "recent"]));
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
  // Several archived games installed again in one go (one game goes through the single flow in `action`).
  const [reinstalling, setReinstalling] = useState<Game[] | null>(null);
  // "Check my games" (all of them, or just the ones in `only`), and the little the app remembers of the last check of this card.
  const [checking, setChecking] = useState<{ only?: string[] } | null>(null);
  const { remembered, remember } = useCheckMemory(card?.label);
  // The command palette asks for the window (it never starts the check).
  useEffect(() => subscribeGamesCheck(() => takeGamesCheckRequest() && setChecking({})), []);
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
  const counts = useMemo(() => filterCounts(games, favourites), [games, favourites]);
  const staleChip = chip !== "all" && final && data !== null && counts[chip] === 0;
  const filters = useMemo<ReadonlySet<FilterId>>(() => (chip === "all" || staleChip ? new Set<FilterId>() : new Set<FilterId>([chip])), [chip, staleChip]);
  const setFilters = (next: ReadonlySet<FilterId>) => rememberChip([...next][0] ?? "all");
  usePageRefresh(reload, final);
  // Card health sends the person here to review the archived games: the Archived list is on when they arrive (nothing is read or changed by asking).
  useEffect(
    () =>
      subscribeGamesIntent(() => {
        if (takeGamesIntent() !== "archived") return;
        setQuery("");
        rememberChip("archived");
      }),
    [rememberChip],
  );
  // The panel shows the freshest read of its game (names can arrive after it was opened).
  const openGame = open ? (games.find((g) => g.id === open.id) ?? open) : null;
  const archivedGames = useMemo(() => games.filter((g) => g.archived === true), [games]);
  const libraryCount = games.length - archivedGames.length;
  // While the read goes on, the header follows the engine's own counts (the archived games arrive with the final list).
  const headerGames = final ? libraryCount : stream.games || libraryCount;
  const headerArchived = final ? archivedGames.length : stream.archived || archivedGames.length;
  const showingArchived = filters.has("archived");
  // What the game folders hold of the archived games: asked once for all of them, only while the list or a panel of one is on screen.
  const found = useArchivedMatch(card?.id ?? null, archivedGames, final && (showingArchived || openGame?.archived === true));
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
  const byId = useMemo(() => new Map(games.map((g) => [g.id, g])), [games]);
  const copy = useCopy();
  const allShownSelected = shown.length > 0 && shown.every((g) => selected.has(g.id));
  // Changing a game needs a card the app may write AND games it can reach: games in the console's own storage are shown, never changed.
  const canChange = cardGames?.canChange ?? true;
  const cardWritable = card?.writable ?? false;
  const writable = cardWritable && canChange;
  const canAdd = cardWritable && (cardGames?.canInstall ?? true);
  // Why a game cannot be changed, in the words the screen already uses (the card's own, or the engine's); null when it can.
  const whyNot = !cardWritable ? (card?.reason ?? t("native.menu.lookOnly")) : !canChange ? (cardGames?.why?.whatHappened ?? t("native.menu.cannotChange")) : null;

  /** The context menu of a row (or of the whole choice when the row is part of it). Every item opens the flow the screen already has: nothing here changes a card by itself. */
  const menuFor = (id: string, targets: string[]): RowMenu | null => {
    const game = byId.get(id);
    if (!game) return null;
    if (targets.length > 1) {
      return {
        label: t("native.menu.label.many", { count: targets.length }),
        groups: [[{ id: "remove", label: t("native.menu.removeMany", { count: targets.length }), icon: Trash2, danger: true, hint: shortcutText("list-remove"), disabled: whyNot ?? undefined, run: () => setRemoving(targets.map((gameId) => ({ gameId, parts: "everything" as const }))) }]],
      };
    }
    const reading = game.partial === true;
    const blocked = whyNot ?? (reading ? t("native.menu.reading") : undefined);
    const onCard = game.storage === "card" || game.storage === "both";
    return {
      label: t("native.menu.label", { name: game.name }),
      groups: [
        [
          { id: "open", label: t("native.menu.open"), icon: PackageOpen, hint: shortcutText("list-open"), run: () => setOpen(game) },
          !game.archived ? { id: "check", label: t("gcheck.menu"), icon: ShieldCheck, disabled: reading ? t("native.menu.reading") : undefined, run: () => setChecking({ only: [game.id] }) } : null,
        ],
        [
          game.update && !game.archived ? { id: "update", label: `${t("drawer.action.update")} (${game.update.toVersion})`, icon: ArrowUpCircle, disabled: blocked, run: () => setAction({ kind: "update", game }) } : null,
          game.archived ? { id: "reinstall", label: t("drawer.archived.install"), icon: ArrowUpCircle, disabled: blocked, run: () => setAction({ kind: "reinstall", game, what: "game" }) } : null,
          !game.archived ? { id: "move", label: onCard ? t("drawer.action.moveToConsole") : t("drawer.action.moveToCard"), icon: ArrowRightLeft, disabled: blocked, run: () => setAction({ kind: "move", game, to: onCard ? "console" : "card" }) } : null,
        ],
        [{ id: "copy", label: t("native.menu.copyName"), icon: Copy, run: () => copy(game.name) }],
        [{ id: "remove", label: t(game.archived ? "drawer.archived.remove" : "drawer.action.removeAll"), icon: Trash2, danger: true, hint: shortcutText("list-remove"), disabled: blocked, run: () => setRemoving([{ gameId: game.id, parts: "everything" }]) }],
      ],
    };
  };
  // The two things the archived list does: install again (one game goes through the single flow, several through the one that plans them together) and clear the entries.
  const installAgain = (list: Game[]) => (list.length === 1 ? setAction({ kind: "reinstall", game: list[0], what: "game" }) : list.length > 1 ? setReinstalling(list) : undefined);
  const removeEntries = (list: Game[]) => setRemoving(list.map((g) => ({ gameId: g.id, parts: "everything" as const })));
  const nav = {
    selecting,
    onSelectingChange: (on: boolean) => (on ? setSelecting(true) : stopSelecting()),
    onSelectedChange: setSelected,
    enabled: writable,
    canSelect: (id: string) => byId.get(id)?.partial !== true,
    // Delete starts the same review as the Remove button: nothing is removed until it is confirmed there.
    onDelete: (ids: string[]) => writable && ids.length > 0 && setRemoving(ids.map((gameId) => ({ gameId, parts: "everything" as const }))),
    menuFor,
  };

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
  // Add games is the page bar's button; here the quiet one is the check, which only reads.
  const checkButton = (
    <Button icon={<ShieldCheck size={16} aria-hidden="true" />} title={t("gcheck.button.hint")} onClick={() => setChecking({})} disabled={!final || libraryCount === 0}>
      {t("gcheck.button")}
    </Button>
  );
  const lastCheck = rememberedLine(remembered);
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
              {checkButton}
            </>
          }
        >
          <p>{summaryLine}</p>
          {lastCheck ? <p className="gcheck-last" data-tone={lastCheck.tone}>{lastCheck.text}</p> : null}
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
            {canChange && !showingArchived ? (
              <Button icon={<ListChecks size={16} aria-hidden="true" />} aria-pressed={selecting} onClick={() => (selecting ? stopSelecting() : setSelecting(true))} disabled={!writable}>
                {t("select.toggle")}
              </Button>
            ) : null}
          </div>
          <FilterChips<FilterId | "all"> label={t("games.chips.label")} value={chipValue} onChange={setChip} choices={chipChoices} />
          {selecting && !showingArchived ? (
            <div className="select-bar" role="group" aria-label={t("select.bar")}>
              <label className="switch-row" title={withShortcut(t("select.all"), "list-all")}>
                <input type="checkbox" checked={allShownSelected} onChange={() => setSelected(allShownSelected ? new Set() : new Set(shown.map((g) => g.id)))} /> {t("select.all")}
              </label>
              <span className="select-count" aria-live="polite">
                {t("select.count", { count: selected.size })}
              </span>
              <span className="toolbar-end">
                <button type="button" className="btn-danger" title={withShortcut(t("select.remove"), "list-remove")} disabled={selected.size === 0} onClick={() => setRemoving([...selected].map((gameId) => ({ gameId, parts: "everything" as const })))}>
                  {t("select.remove")}
                </button>
                <button type="button" className="btn-ghost" onClick={stopSelecting}>
                  {t("common.cancel")}
                </button>
              </span>
            </div>
          ) : null}
          <div className="toolbar-meta">
            <span aria-live="polite">{filtered ? t("games.count.filtered", { shown: shown.length, total: games.length }) : t("games.count", { count: shown.length })}</span>
          </div>
          {shown.length === 0 && onlyArchived ? (
            <EmptyState icon={<Archive size={28} aria-hidden="true" />} title={t("games.archived.none.title")} body={t("games.archived.none.body", { count: archivedGames.length })} action={<Button onClick={() => setFilters(new Set<FilterId>(["archived"]))}>{t("games.archived.none.action")}</Button>} />
          ) : shown.length === 0 ? (
            <EmptyState icon={<SearchX size={28} aria-hidden="true" />} title={t("games.noMatch.title")} body={t("games.noMatch.body")} action={<button type="button" className="btn-secondary" onClick={() => { setQuery(""); setFilters(new Set()); }}>{t("games.noMatch.action")}</button>} />
          ) : showingArchived ? (
            <ArchivedReview games={shown} total={archivedGames} writable={writable} found={found} onOpen={setOpen} onInstall={installAgain} onRemove={removeEntries} onOpenFolders={openFolders} />
          ) : (
            <GameGrid games={shown} mode={mode} favourites={favourites} onOpen={setOpen} onToggleFavourite={(g) => toggleFavourite(g.id)} selecting={selecting} selectedIds={selected} onToggleSelect={toggleSelect} onUpdate={writable ? (g) => setAction({ kind: "update", game: g }) : undefined} nav={nav} />
          )}
        </>
      ) : null}
      <EmummcSection onOpen={setOpen} favourites={favourites} onToggleFavourite={(g) => toggleFavourite(g.id)} />
      {openGame && !action && !removing && !reinstalling && !checking ? (
        openGame.archived ? (
          <ArchivedDrawer game={openGame} match={found.matches.get(openGame.id) ?? blank("checking")} writable={writable} onClose={() => setOpen(null)} onInstallAgain={() => installAgain([openGame])} onRemove={() => removeEntries([openGame])} onLook={found.look} onOpenFolders={openFolders ? () => { setOpen(null); openFolders(); } : undefined} />
        ) : (
          <GameDrawer game={openGame} writable={writable} names={names} onClose={() => setOpen(null)} onAction={setAction} onRemove={(item) => setRemoving([{ gameId: openGame.id, ...item }])} onCheck={() => setChecking({ only: [openGame.id] })} />
        )
      ) : null}
      {checking && card ? (
        <GamesCheck
          key={checking.only?.join(",") ?? "all"}
          cardId={card.id}
          cardLabel={card.label}
          games={games}
          only={checking.only}
          canChange={writable}
          paused={removing !== null}
          onChecked={remember}
          onAddAgain={canAdd ? (id) => { setChecking(null); setOpen(null); openAdd([id]); } : undefined}
          onRemove={(id) => setRemoving([{ gameId: id, parts: "everything" }])}
          onClose={() => { setChecking(null); setOpen(null); }}
        />
      ) : null}
      {action ? <ActionFlow key={`${action.kind}-${action.kind === "move" ? action.to : action.kind === "reinstall" ? action.what : ""}`} request={action} onClose={() => { setAction(null); setOpen(null); }} onFollowUp={setAction} onOpenFolders={openFolders ? () => { setAction(null); setOpen(null); openFolders(); } : undefined} /> : null}
      {reinstalling ? <ReinstallManyFlow games={reinstalling} onClose={() => { setReinstalling(null); setOpen(null); }} onOpenFolders={openFolders ? () => { setReinstalling(null); setOpen(null); openFolders(); } : undefined} /> : null}
      {removing ? (
        <RemoveFlow
          items={removing}
          leftover={removing.every((item) => byId.get(item.gameId)?.archived === true)}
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
