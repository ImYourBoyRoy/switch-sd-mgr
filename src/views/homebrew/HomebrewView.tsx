// ./src/views/homebrew/HomebrewView.tsx
/**
 * Homebrew: keep the homebrew on the chosen card up to date. It lists what is on the card by what the card's own files say (never a manifest), what has
 * an update, what is not on the card and could be added, and where the newest versions come from. It reads the same care status as My SD and goes through
 * the same plan (say before), staged work, result and Undo; the only filled button is "Update 3 things" when something is proven behind. The main card is
 * look only: a banner says so once and no button pretends otherwise.
 */
import { useMemo, useState } from "react";
import { ChevronDown, ChevronRight, SearchX, Sparkles } from "lucide-react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { Button, EmptyState, ErrorPanel, FilterChips, LoadingStrip, SearchBox, SkeletonRows, SummaryPanel } from "../../components/kit";
import { LookOnlyBanner } from "../care/CareTiles";
import { CareChange } from "../care/CareChange";
import { CardKindNote, CareFresh, CareHeader, cardLine } from "../care/CareHeader";
import { CareRunsBar } from "../care/CareRunsBar";
import { AppRow, ItemList, StartUpRow } from "../care/CareRows";
import type { RowContext } from "../care/CareRows";
import { APP_FILTERS, emummcLayoutOf, systemFacts } from "../care/careModel";
import type { AppFilter } from "../care/careModel";
import { useCareScreen } from "../care/useCareScreen";
import { behindItems, filterCount, homebrewLine, rowKey, updateNames, sectionsOf } from "./homebrewModel";
import type { HomebrewRow } from "./homebrewModel";
import { WhereFrom } from "./WhereFrom";

/** The "can be added" list is long (the whole store): show a dozen, then more on request, never the whole store at once. */
const ADD_FIRST = 12;
const ADD_MORE = 60;

function Rows({ rows, ctx, columns = 1 }: { rows: HomebrewRow[]; ctx: RowContext; columns?: 1 | 2 }) {
  return (
    <ItemList columns={columns}>
      {rows.map((row) => (row.kind === "startup" ? <StartUpRow key={rowKey(row)} kind={row.id} item={row.item} ctx={ctx} /> : <AppRow key={rowKey(row)} app={row.app} ctx={ctx} />))}
    </ItemList>
  );
}

function Section({ id, title, count, aside, children }: { id: string; title: string; count: number; aside?: React.ReactNode; children: React.ReactNode }) {
  return (
    <section className="hb-section" aria-labelledby={id}>
      <div className="hb-head">
        <h2 id={id}>{title}</h2>
        <span className="hb-count num">{count}</span>
        {aside ? <span className="hb-aside">{aside}</span> : null}
      </div>
      {children}
    </section>
  );
}

export function HomebrewView({ openSystem }: { openSystem: () => void }) {
  const { cardRef, cardName, care, change, canChange, lookOnly, why, network, runsVersion, leaveAlone, leaving } = useCareScreen();
  const status = care.status;
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState<AppFilter>("all");
  const [showQuiet, setShowQuiet] = useState(true);
  const [addCount, setAddCount] = useState(ADD_FIRST);
  const searching = query.trim() !== "" || filter !== "all";
  const sections = useMemo(() => (status ? sectionsOf(status, query, filter) : null), [status, query, filter]);
  const items = useMemo(() => (status ? behindItems(status) : []), [status]);
  const isSwitch = status?.card.kind === "switch_card";
  const ctx: RowContext = { card: cardRef ?? "", cardName, network, canChange, onChange: (label, ids) => change.start(label, ids), onLeaveAlone: leaveAlone, leaving };
  const finished = care.justFinished && !care.working ? t("care.loading.done") : null;
  const fresh = care.view?.online.state === "checked";
  const systemReady = status ? systemFacts(status).verdict.tone === "warn" : false;
  const shownAdd = sections ? (searching ? sections.add.slice(0, ADD_MORE) : sections.add.slice(0, addCount)) : [];
  const whole = status ? sectionsOf(status, "", "all") : null;
  const total = whole ? whole.updates.length + whole.leftAlone.length + whole.look.length + whole.installed.length + whole.byHand.length : 0;
  const count = items.length;
  const updateLabel = t("homebrew.action.updateAll", { count });
  const action =
    count > 0 ? (
      canChange ? (
        <Button variant="primary" size="lg" onClick={() => change.start(t("homebrew.change.all"), items)}>
          {updateLabel}
        </Button>
      ) : (
        <Button variant="secondary" size="lg" aria-disabled="true" aria-describedby="care-why" onClick={(event) => event.preventDefault()}>
          {updateLabel}
        </Button>
      )
    ) : null;
  return (
    <div className="view care-view homebrew-view">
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
            <SearchBox value={query} onChange={setQuery} placeholder={t("care.apps.search")} />
            <FilterChips
              label={t("homebrew.filter.label")}
              value={filter}
              onChange={setFilter}
              choices={APP_FILTERS.map((f) => ({ id: f, label: t(`homebrew.chip.${f === "all" ? "all" : f}` as StringKey), count: filterCount(status, f) }))}
            />
          </div>
          {searching && sections.updates.length + sections.leftAlone.length + sections.look.length + sections.installed.length + sections.byHand.length + sections.add.length === 0 ? (
            <EmptyState icon={<SearchX size={32} strokeWidth={1.5} aria-hidden="true" />} title={t("homebrew.nomatch.title")} body={t("care.apps.none")} />
          ) : null}
          {!searching && total === 0 && sections.add.length > 0 ? <EmptyState icon={<Sparkles size={32} strokeWidth={1.5} aria-hidden="true" />} title={t("homebrew.empty.none")} body={t("homebrew.empty.none.detail")} /> : null}
          {sections.updates.length > 0 ? (
            <Section id="hb-updates" title={t("homebrew.section.updates")} count={sections.updates.length}>
              <Rows rows={sections.updates} ctx={ctx} />
            </Section>
          ) : null}
          {sections.leftAlone.length > 0 ? (
            <Section id="hb-left" title={t("homebrew.section.leftAlone")} count={sections.leftAlone.length}>
              <p className="care-quiet">{t("homebrew.leftAlone.note")}</p>
              <Rows rows={sections.leftAlone} ctx={ctx} />
            </Section>
          ) : null}
          {sections.look.length > 0 ? (
            <Section id="hb-look" title={t("homebrew.section.look")} count={sections.look.length}>
              {sections.look.some((row) => row.kind === "app" && (row.app.status === "different" || row.app.status === "version_unknown")) ? <p className="care-quiet">{t("homebrew.look.note")}</p> : null}
              <Rows rows={sections.look} ctx={ctx} />
            </Section>
          ) : null}
          {sections.installed.length > 0 ? (
            <Section
              id="hb-installed"
              title={t("homebrew.section.installed")}
              count={sections.installed.length}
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
            <Section id="hb-byhand" title={t("homebrew.section.byHand")} count={sections.byHand.length}>
              <p className="care-quiet">{t("homebrew.byHand.note")}</p>
              <Rows rows={sections.byHand.map((app) => ({ kind: "app" as const, app }))} ctx={ctx} columns={2} />
            </Section>
          ) : null}
          {sections.add.length > 0 ? (
            <Section id="hb-add" title={t("homebrew.section.add")} count={sections.add.length}>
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
        </div>
      ) : null}
      <CareChange flow={change} confirmLabel={change.state.phase === "idle" ? "" : change.state.label} cardName={cardName} layout={status ? emummcLayoutOf(status) : null} />
    </div>
  );
}
