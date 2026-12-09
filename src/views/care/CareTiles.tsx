// ./src/views/care/CareTiles.tsx
/**
 * The four tiles of My SD (start-up files, firmware, homebrew, games), the card checks strip, the look-only banner and the starter set of an empty card.
 * Each tile has the same parts: an icon, a status pill, one plain line and one action. The long lists live on their own screens (Homebrew, Firmware);
 * a tile only says where the card stands and offers the one thing to do. A look-only card gets a banner once and no button that cannot work.
 */
import { Boxes, CircleHelp, Cpu, Lock, Rocket, ShieldCheck, TriangleAlert } from "lucide-react";
import { t } from "../../i18n";
import type { CardStatus } from "../../api/careTypes";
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
      action={
        ctx.canChange && behind.length > 0 ? (
          <Button variant="quiet" onClick={() => ctx.onChange(t("care.change.startup"), behind)}>{behind.length > 1 ? t("care.tile.updateBoth") : t("care.action.update")}</Button>
        ) : (
          <Button variant="quiet" onClick={openHomebrew}>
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
  const line = mustRead ? t("care.tile.system.unread") : ready ? t("care.tile.system.ready", { have: have ?? "", want: want ?? "" }) : facts.summary;
  let action: React.ReactNode;
  if (mustRead) {
    action = (
      <Button variant="quiet" busy={closerBusy} onClick={onLookCloser} disabled={closerBusy}>
        {t("care.action.readSystem")}
      </Button>
    );
  } else if (ctx.canChange && facts.getable) {
    action = (
      <Button variant="quiet" onClick={() => ctx.onChange(t(facts.route === "emummc" ? "care.change.emummc" : "care.change.firmware", { version: facts.getable ?? "" }), ["system_software"])}>{t("care.action.update")}</Button>
    );
  } else {
    action = (
      <Button variant="quiet" onClick={openSystem}>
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
      action={
        read && ctx.canChange && c.behind > 0 ? (
          <Button variant="quiet" onClick={() => ctx.onChange(t("care.change.apps"), behindIds)}>{t("care.tile.updateCount", { count: c.behind })}</Button>
        ) : (
          <Button variant="quiet" onClick={openHomebrew}>
            {t("care.tile.open.homebrew")}
          </Button>
        )
      }
    />
  );
}

/** What the engine's cheap checks found, and the jump to the full card check: a slim strip under the tiles. */
export function ChecksStrip({ status, openHealth }: { status: CardStatus; openHealth: () => void }) {
  const found = lookIssues(status);
  const Icon = found.length > 0 ? TriangleAlert : ShieldCheck;
  return (
    <section className="check-strip" data-tone={found.length > 0 ? "warn" : "good"} aria-labelledby="care-checks-title">
      <span className="tile-icon" aria-hidden="true">
        <Icon size={20} />
      </span>
      <div className="check-copy">
        <h3 id="care-checks-title">{t("care.group.checks")}</h3>
        <p>{found.length > 0 ? t("care.area.checks.found", { count: found.length }) : t("care.area.checks.none")}</p>
        {found.length > 0 ? (
          <ul className="care-issues">
            {found.map((issue) => (
              <li key={issue.code} className="care-issue" data-severity={issue.severity}>
                <span className="care-name">{issue.what_happened}</span>
                <span className="care-sub">{issue.what_to_do}</span>
              </li>
            ))}
          </ul>
        ) : null}
      </div>
      <Button variant={found.length > 0 ? "secondary" : "quiet"} onClick={openHealth}>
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
