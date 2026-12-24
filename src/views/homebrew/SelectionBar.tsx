// ./src/views/homebrew/SelectionBar.tsx
/**
 * The bar at the foot of the Homebrew screen while the person is choosing several things: how many are chosen (read out by a screen reader when it changes), Select all and
 * Clear, and only the actions that apply to this choice, each with its count ("Update 2", "Install 3", "Remove 1"). The first of Update, Install, Reinstall is the one filled
 * button; Remove is always a plain outlined one, kept away from it, and every action opens the plan first ("say before"): nothing is changed from this bar. On a look-only
 * card, or while the card is being read, the actions are present but cannot be pressed, and the page's own sentence says why.
 */
import { Trash2 } from "lucide-react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { Button } from "../../components/kit";
import { withShortcut } from "../../lib/nativeKeys";
import { barActions } from "./selectionModel";
import type { BarAction, BulkAction, BulkSummary } from "./selectionModel";

const RANK: Record<BulkAction, number> = { remove: 0, reinstall: 1, install: 2, update: 3 };

/** Remove first and away from the filled button, the filled one last (on the right, where the eye ends). */
function inBarOrder(actions: BarAction[]): BarAction[] {
  return [...actions].sort((a, b) => (a.primary ? 9 : RANK[a.action]) - (b.primary ? 9 : RANK[b.action]));
}

export interface SelectionBarProps {
  summary: BulkSummary;
  /** Chosen things that are not on screen right now (a filter, a search or a folded list hides them). */
  hidden: number;
  /** Every thing on screen that can be chosen is chosen: Select all has nothing left to do. */
  allChosen: boolean;
  /** Nothing on screen can be chosen. */
  nothingToChoose: boolean;
  onSelectAll: () => void;
  onClear: () => void;
  onAction: (action: BulkAction, ids: string[]) => void;
  /** Why the actions cannot be pressed: `look_only` (the page has a sentence with the id `care-why`), `working` (the card is being read), or null. */
  blocked: "look_only" | "working" | null;
}

export function SelectionBar({ summary, hidden, allChosen, nothingToChoose, onSelectAll, onClear, onAction, blocked }: SelectionBarProps) {
  const actions = inBarOrder(barActions(summary));
  return (
    <section className="hb-bar" aria-label={t("homebrew.select.bar")}>
      <div className="hb-bar-count">
        <span className="hb-bar-number" role="status" aria-live="polite" aria-atomic="true">
          {summary.count > 0 ? t("homebrew.select.count", { count: summary.count }) : t("homebrew.select.none")}
        </span>
        {hidden > 0 ? <span className="hb-bar-note">{t("homebrew.select.hidden", { count: hidden })}</span> : summary.count === 0 && !nothingToChoose ? <span className="hb-bar-note">{t("homebrew.select.hint")}</span> : null}
        {blocked === "working" ? <span className="hb-bar-note">{t("homebrew.select.working")}</span> : null}
      </div>
      <div className="hb-bar-pick">
        {!allChosen && !nothingToChoose ? (
          <Button variant="quiet" size="sm" title={withShortcut(t("homebrew.select.all"), "list-all")} onClick={onSelectAll}>
            {t("homebrew.select.all")}
          </Button>
        ) : null}
        {summary.count > 0 ? (
          <Button variant="quiet" size="sm" title={withShortcut(t("homebrew.select.clear"), "escape")} onClick={onClear}>
            {t("homebrew.select.clear")}
          </Button>
        ) : null}
      </div>
      <div className="hb-bar-actions">
        {actions.map((a) => (
          <Button
            key={a.action}
            variant={a.primary ? "primary" : "secondary"}
            icon={a.action === "remove" ? <Trash2 size={16} aria-hidden="true" /> : undefined}
            aria-label={t(`homebrew.bulk.${a.action}.aria` as StringKey, { count: a.count })}
            aria-disabled={blocked ? "true" : undefined}
            aria-describedby={blocked === "look_only" ? "care-why" : undefined}
            data-action={a.action}
            onClick={(event) => (blocked ? event.preventDefault() : onAction(a.action, a.ids))}
          >
            {t(`homebrew.bulk.${a.action}` as StringKey, { count: a.count })}
          </Button>
        ))}
      </div>
    </section>
  );
}
