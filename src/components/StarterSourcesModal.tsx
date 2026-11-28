// ./src/components/StarterSourcesModal.tsx
/** First-run source catalog choices: the starter set, a local file or an empty list. A failure shows here, in three parts. */
import { t } from "../i18n";
import { Modal } from "./kit";
import { StarterChoices } from "./StarterChoices";

interface StarterSourcesModalProps {
  open: boolean;
  close: () => void;
  /** How many sources the starter set holds, when known. */
  starterCount?: number;
  startFresh: () => void;
  /** Asks for a file and imports it (resolves with the count, or null when no file was chosen). */
  importLocal: () => Promise<number | null>;
  /** Fills the list with the starter set (resolves with the count). */
  useBundledDefaults: () => Promise<number>;
  /** After a successful choice: go and scan for updates. */
  onScan: () => void;
}

export function StarterSourcesModal({ open, close, starterCount, startFresh, importLocal, useBundledDefaults, onScan }: StarterSourcesModalProps) {
  if (!open) {
    return null;
  }

  return (
    <Modal label={t("modal.startersourcesmodal")} onClose={close} className="starter-modal">
      <div className="panel-header">
        <div>
          <h2>{t("starter.title")}</h2>
          <small>{t("starter.subtitle")}</small>
        </div>
        <button type="button" className="btn-ghost" onClick={close}>
          {t("starter.close")}
        </button>
      </div>
      <StarterChoices starterCount={starterCount} useStarter={useBundledDefaults} importFile={importLocal} startFresh={startFresh} onScan={onScan} />
    </Modal>
  );
}
