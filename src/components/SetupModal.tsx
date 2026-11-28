// ./src/components/SetupModal.tsx
/**
 * The live first-run setup: a short walk (card, keys, folders, sources, ready) in which every choice is applied the moment it is made.
 * Steps that are already satisfied are skipped on the first run (all five show when it is run again from Settings). Every step has Back
 * and Skip. Console keys are found by the engine and shown as counts only: no key is ever displayed, copied or sent anywhere.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { ReactNode } from "react";
import { CheckCircle2, FolderOpen, HardDrive, KeyRound } from "lucide-react";
import { t } from "../i18n";
import type { StringKey } from "../i18n";
import { mapSetupError } from "../api/errors";
import { formatBytes } from "../api/format";
import { UiErrorException } from "../api/gamesApi";
import type { SetupCard, SetupController, SetupFolder, SetupFolderKey, SetupStatus } from "../api/setupApi";
import type { UiError } from "../api/types";
import { ErrorPanel, LiveLoader, Modal, snapshotOf } from "./kit";
import { StarterChoices } from "./StarterChoices";

type StepId = "card" | "keys" | "folders" | "sources" | "ready";
const ALL_STEPS: StepId[] = ["card", "keys", "folders", "sources", "ready"];

interface SetupModalProps {
  open: boolean;
  /** Run again from Settings: every step is shown, even the ones already set. */
  rerun: boolean;
  controller: SetupController;
  /** Asks for a folder (the native dialog). */
  browse: () => Promise<string | null>;
  useStarter: () => Promise<number>;
  importFile: () => Promise<number | null>;
  /** Setup is finished or closed: remember it and close. */
  onFinish: () => void;
  /** Finish and go to the scan. */
  onScan: () => void;
  /** Something was changed: the app reloads what it shows. */
  onChanged?: () => void;
  /** How often to look for a plugged-in card or a keys file while those steps show (0 turns it off). */
  pollMs?: number;
}

const errorOf = (failure: unknown): UiError => (failure instanceof UiErrorException ? failure.error : mapSetupError(failure));

function cardName(card: SetupCard): string {
  return card.label ?? t("setup.card.unnamed");
}

function roleText(card: SetupCard): string {
  if (card.isMain) return t("setup.card.role.main_card");
  return card.role === "test_card" ? t("setup.card.role.test_card") : t("setup.card.role.other");
}

function FolderBadge({ folder }: { folder: SetupFolder }) {
  const [text, tone] = !folder.exists ? [t("setup.folders.missing"), "neutral"] : folder.writable ? [t("setup.folders.ready"), "good"] : [t("setup.folders.readonly"), "danger"];
  return (
    <span className="setup-badge" data-tone={tone}>
      {text}
    </span>
  );
}

function keysWhere(status: SetupStatus): string {
  const used = status.keys.locations.find((k) => k.inUse);
  return used ? t(`setup.keys.where.${used.source}` as StringKey) : "";
}

export function SetupModal({ open, rerun, controller, browse, useStarter, importFile, onFinish, onScan, onChanged, pollMs = 4000 }: SetupModalProps) {
  const loadingSnapshot = useMemo(() => snapshotOf({ stage: "setup", message: t("setup.loading") }), []);
  const [status, setStatus] = useState<SetupStatus | null>(null);
  const [loadError, setLoadError] = useState<UiError | null>(null);
  const [steps, setSteps] = useState<StepId[] | null>(null);
  const [index, setIndex] = useState(0);
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const [actionError, setActionError] = useState<UiError | null>(null);
  const planned = useRef(false);

  const load = useCallback(async () => {
    try {
      const next = await controller.load();
      setStatus(next);
      setLoadError(null);
      if (!planned.current) {
        planned.current = true;
        setSteps(rerun ? ALL_STEPS : ALL_STEPS.filter((id) => id === "ready" || !next.satisfied[id]));
      }
    } catch (failure) {
      setLoadError(errorOf(failure));
    }
  }, [controller, rerun]);

  useEffect(() => {
    if (open) {
      void load();
      return;
    }
    // Closed: the next opening starts again from the first step with a fresh look.
    planned.current = false;
    setSteps(null);
    setStatus(null);
    setIndex(0);
    setNotice(null);
    setActionError(null);
  }, [open, load]);

  const stepId: StepId | null = steps ? steps[Math.min(index, steps.length - 1)] : null;
  useEffect(() => {
    if (!open || pollMs <= 0 || (stepId !== "card" && stepId !== "keys")) return;
    const timer = window.setInterval(() => void load(), pollMs);
    return () => window.clearInterval(timer);
  }, [open, pollMs, stepId, load]);

  if (!open) return null;

  const go = (to: number) => {
    setNotice(null);
    setActionError(null);
    setIndex(to);
  };

  /** Applies one choice at once, then looks again so the screen shows what is now true. */
  const apply = async (work: () => Promise<string | void>) => {
    setBusy(true);
    setActionError(null);
    try {
      const message = await work();
      setNotice(message ?? null);
      await load();
      onChanged?.();
    } catch (failure) {
      setActionError(errorOf(failure));
    } finally {
      setBusy(false);
    }
  };

  const chooseFolder = async (key: SetupFolderKey) => {
    const picked = await browse();
    if (!picked) return;
    await apply(async () => {
      await controller.setFolder(key, picked);
      return t("setup.folders.changed", { path: picked });
    });
  };

  const chooseCard = (card: SetupCard) =>
    apply(async () => {
      await controller.setFolder("card", card.mount);
      return t(card.isMain ? "setup.card.chosen.main" : "setup.card.chosen", { name: cardName(card) });
    });

  const makeKeysFolder = () =>
    apply(async () => {
      const made = await controller.makeKeysFolder();
      return t(made.created ? "setup.keys.made" : "setup.keys.folderExists", { path: made.path });
    });

  const body = (): ReactNode => {
    if (loadError) return <ErrorPanel error={loadError} onRetry={() => void load()} />;
    if (!status || !stepId) {
      return <LiveLoader scene="card" size="sm" snapshot={loadingSnapshot} title={t("loader.title.card")} />;
    }
    switch (stepId) {
      case "card":
        return (
          <>
            <h3>{t("setup.card.title")}</h3>
            <p>{t("setup.card.lead")}</p>
            {status.satisfied.card ? <p className="job-note">{t("setup.alreadySet")}</p> : null}
            {status.cards.length === 0 ? (
              <p className="job-note">{t("setup.card.none")}</p>
            ) : (
              <ul className="setup-list">
                {status.cards.map((card) => (
                  <li key={card.mount} className="setup-row" data-selected={card.selected}>
                    <HardDrive size={20} aria-hidden="true" />
                    <div className="setup-row-main">
                      <strong>{cardName(card)}</strong>
                      <span>{roleText(card)}</span>
                      <small>
                        {card.freeBytes !== null ? t("setup.card.free", { free: formatBytes(card.freeBytes), size: formatBytes(card.sizeBytes) }) : formatBytes(card.sizeBytes)}
                        {card.hasKeys ? ` · ${t("setup.card.hasKeys")}` : ""}
                      </small>
                    </div>
                    <button type="button" className={card.selected ? "btn-secondary" : "btn-primary"} disabled={busy || card.selected} onClick={() => void chooseCard(card)} aria-label={`${card.selected ? t("setup.card.inUse") : t("setup.card.use")}: ${cardName(card)}`}>
                      {card.selected ? t("setup.card.inUse") : t("setup.card.use")}
                    </button>
                  </li>
                ))}
              </ul>
            )}
            <div className="setup-row">
              <FolderOpen size={20} aria-hidden="true" />
              <div className="setup-row-main">
                <strong>{t("setup.card.folder")}</strong>
                <small>{t("setup.card.folder.current", { path: status.folders.card.path })}</small>
              </div>
              <button type="button" className="btn-secondary" disabled={busy} onClick={() => void chooseFolder("card")}>
                {t("setup.folders.browse")}
              </button>
            </div>
          </>
        );
      case "keys": {
        const used = status.keys.locations.find((k) => k.inUse);
        return (
          <>
            <h3>{t("setup.keys.title")}</h3>
            <p>{t("setup.keys.lead")}</p>
            {used ? (
              <div className="setup-found" role="status">
                <KeyRound size={20} aria-hidden="true" />
                <div className="setup-row-main">
                  <strong>{t("setup.keys.found", { where: keysWhere(status) })}</strong>
                  <span>
                    {t("setup.keys.counts", { count: used.masterKeys })} {used.completeForGames ? t("setup.keys.ready") : t("setup.keys.partial")}
                  </span>
                  {used.source === "sd_card" ? <small>{t("setup.keys.inplace")}</small> : null}
                  {used.titleKeys !== null ? <small>{t("setup.keys.titleKeys", { count: used.titleKeys })}</small> : null}
                </div>
              </div>
            ) : (
              <div className="setup-found" data-tone="warn" role="status">
                <KeyRound size={20} aria-hidden="true" />
                <div className="setup-row-main">
                  <strong>{t("setup.keys.none")}</strong>
                  <span>{t("setup.keys.none.how")}</span>
                </div>
              </div>
            )}
            <div className="button-row compact-row">
              <button type="button" className="btn-secondary" disabled={busy} onClick={() => void makeKeysFolder()}>
                {t("setup.keys.make")}
              </button>
            </div>
          </>
        );
      }
      case "folders": {
        const rows: Array<{ key: string; label: string; help: string; folder: SetupFolder; change?: SetupFolderKey }> = [
          { key: "workspace", label: t("setup.folders.workspace"), help: t("setup.folders.workspace.help"), folder: status.folders.workspace },
          { key: "data", label: t("setup.folders.data"), help: t("setup.folders.data.help"), folder: status.folders.data, change: "data" },
          { key: "custom", label: t("setup.folders.custom"), help: t("setup.folders.custom.help"), folder: status.folders.custom, change: "custom" },
          { key: "backups", label: t("setup.folders.backups"), help: t("setup.folders.backups.help"), folder: status.folders.backups },
        ];
        return (
          <>
            <h3>{t("setup.folders.title")}</h3>
            <p>{t("setup.folders.lead")}</p>
            <ul className="setup-list">
              {rows.map((row) => (
                <li key={row.key} className="setup-row">
                  <FolderOpen size={20} aria-hidden="true" />
                  <div className="setup-row-main">
                    <strong>{row.label}</strong>
                    <small>{row.help}</small>
                    <code className="setup-path">{row.folder.path}</code>
                  </div>
                  <FolderBadge folder={row.folder} />
                  {row.change ? (
                    <button type="button" className="btn-secondary" disabled={busy} onClick={() => void chooseFolder(row.change as SetupFolderKey)} aria-label={`${t("setup.folders.browse")} ${row.label}`}>
                      {t("setup.folders.browse")}
                    </button>
                  ) : null}
                </li>
              ))}
            </ul>
          </>
        );
      }
      case "sources":
        return (
          <>
            <h3>{t("setup.sources.title")}</h3>
            <p>{t("setup.sources.lead")}</p>
            {status.sources.count > 0 ? <p className="job-note">{t("setup.sources.have", { count: status.sources.count })}</p> : null}
            <StarterChoices
              starterCount={status.sources.starterCount}
              useStarter={useStarter}
              importFile={importFile}
              startFresh={() => go(index + 1)}
              onAdded={() => {
                void load();
                onChanged?.();
              }}
            />
          </>
        );
      case "ready": {
        const used = status.keys.locations.find((k) => k.inUse);
        const chosen = status.cards.find((c) => c.selected);
        const lines: Array<[StringKey, string]> = [
          ["setup.ready.card", status.satisfied.card ? (chosen ? cardName(chosen) : status.folders.card.path) : t("setup.ready.notSet")],
          ["setup.ready.keys", used ? t("setup.ready.keys.found", { where: keysWhere(status) }) : t("setup.ready.notSet")],
          ["setup.ready.folders", status.satisfied.folders ? t("setup.ready.folders.ok") : t("setup.ready.folders.notReady")],
          ["setup.ready.sources", status.sources.count > 0 ? t("setup.ready.sources.count", { count: status.sources.count }) : t("setup.ready.notSet")],
        ];
        return (
          <>
            <h3>
              <CheckCircle2 size={20} aria-hidden="true" /> {t("setup.ready.title")}
            </h3>
            {steps && steps.length === 1 ? <p className="job-note">{t("setup.allDone")}</p> : null}
            <p>{t("setup.ready.lead")}</p>
            <ul className="setup-summary">
              {lines.map(([key, value]) => (
                <li key={key}>{t(key, { value })}</li>
              ))}
            </ul>
            <p>{t("setup.ready.next")}</p>
            <small>{t("setup.ready.again")}</small>
          </>
        );
      }
    }
  };

  const last = steps ? index >= steps.length - 1 : false;
  const keysFound = status?.keys.locations.some((k) => k.inUse) ?? false;

  return (
    <Modal label={t("modal.setup")} onClose={onFinish} className="setup-modal">
      <div className="panel-header">
        <div>
          <h2>{t("setup.title")}</h2>
          {steps ? <small>{t("setup.step", { current: Math.min(index, steps.length - 1) + 1, total: steps.length })}</small> : null}
        </div>
        <button type="button" className="btn-ghost" onClick={onFinish}>
          {t("setup.close")}
        </button>
      </div>
      {steps ? (
        <ol className="setup-dots" aria-label={t("setup.title")}>
          {steps.map((id, position) => (
            <li key={id} className={position === index ? "active" : position < index ? "past" : ""} aria-current={position === index ? "step" : undefined}>
              {t(`setup.step.${id}` as StringKey)}
            </li>
          ))}
        </ol>
      ) : null}
      <div className="setup-step">
        {body()}
        {notice ? (
          <p className="setup-notice" role="status">
            {notice}
          </p>
        ) : null}
        {actionError ? <ErrorPanel error={actionError} onRetry={() => setActionError(null)} /> : null}
      </div>
      <div className="button-row compact-row end-row">
        <button type="button" className="btn-secondary" disabled={index === 0} onClick={() => go(Math.max(index - 1, 0))}>
          {t("setup.back")}
        </button>
        {last ? (
          <>
            <button type="button" className="btn-secondary" onClick={onFinish}>
              {t("setup.done")}
            </button>
            <button type="button" className="btn-primary" onClick={onScan}>
              {t("setup.ready.scan")}
            </button>
          </>
        ) : (
          <>
            <button type="button" className="btn-ghost" onClick={() => go(index + 1)}>
              {t("setup.skip")}
            </button>
            {stepId === "keys" && !keysFound ? (
              <button type="button" className="btn-primary" disabled={busy} onClick={() => void load()}>
                {t("setup.checkAgain")}
              </button>
            ) : (
              <button type="button" className="btn-primary" disabled={!steps || !status} onClick={() => go(index + 1)}>
                {stepId === "keys" ? t("setup.keys.use") : t("setup.next")}
              </button>
            )}
          </>
        )}
      </div>
    </Modal>
  );
}
