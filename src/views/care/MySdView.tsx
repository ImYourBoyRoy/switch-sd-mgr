// ./src/views/care/MySdView.tsx
/**
 * My SD: one page for the card you chose. Is it up to date? What is on it (the start-up files, the system software, every app), what is
 * missing, and what "Make this card current" does. On a card this app may change, "Make this card current", "Update", "Install" and "Update all"
 * open the plan (say before), the staged work, and the result with an Undo (show after); on the main card every one of them is present, cannot be
 * used and says why (look only). The page shows what it knows at once (the engine's last answers with their age), then settles row by row as the
 * engine's progress arrives; one slim strip says what is happening.
 */
import { useCallback, useMemo, useState } from "react";
import { ChevronDown, ChevronRight, RefreshCw } from "lucide-react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { formatBytes } from "../../api/format";
import { ErrorPanel, InlineLoader, LoadingStrip, SearchBox, SkeletonRows } from "../../components/kit";
import { useGames } from "../games/GamesContext";
import { AllCards } from "./AllCards";
import { AppRow, GroupTitle, StartUpRow, SystemRow } from "./CareRows";
import type { RowContext } from "./CareRows";
import { GamesGroup } from "./CareGames";
import { APP_FILTERS, groupApps, matchesFilter, matchesQuery, moodOf, onlineLine, planPreview, planSentence } from "./careModel";
import type { AppFilter, CareMood } from "./careModel";
import type { CardStatus } from "../../api/careTypes";
import { useCare } from "./useCare";
import { CareChange } from "./CareChange";
import { CareRunsBar } from "./CareRunsBar";
import { useCareChange } from "./useCareChange";

const RECOMMENDED_SHOWN = 12;

function Hero({ status, mood, why, cardName, fresh, canChange, onMakeCurrent }: { status: CardStatus; mood: CareMood; why: string; cardName: string; fresh: boolean; canChange: boolean; onMakeCurrent: () => void }) {
  const preview = planPreview(status);
  const sentence = planSentence(preview);
  const behind = preview.updates;
  const ams = status.start_up.atmosphere.installed;
  const hekate = status.start_up.hekate.installed;
  let title: string;
  let detail: string | null = null;
  switch (mood) {
    case "behind":
      title = t("care.hero.behind", { count: behind });
      detail = sentence;
      break;
    case "current":
      title = t(fresh ? "care.hero.current" : "care.hero.current.saved");
      detail = t(fresh ? "care.hero.current.detail" : "care.hero.current.saved.detail", { atmosphere: ams ?? t("care.all.none"), hekate: hekate ?? t("care.all.none"), count: status.apps.counts.current });
      break;
    case "blank":
      title = t("care.hero.blank");
      detail = sentence ? `${sentence} ${t("care.hero.blank.note")}` : t("care.hero.blank.note");
      break;
    case "format":
      title = t("care.hero.format");
      detail = t("care.hero.format.detail");
      break;
    case "closed":
      title = t("care.hero.closed", { name: cardName });
      detail = t("care.hero.closed.detail");
      break;
    default:
      title = t(`care.hero.other.${status.card.kind}` as StringKey);
      detail = t("care.hero.other.detail");
  }
  const action = mood === "behind" || mood === "current" ? t("care.action.makeCurrent") : mood === "blank" ? t("care.action.setUp") : null;
  return (
    <section className="care-hero" data-mood={mood} data-fresh={fresh ? "true" : "false"} aria-labelledby="care-hero-title">
      <div className="care-hero-copy">
        <h2 id="care-hero-title">{title}</h2>
        {detail ? <p>{detail}</p> : null}
      </div>
      {action && mood !== "current" ? (
        <div className="care-hero-act">
          {canChange && mood === "behind" ? (
            <button type="button" className="btn-primary care-make" onClick={onMakeCurrent}>
              {action}
            </button>
          ) : (
            <button type="button" className="btn-secondary care-make" aria-disabled="true" aria-describedby="care-why" onClick={(event) => event.preventDefault()}>
              {action}
            </button>
          )}
        </div>
      ) : null}
      {(mood === "behind" && !canChange) || mood === "blank" ? (
        <p className="care-why" id="care-why">
          {why}
        </p>
      ) : (
        <span className="sr-only" id="care-why">
          {why}
        </span>
      )}
    </section>
  );
}

function AppsGroup({ status, ctx }: { status: CardStatus; ctx: RowContext }) {
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState<AppFilter>("all");
  const [showAllRecommended, setShowAllRecommended] = useState(false);
  const [showQuiet, setShowQuiet] = useState(false);
  const shown = useMemo(() => status.apps.items.filter((a) => matchesFilter(a, filter) && matchesQuery(a, query)), [status.apps.items, filter, query]);
  const groups = useMemo(() => groupApps(shown), [shown]);
  const searching = query.trim() !== "" || filter !== "all";
  const recommended = showAllRecommended || searching ? groups.recommended : groups.recommended.slice(0, RECOMMENDED_SHOWN);
  const c = status.apps.counts;
  if (status.apps.state !== "ok") return null;
  return (
    <section className="care-group" aria-labelledby="care-apps-title">
      <GroupTitle
        title={t("care.group.apps")}
        aside={status.apps.catalogue.available ? t("care.apps.catalogue", { count: status.apps.catalogue.packages }) : t("care.apps.noCatalogue")}
        action={
          ctx.canChange && c.behind > 0 ? (
            <button type="button" className="btn-secondary" onClick={() => ctx.onChange(t("care.change.apps"), status.apps.items.filter((a) => a.status === "behind").map((a) => a.id))}>
              {t("care.action.updateAll")}
            </button>
          ) : null
        }
      />
      <h3 className="sr-only" id="care-apps-title">
        {t("care.group.apps")}
      </h3>
      <div className="care-toolbar">
        <SearchBox value={query} onChange={setQuery} placeholder={t("care.apps.search")} />
        <label className="care-filter">
          <span className="sr-only">{t("care.apps.filter")}</span>
          <select className="sort-select" value={filter} onChange={(e) => setFilter(e.target.value as AppFilter)}>
            {APP_FILTERS.map((f) => (
              <option key={f} value={f}>
                {t(`care.filter.${f}` as StringKey, { count: f === "all" ? status.apps.items.length : f === "behind" ? c.behind : f === "not_installed" ? c.not_installed : f === "by_hand" ? c.by_hand : c.unknown + c.ahead })}
              </option>
            ))}
          </select>
        </label>
      </div>
      {shown.length === 0 ? <p className="care-quiet">{t("care.apps.none")}</p> : null}
      {groups.attention.length > 0 ? (
        <ul className="care-list">
          {groups.attention.map((app) => (
            <AppRow key={app.id} app={app} ctx={ctx} />
          ))}
        </ul>
      ) : null}
      {groups.quiet.length > 0 ? (
        <>
          <button type="button" className="care-fold" aria-expanded={showQuiet || searching} onClick={() => setShowQuiet(!showQuiet)}>
            {showQuiet || searching ? <ChevronDown size={16} aria-hidden="true" /> : <ChevronRight size={16} aria-hidden="true" />}
            {t("care.apps.upToDate", { count: groups.quiet.length })}
          </button>
          {showQuiet || searching ? (
            <ul className="care-list">
              {groups.quiet.map((app) => (
                <AppRow key={app.id} app={app} ctx={ctx} />
              ))}
            </ul>
          ) : null}
        </>
      ) : null}
      {groups.recommended.length > 0 ? (
        <>
          <h3 className="care-sub-title">{t("care.apps.recommended", { count: groups.recommended.length })}</h3>
          <ul className="care-list">
            {recommended.map((app) => (
              <AppRow key={app.id} app={app} ctx={ctx} />
            ))}
          </ul>
          {groups.recommended.length > recommended.length ? (
            <button type="button" className="care-fold" onClick={() => setShowAllRecommended(true)}>
              <ChevronRight size={16} aria-hidden="true" />
              {t("care.apps.showAll", { count: groups.recommended.length })}
            </button>
          ) : null}
        </>
      ) : null}
      {groups.byHand.length > 0 ? (
        <>
          <h3 className="care-sub-title">{t("care.apps.byHand", { count: groups.byHand.length })}</h3>
          <ul className="care-list">
            {groups.byHand.map((app) => (
              <AppRow key={app.id} app={app} ctx={ctx} />
            ))}
          </ul>
        </>
      ) : null}
      {status.apps.truncated ? <p className="care-quiet">{t("care.apps.truncated")}</p> : null}
      <p className="care-browse" aria-disabled="true">
        {status.apps.catalogue.available ? t("care.apps.browse", { count: status.apps.catalogue.packages }) : t("care.apps.browse.none")} <span className="care-soon">{t("care.soon")}</span>
      </p>
    </section>
  );
}

function Issues({ status }: { status: CardStatus }) {
  const list = status.issues.filter((i) => i.category === "attention" || i.severity === "problem" || i.severity === "warning");
  if (list.length === 0) return null;
  return (
    <section className="care-group" aria-labelledby="care-issues-title">
      <GroupTitle title={t("care.group.look")} />
      <h3 className="sr-only" id="care-issues-title">
        {t("care.group.look")}
      </h3>
      <ul className="care-issues">
        {list.map((issue) => (
          <li key={issue.code} className="care-issue" data-severity={issue.severity}>
            <span className="care-name">{issue.what_happened}</span>
            <span className="care-sub">{issue.what_to_do}</span>
          </li>
        ))}
      </ul>
    </section>
  );
}

export function MySdView({ openGames, openLibrary, openHealth }: { openGames: () => void; openLibrary: () => void; openHealth: () => void }) {
  const { card, cards, selectCard } = useGames();
  const cardRef = card ? `card:${card.label}` : null;
  const care = useCare(cardRef);
  const [showCards, setShowCards] = useState(false);
  const status = care.status;
  const mood = status ? moodOf(status) : null;
  const cardName = card?.label ?? "";
  const lookOnly = card ? !card.writable : false;
  // This app may change a Switch card that is not look only. The engine refuses anything else again, whatever this page shows.
  const canChange = Boolean(card?.writable) && status?.card.kind === "switch_card" && status.card.writable && !status.card.is_main;
  const why = card?.reason === "main" || status?.card.is_main ? t("care.why.main") : lookOnly ? t("care.why.lookOnly") : t("care.why.setup");
  const online = care.view ? onlineLine(care.view.online) : null;
  const fresh = care.view?.online.state === "checked";
  const network = care.view ? care.view.online.state === "checked" || care.view.online.state === "partial" : false;
  const [runsVersion, setRunsVersion] = useState(0);
  const changed = useCallback(() => {
    care.reload();
    setRunsVersion((v) => v + 1);
  }, [care.reload]); // eslint-disable-line react-hooks/exhaustive-deps
  const change = useCareChange(cardRef, changed);
  const ctx: RowContext = { card: cardRef ?? "", cardName, why, network, canChange, onChange: (label, items) => change.start(label, items) };
  const switchy = status?.card.kind === "switch_card" || status?.card.kind === "blank";
  const kindText = status ? t(`care.kind.${status.card.kind}` as StringKey) : "";
  const sizeText = status ? [status.card.size_bytes > 0 ? formatBytes(status.card.size_bytes) : null, status.card.free_bytes !== null ? t("common.free", { size: formatBytes(status.card.free_bytes) }) : null].filter(Boolean).join(", ") : "";
  const finished = care.justFinished && !care.working ? t("care.loading.done") : null;
  return (
    <div className="view care-view">
      <header className="care-head">
        <div className="care-head-copy">
          <h1>{t("care.title")}</h1>
          <p className="subtitle">{status ? `${cardName} · ${kindText}${sizeText ? ` · ${sizeText}` : ""}${lookOnly && status.card.is_main ? ` · ${t("care.lookOnly.short")}` : ""}` : t("care.subtitle")}</p>
        </div>
        <div className="care-head-actions">
          <button type="button" className="btn-primary" onClick={care.lookAgain} disabled={care.working || !cardRef}>
            {care.working && !care.loading ? <InlineLoader hideLabel size="sm" /> : <RefreshCw size={16} aria-hidden="true" />} {t("care.lookAgain")}
          </button>
        </div>
      </header>
      <div className="care-meta">
        {online ? (
          <span className="care-fresh" data-tone={online.tone}>
            {online.text}
          </span>
        ) : (
          <span />
        )}
        {cards.length > 1 ? (
          <button type="button" className="care-fold" aria-expanded={showCards} onClick={() => setShowCards(!showCards)}>
            {showCards ? <ChevronDown size={16} aria-hidden="true" /> : <ChevronRight size={16} aria-hidden="true" />}
            {t("care.all.toggle", { count: cards.length })}
          </button>
        ) : null}
      </div>
      {showCards ? <AllCards selectedLabel={card?.label ?? null} onChoose={(label) => { const found = cards.find((c) => c.label === label); if (found) selectCard(found.id); }} /> : null}
      {care.error ? <ErrorPanel error={care.error} onRetry={care.lookAgain} /> : null}
      {canChange ? <CareRunsBar cardRef={cardRef} version={runsVersion} onUndo={(run) => change.undo(run, t("care.undo.title"))} onFinish={(hash) => change.resume(hash, t("care.action.makeCurrent"))} /> : null}
      {care.working ? <LoadingStrip snapshot={care.snapshot} title={t("care.loading.title", { name: cardName })} slowNote={t("care.loading.slow")} /> : null}
      {finished ? <LoadingStrip snapshot={care.snapshot} title="" finished={finished} onGone={care.clearFinished} /> : null}
      {care.loading && !status ? (
        <>
          <section className="care-group" aria-hidden="true">
            <GroupTitle title={t("care.group.startup")} />
            <SkeletonRows kind="care" count={2} />
          </section>
          <section className="care-group" aria-hidden="true">
            <GroupTitle title={t("care.group.apps")} />
            <SkeletonRows kind="care" count={6} />
          </section>
        </>
      ) : null}
      {status && mood ? (
        <div className="care-body" data-busy={care.working ? "true" : undefined}>
          <Hero status={status} mood={mood} why={why} cardName={cardName} fresh={fresh} canChange={canChange} onMakeCurrent={() => change.start(t("care.action.makeCurrent"))} />
          {switchy ? (
            <section className="care-group">
              <GroupTitle
                title={t("care.group.startup")}
                action={
                  canChange && status.start_up.atmosphere.status === "behind" && status.start_up.hekate.status === "behind" ? (
                    <button type="button" className="btn-secondary" onClick={() => change.start(t("care.change.startup"), ["atmosphere", "hekate"])}>
                      {t("care.action.updateAll")}
                    </button>
                  ) : null
                }
              />
              <ul className="care-list">
                <StartUpRow kind="atmosphere" item={status.start_up.atmosphere} ctx={ctx} />
                <StartUpRow kind="hekate" item={status.start_up.hekate} ctx={ctx} />
              </ul>
            </section>
          ) : null}
          {status.card.kind === "switch_card" ? (
            <section className="care-group">
              <GroupTitle title={t("care.group.system")} />
              <ul className="care-list">
                <SystemRow status={status} onLookCloser={care.lookCloser} closerBusy={care.working} />
              </ul>
            </section>
          ) : null}
          {switchy ? <AppsGroup status={status} ctx={ctx} /> : null}
          {status.card.kind === "switch_card" ? <GamesGroup cardRef={cardRef ?? ""} cardId={card?.id ?? ""} openGames={openGames} openLibrary={openLibrary} /> : null}
          <Issues status={status} />
          {status.card.kind === "switch_card" ? (
            <section className="care-group care-checks">
              <GroupTitle title={t("care.group.checks")} />
              <p className="care-quiet">
                {t("care.checks.line")}{" "}
                <button type="button" className="btn-ghost" onClick={openHealth}>
                  {t("care.checks.open")}
                </button>
              </p>
            </section>
          ) : null}
        </div>
      ) : null}
      <CareChange flow={change} confirmLabel={change.state.phase === "idle" ? "" : change.state.label} cardName={cardName} />
    </div>
  );
}
