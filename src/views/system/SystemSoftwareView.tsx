// ./src/views/system/SystemSoftwareView.tsx
/**
 * Firmware: keep the console's firmware current from the chosen card. It shows three steps (what is on the card, the newest version the card may use,
 * the newest released) and has one button. The way the update reaches the console is found from the card, not chosen: a card with an emuMMC partition is updated
 * offline, inside its emuMMC; any other card gets the files in its firmware folder for Daybreak. One small "What this does" fold holds the explanation; the plan names the
 * checks and the undo before anything is written, and the result shows what was read back.
 */
import { useEffect, useRef } from "react";
import { t } from "../../i18n";
import { Button, ErrorPanel, Fold, LoadingStrip, SkeletonRows, StepTrack, SummaryPanel } from "../../components/kit";
import { LookOnlyBanner } from "../care/CareTiles";
import { CareChange } from "../care/CareChange";
import { CardKindNote, CareFresh, CareHeader, cardLine } from "../care/CareHeader";
import { CareRunsBar } from "../care/CareRunsBar";
import { emummcLayoutOf, systemFacts } from "../care/careModel";
import type { SystemFacts } from "../care/careModel";
import { FIRMWARE_STEPS } from "../care/CareReview";
import { useCareScreen } from "../care/useCareScreen";
import { systemHero, systemSteps } from "./systemModel";

/** What happens when the button is pressed, in a few plain lines; for the Daybreak route the steps to finish on the console are numbered. */
function WhatHappens({ facts }: { facts: SystemFacts }) {
  const emummc = facts.route === "emummc";
  return (
    <>
      <p>{t(emummc ? (facts.layout === "files" ? "system.route.emummc.files.sub" : "system.route.emummc.sub") : facts.emummcProblem ? "system.route.folder.broken.sub" : "system.route.folder.sub")}</p>
      {emummc ? null : (
        <ol className="care-firmware-steps">
          {FIRMWARE_STEPS.map((key) => (
            <li key={key}>{t(key)}</li>
          ))}
        </ol>
      )}
      <p>{t("system.safe.short")}</p>
    </>
  );
}

export function SystemSoftwareView({ openHomebrew }: { openHomebrew: () => void }) {
  const { cardRef, cardName, care, change, canChange, lookOnly, why, runsVersion } = useCareScreen();
  const status = care.status;
  const isSwitch = status?.card.kind === "switch_card";
  const facts = status && isSwitch ? systemFacts(status) : null;
  const fresh = care.view?.online.state === "checked";
  const hero = status && facts ? systemHero(status, facts, fresh) : null;
  const label = facts?.getable ? t(facts.route === "emummc" ? "care.change.emummc" : "care.change.firmware", { version: facts.getable }) : "";
  const finished = care.justFinished && !care.working ? t("care.loading.done") : null;
  // Reading the card's firmware changes nothing, so the page does it by itself once per card instead of asking for a click; the button stays for when it could not be read.
  const autoRead = useRef<string | null>(null);
  const needsRead = Boolean(facts?.canLookCloser && facts.placed === null);
  const lookCloser = care.lookCloser;
  useEffect(() => {
    if (!needsRead || care.working || !cardRef || autoRead.current === cardRef) return;
    autoRead.current = cardRef;
    lookCloser();
  }, [needsRead, care.working, cardRef, lookCloser]);
  const startUpFirst = Boolean(status && status.firmware.verdict.start_up_update_first && status.firmware.verdict.code === "update_ready");
  // One button: Update when there is something to put on the card, Read it when the card's version has not been read, nothing otherwise.
  let action: React.ReactNode = null;
  if (facts?.canLookCloser && facts.placed === null) {
    action = (
      <Button variant="primary" size="lg" busy={care.working} onClick={care.lookCloser} disabled={care.working}>
        {t("care.action.readSystem")}
      </Button>
    );
  } else if (facts?.getable) {
    action = canChange ? (
      <Button variant="primary" size="lg" onClick={() => change.start(label, ["system_software"])}>
        {t("care.action.update")}
      </Button>
    ) : (
      <Button variant="secondary" size="lg" aria-disabled="true" aria-describedby="care-why" onClick={(event) => event.preventDefault()}>
        {t("care.action.update")}
      </Button>
    );
  }
  return (
    <div className="view care-view system-view">
      <CareHeader title={t("system.title")} subtitle={cardLine(status, cardName, t("system.subtitle"))} lookAgain={care.lookAgain} working={care.working} loading={care.loading} disabled={!cardRef} primary={Boolean(action) && (Boolean(canChange) || Boolean(facts?.canLookCloser && facts.placed === null))} />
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
          <SummaryPanel id="sys-hero-title" mood={hero.mood} title={hero.title} action={action}>
            <p>{hero.detail}</p>
            {startUpFirst ? (
              <p>
                <button type="button" className="care-fold" onClick={openHomebrew}>
                  {t("system.startUpFirst.open")}
                </button>
              </p>
            ) : null}
          </SummaryPanel>
          <StepTrack quiet label={t("system.steps.label")} steps={systemSteps(status, facts)} />
          <div className="fold-group">
            <Fold title={t("system.fold.what")}>
              <WhatHappens facts={facts} />
            </Fold>
          </div>
        </div>
      ) : null}
      <CareChange flow={change} confirmLabel={change.state.phase === "idle" ? "" : change.state.label} cardName={cardName} layout={status ? emummcLayoutOf(status) : null} />
    </div>
  );
}
