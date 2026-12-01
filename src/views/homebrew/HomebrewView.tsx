// ./src/views/homebrew/HomebrewView.tsx
/**
 * Homebrew: keep the homebrew on the chosen card up to date. It lists what is on the card by what the card's own files say (never a manifest), what has
 * an update, what is not on the card and could be added, and where the newest versions come from. It reads the same care status as My SD and goes through
 * the same plan (say before), staged work, result and Undo; the only filled button is "Update everything" when something is proven behind, otherwise
 * Look again. The main card is look only: a banner says so once and no button pretends otherwise.
 */
import { useMemo, useState } from "react";
import { ChevronDown, ChevronRight } from "lucide-react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { ErrorPanel, LoadingStrip, SearchBox, SkeletonRows } from "../../components/kit";
import { LookOnlyBanner } from "../care/CareAreas";
import { CareChange } from "../care/CareChange";
import { CardKindNote, CareFresh, CareHeader, cardLine } from "../care/CareHeader";
import { CareRunsBar } from "../care/CareRunsBar";
import { AppRow, StartUpRow } from "../care/CareRows";
import type { RowContext } from "../care/CareRows";
import { APP_FILTERS, systemFacts } from "../care/careModel";
import type { AppFilter } from "../care/careModel";
import { useCareScreen } from "../care/useCareScreen";
import type { CardStatus } from "../../api/careTypes";
import { behindItems, filterCount, homebrewLine, rowKey, sectionsOf } from "./homebrewModel";
import type { HomebrewRow } from "./homebrewModel";
import { WhereFrom } from "./WhereFrom";

/** The "can be added" list is long (the whole store): show a dozen, then more on request, never the whole store at once. */
const ADD_FIRST = 12;
const ADD_MORE = 60;

function Rows({ rows, ctx }: { rows: HomebrewRow[]; ctx: RowContext }) {
  return (
    <ul className="care-list">
      {rows.map((row) => (row.kind === "startup" ? <StartUpRow key={rowKey(row)} kind={row.id} item={row.item} ctx={ctx} /> : <AppRow key={rowKey(row)} app={row.app} ctx={ctx} />))}
    </ul>
  );
}

function Section({ id, title, children }: { id: string; title: string; children: React.ReactNode }) {
  return (
    <section className="hb-section" aria-labelledby={id}>
      <h2 id={id} className="hb-title">
        {title}
      </h2>
      {children}
    </section>
  );
}

function Hero({ status, count, fresh, systemReady, openSystem, canChange, onUpdate }: { status: CardStatus; count: number; fresh: boolean; systemReady: boolean; openSystem: () => void; canChange: boolean; onUpdate: () => void }) {
  const whole = sectionsOf(status, "", "all");
  const mood = count > 0 ? "behind" : "current";
  return (
    <section className="care-hero" data-mood={mood} data-fresh={fresh ? "true" : "false"} aria-labelledby="hb-hero-title">
      <div className="care-hero-copy">
        <h2 id="hb-hero-title">{t(count > 0 ? "homebrew.hero.behind" : fresh ? "homebrew.hero.current" : "homebrew.hero.current.saved", { count })}</h2>
        <p>{homebrewLine(whole) || t("homebrew.hero.empty")}</p>
        {systemReady ? (
          <p>
            {t("homebrew.hero.system")}{" "}
            <button type="button" className="care-fold" onClick={openSystem}>
              {t("homebrew.hero.system.open")}
            </button>
          </p>
        ) : null}
      </div>
      {count > 0 ? (
        <div className="care-hero-act">
          {canChange ? (
            <button type="button" className="btn-primary care-make" onClick={onUpdate}>
              {t("homebrew.action.updateAll", { count })}
            </button>
          ) : (
            <button type="button" className="btn-secondary care-make" aria-disabled="true" aria-describedby="care-why" onClick={(event) => event.preventDefault()}>
              {t("homebrew.action.updateAll", { count })}
            </button>
          )}
        </div>
      ) : null}
    </section>
  );
}

export function HomebrewView({ openSystem }: { openSystem: () => void }) {
  const { cardRef, cardName, care, change, canChange, lookOnly, why, network, runsVersion } = useCareScreen();
  const status = care.status;
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState<AppFilter>("all");
  const [showQuiet, setShowQuiet] = useState(true);
  const [addCount, setAddCount] = useState(ADD_FIRST);
  const searching = query.trim() !== "" || filter !== "all";
  const sections = useMemo(() => (status ? sectionsOf(status, query, filter) : null), [status, query, filter]);
  const items = useMemo(() => (status ? behindItems(status) : []), [status]);
  const isSwitch = status?.card.kind === "switch_card";
  const ctx: RowContext = { card: cardRef ?? "", cardName, network, canChange, onChange: (label, ids) => change.start(label, ids) };
  const heroPrimary = canChange && items.length > 0;
  const finished = care.justFinished && !care.working ? t("care.loading.done") : null;
  const systemReady = status ? systemFacts(status).verdict.tone === "warn" : false;
  const shownAdd = sections ? (searching ? sections.add.slice(0, ADD_MORE) : sections.add.slice(0, addCount)) : [];
  return (
    <div className="view care-view homebrew-view">
      <CareHeader title={t("homebrew.title")} subtitle={cardLine(status, cardName, t("homebrew.subtitle"))} lookAgain={care.lookAgain} working={care.working} loading={care.loading} disabled={!cardRef} primary={heroPrimary} />
      <CareFresh view={care.view} />
      {care.error ? <ErrorPanel error={care.error} onRetry={care.lookAgain} /> : null}
      {status && lookOnly ? <LookOnlyBanner text={why} /> : null}
      {canChange && change.state.phase === "idle" ? <CareRunsBar cardRef={cardRef} version={runsVersion} onUndo={(run) => change.undo(run, t("care.undo.title"))} onFinish={(hash) => change.resume(hash, t("homebrew.change.all"))} /> : null}
      {care.working ? <LoadingStrip snapshot={care.snapshot} title={t("care.loading.title", { name: cardName })} slowNote={t("care.loading.slow")} /> : null}
      {finished ? <LoadingStrip snapshot={care.snapshot} title="" finished={finished} onGone={care.clearFinished} /> : null}
      {care.loading && !status ? <SkeletonRows kind="areas" count={4} /> : null}
      {status && !isSwitch ? <CardKindNote status={status} cardName={cardName} blank="care.hero.blank.detail" /> : null}
      {status && isSwitch && sections ? (
        <div className="care-body" data-busy={care.working ? "true" : undefined}>
          <Hero status={status} count={items.length} fresh={care.view?.online.state === "checked"} systemReady={systemReady} openSystem={openSystem} canChange={Boolean(canChange)} onUpdate={() => change.start(t("homebrew.change.all"), items)} />
          {status.apps.state !== "ok" ? <p className="care-quiet">{t("homebrew.notRead")}</p> : null}
          <div className="care-toolbar">
            <SearchBox value={query} onChange={setQuery} placeholder={t("care.apps.search")} />
            <label className="care-filter">
              <span className="sr-only">{t("care.apps.filter")}</span>
              <select className="sort-select" value={filter} onChange={(e) => setFilter(e.target.value as AppFilter)}>
                {APP_FILTERS.map((f) => (
                  <option key={f} value={f}>
                    {t(`care.filter.${f}` as StringKey, { count: filterCount(status, f) })}
                  </option>
                ))}
              </select>
            </label>
          </div>
          {searching && sections.updates.length + sections.look.length + sections.installed.length + sections.byHand.length + sections.add.length === 0 ? <p className="care-quiet">{t("care.apps.none")}</p> : null}
          {sections.updates.length > 0 ? (
            <Section id="hb-updates" title={t("homebrew.section.updates", { count: sections.updates.length })}>
              <Rows rows={sections.updates} ctx={ctx} />
            </Section>
          ) : null}
          {sections.look.length > 0 ? (
            <Section id="hb-look" title={t("homebrew.section.look", { count: sections.look.length })}>
              <Rows rows={sections.look} ctx={ctx} />
            </Section>
          ) : null}
          {sections.installed.length > 0 ? (
            <Section id="hb-installed" title={t("homebrew.section.installed", { count: sections.installed.length })}>
              <button type="button" className="care-fold" aria-expanded={showQuiet || searching} onClick={() => setShowQuiet(!showQuiet)}>
                {showQuiet || searching ? <ChevronDown size={16} aria-hidden="true" /> : <ChevronRight size={16} aria-hidden="true" />}
                {t(showQuiet || searching ? "homebrew.hide" : "homebrew.show")}
              </button>
              {showQuiet || searching ? <Rows rows={sections.installed} ctx={ctx} /> : null}
            </Section>
          ) : null}
          {sections.byHand.length > 0 ? (
            <Section id="hb-byhand" title={t("homebrew.section.byHand", { count: sections.byHand.length })}>
              <p className="care-quiet">{t("homebrew.byHand.note")}</p>
              <Rows rows={sections.byHand.map((app) => ({ kind: "app" as const, app }))} ctx={ctx} />
            </Section>
          ) : null}
          {sections.add.length > 0 ? (
            <Section id="hb-add" title={t("homebrew.section.add", { count: sections.add.length })}>
              <Rows rows={shownAdd} ctx={ctx} />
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
      <CareChange flow={change} confirmLabel={change.state.phase === "idle" ? "" : change.state.label} cardName={cardName} />
    </div>
  );
}
