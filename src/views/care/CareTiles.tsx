// ./src/views/care/CareTiles.tsx
/**
 * The four tiles of My SD (start-up files, firmware, homebrew, games), the card checks strip, the look-only banner and the starter set of an empty card.
 * Each tile has the same parts: an icon, a status pill, one plain line and one action (a real button). The whole tile leads to its page. The long lists live on
 * their own screens (Homebrew, Firmware); a tile only says where the card stands and offers the one thing to do. A look-only card gets a banner once and no button that cannot work.
 */
import { Boxes, CircleHelp, Cpu, Lock, Rocket, ShieldCheck, TriangleAlert } from "lucide-react";
import { t } from "../../i18n";
import type { CardStatus } from "../../api/careTypes";
import type { HealthFinding, HealthReport } from "../../api/types";
import { splitFindings } from "../games/healthSplit";
import type { AutoChecks } from "./useAutoChecks";
import { Button, Fold, StatTile, StatusPill } from "../../components/kit";
import type { RowContext } from "./CareRows";
import { appsLine, appsVerdict, lookIssues, startUpLine, startUpVerdict, systemFacts, verdictPill } from "./careModel";
import type { AreaVerdict, Tone } from "./careModel";

const tileTone = (tone: Tone): "good" | "accent" | "neutral" => (tone === "good" ? "good" : tone === "warn" ? "accent" : "neutral");

function VerdictPill({ verdict }: { verdict: AreaVerdict }) {
  return <StatusPill tone={verdictPill(verdict.tone)}>{verdict.word}</StatusPill>;
}

/** "Look only" once, at the top: the one sentence that says why nothing on this page can change the card. */
export function LookOnlyBanner({ text }: { text: string }) {
  return (
    <section className="care-banner" aria-labelledby="care-banner-title">
      <span className="tile-icon" aria-hidden="true">
        <Lock size={20} />
      </span>
      <div>
        <h2 id="care-banner-title">{t("care.banner.title")}</h2>
        <p id="care-why">{text}</p>
      </div>
    </section>
  );
}

export function StartUpTile({ status, ctx, openHomebrew }: { status: CardStatus; ctx: RowContext; openHomebrew: () => void }) {
  const verdict = startUpVerdict(status);
  const behind = (["atmosphere", "hekate"] as const).filter((id) => status.start_up[id].status === "behind" && !status.start_up[id].left_alone);
  return (
    <StatTile
      icon={Rocket}
      title={t("care.group.startup")}
      tone={tileTone(verdict.tone)}
      status={<VerdictPill verdict={verdict} />}
      line={startUpLine(status)}
      onOpen={openHomebrew}
      action={
        ctx.canChange && behind.length > 0 ? (
          <Button variant="secondary" size="sm" onClick={() => ctx.onChange(t("care.change.startup"), behind)}>{behind.length > 1 ? t("care.tile.updateBoth") : t("care.action.update")}</Button>
        ) : (
          <Button variant="secondary" size="sm" onClick={openHomebrew}>
            {t("care.tile.open.homebrew")}
          </Button>
        )
      }
    />
  );
}

export function SystemTile({ status, ctx, onLookCloser, closerBusy, openSystem }: { status: CardStatus; ctx: RowContext; onLookCloser: () => void; closerBusy: boolean; openSystem: () => void }) {
  const facts = systemFacts(status);
  const v = status.firmware.verdict;
  const have = status.firmware.installed;
  const want = v.wanted ?? v.recommended;
  const placed = facts.placed !== null && facts.route === "folder";
  const unread = !placed && (facts.canLookCloser || facts.verdict.word === t("care.state.cantSee"));
  const mustRead = facts.canLookCloser && !placed;
  const ready = v.code === "update_ready" && have !== null && want !== null;
  const line = mustRead ? t(closerBusy ? "care.tile.system.reading" : "care.tile.system.unread") : ready ? t("care.tile.system.ready", { have: have ?? "", want: want ?? "" }) : facts.summary;
  let action: React.ReactNode;
  if (mustRead) {
    action = (
      <Button variant="secondary" size="sm" busy={closerBusy} onClick={onLookCloser} disabled={closerBusy}>
        {t("care.action.readSystem")}
      </Button>
    );
  } else if (ctx.canChange && facts.getable) {
    action = (
      <Button variant="secondary" size="sm" onClick={() => ctx.onChange(t(facts.route === "emummc" ? "care.change.emummc" : "care.change.firmware", { version: facts.getable ?? "" }), ["system_software"])}>{t("care.action.update")}</Button>
    );
  } else {
    action = (
      <Button variant="secondary" size="sm" onClick={openSystem}>
        {t("care.tile.open.system")}
      </Button>
    );
  }
  return (
    <StatTile
      icon={Cpu}
      title={t("care.group.system")}
      tone={unread ? "neutral" : tileTone(facts.verdict.tone)}
      status={unread ? <StatusPill tone="neutral" icon={<CircleHelp size={14} strokeWidth={2.5} aria-hidden="true" />}>{t("care.pill.unread")}</StatusPill> : <VerdictPill verdict={facts.verdict} />}
      line={line}
      action={action}
      onOpen={openSystem}
    />
  );
}

export function HomebrewTile({ status, ctx, openHomebrew }: { status: CardStatus; ctx: RowContext; openHomebrew: () => void }) {
  const c = status.apps.counts;
  const read = status.apps.state === "ok";
  const verdict = appsVerdict(status);
  const behindIds = status.apps.items.filter((a) => a.status === "behind" && !a.left_alone).map((a) => a.id);
  return (
    <StatTile
      icon={Boxes}
      title={t("care.group.homebrew")}
      tone={read ? tileTone(verdict.tone) : "neutral"}
      status={read ? <VerdictPill verdict={verdict} /> : null}
      line={read ? appsLine(status) : t("homebrew.notRead")}
      onOpen={openHomebrew}
      action={
        read && ctx.canChange && c.behind > 0 ? (
          <Button variant="secondary" size="sm" onClick={() => ctx.onChange(t("care.change.apps"), behindIds)}>{t("care.tile.updateCount", { count: c.behind })}</Button>
        ) : (
          <Button variant="secondary" size="sm" onClick={openHomebrew}>
            {t("care.tile.open.homebrew")}
          </Button>
        )
      }
    />
  );
}

/** The whole-card check in one sentence, from what it found (the same split as Card health: fine, worth a look, wrong), and the findings it lists (the worst first). */
function checkSummary(report: HealthReport): { text: string; tone: "good" | "warn"; listed: HealthFinding[] } {
  const { problems, look } = splitFindings(report.findings);
  const listed = [...problems, ...look].slice(0, 3);
  if (problems.length > 0) return { text: t(look.length > 0 ? "care.checks.problemAndLook" : "care.checks.problem", { count: problems.length }), tone: "warn", listed };
  if (look.length > 0) return { text: t("care.checks.look", { count: look.length }), tone: "warn", listed };
  const partial = report.overall === "not_checked" || (report.unchecked?.length ?? 0) > 0;
  return { text: t(partial ? "care.checks.partial" : "care.checks.good"), tone: "good", listed };
}

/**
 * What the card's checks found, in one strip under the tiles. Until the whole-card check (it runs by itself after the first look, `checks`) has an answer, the
 * engine's quick findings stand in; once it has, the strip speaks only for it: Card health lists the same findings (it now includes the card's own checks), so the
 * two never disagree. While the check runs the strip says so.
 */
export function ChecksStrip({ status, openHealth, checks }: { status: CardStatus; openHealth: () => void; checks?: AutoChecks }) {
  const quick = lookIssues(status);
  const summary = checks?.phase === "done" && checks.report ? checkSummary(checks.report) : null;
  const running = checks?.phase === "running" && !summary;
  const tone = summary ? summary.tone : quick.length > 0 ? "warn" : "good";
  const Icon = tone === "warn" ? TriangleAlert : ShieldCheck;
  const lead = running ? t("care.checks.running") : summary ? summary.text : checks?.phase === "failed" ? t("care.checks.failed") : quick.length > 0 ? t("care.area.checks.found", { count: quick.length }) : t("care.area.checks.none");
  const rows = summary ? summary.listed.map((f) => ({ key: f.id, what: f.whatHappened || f.title, next: f.whatToDo, severity: f.severity })) : quick.map((i) => ({ key: i.code, what: i.what_happened, next: i.what_to_do, severity: i.severity }));
  return (
    <section className="check-strip" data-tone={tone} data-busy={running ? "true" : undefined} aria-labelledby="care-checks-title">
      <span className="tile-icon" aria-hidden="true">
        <Icon size={20} />
      </span>
      <div className="check-copy">
        <h3 id="care-checks-title">{t("care.group.checks")}</h3>
        <p role={running ? "status" : undefined}>{lead}</p>
        {rows.length > 0 ? (
          <ul className="care-issues">
            {rows.map((row) => (
              <li key={row.key} className="care-issue" data-severity={row.severity}>
                <span className="care-name">{row.what}</span>
                <span className="care-sub">{row.next}</span>
              </li>
            ))}
          </ul>
        ) : null}
      </div>
      <Button variant="secondary" size="sm" onClick={openHealth}>
        {t("care.checks.open")}
      </Button>
    </section>
  );
}

/** An empty card: what a starter card usually holds, as a quiet read-only list (nothing here installs anything). */
export function StarterPanel({ status }: { status: CardStatus }) {
  const apps = status.apps.items.filter((a) => a.status === "not_installed");
  return (
    <div className="starter-panel">
      <p className="care-quiet">{t("care.area.starter.line", { count: apps.length })}</p>
      <Fold title={t("care.area.starter.name")}>
        <ul className="care-starter">
          <li>{t("care.area.starter.item")}</li>
          {apps.map((app) => (
            <li key={app.id}>{app.name}</li>
          ))}
        </ul>
      </Fold>
    </div>
  );
}
