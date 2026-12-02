// ./src/views/backups/BackupFirstNotice.tsx
/**
 * The calm notice in the review of a change to the emuMMC (the system software update, a restore): does the repository hold a backup of THIS emuMMC (the
 * same card and the same console)? Not blocking: the owner decides. With none it says so and offers "Back up first", which goes to the Backups screen;
 * with one it says when it was made and whether it was read back. The engine decides what counts as a backup of this emuMMC (`for_card`).
 */
import { ShieldAlert, ShieldCheck } from "lucide-react";
import { t } from "../../i18n";
import { Button } from "../../components/kit";
import { useAppActions } from "../../hooks/useAppActions";
import { dateText } from "./backupsModel";
import { useBackups } from "./useBackups";

export function BackupFirstNotice({ cardRef }: { cardRef: string | null }) {
  const { data } = useBackups(cardRef);
  const { openBackups } = useAppActions();
  const found = data?.for_card ?? null;
  if (!found) return null;
  if (found.state === "none") {
    return (
      <div className="backup-notice" data-state="none" role="note">
        <ShieldAlert size={18} aria-hidden="true" />
        <div className="backup-notice-copy">
          <h3>{t("backups.notice.none")}</h3>
          <p>{t("backups.notice.none.detail")}</p>
        </div>
        <Button size="sm" onClick={openBackups}>
          {t("backups.notice.action")}
        </Button>
      </div>
    );
  }
  return (
    <div className="backup-notice" data-state={found.state} role="note">
      <ShieldCheck size={18} aria-hidden="true" />
      <div className="backup-notice-copy">
        <h3>{t("backups.notice.have", { date: dateText(found.newest_created) })}</h3>
        <p>{t(found.state === "verified" ? "backups.notice.have.verified" : "backups.notice.have.unchecked")}</p>
      </div>
    </div>
  );
}
