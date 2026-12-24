// ./src/views/games/AddPicker.tsx
/**
 * The "Choose what to add" step of the Add games wizard, as a per-GAME list: the same rows and the same engine list as the Game library
 * (cover from the package's own icon, a clean name from the content meta, maker, game version, update version, extras have of known, what adding
 * brings, a state tag in plain words). The card is compared by the engine (`library_list` with a card), so "New to this card", "Update ready",
 * "Extras to add" and "Can't be added" (with the reason) are its words, not computed here. A row's checkbox chooses the game with its sensible
 * default parts; "Choose parts" opens the parts of the game (the game, its update, each extra) so the person can add only the update or only
 * some extras. File names are never shown here: they are in the detail, as "found in folder X as file Y".
 */
import { useCallback, useEffect, useRef, useState } from "react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { toUiError, useGamesApi } from "../../api/gamesApi";
import type { LibraryFilterId, LibraryGame, LibraryList, UiError } from "../../api/types";
import { EmptyState, ErrorPanel, SearchBox, SkeletonRows } from "../../components/kit";
import { LibraryDrawer } from "./LibraryDrawer";
import { LibraryListView } from "./LibraryRows";
import { ADD_FILTERS, isAddable } from "./libraryModel";
import type { Choice, Choices } from "./libraryModel";

/** Up to this many ready games are ticked for the person when the step opens; with more, nothing is ticked on its own. */
export const AUTO_TICK_LIMIT = 30;

type Chip = "all" | LibraryFilterId;

export interface AddPickerProps {
  cardId: string;
  cardLabel: string;
  choices: Choices;
  onChoices: (next: Choices) => void;
  /** True the first time the step opens (what is ready is ticked for the person); false when coming back (Back from Check), so the choices stay as they were. */
  fresh?: boolean;
  /** Takes the person back to "Where from" (shown when the folders hold no games at all). */
  onLookFirst?: () => void;
  /** Bumps when the wizard wants the list read again (after a scan). */
  version?: number;
}

export function AddPicker({ cardId, cardLabel, choices, onChoices, fresh = true, onLookFirst, version = 0 }: AddPickerProps) {
  const api = useGamesApi();
  const [query, setQuery] = useState("");
  const [chip, setChip] = useState<Chip>("ready");
  const [list, setList] = useState<LibraryList | null>(null);
  const [error, setError] = useState<UiError | null>(null);
  const [open, setOpen] = useState<string | null>(null);
  const run = useRef(0);
  const started = useRef(false);
  const choicesRef = useRef(choices);
  choicesRef.current = choices;

  useEffect(() => {
    const mine = (run.current += 1);
    const timer = window.setTimeout(
      () => {
        api.libraryList({ query, filters: chip === "all" ? [] : [chip], sort: "name", group: "none", cardId }).then(
          (next) => {
            if (mine !== run.current) return;
            setList(next);
            setError(null);
            // The first time the step opens with nothing chosen: tick everything ready when that is only a handful. Coming back keeps the choices.
            if (!started.current) {
              started.current = true;
              if (fresh && choicesRef.current.size === 0 && next.counts.ready > 0 && next.counts.ready <= AUTO_TICK_LIMIT && chip === "ready" && query === "") {
                onChoices(new Map(next.rows.filter(isAddable).map((g) => [g.id, { mode: "default" } as Choice])));
              }
            }
          },
          (raw) => mine === run.current && setError(toUiError(raw)),
        );
      },
      query === "" ? 0 : 150,
    );
    return () => window.clearTimeout(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [api, cardId, query, chip, version]);

  const toggle = useCallback(
    (game: LibraryGame) => {
      const next = new Map(choicesRef.current);
      if (next.has(game.id)) next.delete(game.id);
      else next.set(game.id, { mode: "default" });
      onChoices(next);
    },
    [onChoices],
  );
  const openParts = useCallback((game: LibraryGame) => setOpen(game.id), []);
  const chooseEverything = async () => {
    try {
      const all = await api.libraryList({ query: "", filters: ["ready"], sort: "name", group: "none", cardId });
      onChoices(new Map(all.rows.filter(isAddable).map((g) => [g.id, { mode: "default" } as Choice])));
    } catch (raw) {
      setError(toUiError(raw));
    }
  };
  const counts = list?.counts;
  const chips: Chip[] = ["ready", ...ADD_FILTERS.filter((id) => id !== "ready"), "all"];
  const chipLabel = (id: Chip) => t(`add.chip.${id}` as StringKey);
  const rows = list?.rows ?? [];
  const manyReady = (counts?.ready ?? 0) > AUTO_TICK_LIMIT && choices.size === 0;
  return (
    <div className="add-picker">
      <div className="toolbar lib-toolbar add-toolbar">
        <SearchBox value={query} onChange={setQuery} placeholder={t("library.search")} />
        <div className="seg seg-compact" role="group" aria-label={t("library.filter.button")}>
          {chips.map((id) => {
            const count = id === "all" ? counts?.all : counts?.[id];
            return (
              <button key={id} type="button" className="btn-secondary" aria-pressed={chip === id} onClick={() => setChip(id)}>
                {chipLabel(id)}
                {count !== undefined ? <span className="count-badge">{count}</span> : null}
              </button>
            );
          })}
        </div>
      </div>
      <div className="add-summary">
        <span className="add-summary-count" aria-live="polite">
          {list ? t("add.pick.summary", { shown: list.matched, total: list.total }) : ""}
        </span>
        {manyReady ? <span className="add-summary-note">{t("add.pick.many", { count: counts?.ready ?? 0 })}</span> : null}
        <span className="add-summary-actions">
          <button type="button" className="btn-ghost" onClick={() => void chooseEverything()}>
            {t("add.pick.selectAll")}
          </button>
          <button type="button" className="btn-ghost" onClick={() => onChoices(new Map())}>
            {t("add.pick.clear")}
          </button>
        </span>
      </div>
      {error ? <ErrorPanel error={error} onRetry={() => setError(null)} /> : null}
      {!list && !error ? <SkeletonRows kind="found" count={5} /> : null}
      {list && rows.length === 0 && list.total === 0 && query === "" ? (
        <EmptyState title={t("add.pick.empty.none.title")} body={t("add.pick.empty.none.body")} action={onLookFirst ? <button type="button" className="btn-primary" onClick={onLookFirst}>{t("add.pick.empty.none.action")}</button> : undefined} />
      ) : null}
      {list && rows.length === 0 && !(list.total === 0 && query === "") ? <EmptyState title={t("add.pick.empty.title")} body={t(query ? "games.noMatch.body" : "add.pick.empty.body")} /> : null}
      {list && rows.length > 0 ? (
        <>
          <LibraryListView list={list} group="none" mode="add" cardLabel={cardLabel} selectable selectedIds={new Set(choices.keys())} isDisabled={(g) => !isAddable(g)} onOpen={openParts} onToggle={toggle} onParts={openParts} label={t("add.pick.title")} />
        </>
      ) : null}
      {open ? (
        <LibraryDrawer
          applicationId={open}
          cardId={cardId}
          cardLabel={cardLabel}
          onClose={() => setOpen(null)}
          choice={choices.get(open)}
          onChoice={(id, choice) => {
            const next = new Map(choicesRef.current);
            if (choice === null) next.delete(id);
            else next.set(id, choice);
            onChoices(next);
          }}
        />
      ) : null}
    </div>
  );
}
