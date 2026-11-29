// ./src/views/care/CareRows.tsx
/**
 * The rows of My SD: Atmosphere and Hekate, the system software, and one row per app. A row is a thing, not a package: a picture, a name with
 * one plain line, the version, one status word with a mark (never colour alone) and one action. On a card this app may change the action opens
 * the plan for that one thing; on a look-only card (the main card) it is present but unavailable and says why in words (the one sentence the page
 * also states in full above the lists).
 */
import { useId } from "react";
import { ArrowUp, Check, CircleHelp, Minus } from "lucide-react";
import { t } from "../../i18n";
import type { AppState, CardStatus, CareApp, StartUpItem } from "../../api/careTypes";
import { CareIcon, PlainIcon } from "./CareIcon";
import { appVersionText, stateWord, toneOf, versionText } from "./careModel";
import type { Tone } from "./careModel";

export interface RowContext {
  /** `card:LABEL` of the card being shown (for icons). */
  card: string;
  /** The card's name, for sentences ("Not on SWITCHTEST"). */
  cardName: string;
  /** Why no action is available (the same words on every row). */
  why: string;
  /** The catalogue's pictures may be downloaded (the person has pressed Look again and the store answered). */
  network: boolean;
  /** This app may change the card (a Switch card that is not look only): the actions open a plan. */
  canChange: boolean;
  /** Opens the plan for these things (`label` is the panel's title and the confirm button). */
  onChange: (label: string, items: string[]) => void;
}

export function StatePill({ tone, state }: { tone: Tone; state: AppState | StartUpItem["status"] }) {
  const Icon = tone === "good" ? Check : tone === "warn" ? ArrowUp : tone === "neutral" ? Minus : CircleHelp;
  return (
    <span className="care-state" data-tone={tone}>
      <Icon size={14} strokeWidth={2.25} aria-hidden="true" />
      {stateWord(state)}
    </span>
  );
}

/** The row's own action: opens the plan for this one thing. */
export function ChangeAction({ label, name, onClick }: { label: string; name: string; onClick: () => void }) {
  return (
    <button type="button" className="btn-secondary care-act" aria-label={`${label} ${name}`} onClick={onClick}>
      {label}
    </button>
  );
}

/** A button that is there but cannot be used yet: it can be focused, says why, and does nothing. */
export function UnavailableAction({ label, why, id }: { label: string; why: string; id: string }) {
  return (
    <button type="button" className="btn-secondary care-act" aria-disabled="true" aria-describedby={id} title={why} onClick={(event) => event.preventDefault()}>
      {label}
    </button>
  );
}

interface ShellProps {
  icon: React.ReactNode;
  name: string;
  sub?: string | null;
  version?: string;
  state: React.ReactNode;
  action?: React.ReactNode;
  tone?: Tone;
  note?: React.ReactNode;
}

/** The one row layout, used by every group, so columns line up from the first row to the last. */
function Row({ icon, name, sub, version, state, action, tone, note }: ShellProps) {
  return (
    <li className="care-row" data-tone={tone}>
      {icon}
      <span className="care-main">
        <span className="care-name">{name}</span>
        {sub ? <span className="care-sub">{sub}</span> : null}
      </span>
      <span className="care-version num">{version}</span>
      <span className="care-status">{state}</span>
      <span className="care-action">{action}</span>
      {note ? <span className="care-note">{note}</span> : null}
    </li>
  );
}

/** Update or Install for one thing: opens the plan on a card this app may change, otherwise says why it cannot. */
function RowAction({ ctx, id, name, install }: { ctx: RowContext; id: string; name: string; install: boolean }) {
  const label = t(install ? "care.action.install" : "care.action.update");
  if (!ctx.canChange) return <UnavailableAction label={label} why={ctx.why} id="care-why" />;
  return <ChangeAction label={label} name={name} onClick={() => ctx.onChange(t(install ? "care.change.install" : "care.change.update", { name }), [id])} />;
}

function startUpSub(kind: "atmosphere" | "hekate", item: StartUpItem, ctx: RowContext): string {
  if (item.status === "not_on_card") return t("care.row.notOn", { card: ctx.cardName });
  if (item.status === "unknown_version") return t("care.row.versionUnreadable");
  if (item.status === "behind" && item.supports_up_to) return t("care.row.supports", { version: item.supports_up_to });
  return t(kind === "atmosphere" ? "care.row.atmosphere.what" : "care.row.hekate.what");
}

export function StartUpRow({ kind, item, ctx }: { kind: "atmosphere" | "hekate"; item: StartUpItem; ctx: RowContext }) {
  const behind = item.status === "behind";
  return (
    <Row
      icon={<PlainIcon letter={kind === "atmosphere" ? "A" : "H"} />}
      name={t(kind === "atmosphere" ? "care.row.atmosphere" : "care.row.hekate")}
      sub={startUpSub(kind, item, ctx)}
      version={versionText(item.installed, item.latest, behind)}
      state={<StatePill tone={toneOf(item.status)} state={item.status} />}
      action={item.status === "behind" || item.status === "not_on_card" ? <RowAction ctx={ctx} id={kind} name={t(kind === "atmosphere" ? "care.row.atmosphere" : "care.row.hekate")} install={item.status === "not_on_card"} /> : null}
    />
  );
}

/** The system software row: what the verdict says in the engine's own codes, put into words that name who limits what. */
export function SystemRow({ status, onLookCloser, closerBusy }: { status: CardStatus; onLookCloser: () => void; closerBusy: boolean }) {
  const v = status.firmware.verdict;
  const have = status.firmware.installed;
  const ready = v.code === "update_ready";
  const stayOn = v.stay_on !== null && v.official_latest !== null;
  let sub: string;
  if (stayOn) sub = t("care.system.stayOn", { latest: v.official_latest ?? "", who: t(v.limited_by === "hekate" ? "care.row.hekate" : "care.row.atmosphere"), version: v.stay_on ?? "" });
  else if (ready && v.start_up_update_first) sub = t("care.system.startUpFirst");
  else if (ready) sub = t("care.system.safe", { version: v.wanted ?? "" });
  else if (v.code === "up_to_date") sub = t("care.system.upToDate");
  else if (v.code === "ahead_of_support") sub = t("care.system.ahead");
  else if (v.code === "unknown_latest" || v.code === "unknown_support") sub = t("care.system.unknown");
  else sub = t(`care.system.note.${status.firmware.installed_note ?? "not_asked"}` as Parameters<typeof t>[0]);
  const state: AppState | StartUpItem["status"] = ready ? "behind" : v.code === "up_to_date" ? "current" : "version_unknown";
  const wanted = v.wanted ?? v.recommended;
  const version = ready && have && wanted ? versionText(have, wanted, true) : (have ?? (wanted ? t("care.version.newestUsable", { version: wanted }) : ""));
  const canLookCloser = have === null && status.firmware.installed_note !== "no_emummc" && status.card.readable;
  return (
    <Row
      icon={<PlainIcon letter="S" />}
      name={t("care.row.system")}
      sub={sub}
      version={version}
      state={have === null && !ready && v.code !== "up_to_date" ? <span className="care-state" data-tone="info"><CircleHelp size={14} strokeWidth={2.25} aria-hidden="true" />{t("care.state.cantSee")}</span> : <StatePill tone={toneOf(state)} state={state} />}
      action={
        ready ? (
          <>
            <UnavailableAction label={t("care.action.update")} why={t("care.why.system")} id="care-why-system" />
            <span className="sr-only" id="care-why-system">
              {t("care.why.system")}
            </span>
          </>
        ) : canLookCloser ? (
          <button type="button" className="btn-secondary care-act" onClick={onLookCloser} disabled={closerBusy}>
            {t("care.action.lookCloser")}
          </button>
        ) : null
      }
    />
  );
}

function appSub(app: CareApp): string {
  if (app.status === "behind" || app.status === "current") return app.summary ?? "";
  if (app.status === "different") return t("care.row.differs");
  if (app.status === "version_unknown") return t("care.row.versionUnreadable");
  if (app.status === "latest_unknown") return t("care.row.latestUnknown");
  if (app.status === "ahead") return t("care.row.ahead");
  return app.summary ?? "";
}

export function AppRow({ app, ctx }: { app: CareApp; ctx: RowContext }) {
  const sub = appSub(app);
  const action = app.status === "behind" ? "update" : app.status === "not_installed" ? "install" : null;
  const origin = app.tracked_by ? t(app.tracked_by === "record" ? "care.row.trackedRecord" : "care.row.trackedStore") : null;
  return (
    <Row
      icon={<CareIcon icon={app.icon} card={ctx.card} network={ctx.network} />}
      name={app.name}
      sub={[sub, app.kind === "overlay" ? t("care.kind.overlay") : app.kind === "module" ? t("care.kind.module") : null, origin].filter(Boolean).join(" · ") || null}
      version={appVersionText(app)}
      state={<StatePill tone={toneOf(app.status)} state={app.status} />}
      action={action ? <RowAction ctx={ctx} id={app.id} name={app.name} install={action === "install"} /> : null}
    />
  );
}

/** A heading for a group: the title and, when useful, one quiet line of facts beside it. */
export function GroupTitle({ title, aside, action }: { title: string; aside?: React.ReactNode; action?: React.ReactNode }) {
  const id = useId();
  return (
    <div className="care-group-head">
      <h2 id={id}>{title}</h2>
      {aside ? <span className="care-aside">{aside}</span> : null}
      {action ? <span className="care-group-action">{action}</span> : null}
    </div>
  );
}
