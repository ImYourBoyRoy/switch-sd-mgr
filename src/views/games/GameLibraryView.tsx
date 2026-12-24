// ./src/views/games/GameLibraryView.tsx
/**
 * The Game library: choose the game folders, press "Look for games", and see the library as one row per GAME (cover, name and maker, game
 * version, update version, extras have of known, size, state tags) while the scan is still filling it. Search, filters with live counts, sort
 * and grouping are the engine's; the list is windowed so hundreds of games stay smooth. "Add to card" opens the Add games step with the chosen
 * games. Nothing here changes a card or a file: it reads the folders and says what it found.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { CirclePlus, Copy, FolderOpen, Gamepad2, Package, PackageOpen, Search, SearchX, ArrowUpCircle } from "lucide-react";
import type { LucideIcon } from "lucide-react";
import { t } from "../../i18n";
import { relativeTime } from "../../api/format";
import { toUiError, useGamesApi } from "../../api/gamesApi";
import type { LibraryFilterId, LibraryGame, LibraryGroup, LibraryList, LibrarySort, UiError } from "../../api/types";
import { PageHeader } from "../../components/ui";
import { Button, EmptyState, ErrorPanel, LiveLoader, SkeletonRows, useSnapshotOf, useToast } from "../../components/kit";
import { useCopy, usePageRefresh, useRememberedState } from "../../components/native";
import type { RowMenu } from "../../components/native";
import { useAppActions } from "../../hooks/useAppActions";
import { shortcutText, withShortcut } from "../../lib/nativeKeys";
import { oneOf, writeRemembered } from "../../lib/nativeStorage";
import { useGames } from "./GamesContext";
import { AddFolderEmpty, LibraryFolders } from "./LibraryFolders";
import { LibraryDrawer } from "./LibraryDrawer";
import { LibraryListView } from "./LibraryRows";
import { LibraryToolbar } from "./LibraryToolbar";
import { LIBRARY_FILTERS, chooseHint, scanDoneText } from "./libraryModel";
import { readRemembered } from "../../lib/nativeStorage";
import { useFolderActions } from "./useFolderActions";
import { useLibraryFolders } from "./useLibrary";
import { useFolderScan } from "./useFolderScan";

const GROUP_KEY = "ssm.libraryGroup";

/** "Looked at 140 of 530 files. Found 118 games, 12 updates and 40 extras." from what the scan has reported so far. */
function scanCounts(snapshot: { done: number | null; total: number | null; found: Record<string, number> }): string {
  const found = snapshot.found;
  const counts = t("library.scan.counts", { games: found.games ?? 0, updates: found.updates ?? 0, extras: found.extras ?? 0 });
  return snapshot.done !== null && snapshot.total !== null && snapshot.total > 0 ? `${t("library.scan.progress", { done: Math.min(snapshot.done, snapshot.total), total: snapshot.total })} ${counts}` : counts;
}
/** One number of the overview with its icon; the ones about the card are buttons that show just those games. */
function Stat({ icon: Icon, value, label, tone, onShow, active }: { icon: LucideIcon; value: number; label: string; tone?: "accent"; onShow?: () => void; active?: boolean }) {
  const body = (
    <>
      <span className="tile-icon" data-tone={tone} aria-hidden="true">
        <Icon size={20} strokeWidth={2} />
      </span>
      <span className="library-overview-text">
        <strong className="num">{value}</strong>
        <span>{label}</span>
      </span>
    </>
  );
  return onShow ? (
    <button type="button" className="library-overview-stat" data-action="true" aria-pressed={active} title={t("library.summary.showThese")} onClick={onShow}>
      {body}
    </button>
  ) : (
    <div className="library-overview-stat">{body}</div>
  );
}

const GROUPS: LibraryGroup[] = ["none", "letter", "folder", "status"];

function readGroup(): LibraryGroup {
  try {
    const stored = window.localStorage.getItem(GROUP_KEY);
    return GROUPS.find((g) => g === stored) ?? "letter";
  } catch {
    return "letter";
  }
}

export function GameLibraryView({ openAdd }: { openAdd: (applicationIds: string[]) => void }) {
  const api = useGamesApi();
  const { card, cardGames } = useGames();
  const toast = useToast();
  const folders = useLibraryFolders();
  const [list, setList] = useState<LibraryList | null>(null);
  const [error, setError] = useState<UiError | null>(null);
  const [query, setQuery] = useState("");
  // The chip and the sort are remembered for next time; a remembered chip that matches nothing today is dropped once the list has arrived.
  const [filters, setFilters] = useState<ReadonlySet<LibraryFilterId>>(() => {
    const chip = readRemembered<LibraryFilterId | "all">("libraryFilter", "all", oneOf<LibraryFilterId | "all">(["all", ...LIBRARY_FILTERS]));
    return chip === "all" ? new Set<LibraryFilterId>() : new Set<LibraryFilterId>([chip]);
  });
  const [sort, setSort] = useRememberedState<LibrarySort>("librarySort", "name", oneOf<LibrarySort>(["name", "newest", "size"]));
  const [group, setGroupState] = useState<LibraryGroup>(readGroup);
  const [folder, setFolder] = useState("");
  const [open, setOpen] = useState<string | null>(null);
  const [selecting, setSelecting] = useState(false);
  const [selected, setSelected] = useState<ReadonlySet<string>>(new Set());
  const [compare, setCompare] = useState(false);
  const [manage, setManage] = useState(false);
  const [tick, setTick] = useState(0);
  const run = useRef(0);

  const setGroup = (next: LibraryGroup) => {
    setGroupState(next);
    try {
      window.localStorage.setItem(GROUP_KEY, next);
    } catch {
      /* not remembered */
    }
  };

  const found = useRef<Record<string, number>>({});
  const scan = useFolderScan((summary) => {
    void folders.reload();
    setTick((n) => n + 1);
    if (summary) toast.push({ tone: "neutral", text: scanDoneText(summary, found.current), ttl: 5000 });
  });
  useEffect(() => {
    if (scan.progress?.found) found.current = scan.progress.found;
  }, [scan.progress]);
  const snapshot = useSnapshotOf(scan.progress);
  const scanning = scan.scanning;
  const writable = card?.writable ?? false;
  // Adding needs a card the app may change AND games it may add to: a card whose games live in the console's own storage says so (the engine's words) instead of leading to a page with nothing on it.
  const canAdd = writable && (cardGames?.canInstall ?? true);
  const hint = canAdd ? null : chooseHint(card, cardGames);
  const cardId = compare && card ? card.id : undefined;

  // The list: asked again when the search, filters, sort, grouping or card change, and about every second while a scan fills it.
  const filterKey = [...filters].sort().join(",");
  useEffect(() => {
    const mine = (run.current += 1);
    const timer = window.setTimeout(() => {
      api
        .libraryList({ query, filters: [...filters], folder: folder || undefined, sort, group, cardId })
        .then(
          (next) => {
            if (mine !== run.current) return;
            setList(next);
            setError(null);
          },
          (raw) => mine === run.current && setError(toUiError(raw)),
        )
        .finally(() => mine === run.current && setCompare(card !== null));
    }, query === "" ? 0 : 150);
    return () => window.clearTimeout(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [api, query, filterKey, sort, group, folder, cardId, tick, card?.id]);
  useEffect(() => {
    if (!scanning) return;
    // The saved index is flushed as the scan goes, so the list and each folder's counts fill while it runs.
    let beats = 0;
    const timer = window.setInterval(() => {
      beats += 1;
      setTick((n) => n + 1);
      if (beats % 3 === 0) void folders.reload();
    }, 900);
    return () => window.clearInterval(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [scanning]);

  const gameFolders = (folders.data?.folders ?? []).filter((f) => f.purpose === "games");
  const hasFolders = (folders.data?.folders.length ?? 0) > 0;
  // Folders kept for other things (firmware, apps) are not game folders: with none for games the page asks for one, like with no folder at all.
  const hasGameFolders = gameFolders.length > 0;
  const noFolders = folders.data !== null && !hasGameFolders;
  const anyEnabled = gameFolders.some((f) => f.enabled);
  const lastLooked = folders.data?.lastScan ?? null;
  const canLook = anyEnabled && !scanning;
  const setOnly = (id: LibraryFilterId) => setFilters((current) => (current.has(id) ? new Set() : new Set([id])));
  const toggleFilter = (id: LibraryFilterId) =>
    setFilters((current) => {
      const next = new Set(current);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  const toggleSelect = useCallback((game: LibraryGame) => {
    setSelected((current) => {
      const next = new Set(current);
      if (next.has(game.id)) next.delete(game.id);
      else next.add(game.id);
      return next;
    });
  }, []);
  const stopSelecting = () => {
    setSelecting(false);
    setSelected(new Set());
  };
  const open_ = useCallback((game: LibraryGame) => setOpen(game.id), []);
  useEffect(() => {
    writeRemembered("libraryFilter", [...filters][0] ?? "all");
  }, [filters]);
  const checkedChip = useRef(false);
  useEffect(() => {
    // The first answer is read without the card; the chips about the card only count once the list was compared with it.
    if (!list || checkedChip.current || (card !== null && !list.card)) return;
    checkedChip.current = true;
    if (filters.size > 0 && [...filters].every((id) => (list.counts[id] ?? 0) === 0)) setFilters(new Set());
    // Only the first answer decides: after that the person is the one choosing.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [list]);
  const filtered = query.trim() !== "" || filters.size > 0 || folder !== "";
  const rows = list?.rows ?? [];
  const counts = list?.counts;
  const subtitle = t("library.subtitle");
  const cardLabel = card?.label;
  const withCard = Boolean(cardId && list?.card);
  const chosenAddable = useMemo(() => [...selected], [selected]);

  const look = (rescan = false) => void scan.start(rescan);
  // The folder manager: look through one folder, open it in the file manager, give it a new name. An engine without a call leaves its button out.
  const lookOne = (f: { label: string }) => void scan.start(false, f.label);
  const folderActions = useFolderActions(folders, (renamed) => {
    if (renamed && folder === renamed.from) setFolder("");
    setTick((n) => n + 1);
  });
  const errors = error ?? folders.error ?? scan.error;
  // F5 and Ctrl+R: the screen's own "Look again".
  usePageRefresh(() => look(), canLook && hasGameFolders);
  const copy = useCopy();
  const { openFolder } = useAppActions();
  const rowsById = useMemo(() => new Map((list?.rows ?? []).map((g) => [g.id, g])), [list]);
  const pathOfFolder = (label: string) => folders.data?.folders.find((f) => f.label === label)?.path;
  /** The context menu of a game row (or of the whole choice): the details, adding to the card through the same Add games step, the folder it is in, copying its name. */
  const menuFor = (id: string, targets: string[]): RowMenu | null => {
    const game = rowsById.get(id);
    if (!game) return null;
    const noAdd = (g: LibraryGame) => (!canAdd ? (hint ?? t("library.choose.cannot")) : g.card?.cantAdd ? t(g.card.cantAdd === "damaged" ? "library.cant.damaged" : "library.cant.no_game") : undefined);
    if (targets.length > 1) {
      const addable = targets.filter((target) => {
        const g = rowsById.get(target);
        return g !== undefined && noAdd(g) === undefined;
      });
      return {
        label: t("native.menu.label.many", { count: targets.length }),
        groups: [[{ id: "add", label: t("native.menu.addMany", { count: addable.length }), icon: CirclePlus, disabled: addable.length === 0 ? (hint ?? t("library.choose.cannot")) : undefined, run: () => openAdd(addable) }]],
      };
    }
    const places = [...new Set(game.folders)].flatMap((label) => {
      const path = pathOfFolder(label);
      return path ? [{ label, path }] : [];
    });
    return {
      label: t("native.menu.label", { name: game.label }),
      groups: [
        [
          { id: "open", label: t("native.menu.open"), icon: PackageOpen, hint: shortcutText("list-open"), run: () => setOpen(game.id) },
          { id: "add", label: t("library.drawer.add"), icon: CirclePlus, disabled: noAdd(game), run: () => openAdd([game.id]) },
        ],
        places.slice(0, 3).map((place) => ({ id: `folder-${place.label}`, label: places.length === 1 ? t("folders.mgr.action.open") : `${t("folders.mgr.action.open")}: ${place.label}`, icon: FolderOpen, run: () => openFolder(place.path) })),
        [
          { id: "copy", label: t("native.menu.copyName"), icon: Copy, run: () => copy(game.label) },
          places[0] ? { id: "copy-path", label: t("native.menu.copyPath"), icon: Copy, run: () => copy(places[0].path) } : null,
        ],
      ],
    };
  };
  // Plain clicks keep opening a game (as the checkboxes always did); Ctrl- and Shift-click, Ctrl+A and Space choose, and the choice feeds the same "Add to card" bar.
  const nav = {
    onSelectingChange: (on: boolean) => (on ? setSelecting(true) : stopSelecting()),
    onSelectedChange: setSelected,
    enabled: canAdd,
    canSelect: (id: string) => rowsById.get(id)?.card?.cantAdd === undefined,
    menuFor,
  };
  // One filled button at a time: the empty state's own Look button, or the selection bar's Add, takes it from the header.
  const nothingFound = hasGameFolders && list !== null && list.total === 0 && !scanning && !error;
  // The next step is adding what the card is missing when the card is compared and something is new to it; otherwise it is looking for games.
  const addNext = withCard && canAdd && !selecting && Boolean(counts && (counts.not_on_card > 0 || counts.update_ready > 0));
  const lookPrimary = !(nothingFound || selecting || addNext);

  return (
    <div className="view view-fill library-view">
      <PageHeader
        title={t("library.title")}
        subtitle={subtitle}
        actions={
          <>
            {list && list.total > 0 ? (
              <Button variant={addNext ? "primary" : "secondary"} aria-pressed={selecting} onClick={() => (selecting ? stopSelecting() : setSelecting(true))} disabled={!canAdd} title={hint ?? undefined} aria-describedby={hint ? "library-choose-hint" : undefined}>
                {t("library.choose")}
              </Button>
            ) : null}
            {hint ? (
              <span id="library-choose-hint" className="sr-only">
                {hint}
              </span>
            ) : null}
            {hasGameFolders ? (
              <Button variant={lookPrimary ? "primary" : "secondary"} icon={<Search size={18} aria-hidden="true" />} onClick={() => look()} disabled={!canLook} title={list && list.total > 0 ? withShortcut(t("library.look.again"), "refresh") : undefined}>
                {list && list.total > 0 ? t("library.look.again") : t("library.look")}
              </Button>
            ) : null}
          </>
        }
      />
      {hasGameFolders && list && list.total > 0 ? (
        <section className="library-overview" aria-label={t("library.summary.label")}>
          <Stat icon={Gamepad2} value={list.total} label={t("library.summary.games")} />
          {withCard ? null : <Stat icon={Package} value={list.packages} label={t("library.summary.packages")} />}
          {withCard ? null : <Stat icon={FolderOpen} value={gameFolders.length} label={t("library.summary.folders")} />}
          {withCard && counts ? (
            <>
              <Stat icon={CirclePlus} tone="accent" value={counts.not_on_card} label={t("library.summary.notOnCard", { card: cardLabel ?? "" })} onShow={() => setOnly("not_on_card")} active={filters.has("not_on_card")} />
              <Stat icon={ArrowUpCircle} tone="accent" value={counts.update_ready} label={t("library.summary.updateReady")} onShow={() => setOnly("update_ready")} active={filters.has("update_ready")} />
            </>
          ) : null}
        </section>
      ) : null}
      {errors ? <ErrorPanel error={errors} onRetry={() => { setError(null); folders.clearError(); scan.clearError(); setTick((n) => n + 1); }} /> : null}
      {folders.data === null && !folders.error ? <SkeletonRows kind="sources" count={2} /> : null}
      {noFolders ? <AddFolderEmpty busy={false} onAdd={() => void folders.add("games")} /> : null}
      {hasFolders && folders.data ? (
        <LibraryFolders
          folders={folders.data.folders}
          busy={scanning}
          open={manage || (list !== null && list.total === 0 && !scanning)}
          onToggleOpen={() => setManage((v) => !v)}
          onAdd={(purpose) => void folders.add(purpose)}
          lastScan={lastLooked}
          lookingAt={scan.folder}
          onLook={lookOne}
          onRetry={() => void folders.reload()}
          onOpen={folderActions.open}
          onRename={folderActions.rename}
          can={folderActions.can}
          onSetEnabled={(f, enabled) => void folders.setEnabled(f.label, enabled).then(() => setTick((n) => n + 1))}
          onRemove={(f) => void folders.remove(f.label).then(() => setTick((n) => n + 1))}
        />
      ) : null}
      {scanning ? (
        <LiveLoader
          scene="library"
          size="sm"
          snapshot={snapshot.message ? snapshot : { ...snapshot, message: t("library.scan.starting") }}
          title={t("loader.title.library")}
          note={`${scanCounts(snapshot)} ${t("progress.canUse")} ${t("progress.cancelSafe")}`}
          actions={
            <button type="button" className="btn-secondary" onClick={scan.stop}>
              {t("progress.cancel")}
            </button>
          }
        />
      ) : null}
      {hasGameFolders && !list && !error ? <SkeletonRows kind="games" count={6} /> : null}
      {hasGameFolders && list && list.namesPending > 0 && !scanning ? <p className="drawer-note">{t("library.names.pending", { count: list.namesPending })}</p> : null}
      {nothingFound ? (
        <div className="library-nothing">
          <EmptyState
            icon={<Search size={28} aria-hidden="true" />}
            title={t(!anyEnabled ? "library.nothing.paused.title" : lastLooked !== null ? "library.nothing.looked.title" : "library.nothing.title")}
            body={!anyEnabled ? t("library.nothing.paused.body") : lastLooked !== null ? t("library.nothing.looked.body", { when: relativeTime(lastLooked) }) : t("library.nothing.body")}
            action={canLook ? <Button variant="primary" size="lg" onClick={() => look()}>{t(lastLooked !== null ? "library.look.again" : "library.look")}</Button> : undefined}
          />
        </div>
      ) : null}
      {hasGameFolders && list && list.total > 0 && counts ? (
        <>
          <LibraryToolbar query={query} onQuery={setQuery} filters={filters} onToggleFilter={toggleFilter} onClearFilters={() => setFilters(new Set())} counts={counts} withCard={withCard} sort={sort} onSort={setSort} group={group} onGroup={setGroup} folders={list.folders} folder={folder} onFolder={setFolder} countText={filtered ? t("library.count.filtered", { shown: list.matched, total: list.total }) : ""} />
          {selecting ? (
            <div className="select-bar" role="group" aria-label={t("library.choose.bar")}>
              <span className="select-count" aria-live="polite">
                {t("select.count", { count: selected.size })}
              </span>
              <span className="toolbar-end">
                <button type="button" className="btn-primary" disabled={selected.size === 0} onClick={() => openAdd(chosenAddable)}>
                  {t("library.choose.add")}
                </button>
                <button type="button" className="btn-ghost" onClick={stopSelecting}>
                  {t("common.cancel")}
                </button>
              </span>
            </div>
          ) : null}
          {rows.length === 0 ? (
            <EmptyState icon={<SearchX size={28} aria-hidden="true" />} title={t("games.noMatch.title")} body={t("games.noMatch.body")} action={<Button onClick={() => { setQuery(""); setFilters(new Set()); setFolder(""); }}>{t("games.noMatch.action")}</Button>} />
          ) : (
            <LibraryListView list={list} group={group} mode="library" cardLabel={cardLabel} selectable={selecting} selectedIds={selected} onOpen={open_} onToggle={toggleSelect} nav={nav} />
          )}
        </>
      ) : null}
      {open ? (
        <LibraryDrawer
          applicationId={open}
          cardId={cardId}
          cardLabel={cardLabel}
          onClose={() => setOpen(null)}
          onAdd={canAdd ? (id) => { setOpen(null); openAdd([id]); } : undefined}
        />
      ) : null}
    </div>
  );
}
