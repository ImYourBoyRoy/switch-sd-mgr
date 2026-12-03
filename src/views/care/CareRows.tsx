/**
 * The rows of Homebrew: Atmosphere and Hekate, and one row per app. A row is a thing, not a package: a picture, a name with one plain line, the version (or
 * the change "1.12.1 -> 1.12.2"), one status pill (never colour alone: a mark and words) and one action. On a card this app may change the action opens the
 * plan for that one thing; on a look-only card (the main card) there is no action at all: the banner at the top of the page says why, once.
 */
import { Layers, Power } from "lucide-react";
import { t } from "../../i18n";
import type { AppState, CareApp, StartUpItem } from "../../api/careTypes";
import { Button, ItemRow, StatusPill } from "../../components/kit";
import { CareIcon, PlainIcon } from "./CareIcon";
import { appVersionText, hekateFilesOnly, hekateOldWords, pillToneOf, pillWord } from "./careModel";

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
  /** Remembers (or with `stop` forgets) "leave this one alone" on the card; absent on a screen that does not offer it. */
  onLeaveAlone?: (id: string, name: string, stop: boolean) => void;
  /** The id that is being written right now (its button waits). */
  leaving?: string | null;
}

/** The pill of a thing the card's record says to leave alone (words and a mark: never colour alone). */
export function LeftAlonePill() {
  return <StatusPill tone="neutral">{t("care.pill.leftAlone")}</StatusPill>;
}

export function StatePill({ state }: { state: AppState | StartUpItem["status"] }) {
  return <StatusPill tone={pillToneOf(state)}>{pillWord(state)}</StatusPill>;
}

/** Update or Install for one thing: opens the plan on a card this app may change. On a look-only card there is no button (the page's banner says why). */
function RowAction({ ctx, id, name, install }: { ctx: RowContext; id: string; name: string; install: boolean }) {
  const label = t(install ? "care.action.install" : "care.action.update");
  if (!ctx.canChange) return null;
  return (
    <Button size="sm" aria-label={`${label} ${name}`} onClick={() => ctx.onChange(t(install ? "care.change.install" : "care.change.update", { name }), [id])}>
      {label}
    </Button>
  );
}

/**
 * The choice for an app whose two versions cannot be put in order (or whose installed version cannot be read): "Update to 1.14", or "Reinstall the current version".
 * It is never ticked by Update everything; pressed on its row it opens the same plan (the download is checked like any update) with this one thing ticked.
 */
function ChoiceAction({ ctx, app }: { ctx: RowContext; app: CareApp }) {
  const newest = app.latest?.version ?? null;
  if (!ctx.canChange || newest === null || app.installed === null) return null;
  const known = app.installed.version !== null;
  const label = known ? t("care.action.updateTo", { version: newest }) : t("care.action.reinstall");
  const aria = known ? t("care.action.updateTo.aria", { name: app.name, version: newest }) : t("care.action.reinstall.aria", { name: app.name });
  const title = known ? t("care.change.updateTo", { name: app.name, version: newest }) : t("care.change.reinstall", { name: app.name });
  return (
    <Button variant="secondary" size="sm" aria-label={aria} onClick={() => ctx.onChange(title, [app.id])}>
      {label}
    </Button>
  );
}

/** "Leave this one alone" / "Stop leaving it alone" for one row of a card this app may change; a quiet button beside the row's own action. */
function LeaveAction({ ctx, id, name, left }: { ctx: RowContext; id: string; name: string; left: boolean }) {
  if (!ctx.canChange || !ctx.onLeaveAlone) return null;
  const busy = ctx.leaving === id;
  return (
    <Button variant="quiet" size="sm" busy={busy} disabled={busy} aria-label={t(left ? "care.choose.stopLeaving.aria" : "care.choose.leaveAlone.aria", { name })} onClick={() => ctx.onLeaveAlone?.(id, name, left)}>
      {t(left ? "care.choose.stopLeaving" : "care.choose.leaveAlone")}
    </Button>
  );
}

function startUpSub(kind: "atmosphere" | "hekate", item: StartUpItem, ctx: RowContext): string {
  if (item.status === "not_on_card") return t("care.row.notOn", { card: ctx.cardName });
  if (item.status === "unknown_version") return t("care.row.versionUnreadable");
  // Hekate is judged by all of its files: say which are old, the same words the engine's finding and the My SD tile use.
  if (kind === "hekate" && item.status === "behind") {
    const files = hekateOldWords(item.set);
    if (files) return t("care.row.hekate.old", { files });
  }
  if (item.status === "behind" && item.supports_up_to) return t("care.row.supports", { version: item.supports_up_to });
  return t(kind === "atmosphere" ? "care.row.atmosphere.what" : "care.row.hekate.what");
}

export function StartUpRow({ kind, item, ctx }: { kind: "atmosphere" | "hekate"; item: StartUpItem; ctx: RowContext }) {
  const left = item.left_alone && item.status !== "not_on_card";
  const behind = item.status === "behind" && !left;
  const name = t(kind === "atmosphere" ? "care.row.atmosphere" : "care.row.hekate");
  return (
    <ItemRow
      art={<PlainIcon glyph={kind === "atmosphere" ? Layers : Power} />}
      name={name}
      sub={startUpSub(kind, item, ctx)}
      change={behind && item.installed && item.latest && !hekateFilesOnly(item) ? { from: item.installed, to: item.latest } : null}
      version={behind && item.installed && item.latest && !hekateFilesOnly(item) ? undefined : (item.installed ?? undefined)}
      status={left ? <LeftAlonePill /> : <StatePill state={item.status} />}
      lean={behind ? "update" : "quiet"}
      longSub={kind === "hekate" && behind && hekateOldWords(item.set) !== ""}
      action={
        <>
          {behind || item.status === "not_on_card" ? <RowAction ctx={ctx} id={kind} name={name} install={item.status === "not_on_card"} /> : null}
          {item.status !== "not_on_card" && (left || behind) ? <LeaveAction ctx={ctx} id={kind} name={name} left={left} /> : null}
        </>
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
  const left = app.left_alone && app.installed !== null;
  const action = app.status === "behind" && !left ? "update" : app.status === "not_installed" ? "install" : null;
  const origin = app.tracked_by ? t(app.tracked_by === "record" ? "care.row.trackedRecord" : "care.row.trackedStore") : null;
  const have = app.installed?.version ?? null;
  const newest = app.latest?.version ?? null;
  const behind = app.status === "behind" && !left && have !== null && newest !== null;
  // "Update to 1.14" / "Reinstall the current version": the row has a longer action phrase.
  const choice = !left && ctx.canChange && newest !== null && app.installed !== null && (app.status === "different" || app.status === "version_unknown");
  return (
    <ItemRow
      art={<CareIcon icon={app.icon} card={ctx.card} network={ctx.network} name={app.name} />}
      name={app.name}
      sub={[sub, app.kind === "overlay" ? t("care.kind.overlay") : app.kind === "module" ? t("care.kind.module") : null, origin].filter(Boolean).join(" · ") || null}
      change={behind ? { from: have, to: newest } : null}
      version={behind ? undefined : appVersionText(app)}
      status={left ? <LeftAlonePill /> : <StatePill state={app.status} />}
      lean={app.status === "behind" && !left ? "update" : "quiet"}
      wideAction={choice}
      action={
        <>
          {action ? <RowAction ctx={ctx} id={app.id} name={app.name} install={action === "install"} /> : null}
          {!left && (app.status === "different" || app.status === "version_unknown") ? <ChoiceAction ctx={ctx} app={app} /> : null}
          {app.installed !== null && (left || app.status === "behind") ? <LeaveAction ctx={ctx} id={app.id} name={app.name} left={left} /> : null}
        </>
      }
    />
  );
}

/** A list of rows: one column of cards, or two for the long ones (what is on the card, what could be added). */
export function ItemList({ children, columns = 1 }: { children: React.ReactNode; columns?: 1 | 2 }) {
  return (
    <ul className="item-list" data-columns={columns === 2 ? "2" : undefined}>
      {children}
    </ul>
  );
}
