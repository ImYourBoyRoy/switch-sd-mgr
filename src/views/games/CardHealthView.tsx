/**
 * Card health: one summary panel, three numbers (what passed, what is worth a look, what is wrong), then every finding as a card in three plain parts
 * (what happened, what is still safe, what to do), written by the engine and shown as written. A fix button (named for what it removes) appears only when the
 * engine can apply the fix; otherwise the finding says what to do. The checks that came out fine are one calm list at the end.
 */
import { useMemo, useState } from "react";
import { CircleAlert, CircleCheck, HeartPulse, Info, Lightbulb, RefreshCw, TriangleAlert } from "lucide-react";
import type { LucideIcon } from "lucide-react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { hasString } from "../../i18n";
import { useGamesApi } from "../../api/gamesApi";
import type { HealthFinding, Severity, UncheckedItem } from "../../api/types";
import { Button, Disclosure, ErrorPanel, ListSection, LoadingPanel, ScreenHead, StatGrid, StatTile, StatusPill, SummaryPanel, ThreePart } from "../../components/kit";
import type { IconTone, PillTone } from "../../components/kit";
import { ActionFlow } from "./ActionFlow";
import { RepairFlow } from "./RepairFlow";
import { fixLabel } from "./actionLabels";
import { useCardData, useGames } from "./GamesContext";

const ICONS: Record<Severity, LucideIcon> = { ok: CircleCheck, info: Info, advice: Lightbulb, warning: CircleAlert, problem: TriangleAlert };
const TONE: Record<Severity, IconTone> = { ok: "good", info: "accent", advice: "accent", warning: "warn", problem: "danger" };
const PILL: Record<Severity, PillTone> = { ok: "good", info: "neutral", advice: "accent", warning: "warn", problem: "danger" };

/** How the findings split into the three numbers: fine, worth a look (ideas, notes, warnings), and wrong. */
export function splitFindings(findings: readonly HealthFinding[]): { good: HealthFinding[]; look: HealthFinding[]; problems: HealthFinding[] } {
  return {
    good: findings.filter((f) => f.severity === "ok"),
    look: findings.filter((f) => f.severity === "info" || f.severity === "advice" || f.severity === "warning"),
    problems: findings.filter((f) => f.severity === "problem"),
  };
}

/** The title, falling back to the one-line sentence the app knows for the code when the engine gave none. */
function titleOf(f: HealthFinding): string {
  if (f.title) return f.title;
  const key = `health.code.${f.code}`;
  return hasString(key) ? t(key as StringKey, { count: f.count ?? 0 }) : f.code;
}

function FindingCard({ finding, canFix, onFix, names, onRepair, partial }: { finding: HealthFinding; canFix: boolean; onFix: () => void; names: Map<string, string>; onRepair: (gameId: string) => void; partial?: string | null }) {
  const Icon = ICONS[finding.severity];
  const tone = TONE[finding.severity];
  const threePart = Boolean(finding.whatHappened);
  const repairs = canFix && finding.repairGameIds ? finding.repairGameIds : [];
  return (
    <li className="finding-card" data-tone={tone}>
      <header className="finding-card-head">
        <span className="icon-tile" data-tone={tone} aria-hidden="true">
          <Icon size={20} strokeWidth={2} />
        </span>
        <h3>{titleOf(finding)}</h3>
        <StatusPill tone={PILL[finding.severity]}>{t(`health.severity.${finding.severity}` as StringKey)}</StatusPill>
      </header>
      {threePart ? <ThreePart wide tone={tone} what={finding.whatHappened} safe={finding.stillSafe} next={finding.whatToDo} /> : null}
      {finding.code === "records_broken" && !threePart ? <p className="care-quiet">{t("health.help.broken")}</p> : null}
      {(finding.fixId && canFix) || repairs.length > 0 ? (
        <div className="finding-actions" role="group" aria-label={t("repair.games")}>
          {repairs.map((id) => (
            <Button key={id} onClick={() => onRepair(id)}>
              {repairs.length > 1 ? t("repair.button.for", { name: names.get(id) ?? t("games.unnamed") }) : t("repair.button")}
            </Button>
          ))}
          {finding.fixId && canFix ? <Button onClick={onFix}>{fixLabel(finding)}</Button> : null}
        </div>
      ) : null}
      {finding.fixId && canFix && partial ? <p className="care-quiet">{partial}</p> : null}
      {finding.details && finding.details.length > 0 ? (
        <Disclosure label={t("health.technical")}>
          <pre className="details-box">{finding.details.join("\n")}</pre>
        </Disclosure>
      ) : null}
    </li>
  );
}

/** A check that could not run: three plain parts and no alarm. Nothing is known to be wrong with it. */
function UncheckedCard({ item }: { item: UncheckedItem }) {
  return (
    <li className="finding-card" data-tone="accent">
      <header className="finding-card-head">
        <span className="icon-tile" data-tone="accent" aria-hidden="true">
          <Info size={20} strokeWidth={2} />
        </span>
        <h3>{item.title}</h3>
      </header>
      <ThreePart wide tone="accent" what={item.whatHappened} safe={item.stillSafe} next={item.whatToDo} />
    </li>
  );
}

export function CardHealthView() {
  const api = useGamesApi();
  const { card } = useGames();
  const { data, loading, error, reload } = useCardData((id) => api.cardHealth(id));
  const firmware = useCardData((id) => api.firmwareStatus(id));
  const games = useCardData((id) => api.listGames(id));
  const names = useMemo(() => new Map((games.data ?? []).map((g) => [g.id, g.name])), [games.data]);
  const [tidying, setTidying] = useState(false);
  const [repairing, setRepairing] = useState<string | null>(null);

  const overall = data?.overall ?? null;
  const writable = card?.writable ?? false;
  const split = data ? splitFindings(data.findings) : null;
  const toDo = split ? [...split.problems, ...split.look] : [];
  // The checks that could not run (never findings): three plain parts each; an older engine's one-line notes fall back to plain text.
  const unchecked = data?.unchecked ?? [];
  // When only some of the empty folders can be removed here, one short sentence says which (the same numbers Make room shows).
  const tidy = data?.tidy;
  const partial = tidy && tidy.emptyFoldersRemovable > 0 && tidy.emptyFoldersRemovable < tidy.emptyFoldersFound ? t("room.left.partial", { removable: tidy.emptyFoldersRemovable, found: tidy.emptyFoldersFound, rest: tidy.emptyFoldersFound - tidy.emptyFoldersRemovable }) : null;
  const fixable = Boolean(data?.findings.some((f) => writable && (f.fixId || (f.repairGameIds?.length ?? 0) > 0)));
  return (
    <div className="view care-view health-view">
      <ScreenHead
        title={t("health.title")}
        subtitle={t("health.subtitle")}
        action={
          <Button variant={fixable ? "secondary" : "primary"} icon={<RefreshCw size={16} aria-hidden="true" />} onClick={reload}>
            {t("health.check")}
          </Button>
        }
      />
      {error ? <ErrorPanel error={error} onRetry={reload} /> : null}
      {loading && !data ? <LoadingPanel scene="card" topic="health" rows="plain" rowCount={3} /> : null}
      {data && split ? (
        <div className="care-body">
          <SummaryPanel
            id="health-summary-title"
            mood={overall === "good" ? "current" : overall === "problem" ? "danger" : "attention"}
            icon={overall === "good" || overall === "not_checked" ? HeartPulse : undefined}
            title={overall === "good" ? (unchecked.length > 0 && data.headline ? data.headline : t("health.ok.title")) : overall === "problem" ? t("health.problem.title") : overall === "not_checked" ? t("health.notchecked.title") : t("health.attention.title")}
          >
            <p>
              {overall === "good"
                ? unchecked.length > 0
                  ? t("health.ok.partial", { count: split.good.length })
                  : t("health.ok.body")
                : overall === "problem"
                  ? t("health.problem.body")
                  : overall === "not_checked"
                    ? t("health.notchecked.body")
                    : t("health.attention.body")}
            </p>
            {firmware.data?.installed ? <p>{t("health.system", { version: firmware.data.installed })}</p> : firmware.error ? <p>{t("health.system.unknown")}</p> : null}
          </SummaryPanel>
          <StatGrid columns={3}>
            <StatTile icon={CircleCheck} tone="good" title={t("health.stat.good")} value={String(split.good.length)} line={t("health.stat.good.line")} />
            <StatTile icon={CircleAlert} tone={split.look.length > 0 ? "warn" : "neutral"} title={t("health.stat.look")} value={split.look.length > 0 ? String(split.look.length) : t("health.stat.none")} line={t("health.stat.look.line")} />
            <StatTile icon={TriangleAlert} tone={split.problems.length > 0 ? "danger" : "neutral"} title={t("health.stat.problem")} value={split.problems.length > 0 ? String(split.problems.length) : t("health.stat.none")} line={t("health.stat.problem.line")} />
          </StatGrid>
          {toDo.length > 0 ? (
            <ListSection title={t("health.section.look")} count={toDo.length}>
              <ul className="finding-cards">
                {toDo.map((f) => (
                  <FindingCard key={f.id} finding={f} canFix={writable} onFix={() => setTidying(true)} names={names} onRepair={setRepairing} partial={f.code === "empty_folders" ? partial : null} />
                ))}
              </ul>
            </ListSection>
          ) : null}
          {split.good.length > 0 ? (
            <ListSection title={t("health.section.good")} count={split.good.length}>
              <ul className="finding-cards" data-quiet="true">
                {split.good.map((f) => (
                  <FindingCard key={f.id} finding={f} canFix={writable} onFix={() => setTidying(true)} names={names} onRepair={setRepairing} />
                ))}
              </ul>
            </ListSection>
          ) : null}
          {unchecked.length > 0 ? (
            <ListSection title={t("health.section.unchecked")} count={unchecked.length} note={t("health.notChecked.sub")}>
              <ul className="finding-cards">
                {unchecked.map((u) => (
                  <UncheckedCard key={u.id} item={u} />
                ))}
              </ul>
            </ListSection>
          ) : data.notChecked.length > 0 ? (
            <ListSection title={t("health.notChecked.title")} count={data.notChecked.length}>
              <ul className="finding-cards" data-quiet="true">
                {data.notChecked.map((line) => (
                  <li className="finding-card" key={line}>
                    <p>{line}</p>
                  </li>
                ))}
              </ul>
            </ListSection>
          ) : null}
        </div>
      ) : null}
      {repairing ? (
        <RepairFlow
          gameId={repairing}
          onClose={() => {
            setRepairing(null);
            reload();
          }}
        />
      ) : null}
      {tidying ? (
        <ActionFlow
          request={{ kind: "fix" }}
          onClose={() => {
            setTidying(false);
            reload();
          }}
        />
      ) : null}
    </div>
  );
}
