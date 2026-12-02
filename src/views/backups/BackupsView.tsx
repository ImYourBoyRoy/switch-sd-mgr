// ./src/views/backups/BackupsView.tsx
/**
 * Backups: the one screen for keeping a copy of your emuMMC and putting one back. At the top, one sentence ("Your emuMMC on SWITCHTEST has no backup yet" or
 * "Last backup: 1 Dec 2026, verified") and one button, "Back up my emuMMC". Under it the repository: every backup as a row (when, which card and console it came
 * from, how it is kept, how big, whether it was read back and matched) with Verify and Restore, and an "Add a record" for a backup made without one. At the
 * bottom, "Saved copies": what the app kept before it changed your card's files, each with a quiet "Put it back". A backup only ever READS the card and writes
 * a file on this computer; a restore compares first (read-only), says who the backup came from, and asks for more when it is not known to be this card and
 * console. The engine decides everything; this only shows it.
 */
import { FileArchive, FolderOpen, ShieldCheck, ShieldPlus } from "lucide-react";
import { t } from "../../i18n";
import { Button, ErrorPanel, Fold, IconTile, ItemRow, JobProgress, SkeletonRows, StatusPill, SummaryPanel } from "../../components/kit";
import { useAppActions } from "../../hooks/useAppActions";
import { CareHeader, cardLine } from "../care/CareHeader";
import { LookOnlyBanner } from "../care/CareTiles";
import { useCareScreen } from "../care/useCareScreen";
import { useGames } from "../games/GamesContext";
import { BackupMake } from "./BackupMake";
import { RestoreChange } from "./RestoreChange";
import { SavedCopies } from "./SavedCopies";
import { backupCardOf, backupSub, backupTitle, checkedLine, heroOf, originOf, stateOf } from "./backupsModel";
import { useBackupMake, useBackups, useRowWork } from "./useBackups";
import { useRestore } from "./useRestore";

export function BackupsView({ openGames }: { openGames: () => void }) {
  const { card } = useGames();
  const { cardRef, cardName, care, canChange, lookOnly, runsVersion } = useCareScreen();
  const backups = useBackups(cardRef);
  const { openFolder } = useAppActions();
  const { reload: reloadBackups } = backups;
  const { reload: reloadCare } = care;
  const reloadAll = () => {
    reloadBackups();
    reloadCare();
  };
  const make = useBackupMake(cardRef, reloadAll);
  const restore = useRestore(cardRef, card?.id ?? null, reloadAll);
  const rows = useRowWork(reloadBackups);
  const status = care.status;
  const kind = status ? backupCardOf(status) : null;
  const images = backups.data?.images ?? [];
  const hero = kind ? heroOf(kind, backups.data?.for_card ?? null, cardName) : null;
  const busy = make.state.phase !== "idle" || restore.state.phase !== "idle" || rows.work !== null;
  const loading = care.loading || (backups.loading && !backups.data);
  const action = hero?.canMake ? (
    <Button variant="primary" size="lg" icon={<ShieldPlus size={18} aria-hidden="true" />} onClick={make.start} disabled={busy}>
      {t("backups.action.make")}
    </Button>
  ) : null;
  const lookAgain = () => {
    care.lookAgain();
    backups.reload();
  };
  const folder = backups.data?.folder ?? "";
  return (
    <div className="view care-view backups-view">
      <CareHeader title={t("backups.title")} subtitle={cardLine(status, cardName, t("backups.subtitle"))} lookAgain={lookAgain} working={care.working || backups.loading} loading={loading} disabled={!cardRef} primary={Boolean(action)} />
      {care.error ? <ErrorPanel error={care.error} onRetry={care.lookAgain} /> : null}
      {backups.error ? <ErrorPanel error={backups.error} onRetry={backups.reload} /> : null}
      {status && lookOnly && kind === "ready" ? <LookOnlyBanner text={t("backups.lookOnly.why")} /> : null}
      {loading && !status ? <SkeletonRows kind="areas" count={3} /> : null}
      {status && hero ? (
        <div className="care-body" data-busy={care.working ? "true" : undefined}>
          <SummaryPanel id="backups-hero-title" mood={hero.mood} icon={ShieldCheck} title={hero.title} action={action}>
            <p>{hero.detail}</p>
          </SummaryPanel>

          <section className="hb-section" aria-labelledby="backups-list-title">
            <div className="hb-head">
              <h2 id="backups-list-title">{t("backups.list.title")}</h2>
              <span className="hb-count num">{images.length}</span>
            </div>
            {folder ? (
              <p className="care-quiet backups-folder">
                <span>{t("backups.list.lead", { folder })}</span>
                <Button size="sm" variant="quiet" icon={<FolderOpen size={16} aria-hidden="true" />} onClick={() => openFolder(folder)}>
                  {t("backups.folder.open")}
                </Button>
              </p>
            ) : null}
            {rows.work ? <JobProgress title={t(rows.work.kind === "verify" ? "backups.work.verify" : "backups.work.record", { name: backupTitle(rows.work.image) })} progress={rows.progress} onCancel={rows.stop} /> : null}
            {rows.error ? <ErrorPanel error={rows.error} onRetry={rows.dismiss} /> : null}
            {rows.verified ? (
              <p className="backups-result" data-outcome={rows.verified.outcome} role="status">
                {t(`backups.verify.${rows.verified.outcome}`)}{" "}
                <Button size="sm" variant="quiet" onClick={rows.dismiss}>
                  {t("backups.result.dismiss")}
                </Button>
              </p>
            ) : null}
            {rows.recorded ? (
              <p className="backups-result" data-outcome="recorded" role="status">
                {t("backups.record.done")}{" "}
                <Button size="sm" variant="quiet" onClick={rows.dismiss}>
                  {t("backups.result.dismiss")}
                </Button>
              </p>
            ) : null}
            {images.length === 0 && !backups.loading ? (
              <p className="care-quiet backups-empty">{t("backups.empty")}</p>
            ) : (
              <ul className="item-list">
                {images.map((image) => {
                  const state = stateOf(image);
                  const origin = originOf(image);
                  const working = rows.work?.image.path === image.path;
                  return (
                    <ItemRow
                      key={image.path}
                      art={<IconTile icon={FileArchive} tone={image.guard === "match" && image.layout === "ok" ? "accent" : "neutral"} />}
                      name={backupTitle(image)}
                      sub={`${backupSub(image)} · ${checkedLine(image)}`}
                      longSub
                      wideAction
                      status={
                        <span className="backup-pills">
                          <StatusPill tone={state.tone}>{state.text}</StatusPill>
                          {origin ? <StatusPill tone={origin.tone}>{origin.text}</StatusPill> : null}
                        </span>
                      }
                      action={
                        <span className="backup-actions">
                          {image.record === "present" ? (
                            <Button size="sm" onClick={() => rows.verify(image)} disabled={busy} busy={working && rows.work?.kind === "verify"}>
                              {t("backups.row.verify")}
                            </Button>
                          ) : (
                            <Button size="sm" onClick={() => rows.record(image)} disabled={busy} busy={working && rows.work?.kind === "record"}>
                              {t("backups.row.addRecord")}
                            </Button>
                          )}
                          <Button size="sm" onClick={() => restore.start(image)} disabled={busy || !canChange || image.verified === "damaged" || image.verified === "changed"}>
                            {t("backups.row.restore")}
                          </Button>
                        </span>
                      }
                    />
                  );
                })}
              </ul>
            )}
          </section>

          <div className="fold-group">
            <Fold title={t("backups.fold.what")}>
              <p>{t("backups.fold.what.1")}</p>
              <p>{t("backups.fold.what.2")}</p>
            </Fold>
            <Fold title={t("backups.fold.safe")}>
              <p>{t("backups.fold.safe.1")}</p>
              <p>{t("backups.fold.safe.2")}</p>
            </Fold>
          </div>

          <SavedCopies cardRef={cardRef} version={runsVersion} writable={canChange} onChanged={reloadAll} openGames={openGames} />
        </div>
      ) : null}
      <BackupMake flow={make} cardName={cardName} />
      {cardRef ? <RestoreChange flow={restore} cardRef={cardRef} cardName={cardName} /> : null}
    </div>
  );
}
