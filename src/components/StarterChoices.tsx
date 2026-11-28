// ./src/components/StarterChoices.tsx
/**
 * The three ways to begin with sources (the starter set, an imported file, an empty list), with the result shown after:
 * what is about to happen is said before, "Added 48 sources." after, and a failure appears right here in the three-part
 * message (never only in the Logs screen). Used by the "Choose how to begin" dialog and by the setup's sources step.
 */
import { useState } from "react";
import { FileUp, PlusCircle, Sparkles } from "lucide-react";
import { t } from "../i18n";
import { mapSourcesError } from "../api/errors";
import { UiErrorException } from "../api/gamesApi";
import type { UiError } from "../api/types";
import { ErrorPanel } from "./kit";

interface StarterChoicesProps {
  /** How many sources the starter set holds, when known (said before the person chooses). */
  starterCount?: number;
  /** Fills the list with the starter set; resolves with how many sources the list now holds. Rejects with the engine's error. */
  useStarter: () => Promise<number>;
  /** Asks for a file and imports it; resolves with how many sources it held, or null when no file was chosen. */
  importFile: () => Promise<number | null>;
  /** Keeps the list empty. */
  startFresh: () => void;
  /** Shown after a successful choice: go and scan. When absent no scan button is shown (the setup's own Next is the step). */
  onScan?: () => void;
  /** Told about every successful choice. */
  onAdded?: (count: number) => void;
}

export function StarterChoices({ starterCount, useStarter, importFile, startFresh, onScan, onAdded }: StarterChoicesProps) {
  const [working, setWorking] = useState(false);
  const [error, setError] = useState<UiError | null>(null);
  const [added, setAdded] = useState<number | null>(null);

  const run = async (action: () => Promise<number | null>) => {
    setWorking(true);
    setError(null);
    try {
      const count = await action();
      if (count !== null) {
        setAdded(count);
        onAdded?.(count);
      }
    } catch (failure) {
      setError(failure instanceof UiErrorException ? failure.error : mapSourcesError(failure));
    } finally {
      setWorking(false);
    }
  };

  if (added !== null) {
    return (
      <div className="starter-result" role="status">
        <p className="starter-result-main">{t("starter.done", { count: added })}</p>
        <p>{t("starter.done.next")}</p>
        {onScan ? (
          <button type="button" className="btn-primary" onClick={onScan}>
            {t("starter.scan")}
          </button>
        ) : null}
      </div>
    );
  }

  return (
    <div className="starter-choices">
      {error ? <ErrorPanel error={error} onRetry={() => setError(null)} /> : null}
      {working ? (
        <p className="job-note" role="status">
          {t("starter.working")}
        </p>
      ) : null}
      <div className="starter-choice-grid">
        <button type="button" className="starter-choice-card" disabled={working} onClick={() => void run(useStarter)}>
          <span className="starter-choice-icon">
            <Sparkles size={18} aria-hidden="true" />
          </span>
          <strong>{t("starter.use.title")}</strong>
          <p>{starterCount ? t("starter.use.body", { count: starterCount }) : t("starter.use.body.plain")}</p>
          <small>{t("starter.use.hint")}</small>
        </button>
        <button type="button" className="starter-choice-card" disabled={working} onClick={() => void run(importFile)}>
          <span className="starter-choice-icon">
            <FileUp size={18} aria-hidden="true" />
          </span>
          <strong>{t("starter.import.title")}</strong>
          <p>{t("starter.import.body")}</p>
          <small>{t("starter.import.hint")}</small>
        </button>
        <button type="button" className="starter-choice-card" disabled={working} onClick={startFresh}>
          <span className="starter-choice-icon">
            <PlusCircle size={18} aria-hidden="true" />
          </span>
          <strong>{t("starter.fresh.title")}</strong>
          <p>{t("starter.fresh.body")}</p>
          <small>{t("starter.fresh.hint")}</small>
        </button>
      </div>
      <small>{t("starter.footer")}</small>
    </div>
  );
}
