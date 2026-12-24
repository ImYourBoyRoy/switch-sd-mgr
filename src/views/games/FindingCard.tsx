// ./src/views/games/FindingCard.tsx
/**
 * One Card health finding as a card: its title and word, the engine's three plain parts, and (only when the engine can fix it and the card may be changed) ONE real button named
 * for what it takes away, then the technical details. The button is secondary weight: the screen's one filled button stays the page's own next step. What each fix opens is
 * decided by the screen (`onFix`); this only draws it.
 */
import { CircleAlert, CircleCheck, Info, Lightbulb, TriangleAlert } from "lucide-react";
import type { LucideIcon } from "lucide-react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { hasString } from "../../i18n";
import type { HealthFinding, Severity } from "../../api/types";
import { Button, Disclosure, StatusPill, ThreePart } from "../../components/kit";
import type { IconTone, PillTone } from "../../components/kit";
import { fixLabel } from "./actionLabels";
import { beforeWords, fixKindOf } from "./healthFixModel";

const ICONS: Record<Severity, LucideIcon> = { ok: CircleCheck, info: Info, advice: Lightbulb, warning: CircleAlert, problem: TriangleAlert };
const TONE: Record<Severity, IconTone> = { ok: "good", info: "accent", advice: "accent", warning: "warn", problem: "danger" };
const PILL: Record<Severity, PillTone> = { ok: "good", info: "neutral", advice: "accent", warning: "warn", problem: "danger" };

/** The title, falling back to the one-line sentence the app knows for the code when the engine gave none. */
export function titleOf(f: HealthFinding): string {
  if (f.title) return f.title;
  const key = `health.code.${f.code}`;
  return hasString(key) ? t(key as StringKey, { count: f.count ?? 0 }) : f.code;
}

export interface FindingCardProps {
  finding: HealthFinding;
  /** The card may be written: the repair buttons of a half moved game show. */
  canFix: boolean;
  /** The finding's own fix is offered (it has one, and the card and its games allow it). */
  fixable: boolean;
  onFix: (finding: HealthFinding) => void;
  names: Map<string, string>;
  onRepair: (gameId: string) => void;
  /** One quiet true sentence under the fix button (for example how many empty folders no fix covers), or nothing. */
  note?: string | null;
  /** Lines for the technical details instead of the engine's own (the archived games by name, not by id). */
  details?: string[] | null;
}

export function FindingCard({ finding, canFix, fixable, onFix, names, onRepair, note, details }: FindingCardProps) {
  const Icon = ICONS[finding.severity];
  const tone = TONE[finding.severity];
  const threePart = Boolean(finding.whatHappened);
  const repairs = canFix && finding.repairGameIds ? finding.repairGameIds : [];
  const showFix = fixable && fixKindOf(finding) !== undefined;
  const before = showFix ? beforeWords(finding) : null;
  const lines = details ?? finding.details;
  return (
    <li className="finding-card" data-tone={tone} data-fix={showFix ? fixKindOf(finding) : undefined}>
      <header className="finding-card-head">
        <span className="icon-tile" data-tone={tone} aria-hidden="true">
          <Icon size={20} strokeWidth={2} />
        </span>
        <h3>{titleOf(finding)}</h3>
        <StatusPill tone={PILL[finding.severity]}>{t(`health.severity.${finding.severity}` as StringKey)}</StatusPill>
      </header>
      {threePart ? <ThreePart wide tone={tone} what={finding.whatHappened} safe={finding.stillSafe} next={finding.whatToDo} /> : null}
      {finding.code === "records_broken" && !threePart ? <p className="care-quiet">{t("health.help.broken")}</p> : null}
      {before ? <p className="care-quiet">{before}</p> : null}
      {showFix || repairs.length > 0 ? (
        <div className="finding-actions" role="group" aria-label={t("repair.games")}>
          {repairs.map((id) => (
            <Button key={id} onClick={() => onRepair(id)}>
              {repairs.length > 1 ? t("repair.button.for", { name: names.get(id) ?? t("games.unnamed") }) : t("repair.button")}
            </Button>
          ))}
          {showFix ? <Button onClick={() => onFix(finding)}>{fixLabel(finding)}</Button> : null}
        </div>
      ) : null}
      {showFix && note ? <p className="care-quiet">{note}</p> : null}
      {lines && lines.length > 0 ? (
        <Disclosure label={t("health.technical")}>
          <pre className="details-box">{lines.join("\n")}</pre>
        </Disclosure>
      ) : null}
    </li>
  );
}
