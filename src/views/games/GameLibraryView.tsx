// ./src/views/games/GameLibraryView.tsx
/**
 * The Game library: choose the game folders, press "Look for games", and see the library as one row per GAME (cover, name and maker, game
 * version, update version, extras have of known, size, state tags) while the scan is still filling it. Search, filters with live counts, sort
 * and grouping are the engine's; the list is windowed so hundreds of games stay smooth. "Add to card" opens the Add games step with the chosen
 * games. Nothing here changes a card or a file: it reads the folders and says what it found.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { CirclePlus, FolderOpen, Gamepad2, Package, Search, SearchX, ArrowUpCircle } from "lucide-react";
import type { LucideIcon } from "lucide-react";
import { t } from "../../i18n";
import { toUiError, useGamesApi } from "../../api/gamesApi";
import type { LibraryFilterId, LibraryGame, LibraryGroup, LibraryList, LibrarySort, UiError } from "../../api/types";
import { PageHeader } from "../../components/ui";
import { Button, EmptyState, ErrorPanel, LiveLoader, SkeletonRows, useSnapshotOf, useToast } from "../../components/kit";
import { useGames } from "./GamesContext";
import { AddFolderEmpty, LibraryFolders } from "./LibraryFolders";
import { LibraryDrawer } from "./LibraryDrawer";
import { LibraryListView } from "./LibraryRows";
import { LibraryToolbar } from "./LibraryToolbar";
import { useLibraryFolders, useLibraryScan } from "./useLibrary";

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
  const { card } = useGames();
  const toast = useToast();
  const folders = useLibraryFolders();
  const [list, setList] = useState<LibraryList | null>(null);
  const [error, setError] = useState<UiError | null>(null);
  const [query, setQuery] = useState("");
  const [filters, setFilters] = useState<ReadonlySet<LibraryFilterId>>(new Set());
  const [sort, setSort] = useState<LibrarySort>("name");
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
  const scan = useLibraryScan((summary) => {
    void folders.reload();
    setTick((n) => n + 1);
    if (summary) toast.push({ tone: "neutral", text: summary.cancelled ? t("library.scan.stopped") : t("library.scan.done", { games: found.current.games ?? 0, updates: found.current.updates ?? 0, extras: found.current.extras ?? 0 }), ttl: 5000 });
  });
  useEffect(() => {
    if (scan.progress?.found) found.current = scan.progress.found;
  }, [scan.progress]);
  const snapshot = useSnapshotOf(scan.progress);
  const scanning = scan.scanning;
  const writable = card?.writable ?? false;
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
  const noFolders = folders.data !== null && !hasFolders;
  const canLook = gameFolders.some((f) => f.enabled) && !scanning;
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
  const filtered = query.trim() !== "" || filters.size > 0 || folder !== "";
  const rows = list?.rows ?? [];
  const counts = list?.counts;
  const subtitle = t("library.subtitle");
  const cardLabel = card?.label;
  const withCard = Boolean(cardId && list?.card);
  const chosenAddable = useMemo(() => [...selected], [selected]);

  const look = (rescan = false) => void scan.start(rescan);
  const errors = error ?? folders.error ?? scan.error;
  // One filled button at a time: the empty state's own Look button, or the selection bar's Add, takes it from the header.
  const nothingFound = hasFolders && list !== null && list.total === 0 && !scanning && !error;
  // The next step is adding what the card is missing when the card is compared and something is new to it; otherwise it is looking for games.
  const addNext = withCard && writable && !selecting && Boolean(counts && (counts.not_on_card > 0 || counts.update_ready > 0));
  const lookPrimary = !(nothingFound || selecting || addNext);

  return (
    <div className="view view-fill library-view">
      <PageHeader
        title={t("library.title")}
        subtitle={subtitle}
        actions={
          <>
            {list && list.total > 0 ? (
              <Button variant={addNext ? "primary" : "secondary"} aria-pressed={selecting} onClick={() => (selecting ? stopSelecting() : setSelecting(true))} disabled={!writable} title={writable ? undefined : t("library.choose.none")}>
                {t("library.choose")}
              </Button>
            ) : null}
            {hasFolders ? (
              <Button variant={lookPrimary ? "primary" : "secondary"} icon={<Search size={18} aria-hidden="true" />} onClick={() => look()} disabled={!canLook}>
                {list && list.total > 0 ? t("library.look.again") : t("library.look")}
              </Button>
            ) : null}
          </>
        }
      />
      {hasFolders && list && list.total > 0 ? (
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
          onRescan={() => look(true)}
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
      {hasFolders && !list && !error ? <SkeletonRows kind="games" count={6} /> : null}
      {hasFolders && list && list.namesPending > 0 && !scanning ? <p className="drawer-note">{t("library.names.pending", { count: list.namesPending })}</p> : null}
      {hasFolders && list && list.total === 0 && !scanning && !error ? (
        <div className="library-nothing">
          <EmptyState icon={<Search size={28} aria-hidden="true" />} title={t("library.nothing.title")} body={t("library.nothing.body")} action={canLook ? <Button variant="primary" size="lg" onClick={() => look()}>{t("library.look")}</Button> : undefined} />
        </div>
      ) : null}
      {hasFolders && list && list.total > 0 && counts ? (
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
            <LibraryListView list={list} group={group} mode="library" cardLabel={cardLabel} selectable={selecting} selectedIds={selected} onOpen={open_} onToggle={toggleSelect} />
          )}
        </>
      ) : null}
      {open ? (
        <LibraryDrawer
          applicationId={open}
          cardId={cardId}
          cardLabel={cardLabel}
          onClose={() => setOpen(null)}
          onAdd={writable ? (id) => { setOpen(null); openAdd([id]); } : undefined}
        />
      ) : null}
    </div>
  );
}
