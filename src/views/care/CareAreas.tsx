// ./src/views/care/CareAreas.tsx
/**
 * The status rows of My SD: one row per area (start-up files, system software, apps, games, card checks), each with a verdict and one plain line.
 * Short areas say everything in the row; the long ones (start-up files, apps) fold their details behind the row, so the page opens with the answer
 * ("is my card up to date?") and not with a list. A look-only card gets a banner once, and no buttons that cannot work.
 */
import { useId, useMemo, useState } from "react";
import type { ReactNode } from "react";
import { ChevronDown, ChevronRight, Lock } from "lucide-react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import type { CardStatus } from "../../api/careTypes";
import { SearchBox, Term } from "../../components/kit";
import { AppRow, StartUpRow, ToneMark } from "./CareRows";
import type { RowContext } from "./CareRows";
import { APP_FILTERS, appsLine, appsVerdict, checksVerdict, groupApps, lookIssues, matchesFilter, matchesQuery, startUpLine, startUpVerdict, systemFacts } from "./careModel";
import type { AppFilter, AreaVerdict } from "./careModel";

const RECOMMENDED_SHOWN = 12;

interface AreaProps {
  /** The area's name as text (it names the show/hide button). */
  name: string;
  /** What the heading shows, when it is more than the name (a glossary word). A folded area keeps plain text: a button cannot sit inside a button. */
  title?: ReactNode;
  summary: ReactNode;
  verdict?: AreaVerdict | null;
  /** Buttons that belong to the row itself (a jump, a deeper look). */
  action?: ReactNode;
  /** The details behind the row; when there are none the row says everything itself. */
  children?: ReactNode;
}

/** One area: name, one plain line, a verdict with its mark, one jump, and (when there is more) details behind a show/hide button. */
export function AreaRow({ name, title, summary, verdict, action, children }: AreaProps) {
  const [open, setOpen] = useState(false);
  const bodyId = useId();
  const folded = children !== undefined && children !== null;
  return (
    <li className="care-area" data-tone={verdict?.tone} data-open={folded && open ? "true" : undefined}>
      <div className="care-area-head">
        <h2 className="care-area-name" data-folded={folded ? "true" : undefined}>
          {folded ? (
            <button type="button" className="care-area-toggle" aria-expanded={open} aria-controls={bodyId} aria-label={t(open ? "care.area.hide" : "care.area.show", { name })} onClick={() => setOpen(!open)}>
              {open ? <ChevronDown size={16} aria-hidden="true" /> : <ChevronRight size={16} aria-hidden="true" />}
              <span>{name}</span>
            </button>
          ) : (
            (title ?? name)
          )}
        </h2>
        <span className="care-area-state">{verdict ? <ToneMark tone={verdict.tone} word={verdict.word} /> : null}</span>
        <p className="care-area-sum">{summary}</p>
        <span className="care-area-act">{action}</span>
      </div>
      {folded && open ? (
        <div className="care-area-body" id={bodyId}>
          {children}
        </div>
      ) : null}
    </li>
  );
}

/** "Look only" once, at the top: the one sentence that says why nothing on this page can change the card. */
export function LookOnlyBanner({ text }: { text: string }) {
  return (
    <section className="care-banner" aria-labelledby="care-banner-title">
      <Lock size={18} aria-hidden="true" />
      <div>
        <h2 id="care-banner-title">{t("care.banner.title")}</h2>
        <p id="care-why">{text}</p>
      </div>
    </section>
  );
}

export function StartUpArea({ status, ctx }: { status: CardStatus; ctx: RowContext }) {
  const both = status.start_up.atmosphere.status === "behind" && status.start_up.hekate.status === "behind";
  return (
    <AreaRow name={t("care.group.startup")} summary={startUpLine(status)} verdict={startUpVerdict(status)}>
      <ul className="care-list">
        <StartUpRow kind="atmosphere" item={status.start_up.atmosphere} ctx={ctx} />
        <StartUpRow kind="hekate" item={status.start_up.hekate} ctx={ctx} />
      </ul>
      {ctx.canChange && both ? (
        <div className="care-area-tools">
          <button type="button" className="btn-secondary" onClick={() => ctx.onChange(t("care.change.startup"), ["atmosphere", "hekate"])}>
            {t("care.action.updateAll.startup")}
          </button>
        </div>
      ) : null}
    </AreaRow>
  );
}

/** The system software row: what is known about it, and (on a card this app may change) the one button that gets the verified files ready in the card's firmware folder. */
export function SystemArea({ status, ctx, onLookCloser, closerBusy }: { status: CardStatus; ctx: RowContext; onLookCloser: () => void; closerBusy: boolean }) {
  const facts = systemFacts(status);
  return (
    <AreaRow
      name={t("care.group.system")}
      title={<Term glossary="glossary.system">{t("care.group.system")}</Term>}
      summary={facts.version ? `${facts.version} · ${facts.summary}` : facts.summary}
      verdict={facts.verdict}
      action={
        <>
          {ctx.canChange && facts.getable ? (
            <button type="button" className="btn-secondary care-act" onClick={() => ctx.onChange(t(facts.route === "emummc" ? "care.change.emummc" : "care.change.firmware", { version: facts.getable ?? "" }), ["system_software"])}>
              {t(facts.route === "emummc" ? "care.action.updateEmummc" : "care.action.getFirmware", { version: facts.getable })}
            </button>
          ) : null}
          {facts.canLookCloser ? (
            <button type="button" className="btn-secondary care-act" onClick={onLookCloser} disabled={closerBusy}>
              {t("care.action.lookCloser")}
            </button>
          ) : null}
        </>
      }
    />
  );
}

export function AppsArea({ status, ctx }: { status: CardStatus; ctx: RowContext }) {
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
  const aside = status.apps.catalogue.available ? t("care.apps.catalogue", { count: status.apps.catalogue.packages }) : t("care.apps.noCatalogue");
  return (
    <AreaRow name={t("care.group.apps")} summary={`${appsLine(status)}`} verdict={appsVerdict(status)}>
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
        <span className="care-aside">{aside}</span>
        {ctx.canChange && c.behind > 0 ? (
          <button type="button" className="btn-secondary care-toolbar-end" onClick={() => ctx.onChange(t("care.change.apps"), status.apps.items.filter((a) => a.status === "behind").map((a) => a.id))}>
            {t("care.action.updateAll.apps")}
          </button>
        ) : null}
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
    </AreaRow>
  );
}

/** What the engine's cheap checks found, and the jump to the full card check. */
export function ChecksArea({ status, openHealth }: { status: CardStatus; openHealth: () => void }) {
  const found = lookIssues(status);
  return (
    <AreaRow
      name={t("care.group.checks")}
      summary={found.length > 0 ? t("care.area.checks.found", { count: found.length }) : t("care.area.checks.none")}
      verdict={checksVerdict(status)}
      action={
        <button type="button" className="btn-secondary care-act" onClick={openHealth}>
          {t("care.checks.open")}
        </button>
      }
    >
      {found.length > 0 ? (
        <ul className="care-issues">
          {found.map((issue) => (
            <li key={issue.code} className="care-issue" data-severity={issue.severity}>
              <span className="care-name">{issue.what_happened}</span>
              <span className="care-sub">{issue.what_to_do}</span>
            </li>
          ))}
        </ul>
      ) : undefined}
    </AreaRow>
  );
}

/** An empty card: what a starter card usually holds, as a quiet read-only list (nothing here installs anything). */
export function StarterArea({ status }: { status: CardStatus }) {
  const apps = status.apps.items.filter((a) => a.status === "not_installed");
  return (
    <AreaRow name={t("care.area.starter.name")} summary={t("care.area.starter.line", { count: apps.length })}>
      <ul className="care-starter">
        <li>{t("care.area.starter.item")}</li>
        {apps.map((app) => (
          <li key={app.id}>{app.name}</li>
        ))}
      </ul>
    </AreaRow>
  );
}
