// ./src/components/kit/PlanReview.tsx
/** The "say before" screen: one plain sentence, what changes, space, good-to-know notes, then one primary button. */
import { useState } from "react";
import type { ReactNode } from "react";
import { CheckCircle2, ChevronDown, ChevronRight, Eye, ShieldCheck } from "lucide-react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { formatBytes } from "../../api/format";
import type { Plan, PlanItem } from "../../api/types";
import { GameArt } from "./basics";
import { Button } from "./Button";
import { StatusPill } from "./StatusPill";
import { SpaceCheckBar } from "./SpaceCheck";

export function Disclosure({ label, children }: { label?: string; children: ReactNode }) {
  const [open, setOpen] = useState(false);
  return (
    <div className="disclosure">
      <button type="button" className="disclosure-toggle" aria-expanded={open} onClick={() => setOpen(!open)}>
        {open ? <ChevronDown size={16} aria-hidden="true" /> : <ChevronRight size={16} aria-hidden="true" />}
        {open ? t("common.hideDetails") : (label ?? t("common.details"))}
      </button>
      {open ? children : null}
    </div>
  );
}

/** A removal of nothing but archived games: only the console's leftover entries go, no files are involved. */
export function isArchivedRemoval(plan: Plan): boolean {
  const games = plan.removal?.games ?? [];
  return plan.kind === "remove" && games.length > 0 && games.every((g) => g.archived === true);
}

export function planHeadline(plan: Plan): string {
  const names = [...new Set(plan.items.map((i) => i.gameName))];
  const games = names.length === 0 ? t("plan.games", { count: 0 }) : names.length <= 2 ? names.join(" and ") : t("plan.games", { count: names.length });
  if (isArchivedRemoval(plan)) return t("plan.summary.removeArchived", { games });
  const size = formatBytes(plan.kind === "remove" ? plan.bytesFreed : plan.bytesAdded);
  // Only some parts of a game go (chosen extras, the update): say which parts, not just the game.
  const lines = plan.removal?.games ?? [];
  if (plan.kind === "remove" && lines.length > 0 && lines.every((g) => g.partKind !== undefined)) {
    const count = (kind: "extra" | "update") => lines.filter((g) => g.partKind === kind).reduce((n, g) => n + (g.partCount ?? 1), 0);
    const extras = count("extra");
    const updates = count("update");
    const parts = [extras > 0 ? t("plan.parts.extras", { count: extras }) : "", updates > 0 ? t("plan.parts.update") : ""].filter(Boolean).join(" ");
    return t("plan.summary.removeParts", { parts, games, size });
  }
  return t(`plan.summary.${plan.kind}` as StringKey, { games, size });
}

/** A plan of many games (or a game with 99 extras) shows the first lines and a button for the rest. */
const ITEM_LINES = 12;

/** One game of the plan with every part that is added, updated or removed for it (the engine lists one line per package). */
interface PlanGame {
  key: string;
  name: string;
  iconUrl?: string;
  parts: PlanItem[];
  sizeBytes: number;
}

/**
 * The plan's lines grouped by game, in the order they came: a game and its update are one row with one picture, not two rows with the same name.
 * Only for adding and updating, where a game has a handful of parts; a removal or a move lists what it touches line by line (a game can have 99 extras).
 */
export function groupByGame(items: readonly PlanItem[], grouped: boolean): PlanGame[] {
  if (!grouped) return items.map((item, i) => ({ key: `${item.gameName}-${i}`, name: item.gameName, iconUrl: item.iconUrl, parts: [item], sizeBytes: item.sizeBytes }));
  const games = new Map<string, PlanGame>();
  for (const item of items) {
    const key = `${item.gameName}\u0000${item.iconUrl ?? ""}`;
    const game = games.get(key) ?? { key, name: item.gameName, iconUrl: item.iconUrl, parts: [], sizeBytes: 0 };
    game.parts.push(item);
    game.sizeBytes += item.sizeBytes;
    games.set(key, game);
  }
  return [...games.values()];
}

export function PlanReview({ plan, confirmLabel, confirmTone = "primary", confirmDisabled, onConfirm, onBack, onDeselect, busy, where }: { plan: Plan; confirmLabel: string; confirmTone?: "primary" | "danger"; confirmDisabled?: boolean; onConfirm: () => void; onBack?: () => void; onDeselect?: (ids: string[]) => void; busy?: boolean; /** One quiet line under the sentence saying where it goes ("Putting new games on the memory card"). */ where?: string }) {
  const [showAll, setShowAll] = useState(false);
  const blocked = plan.refusals.length > 0;
  const allGames = groupByGame(plan.items, plan.kind === "add" || plan.kind === "update");
  const games = showAll ? allGames : allGames.slice(0, ITEM_LINES);
  const nothing = plan.items.length === 0;
  const refusalText = (r: Plan["refusals"][number]) => t(`plan.refusal.${r.code}` as StringKey, { game: r.gameName ?? "", detail: r.detail ?? "" });
  const warningText = (w: Plan["warnings"][number]) => t(`plan.warning.${w.code}` as StringKey, { game: w.gameName ?? "", detail: w.detail ?? "" });
  return (
    <section className="plan-review" aria-labelledby="plan-headline">
      <p className="plan-eyebrow">
        <StatusPill tone="neutral" icon={<Eye size={14} strokeWidth={2.5} aria-hidden="true" />}>
          {t("plan.eyebrow")}
        </StatusPill>
        <span>{t("plan.eyebrow.note")}</span>
      </p>
      <h2 className="plan-headline" id="plan-headline">
        {nothing ? t("plan.nothing") : planHeadline(plan)}
      </h2>
      {where ? <p className="plan-where">{where}</p> : null}
      {plan.items.length > 0 ? (
        <ul className="plan-items">
          {games.map((game) => (
            <li className="plan-item plan-game" key={game.key}>
              <GameArt url={game.iconUrl} name={game.name} size="md" />
              <span className="plan-game-text">
                <span className="plan-item-name">{game.name}</span>
                <span className="plan-parts">
                  {game.parts.map((part, i) => (
                    <span key={i} className="plan-part">
                      <span className="plan-item-what">{part.what}</span>
                      {game.parts.length > 1 ? <span className="plan-part-size">{formatBytes(part.sizeBytes)}</span> : null}
                    </span>
                  ))}
                </span>
              </span>
              <span className="plan-game-size">{formatBytes(game.sizeBytes)}</span>
            </li>
          ))}
          {allGames.length > games.length ? (
            <li className="plan-item plan-item-more">
              <button type="button" className="btn-ghost" onClick={() => setShowAll(true)}>
                {t("plan.items.more", { count: allGames.length - games.length })}
              </button>
            </li>
          ) : null}
        </ul>
      ) : null}
      {plan.space ? <SpaceCheckBar check={plan.space} onDeselect={onDeselect} /> : null}
      {/* The space bar already says what is left ("fits, with 14.2 GB to spare"): the line below is for plans that have no bar. */}
      {!plan.space && plan.freeAfterBytes >= 0 && !blocked && !nothing ? <p>{t("plan.space.after", { size: formatBytes(plan.freeAfterBytes) })}</p> : null}
      {blocked ? (
        <div className="plan-notes" data-tone="danger" role="alert">
          <h3>{t("plan.blocked.title")}</h3>
          <ul>
            {plan.refusals.map((r, i) => (
              <li key={i}>{refusalText(r)}</li>
            ))}
          </ul>
        </div>
      ) : null}
      {plan.warnings.length > 0 ? (
        <div className="plan-notes" data-tone="warn">
          <h3>{t("plan.warnings.title")}</h3>
          <ul>
            {plan.warnings.map((w, i) => (
              <li key={i}>{warningText(w)}</li>
            ))}
          </ul>
        </div>
      ) : null}
      {!blocked && !nothing && plan.changesCard ? (
        <p className="plan-reassure">
          <ShieldCheck size={18} aria-hidden="true" /> {t(plan.kind === "remove" ? (isArchivedRemoval(plan) ? "plan.safe.removeArchived" : "plan.safe.remove") : plan.kind === "move" ? "plan.safe.move" : "plan.safe")}
        </p>
      ) : null}
      {plan.steps && plan.steps.length > 0 && !blocked ? (
        <div className="plan-steps">
          <h3>{t("plan.steps.title")}</h3>
          <ol>
            {plan.steps.map((s) => (
              <li key={s}>{s}</li>
            ))}
          </ol>
        </div>
      ) : null}
      {plan.needsHelper ? <p className="job-note">{t("plan.helper")}</p> : null}
      <Disclosure>
        <pre className="details-box">{plan.details.join("\n")}</pre>
      </Disclosure>
      <div className="wizard-footer">
        {onBack ? (
          <Button size="lg" onClick={onBack} disabled={busy}>
            {t("plan.back")}
          </Button>
        ) : (
          <span />
        )}
        <Button variant={confirmTone === "danger" ? "danger" : "primary"} size="lg" icon={<CheckCircle2 size={18} aria-hidden="true" />} onClick={onConfirm} disabled={blocked || nothing || busy || confirmDisabled}>
          {confirmLabel}
        </Button>
      </div>
    </section>
  );
}
