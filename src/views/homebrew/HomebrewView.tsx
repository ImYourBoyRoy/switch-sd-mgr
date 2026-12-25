// ./src/views/homebrew/HomebrewView.tsx
/**
 * Homebrew: keep the homebrew on the chosen card up to date. It lists what is on the card by what the card's own files say (never a manifest), what has an update,
 * what is installed, what is not on the card and could be added, and where the newest versions come from; every row says the newest version, its day and where it comes
 * from. It reads the same care status as My SD and goes through the same plan (say before), staged work, result and Undo; the only filled button is "Update 3 things" when
 * something is proven behind. "Select" turns on choosing: a box on every row that can be chosen, one on each list, Select all and Clear, and a bar at the foot with only the
 * actions that apply (Install, Update, Reinstall, Remove), each opening the plan first. The main card is look only: a banner says so once and no button pretends otherwise.
 */
import { Fragment, createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from "react";
import type { MouseEvent } from "react";
import { ChevronDown, ChevronRight, Copy, ListChecks, Pause, RefreshCw, SearchX, Sparkles, Trash2 } from "lucide-react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { Button, EmptyState, ErrorPanel, FilterChips, ItemRowNative, LoadingStrip, SearchBox, SkeletonRows, SummaryPanel, TickBox } from "../../components/kit";
import { useCopy, useListSelection, useRememberedState } from "../../components/native";
import type { RowMenu } from "../../components/native";
import { oneOf } from "../../lib/nativeStorage";
import { shortcutText } from "../../lib/nativeKeys";
import { LookOnlyBanner } from "../care/CareTiles";
import { CareChange } from "../care/CareChange";
import { CardKindNote, CareFresh, CareHeader, cardLine } from "../care/CareHeader";
import { CareRunsBar } from "../care/CareRunsBar";
import { AppRow, ItemList, StartUpRow } from "../care/CareRows";
import type { RowContext } from "../care/CareRows";
import { APP_FILTERS, emummcLayoutOf, systemFacts } from "../care/careModel";
import type { AppFilter } from "../care/careModel";
import { useCareScreen } from "../care/useCareScreen";
import { allRows, behindItems, filterCount, homebrewLine, rowKey, updateNames, sectionsOf } from "./homebrewModel";
import type { HomebrewRow } from "./homebrewModel";
import { SelectionBar } from "./SelectionBar";
import { NOTHING, barActions, hiddenCount, isSelectable, listState, pruned, rangeIds, selectableIds, summarize, withMany } from "./selectionModel";
import type { BulkAction, Selection } from "./selectionModel";
import { WhereFrom } from "./WhereFrom";

/** The "can be added" list is long (the whole store): show a dozen, then more on request, never the whole store at once. */
const ADD_FIRST = 12;
const ADD_MORE = 60;

/** The list's keyboard, click and menu behaviour for the rows (`useListSelection`), given to the rows below the screen through one context. */
const ListBehaviour = createContext<ReturnType<typeof useListSelection> | null>(null);

function Rows({ rows, ctx, columns = 1 }: { rows: HomebrewRow[]; ctx: RowContext; columns?: 1 | 2 }) {
  const list = useContext(ListBehaviour);
  return (
    <ItemList columns={columns} choosing={ctx.select?.on === true} facts>
      {rows.map((row) => {
        const id = rowKey(row);
        const node = row.kind === "startup" ? <StartUpRow kind={row.id} item={row.item} ctx={ctx} /> : <AppRow app={row.app} ctx={ctx} />;
        if (!list) return <Fragment key={id}>{node}</Fragment>;
        // A click on the row itself (not on one of its buttons): Ctrl and Shift choose, and a plain click chooses while choosing.
        const onClick = (event: MouseEvent<HTMLLIElement>) => {
          if ((event.target as HTMLElement).closest("button, a, input, label, select")) return;
          list.pointer(id, event, () => undefined);
        };
        return (
          <ItemRowNative.Provider key={id} value={{ ...list.rowProps(id), onClick }}>
            {node}
          </ItemRowNative.Provider>
        );
      })}
    </ItemList>
  );
}

/** One list of the screen: its heading with the count, and in Select mode a box that chooses (or unchooses) everything in it that is on screen. */
function Section({ id, title, count, aside, pick, children }: { id: string; title: string; count: number; aside?: React.ReactNode; pick?: { ids: string[]; chosen: Selection; onChoose: (ids: string[], on: boolean) => void }; children: React.ReactNode }) {
  const state = pick ? listState(pick.ids, pick.chosen) : "none";
  return (
    <section className="hb-section" aria-labelledby={id}>
      <div className="hb-head">
        {pick && pick.ids.length > 0 ? <TickBox checked={state === "all"} indeterminate={state === "some"} label={t("homebrew.select.list", { title })} onToggle={() => pick.onChoose(pick.ids, state !== "all")} /> : null}
        <h2 id={id}>{title}</h2>
        <span className="hb-count num">{count}</span>
        {aside ? <span className="hb-aside">{aside}</span> : null}
      </div>
      {children}
    </section>
  );
}

const nameOf = (row: HomebrewRow) => (row.kind === "startup" ? t(row.id === "atmosphere" ? "care.row.atmosphere" : "care.row.hekate") : row.app.name);

export function HomebrewView({ openSystem }: { openSystem: () => void }) {
  const { cardRef, cardName, care, change, canChange, lookOnly, why, network, runsVersion, leaveAlone, leaving } = useCareScreen();
  const status = care.status;
  const [query, setQuery] = useState("");
  // The filter chip is remembered; one that matches nothing today (and that the person has not just chosen) is not applied.
  const [filter, rememberFilter] = useRememberedState<AppFilter>("homebrewFilter", "all", oneOf<AppFilter>(APP_FILTERS));
  const [chose, setChose] = useState(false);
  const setFilter = (next: AppFilter) => {
    setChose(true);
    rememberFilter(next);
  };
  const [showQuiet, setShowQuiet] = useState(true);
  const [addCount, setAddCount] = useState(ADD_FIRST);
  const [selecting, setSelecting] = useState(false);
  const [chosen, setChosen] = useState<Selection>(NOTHING);
  const anchor = useRef<string | null>(null);
  // "Version unclear" is a chip only while something is in it; if the last such thing was just fixed, the screen goes back to All instead of showing an empty list.
  const unclearCount = status ? filterCount(status, "unclear") : 0;
  const activeFilter: AppFilter = (filter === "unclear" && unclearCount === 0) || (!chose && status && filter !== "all" && filterCount(status, filter) === 0) ? "all" : filter;
  const searching = query.trim() !== "" || activeFilter !== "all";
  const sections = useMemo(() => (status ? sectionsOf(status, query, activeFilter) : null), [status, query, activeFilter]);
  const items = useMemo(() => (status ? behindItems(status) : []), [status]);
  const isSwitch = status?.card.kind === "switch_card";
  const whole = useMemo(() => (status ? sectionsOf(status, "", "all") : null), [status]);
  // Everything the card lists, whatever a filter shows: a choice keeps what is still listed after the card is read again and drops the rest.
  const listed = useMemo(() => (whole ? allRows(whole) : []), [whole]);
  useEffect(() => {
    setChosen((now) => pruned(now, listed.map(rowKey)));
  }, [listed]);
  // A finished change is not carried over to the next one: what was chosen for it is let go.
  const phase = change.state.phase;
  useEffect(() => {
    if (phase === "done") setChosen(NOTHING);
  }, [phase]);

  const shownAdd = useMemo(() => (sections ? sections.add.slice(0, searching ? ADD_MORE : addCount) : []), [sections, searching, addCount]);
  const foldedAway = !(showQuiet || searching);
  // The rows on screen, in the order they are read: what a shift-click covers and what Select all chooses.
  const visible: HomebrewRow[] = useMemo(
    () => (sections ? [...sections.updates, ...sections.leftAlone, ...sections.unclear, ...(foldedAway ? [] : sections.installed), ...sections.byHand.map((app) => ({ kind: "app" as const, app })), ...shownAdd] : []),
    [sections, shownAdd, foldedAway],
  );
  const visibleIds = useMemo(() => visible.map(rowKey), [visible]);
  const choosable = useMemo(() => selectableIds(visible), [visible]);
  const summary = useMemo(() => summarize(listed, chosen), [listed, chosen]);
  const rowsById = useMemo(() => new Map(listed.map((row) => [rowKey(row), row])), [listed]);
  const can = useCallback((id: string) => {
    const row = rowsById.get(id);
    return row ? isSelectable(row) : false;
  }, [rowsById]);

  const choose = useCallback((ids: string[], on: boolean) => setChosen((now) => withMany(now, ids.filter(can), on)), [can]);
  const onToggle = useCallback(
    (id: string, shift: boolean) => {
      // A shift-click chooses (or unchooses) the whole run from the last box touched to this one, as this box is about to become.
      const from = anchor.current;
      setChosen((now) => withMany(now, shift ? rangeIds(visibleIds, from, id).filter(can) : [id], !now.has(id)));
      anchor.current = id;
    },
    [can, visibleIds],
  );
  const stopSelecting = () => {
    setSelecting(false);
    setChosen(NOTHING);
    anchor.current = null;
  };

  const select = useMemo(() => ({ on: selecting, chosen, can, onToggle }), [selecting, chosen, can, onToggle]);
  const ctx: RowContext = { card: cardRef ?? "", cardName, network, canChange, onChange: (label, ids) => change.start(label, ids), onLeaveAlone: leaveAlone, leaving, select };
  const finished = care.justFinished && !care.working ? t("care.loading.done") : null;
  const fresh = care.view?.online.state === "checked";
  const systemReady = status ? systemFacts(status).verdict.tone === "warn" : false;
  const total = whole ? whole.updates.length + whole.leftAlone.length + whole.unclear.length + whole.installed.length + whole.byHand.length : 0;
  const shownTotal = sections ? allRows(sections).length : 0;
  const count = items.length;
  const updateLabel = t("homebrew.action.updateAll", { count });
  const action =
    count > 0 ? (
      canChange ? (
        <Button variant={selecting && summary.count > 0 ? "secondary" : "primary"} size="lg" onClick={() => change.start(t("homebrew.change.all"), items)}>
          {updateLabel}
        </Button>
      ) : (
        <Button variant="secondary" size="lg" aria-disabled="true" aria-describedby="care-why" onClick={(event) => event.preventDefault()}>
          {updateLabel}
        </Button>
      )
    ) : null;

  /** A bulk action opens the plan for exactly the things it counts (one plan, all of them). Remove asks for the removal plan; the rest are the ordinary change. */
  const runBulk = (kind: BulkAction, ids: string[]) => {
    const first = ids.length === 1 ? rowsById.get(ids[0]) : undefined;
    const name = first ? nameOf(first) : "";
    const label = ids.length === 1 ? t(`homebrew.change.${kind}.one` as StringKey, { name }) : t(`homebrew.change.${kind}` as StringKey, { count: ids.length });
    if (kind === "remove") change.remove(label, ids);
    else change.start(label, ids);
  };
  const barBlocked = care.working ? "working" : !canChange ? "look_only" : null;
  const pickOf = (rows: HomebrewRow[]) => (selecting ? { ids: selectableIds(rows), chosen, onChoose: choose } : undefined);

  // Native list behaviour: the arrow keys walk the rows, Space / Ctrl-click / Shift-click / Ctrl+A choose, Enter starts the row's own Update or Install (its plan opens first), Delete starts the
  // removal plan for what is chosen, and every row has a context menu. Every one of them goes through `runBulk`, so each opens the plan: nothing is changed from here.
  const copy = useCopy();
  const blockedWhy = barBlocked === "working" ? t("homebrew.select.working") : barBlocked === "look_only" ? why || t("native.menu.lookOnly") : undefined;
  const menuFor = (id: string, targets: string[]): RowMenu | null => {
    const row = rowsById.get(id);
    if (!row) return null;
    const one = targets.length === 1;
    const name = nameOf(row);
    const actions = barActions(summarize(listed, new Set(targets)));
    const labelOf = (a: (typeof actions)[number]) => (one ? t(`homebrew.change.${a.action}.one` as StringKey, { name }) : t(`homebrew.bulk.${a.action}` as StringKey, { count: a.count }));
    const doing = actions.filter((a) => a.action !== "remove").map((a) => ({ id: a.action, label: labelOf(a), icon: RefreshCw, disabled: blockedWhy, run: () => runBulk(a.action, a.ids) }));
    const removal = actions.filter((a) => a.action === "remove").map((a) => ({ id: "remove", label: labelOf(a), icon: Trash2, danger: true, hint: shortcutText("list-remove"), disabled: blockedWhy, run: () => runBulk("remove", a.ids) }));
    // "Leave this one alone" is for one thing at a time, on a card the app may change; it only records the wish (the plan is not involved).
    const record = row.kind === "startup" ? row.item : row.app;
    const left = record.left_alone && record.installed !== null;
    const leavable = one && canChange && record.installed !== null && (left || (row.kind === "startup" ? row.item.status === "behind" : row.app.status === "behind"));
    const keep = leavable ? [{ id: "leave", label: t(left ? "care.choose.stopLeaving" : "care.choose.leaveAlone"), icon: Pause, disabled: leaving === id ? t("homebrew.select.working") : undefined, run: () => leaveAlone(id, name, left) }] : [];
    return {
      label: one ? t("native.menu.label", { name }) : t("native.menu.label.manyThings", { count: targets.length }),
      groups: [doing, keep, one ? [{ id: "copy", label: t("native.menu.copyName"), icon: Copy, run: () => copy(name) }] : [], removal],
    };
  };
  const nav = useListSelection({
    ids: visibleIds,
    selected: chosen,
    onSelectedChange: setChosen,
    selecting,
    onSelectingChange: (on) => (on ? setSelecting(true) : stopSelecting()),
    canSelect: can,
    anchor,
    onOpen: (id) => {
      if (barBlocked) return;
      const next = barActions(summarize(listed, new Set([id]))).find((a) => a.action === "update" || a.action === "install");
      if (next) runBulk(next.action, next.ids);
    },
    onDelete: (ids) => {
      if (barBlocked) return;
      const removal = barActions(summarize(listed, new Set(ids))).find((a) => a.action === "remove");
      if (removal) runBulk("remove", removal.ids);
    },
    menuFor,
  });
  return (
    <div className="view care-view homebrew-view" data-selecting={selecting ? "true" : undefined}>
      <CareHeader title={t("homebrew.title")} subtitle={cardLine(status, cardName, t("homebrew.subtitle"))} lookAgain={care.lookAgain} working={care.working} loading={care.loading} disabled={!cardRef} primary={Boolean(canChange) && count > 0} />
      <CareFresh view={care.view} />
      {care.error ? <ErrorPanel error={care.error} onRetry={care.lookAgain} /> : null}
      {status && lookOnly ? <LookOnlyBanner text={why} /> : null}
      {canChange && change.state.phase === "idle" ? <CareRunsBar cardRef={cardRef} version={runsVersion} onUndo={(run) => change.undo(run, t("care.undo.title"))} onFinish={(hash) => change.resume(hash, t("homebrew.change.all"))} /> : null}
      {care.working ? <LoadingStrip snapshot={care.snapshot} title={t("care.loading.title", { name: cardName })} slowNote={t("care.loading.slow")} /> : null}
      {finished ? <LoadingStrip snapshot={care.snapshot} title="" finished={finished} onGone={care.clearFinished} /> : null}
      {care.loading && !status ? <SkeletonRows kind="care" count={4} /> : null}
      {status && !isSwitch ? <CardKindNote status={status} cardName={cardName} blank="care.hero.blank.detail.homebrew" /> : null}
      {status && isSwitch && sections && whole ? (
        <ListBehaviour.Provider value={nav}>
        <div className="care-body" data-busy={care.working ? "true" : undefined}>
          <SummaryPanel
            id="hb-hero-title"
            mood={count > 0 ? "behind" : fresh ? "current" : "neutral"}
            icon={count === 0 && total === 0 ? Sparkles : undefined}
            title={t(count > 0 ? "homebrew.hero.behind" : fresh ? "homebrew.hero.current" : "homebrew.hero.current.saved", { count })}
            action={action}
          >
            <p>{whole.updates.length > 0 ? updateNames(whole.updates) : homebrewLine(whole) || t("homebrew.hero.empty")}</p>
            {systemReady ? (
              <p>
                {t("homebrew.hero.system")}{" "}
                <button type="button" className="care-fold" onClick={openSystem}>
                  {t("homebrew.hero.system.open")}
                </button>
              </p>
            ) : null}
          </SummaryPanel>
          {status.apps.state !== "ok" ? <p className="care-quiet">{t("homebrew.notRead")}</p> : null}
          <div className="list-tools">
            <div className="list-tools-row">
              <SearchBox value={query} onChange={setQuery} placeholder={t("care.apps.search")} />
              <Button variant="secondary" icon={<ListChecks size={16} aria-hidden="true" />} aria-pressed={selecting} onClick={() => (selecting ? stopSelecting() : setSelecting(true))}>
                {t(selecting ? "homebrew.select.done" : "homebrew.select.toggle")}
              </Button>
            </div>
            <FilterChips
              label={t("homebrew.filter.label")}
              value={activeFilter}
              onChange={setFilter}
              choices={APP_FILTERS.filter((f) => f !== "unclear" || unclearCount > 0).map((f) => ({ id: f, label: t(`homebrew.chip.${f}` as StringKey), count: filterCount(status, f) }))}
            />
          </div>
          {searching && shownTotal === 0 ? <EmptyState icon={<SearchX size={32} strokeWidth={1.5} aria-hidden="true" />} title={t("homebrew.nomatch.title")} body={t("care.apps.none")} /> : null}
          {!searching && total === 0 && sections.add.length > 0 ? <EmptyState icon={<Sparkles size={32} strokeWidth={1.5} aria-hidden="true" />} title={t("homebrew.empty.none")} body={t("homebrew.empty.none.detail")} /> : null}
          {sections.updates.length > 0 ? (
            <Section key={`hb-updates-${activeFilter}`} id="hb-updates" title={t("homebrew.section.updates")} count={sections.updates.length} pick={pickOf(sections.updates)}>
              <Rows rows={sections.updates} ctx={ctx} />
            </Section>
          ) : null}
          {sections.leftAlone.length > 0 ? (
            <Section key={`hb-left-${activeFilter}`} id="hb-left" title={t("homebrew.section.leftAlone")} count={sections.leftAlone.length} pick={pickOf(sections.leftAlone)}>
              <p className="care-quiet">{t("homebrew.leftAlone.note")}</p>
              <Rows rows={sections.leftAlone} ctx={ctx} />
            </Section>
          ) : null}
          {sections.unclear.length > 0 ? (
            <Section key={`hb-unclear-${activeFilter}`} id="hb-unclear" title={t("homebrew.section.unclear")} count={sections.unclear.length} pick={pickOf(sections.unclear)}>
              <p className="care-quiet">{t("homebrew.unclear.note")}</p>
              <Rows rows={sections.unclear} ctx={ctx} />
            </Section>
          ) : null}
          {sections.installed.length > 0 ? (
            <Section
              key={`hb-installed-${activeFilter}`}
              id="hb-installed"
              title={t("homebrew.section.installed")}
              count={sections.installed.length}
              pick={foldedAway ? undefined : pickOf(sections.installed)}
              aside={
                <button type="button" className="care-fold" aria-expanded={showQuiet || searching} onClick={() => setShowQuiet(!showQuiet)}>
                  {showQuiet || searching ? <ChevronDown size={16} aria-hidden="true" /> : <ChevronRight size={16} aria-hidden="true" />}
                  {t(showQuiet || searching ? "homebrew.hide" : "homebrew.show")}
                </button>
              }
            >
              {showQuiet || searching ? <Rows rows={sections.installed} ctx={ctx} columns={2} /> : null}
            </Section>
          ) : null}
          {sections.byHand.length > 0 ? (
            <Section key={`hb-byhand-${activeFilter}`} id="hb-byhand" title={t("homebrew.section.byHand")} count={sections.byHand.length}>
              <p className="care-quiet">{t("homebrew.byHand.note")}</p>
              <Rows rows={sections.byHand.map((app) => ({ kind: "app" as const, app }))} ctx={ctx} columns={2} />
            </Section>
          ) : null}
          {sections.add.length > 0 ? (
            <Section key={`hb-add-${activeFilter}`} id="hb-add" title={t("homebrew.section.add")} count={sections.add.length} pick={pickOf(shownAdd)}>
              <p className="care-quiet">{t("homebrew.section.add.note")}</p>
              <Rows rows={shownAdd} ctx={ctx} columns={2} />
              {sections.add.length > shownAdd.length ? (
                searching ? (
                  <p className="care-quiet">{t("homebrew.add.narrow", { shown: shownAdd.length, count: sections.add.length })}</p>
                ) : (
                  <button type="button" className="care-fold" onClick={() => setAddCount(addCount + ADD_MORE)}>
                    <ChevronRight size={16} aria-hidden="true" />
                    {t("homebrew.add.more", { count: Math.min(ADD_MORE, sections.add.length - shownAdd.length) })}
                  </button>
                )
              ) : null}
            </Section>
          ) : null}
          {status.apps.truncated ? <p className="care-quiet">{t("care.apps.truncated")}</p> : null}
          <WhereFrom status={status} view={care.view} />
          {selecting ? (
            <SelectionBar
              summary={summary}
              hidden={hiddenCount(chosen, visibleIds)}
              allChosen={choosable.every((id) => chosen.has(id))}
              nothingToChoose={choosable.length === 0}
              onSelectAll={() => choose(choosable, true)}
              onClear={() => {
                setChosen(NOTHING);
                anchor.current = null;
              }}
              onAction={runBulk}
              blocked={barBlocked}
            />
          ) : null}
        </div>
        </ListBehaviour.Provider>
      ) : null}
      <CareChange flow={change} confirmLabel={change.state.phase === "idle" ? "" : change.state.label} cardName={cardName} layout={status ? emummcLayoutOf(status) : null} />
    </div>
  );
}
