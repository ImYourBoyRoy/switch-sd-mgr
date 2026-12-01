// ./src/views/system/SystemSoftwareView.tsx
/**
 * System software: keep the console's firmware current from the chosen card. It says what is on the card, the newest version the card may use (capped by
 * what the newest Atmosphere and Hekate support), and has one button. The way the update reaches the console is found from the card, not chosen:
 * a card with an emuMMC partition is updated offline, inside its emuMMC; any other card gets the files in its firmware folder for Daybreak. The
 * plan names the checks and the undo before anything is written, the result shows what was read back, and the page keeps the steps to finish on the console.
 */
import { t } from "../../i18n";
import type { CardStatus } from "../../api/careTypes";
import { ErrorPanel, LoadingStrip, SkeletonRows } from "../../components/kit";
import { LookOnlyBanner } from "../care/CareAreas";
import { CareChange } from "../care/CareChange";
import { CardKindNote, CareFresh, CareHeader, cardLine } from "../care/CareHeader";
import { CareRunsBar } from "../care/CareRunsBar";
import { systemFacts } from "../care/careModel";
import type { SystemFacts } from "../care/careModel";
import { FIRMWARE_STEPS } from "../care/CareReview";
import { useCareScreen } from "../care/useCareScreen";
import { systemHero } from "./systemModel";

/** What still has to happen on the console, said on the page and not only in the plan: nothing for an emuMMC card, the Daybreak steps for the others. */
function Finish({ route, placed }: { route: SystemFacts["route"]; placed: boolean }) {
  if (route === "emummc") {
    return (
      <section className="hb-section" aria-labelledby="sys-finish">
        <h2 id="sys-finish" className="hb-title">
          {t("care.review.emummc.title")}
        </h2>
        <p>{t("care.review.emummc.intro")}</p>
      </section>
    );
  }
  return (
    <section className="hb-section" aria-labelledby="sys-finish">
      <h2 id="sys-finish" className="hb-title">
        {t("care.review.firmware.title")}
      </h2>
      <p>{placed ? t("care.done.firmware.next") : t("care.review.firmware.intro")}</p>
      <ol className="care-firmware-steps">
        {FIRMWARE_STEPS.map((key) => (
          <li key={key}>{t(key)}</li>
        ))}
      </ol>
    </section>
  );
}

function Facts({ status, facts, onLookCloser, closerBusy }: { status: CardStatus; facts: SystemFacts; onLookCloser: () => void; closerBusy: boolean }) {
  const v = status.firmware.verdict;
  const have = status.firmware.installed;
  const newestUsable = v.wanted ?? v.recommended;
  return (
    <dl className="sys-facts">
      <div>
        <dt>{t("system.fact.card")}</dt>
        <dd>
          <strong className="num">{have ?? (facts.placed ? t("system.fact.card.folder", { version: facts.placed }) : t("system.fact.card.none"))}</strong>
          {have ? <span className="care-sub">{t(facts.route === "emummc" ? "system.fact.card.emummc" : "system.fact.card.read")}</span> : null}
          {facts.canLookCloser ? (
            <button type="button" className="btn-secondary care-act" onClick={onLookCloser} disabled={closerBusy}>
              {t("care.action.lookCloser")}
            </button>
          ) : null}
        </dd>
      </div>
      <div>
        <dt>{t("system.fact.newest")}</dt>
        <dd>
          <strong className="num">{newestUsable ?? t("system.fact.unknown")}</strong>
          <span className="care-sub">{v.supported_max ? t("system.fact.newest.sub", { version: v.supported_max }) : t("system.fact.newest.unknown")}</span>
        </dd>
      </div>
      <div>
        <dt>{t("system.fact.released")}</dt>
        <dd>
          <strong className="num">{v.official_latest ?? t("system.fact.unknown")}</strong>
          {v.stay_on !== null && v.official_latest !== null ? <span className="care-sub">{t("care.system.stayOn", { latest: v.official_latest, who: t(v.limited_by === "hekate" ? "care.row.hekate" : "care.row.atmosphere"), version: v.stay_on })}</span> : null}
        </dd>
      </div>
      <div>
        <dt>{t("system.fact.route")}</dt>
        <dd>
          <strong>{t(facts.route === "emummc" ? "system.route.emummc" : "system.route.folder")}</strong>
          <span className="care-sub">{t(facts.route === "emummc" ? "system.route.emummc.sub" : "system.route.folder.sub")}</span>
        </dd>
      </div>
    </dl>
  );
}

export function SystemSoftwareView({ openHomebrew }: { openHomebrew: () => void }) {
  const { cardRef, cardName, care, change, canChange, lookOnly, why, runsVersion } = useCareScreen();
  const status = care.status;
  const isSwitch = status?.card.kind === "switch_card";
  const facts = status && isSwitch ? systemFacts(status) : null;
  const fresh = care.view?.online.state === "checked";
  const hero = status && facts ? systemHero(status, facts, fresh) : null;
  const button = facts?.getable ? t(facts.route === "emummc" ? "care.action.updateEmummc" : "care.action.getFirmware", { version: facts.getable }) : null;
  const label = facts?.getable ? t(facts.route === "emummc" ? "care.change.emummc" : "care.change.firmware", { version: facts.getable }) : "";
  const primary = Boolean(canChange && button);
  const finished = care.justFinished && !care.working ? t("care.loading.done") : null;
  const startUpFirst = Boolean(status && status.firmware.verdict.start_up_update_first && status.firmware.verdict.code === "update_ready");
  return (
    <div className="view care-view system-view">
      <CareHeader title={t("system.title")} subtitle={cardLine(status, cardName, t("system.subtitle"))} lookAgain={care.lookAgain} working={care.working} loading={care.loading} disabled={!cardRef} primary={primary} />
      <CareFresh view={care.view} />
      {care.error ? <ErrorPanel error={care.error} onRetry={care.lookAgain} /> : null}
      {status && lookOnly ? <LookOnlyBanner text={why} /> : null}
      {canChange && change.state.phase === "idle" ? <CareRunsBar cardRef={cardRef} version={runsVersion} onUndo={(run) => change.undo(run, t("care.undo.title"))} onFinish={(hash) => change.resume(hash, label || t("system.title"))} /> : null}
      {care.working ? <LoadingStrip snapshot={care.snapshot} title={t("care.loading.title", { name: cardName })} slowNote={t("care.loading.slow")} /> : null}
      {finished ? <LoadingStrip snapshot={care.snapshot} title="" finished={finished} onGone={care.clearFinished} /> : null}
      {care.loading && !status ? <SkeletonRows kind="areas" count={3} /> : null}
      {status && !isSwitch ? <CardKindNote status={status} cardName={cardName} blank="system.blank.detail" /> : null}
      {status && facts && hero ? (
        <div className="care-body" data-busy={care.working ? "true" : undefined}>
          <section className="care-hero" data-mood={hero.mood} data-fresh={fresh ? "true" : "false"} aria-labelledby="sys-hero-title">
            <div className="care-hero-copy">
              <h2 id="sys-hero-title">{hero.title}</h2>
              <p>{hero.detail}</p>
              {startUpFirst ? (
                <p>
                  <button type="button" className="care-fold" onClick={openHomebrew}>
                    {t("system.startUpFirst.open")}
                  </button>
                </p>
              ) : null}
            </div>
            {button ? (
              <div className="care-hero-act">
                {canChange ? (
                  <button type="button" className="btn-primary care-make" onClick={() => change.start(label, ["system_software"])}>
                    {button}
                  </button>
                ) : (
                  <button type="button" className="btn-secondary care-make" aria-disabled="true" aria-describedby="care-why" onClick={(event) => event.preventDefault()}>
                    {button}
                  </button>
                )}
              </div>
            ) : null}
          </section>
          <Facts status={status} facts={facts} onLookCloser={care.lookCloser} closerBusy={care.working} />
          <Finish route={facts.route} placed={facts.placed !== null} />
          <section className="hb-section" aria-labelledby="sys-safe">
            <h2 id="sys-safe" className="hb-title">
              {t("system.safe.title")}
            </h2>
            <p>{t("care.review.firmware.checks")}</p>
            <p>{t("care.review.undo")}</p>
          </section>
        </div>
      ) : null}
      <CareChange flow={change} confirmLabel={change.state.phase === "idle" ? "" : change.state.label} cardName={cardName} />
    </div>
  );
}
