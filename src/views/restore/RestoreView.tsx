// ./src/views/restore/RestoreView.tsx
/**
 * Put my emuMMC back: restore the card's emuMMC from a backup image. The app lists the backups it found (a person never types a path), says which
 * fit this card, and has one button for the obvious one. The comparison with the card is read-only and says how many places differ and how much would
 * be written; only after the person confirms (and types the card's name) is anything written, with an undo file saved first, and the result is read back
 * and compared with the backup. A card this app may not change (the main card) is look only and has no buttons; a card with no emuMMC is told so calmly.
 */
import { ArchiveRestore, FileArchive } from "lucide-react";
import { t } from "../../i18n";
import { Button, ErrorPanel, Fold, IconTile, ItemRow, SkeletonRows, StatusPill, StepTrack, SummaryPanel } from "../../components/kit";
import { CareHeader, cardLine } from "../care/CareHeader";
import { LookOnlyBanner } from "../care/CareTiles";
import { useCareScreen } from "../care/useCareScreen";
import { useGames } from "../games/GamesContext";
import { RestoreChange } from "./RestoreChange";
import { backupSub, backupTitle, fitsPill, heroOf, restoreCardOf } from "./restoreModel";
import { useBackups, useRestore } from "./useRestore";

export function RestoreView() {
  const { card } = useGames();
  const { cardRef, cardName, care, canChange, lookOnly, why } = useCareScreen();
  const backups = useBackups(cardRef);
  const flow = useRestore(cardRef, card?.id ?? null, care.reload);
  const status = care.status;
  const kind = status ? restoreCardOf(status) : null;
  const images = backups.data?.images ?? [];
  const hero = kind ? heroOf(kind, canChange, images, cardName, backups.data?.folder ?? "") : null;
  const action = hero?.action ? (
    <Button variant="primary" size="lg" onClick={() => hero.action && flow.start(hero.action)}>
      {t("restore.hero.action")}
    </Button>
  ) : null;
  const reload = () => {
    care.lookAgain();
    backups.reload();
  };
  const loading = care.loading || (backups.loading && !backups.data);
  const showList = kind === "ready" && images.length > 0;
  return (
    <div className="view care-view restore-view">
      <CareHeader title={t("restore.title")} subtitle={cardLine(status, cardName, t("restore.subtitle"))} lookAgain={reload} working={care.working || backups.loading} loading={loading} disabled={!cardRef} primary={Boolean(action)} />
      {care.error ? <ErrorPanel error={care.error} onRetry={care.lookAgain} /> : null}
      {backups.error ? <ErrorPanel error={backups.error} onRetry={backups.reload} /> : null}
      {status && lookOnly ? <LookOnlyBanner text={why} /> : null}
      {loading && !status ? <SkeletonRows kind="areas" count={3} /> : null}
      {status && hero ? (
        <div className="care-body" data-busy={care.working ? "true" : undefined}>
          <SummaryPanel id="restore-hero-title" mood={hero.mood} icon={ArchiveRestore} title={hero.title} action={action}>
            <p>{hero.detail}</p>
          </SummaryPanel>
          {showList ? (
            <section className="hb-section" aria-labelledby="restore-list-title">
              <div className="hb-head">
                <h2 id="restore-list-title">{t("restore.list.title")}</h2>
                <span className="hb-count num">{images.length}</span>
              </div>
              <p className="care-quiet">{t("restore.list.lead", { folder: backups.data?.folder ?? "" })}</p>
              <ul className="item-list">
                {images.map((image) => {
                  const pill = fitsPill(image);
                  const blocked = !canChange || image.fits === false;
                  return (
                    <ItemRow
                      key={image.path}
                      art={<IconTile icon={FileArchive} tone={image.fits === true ? "accent" : "neutral"} />}
                      name={backupTitle(image)}
                      sub={backupSub(image)}
                      status={<StatusPill tone={pill.tone}>{pill.text}</StatusPill>}
                      action={
                        <Button size="sm" onClick={() => flow.start(image)} disabled={blocked}>
                          {t("restore.row.action")}
                        </Button>
                      }
                    />
                  );
                })}
              </ul>
            </section>
          ) : null}
          {kind === "ready" ? (
            <>
              <StepTrack
                label={t("restore.steps.label")}
                steps={[
                  { id: "compare", label: t("restore.steps.compare"), value: t("restore.steps.compare.value"), sub: t("restore.steps.compare.sub"), state: "current" },
                  { id: "confirm", label: t("restore.steps.confirm"), value: t("restore.steps.confirm.value"), sub: t("restore.steps.confirm.sub"), state: "next" },
                  { id: "write", label: t("restore.steps.write"), value: t("restore.steps.write.value"), sub: t("restore.steps.write.sub"), state: "next" },
                ]}
              />
              <div className="fold-group">
                <Fold title={t("restore.fold.what")}>
                  <p>{t("restore.fold.what.1")}</p>
                  <p>{t("restore.fold.what.2")}</p>
                </Fold>
                <Fold title={t("restore.fold.safe")}>
                  <p>{t("restore.fold.safe.1")}</p>
                  <p>{t("restore.fold.safe.2")}</p>
                </Fold>
              </div>
            </>
          ) : null}
        </div>
      ) : null}
      <RestoreChange flow={flow} cardName={cardName} />
    </div>
  );
}
