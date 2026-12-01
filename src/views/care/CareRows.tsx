// ./src/views/care/CareRows.tsx
/**
 * The rows of My SD: Atmosphere and Hekate, the system software, and one row per app. A row is a thing, not a package: a picture, a name with
 * one plain line, the version, one status word with a mark (never colour alone) and one action. On a card this app may change the action opens
 * the plan for that one thing; on a look-only card (the main card) there is no action at all: the banner at the top of the page says why, once.
 */
import { ArrowUp, Check, CircleHelp, Minus } from "lucide-react";
import { t } from "../../i18n";
import type { AppState, CareApp, StartUpItem } from "../../api/careTypes";
import { CareIcon, PlainIcon } from "./CareIcon";
import { appVersionText, stateWord, toneOf, versionText } from "./careModel";
import type { Tone } from "./careModel";

export interface RowContext {
  /** `card:LABEL` of the card being shown (for icons). */
  card: string;
  /** The card's name, for sentences ("Not on SWITCHTEST"). */
  cardName: string;
  /** The catalogue's pictures may be downloaded (the person has pressed Look again and the store answered). */
  network: boolean;
  /** This app may change the card (a Switch card that is not look only): the actions open a plan. */
  canChange: boolean;
  /** Opens the plan for these things (`label` is the panel's title and the confirm button). */
  onChange: (label: string, items: string[]) => void;
}

/** A status word with its mark (a tick, an arrow, a dash or a question mark): never colour alone. */
export function ToneMark({ tone, word }: { tone: Tone; word: string }) {
  const Icon = tone === "good" ? Check : tone === "warn" ? ArrowUp : tone === "neutral" ? Minus : CircleHelp;
  return (
    <span className="care-state" data-tone={tone}>
      <Icon size={14} strokeWidth={2.25} aria-hidden="true" />
      {word}
    </span>
  );
}

export function StatePill({ tone, state }: { tone: Tone; state: AppState | StartUpItem["status"] }) {
  return <ToneMark tone={tone} word={stateWord(state)} />;
}

/** The row's own action: opens the plan for this one thing. */
export function ChangeAction({ label, name, onClick }: { label: string; name: string; onClick: () => void }) {
  return (
    <button type="button" className="btn-secondary care-act" aria-label={`${label} ${name}`} onClick={onClick}>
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

/** Update or Install for one thing: opens the plan on a card this app may change. On a look-only card there is no button (the page's banner says why). */
function RowAction({ ctx, id, name, install }: { ctx: RowContext; id: string; name: string; install: boolean }) {
  const label = t(install ? "care.action.install" : "care.action.update");
  if (!ctx.canChange) return null;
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
