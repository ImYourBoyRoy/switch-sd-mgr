/**
 * The rows of Homebrew: Atmosphere and Hekate, and one row per app. A row is a thing, not a package: a picture, a name with one plain line, the version (or
 * the change "1.12.1 -> 1.12.2"), one status pill (never colour alone: a mark and words) and one action. On a card this app may change the action opens the
 * plan for that one thing; on a look-only card (the main card) there is no action at all: the banner at the top of the page says why, once.
 */
import { t } from "../../i18n";
import type { AppState, CareApp, StartUpItem } from "../../api/careTypes";
import { Button, ItemRow, StatusPill } from "../../components/kit";
import { CareIcon, PlainIcon } from "./CareIcon";
import { appVersionText, pillToneOf, pillWord } from "./careModel";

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

function startUpSub(kind: "atmosphere" | "hekate", item: StartUpItem, ctx: RowContext): string {
  if (item.status === "not_on_card") return t("care.row.notOn", { card: ctx.cardName });
  if (item.status === "unknown_version") return t("care.row.versionUnreadable");
  if (item.status === "behind" && item.supports_up_to) return t("care.row.supports", { version: item.supports_up_to });
  return t(kind === "atmosphere" ? "care.row.atmosphere.what" : "care.row.hekate.what");
}

export function StartUpRow({ kind, item, ctx }: { kind: "atmosphere" | "hekate"; item: StartUpItem; ctx: RowContext }) {
  const behind = item.status === "behind";
  const name = t(kind === "atmosphere" ? "care.row.atmosphere" : "care.row.hekate");
  return (
    <ItemRow
      art={<PlainIcon letter={kind === "atmosphere" ? "A" : "H"} name={name} />}
      name={name}
      sub={startUpSub(kind, item, ctx)}
      change={behind && item.installed && item.latest ? { from: item.installed, to: item.latest } : null}
      version={behind && item.installed && item.latest ? undefined : (item.installed ?? undefined)}
      status={<StatePill state={item.status} />}
      lean={behind ? "update" : "quiet"}
      action={item.status === "behind" || item.status === "not_on_card" ? <RowAction ctx={ctx} id={kind} name={name} install={item.status === "not_on_card"} /> : null}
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
  const have = app.installed?.version ?? null;
  const newest = app.latest?.version ?? null;
  const behind = app.status === "behind" && have !== null && newest !== null;
  return (
    <ItemRow
      art={<CareIcon icon={app.icon} card={ctx.card} network={ctx.network} name={app.name} />}
      name={app.name}
      sub={[sub, app.kind === "overlay" ? t("care.kind.overlay") : app.kind === "module" ? t("care.kind.module") : null, origin].filter(Boolean).join(" · ") || null}
      change={behind ? { from: have, to: newest } : null}
      version={behind ? undefined : appVersionText(app)}
      status={<StatePill state={app.status} />}
      lean={app.status === "behind" ? "update" : "quiet"}
      action={action ? <RowAction ctx={ctx} id={app.id} name={app.name} install={action === "install"} /> : null}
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
