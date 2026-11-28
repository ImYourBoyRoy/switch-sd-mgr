// ./src/views/games/MyGamesView.tsx
/** My Games: pictures or a list of everything on the selected card, with search, filters, favourites and a detail panel. */
import { useMemo, useState } from "react";
import { Plus } from "lucide-react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { formatBytes } from "../../api/format";
import { useGamesApi } from "../../api/gamesApi";
import type { Game, GamePart, RemoveItem } from "../../api/types";
import { PageHeader } from "../../components/ui";
import { Drawer, EmptyState, ErrorPanel, FilterMenu, GameArt, GameGrid, SearchBox, Skeleton, SortSelect, StatusLegend, StorageChip, ViewToggle } from "../../components/kit";
import { ActionFlow } from "./ActionFlow";
import { RemoveFlow } from "./RemoveFlow";
import type { ActionRequest } from "./ActionFlow";
import { useCardData, useGames, usePersistentSet } from "./GamesContext";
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

const FILTER_IDS: FilterId[] = ["console", "card", "update", "extra", "problem", "favourite"];

function partLabel(part: GamePart): string {
  if (part.kind === "update") return t("drawer.update", { version: part.displayVersion ?? "" });
  if (part.kind === "extra") return part.name ?? t("drawer.part.extra");
  return t("drawer.game");
}

function GameDrawer({ game, writable, onClose, onAction, onRemove }: { game: Game; writable: boolean; onClose: () => void; onAction: (request: ActionRequest) => void; onRemove: (parts: RemoveItem["parts"]) => void }) {
  const extras = game.parts.filter((p) => p.kind === "extra");
  const hasUpdate = game.parts.some((p) => p.kind === "update");
  const onCard = game.storage === "card" || game.storage === "both";
  return (
    <Drawer label={game.name} onClose={onClose}>
      <div className="drawer-head">
        <GameArt url={game.iconUrl} name={game.name} size="lg" />
        <div>
          <p className="drawer-sub">{t("drawer.publisher", { name: game.publisher })}</p>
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
      <section className="drawer-section">
        <h3>{t("drawer.what")}</h3>
        <ul className="part-list">
          {game.parts.map((p) => (
            <li className="part-item" key={p.titleId}>
              <span>{partLabel(p)}</span>
              <span>{formatBytes(p.sizeBytes)}</span>
            </li>
          ))}
          {game.parts.length === 0 ? <li className="part-item">{t("drawer.size", { size: formatBytes(game.sizeBytes) })}</li> : null}
        </ul>
      </section>
      {writable ? (
        <section className="drawer-section">
          <h3>{t("drawer.actions")}</h3>
          <div className="drawer-actions">
            <button type="button" className="btn-secondary" onClick={() => onAction({ kind: "move", game, to: onCard ? "console" : "card" })}>
              {onCard ? t("drawer.action.moveToConsole") : t("drawer.action.moveToCard")}
            </button>
            {extras.length > 0 ? (
              <button type="button" className="btn-secondary" onClick={() => onRemove("extras")}>
                {t("drawer.action.removeExtras")}
              </button>
            ) : null}
            {hasUpdate ? (
              <button type="button" className="btn-secondary" onClick={() => onRemove("update")}>
                {t("drawer.action.removeUpdate")}
              </button>
            ) : null}
            <button type="button" className="btn-danger" onClick={() => onRemove("everything")}>
              {t("drawer.action.removeAll")}
            </button>
          </div>
          <p className="drawer-note">{t("drawer.moveNote")}</p>
          <p className="drawer-note">{t("drawer.action.safe")}</p>
        </section>
      ) : null}
    </Drawer>
  );
}

export function MyGamesView({ openAdd }: { openAdd: () => void }) {
  const api = useGamesApi();
  const { card } = useGames();
  const { data, loading, error, reload } = useCardData((id) => api.listGames(id));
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

  const games = useMemo(() => data ?? [], [data]);
  const counts = useMemo(() => filterCounts(games, favourites), [games, favourites]);
  const shown = useMemo(() => sortGames(filterGames(games, query, filters, favourites), sort, favourites), [games, query, filters, favourites, sort]);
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
  const filtered = query.trim() !== "" || filters.size > 0;
  return (
    <div className="view view-fill games-view">
      <PageHeader
        title={t("games.title")}
        subtitle={t("games.subtitle")}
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
      {loading && !data ? <Skeleton height={320} /> : null}
      {data && games.length === 0 ? <EmptyState title={t("games.empty.title")} body={t("games.empty.body")} action={<button type="button" className="btn-primary" onClick={openAdd}>{t("games.empty.action")}</button>} /> : null}
      {games.length > 0 ? (
        <>
          <div className="toolbar">
              <SearchBox value={query} onChange={setQuery} />
              <FilterMenu<FilterId> label={t("games.filter.button")} active={filters} onToggle={toggleFilter} onClear={() => setFilters(new Set())} options={FILTER_IDS.filter((id) => counts[id] > 0 || filters.has(id)).map((id) => ({ id, label: t(`games.filter.${id}` as StringKey), count: counts[id] }))} />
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
          <div className="toolbar-meta">
            <span aria-live="polite">{filtered ? t("games.count.filtered", { shown: shown.length, total: games.length }) : t("games.count", { count: shown.length })}</span>
            {mode === "grid" ? <StatusLegend /> : null}
          </div>
          {shown.length === 0 ? (
            <EmptyState title={t("games.noMatch.title")} body={t("games.noMatch.body")} action={<button type="button" className="btn-secondary" onClick={() => { setQuery(""); setFilters(new Set()); }}>{t("games.noMatch.action")}</button>} />
          ) : (
            <GameGrid games={shown} mode={mode} favourites={favourites} onOpen={setOpen} onToggleFavourite={(g) => toggleFavourite(g.id)} selecting={selecting} selectedIds={selected} onToggleSelect={toggleSelect} />
          )}
        </>
      ) : null}
      {open && !action && !removing ? <GameDrawer game={open} writable={writable} onClose={() => setOpen(null)} onAction={setAction} onRemove={(parts) => setRemoving([{ gameId: open.id, parts }])} /> : null}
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
