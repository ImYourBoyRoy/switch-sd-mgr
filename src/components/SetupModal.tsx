// ./src/components/SetupModal.tsx
/**
 * The live first-run setup, in ONE window: a checklist of the four things the app needs (card, keys, folders, sources). Each line has a check and
 * one short sentence about where it stands ("SWITCHTEST", "found on your card", "49 sources"); a line that is done stays shut, the first line that still
 * needs the person opens by itself with its controls, and any line can be opened with Change. Every choice is applied the moment it is made, and
 * there is no second screen to read a summary on. The one filled button is always the next thing: Use the picked card, then Look at my card.
 * The card is asked as radio rows with the card in use (or the only card) already picked; a folder on this computer is the quiet alternative.
 * Console keys are found by the engine and shown as counts only: no key is ever displayed, copied or sent anywhere.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { ReactNode } from "react";
import { CheckCircle2, Circle, FolderOpen, HardDrive, KeyRound, X } from "lucide-react";
import { t } from "../i18n";
import type { StringKey } from "../i18n";
import { mapSetupError } from "../api/errors";
import { formatBytes } from "../api/format";
import { UiErrorException } from "../api/gamesApi";
import type { SetupCard, SetupController, SetupFolder, SetupFolderKey, SetupStatus } from "../api/setupApi";
import type { UiError } from "../api/types";
import { ErrorPanel, LiveLoader, Modal, snapshotOf } from "./kit";
import { StarterChoices } from "./StarterChoices";

type ItemId = "card" | "keys" | "folders" | "sources";
const ITEMS: ItemId[] = ["card", "keys", "folders", "sources"];
/** What the person decided for a line: left to the status (a line that is done is shut, one that is not is open), or forced open or shut. */
type View = "auto" | "open" | "closed";

interface SetupModalProps {
  open: boolean;
  /** Run again from Settings: the same window (every line is there, done ones shut); kept so the caller says why it opened it. */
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
  /** How often to look for a plugged-in card or a keys file while one of those lines is open (0 turns it off). */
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

/** The one sentence a line shows while it is shut: where it stands, in the person's words. */
function valueOf(id: ItemId, status: SetupStatus): string {
  switch (id) {
    case "card": {
      const chosen = status.cards.find((c) => c.selected);
      if (chosen) return chosen.freeBytes !== null ? `${cardName(chosen)} · ${t("setup.card.free", { free: formatBytes(chosen.freeBytes), size: formatBytes(chosen.sizeBytes) })}` : cardName(chosen);
      return status.satisfied.card ? status.folders.card.path : t("setup.value.card.none");
    }
    case "keys": {
      const used = status.keys.locations.find((k) => k.inUse);
      return used ? `${t("setup.value.keys.found", { where: keysWhere(status) })} · ${t("setup.keys.counts", { count: used.masterKeys })}` : t("setup.value.keys.none");
    }
    case "folders":
      return status.satisfied.folders ? t("setup.value.folders.ok") : t("setup.ready.folders.notReady");
    case "sources":
      return status.sources.count > 0 ? t("setup.ready.sources.count", { count: status.sources.count }) : t("setup.value.sources.none");
  }
}

export function SetupModal({ open, controller, browse, useStarter, importFile, onFinish, onScan, onChanged, pollMs = 4000 }: SetupModalProps) {
  const loadingSnapshot = useMemo(() => snapshotOf({ stage: "setup", message: t("setup.loading") }), []);
  const [status, setStatus] = useState<SetupStatus | null>(null);
  const [loadError, setLoadError] = useState<UiError | null>(null);
  const [views, setViews] = useState<Record<ItemId, View>>({ card: "auto", keys: "auto", folders: "auto", sources: "auto" });
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const [actionError, setActionError] = useState<UiError | null>(null);
  // The card the person has picked (a mount path); the card in use, or the only card, is picked already.
  const [pick, setPick] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      setStatus(await controller.load());
      setLoadError(null);
    } catch (failure) {
      setLoadError(errorOf(failure));
    }
  }, [controller]);

  const opened = useRef(false);
  useEffect(() => {
    if (open) {
      opened.current = true;
      void load();
      return;
    }
    // Closed: the next opening starts again with a fresh look.
    if (!opened.current) return;
    opened.current = false;
    setStatus(null);
    setViews({ card: "auto", keys: "auto", folders: "auto", sources: "auto" });
    setNotice(null);
    setActionError(null);
    setPick(null);
  }, [open, load]);

  const waiting = status !== null && (!status.satisfied.card || !status.satisfied.keys);
  useEffect(() => {
    if (!open || pollMs <= 0 || !waiting) return;
    const timer = window.setInterval(() => void load(), pollMs);
    return () => window.clearInterval(timer);
  }, [open, pollMs, waiting, load]);

  if (!open) return null;

  // Only the first line that still needs the person opens by itself, so the window stays short; the rest say where they stand and offer "Set up".
  const firstTodo = status ? ITEMS.find((id) => !status.satisfied[id]) : undefined;
  const isOpen = (id: ItemId): boolean => views[id] === "open" || (views[id] === "auto" && id === firstTodo);
  const toggle = (id: ItemId) => {
    setNotice(null);
    setActionError(null);
    setViews((current) => ({ ...current, [id]: isOpen(id) ? "closed" : "open" }));
  };
  const setView = (id: ItemId, view: View) => setViews((current) => ({ ...current, [id]: view }));

  /** Applies one choice at once, then looks again so the screen shows what is now true. */
  const apply = async (work: () => Promise<string | void>): Promise<boolean> => {
    setBusy(true);
    setActionError(null);
    try {
      const message = await work();
      setNotice(message ?? null);
      await load();
      onChanged?.();
      return true;
    } catch (failure) {
      setActionError(errorOf(failure));
      return false;
    } finally {
      setBusy(false);
    }
  };

  /** Asks for a folder and applies it; true when one was chosen and saved. */
  const chooseFolder = async (key: SetupFolderKey): Promise<boolean> => {
    const picked = await browse();
    if (!picked) return false;
    return apply(async () => {
      await controller.setFolder(key, picked);
      return t("setup.folders.changed", { path: picked });
    });
  };

  const chooseCard = async (card: SetupCard): Promise<boolean> => {
    const ok = await apply(async () => {
      await controller.setFolder("card", card.mount);
      return t(card.isMain ? "setup.card.chosen.main" : "setup.card.chosen", { name: cardName(card) });
    });
    // The line shuts itself once the card is in use (back to the status); a card picked from Change goes back to the status too.
    if (ok) setView("card", "auto");
    return ok;
  };

  const makeKeysFolder = () =>
    apply(async () => {
      const made = await controller.makeKeysFolder();
      return t(made.created ? "setup.keys.made" : "setup.keys.folderExists", { path: made.path });
    });

  const cardPick = pick ?? status?.cards.find((c) => c.selected)?.mount ?? (status?.cards.length === 1 ? status.cards[0].mount : null);
  const cardTarget = status?.cards.find((c) => c.mount === cardPick) ?? null;

  const bodyOf = (id: ItemId, current: SetupStatus): ReactNode => {
    switch (id) {
      case "card":
        return current.cards.length === 0 ? (
          <>
            <p className="job-note">{t("setup.card.none")}</p>
            <p className="setup-folder-now">{t("setup.card.folder.current", { path: current.folders.card.path })}</p>
          </>
        ) : (
          <>
            <p>{t("setup.card.lead")}</p>
            <fieldset className="setup-cards" disabled={busy}>
              <legend className="sr-only">{t("setup.card.title")}</legend>
              {current.cards.map((card) => (
                <label key={card.mount} className="setup-row setup-card" data-selected={card.mount === cardTarget?.mount}>
                  <input type="radio" name="setup-card" checked={card.mount === cardTarget?.mount} onChange={() => setPick(card.mount)} />
                  <HardDrive size={20} aria-hidden="true" />
                  <span className="setup-row-main">
                    <strong>{cardName(card)}</strong>
                    <span>{roleText(card)}</span>
                    <small>
                      {card.freeBytes !== null ? t("setup.card.free", { free: formatBytes(card.freeBytes), size: formatBytes(card.sizeBytes) }) : formatBytes(card.sizeBytes)}
                      {card.hasKeys ? ` · ${t("setup.card.hasKeys")}` : ""}
                    </small>
                  </span>
                  {card.selected ? (
                    <span className="setup-badge" data-tone="good">
                      {t("setup.card.inUse")}
                    </span>
                  ) : null}
                </label>
              ))}
            </fieldset>
            <div>
              <button type="button" className="btn-ghost setup-link" disabled={busy} onClick={() => void chooseFolder("card").then((ok) => ok && setView("card", "auto"))}>
                <FolderOpen size={16} aria-hidden="true" /> {t("setup.card.folder.use")}
              </button>
            </div>
          </>
        );
      case "keys": {
        const used = current.keys.locations.find((k) => k.inUse);
        return (
          <>
            <p>{t("setup.keys.lead")}</p>
            {used ? (
              <div className="setup-found" role="status">
                <KeyRound size={20} aria-hidden="true" />
                <div className="setup-row-main">
                  <strong>{t("setup.keys.found", { where: keysWhere(current) })}</strong>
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
              {used ? null : (
                <button type="button" className="btn-secondary" disabled={busy} onClick={() => void load()}>
                  {t("setup.checkAgain")}
                </button>
              )}
              <button type="button" className="btn-secondary" disabled={busy} onClick={() => void makeKeysFolder()}>
                {t("setup.keys.make")}
              </button>
            </div>
          </>
        );
      }
      case "folders": {
        const rows: Array<{ key: string; label: string; help: string; folder: SetupFolder; change?: SetupFolderKey }> = [
          { key: "workspace", label: t("setup.folders.workspace"), help: t("setup.folders.workspace.help"), folder: current.folders.workspace },
          { key: "data", label: t("setup.folders.data"), help: t("setup.folders.data.help"), folder: current.folders.data, change: "data" },
          { key: "custom", label: t("setup.folders.custom"), help: t("setup.folders.custom.help"), folder: current.folders.custom, change: "custom" },
          { key: "backups", label: t("setup.folders.backups"), help: t("setup.folders.backups.help"), folder: current.folders.backups },
        ];
        return (
          <>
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
            <p>{t("setup.sources.lead")}</p>
            {current.sources.count > 0 ? <p className="job-note">{t("setup.sources.have", { count: current.sources.count })}</p> : null}
            <StarterChoices
              starterCount={current.sources.starterCount}
              useStarter={useStarter}
              importFile={importFile}
              startFresh={() => setView("sources", "closed")}
              onAdded={() => {
                // Keep the line open so the result ("Added 48 sources.") stays on the screen.
                setView("sources", "open");
                void load();
                onChanged?.();
              }}
            />
          </>
        );
    }
  };

  const allSet = status !== null && ITEMS.every((id) => status.satisfied[id]);
  const cardSet = status?.satisfied.card === true;
  const needsApply = cardTarget !== null && !cardTarget.selected;
  const noCards = status !== null && status.cards.length === 0;

  /** The one filled button is always the next thing: use the picked card (or a folder when there is no card), then look at the card. */
  const primary = (): { label: string; disabled: boolean; run: () => void } => {
    if (!status) return { label: t("setup.ready.scan"), disabled: true, run: () => undefined };
    if (!cardSet && noCards) return { label: t("setup.card.folder.use"), disabled: busy, run: () => void chooseFolder("card") };
    if (needsApply) return { label: t("setup.card.useNamed", { name: cardName(cardTarget as SetupCard) }), disabled: busy, run: () => void chooseCard(cardTarget as SetupCard) };
    if (!cardSet) return { label: t("setup.card.pickOne"), disabled: true, run: () => undefined };
    return { label: t("setup.ready.scan"), disabled: busy, run: onScan };
  };
  const next = primary();

  const body = (): ReactNode => {
    if (loadError) return <ErrorPanel error={loadError} onRetry={() => void load()} />;
    if (!status) return <LiveLoader scene="card" size="sm" snapshot={loadingSnapshot} title={t("loader.title.card")} />;
    return (
      <ul className="setup-checks">
        {ITEMS.map((id) => {
          const done = status.satisfied[id];
          const shown = isOpen(id);
          const title = t(`setup.step.${id}` as StringKey);
          return (
            <li key={id} className="setup-check" data-state={done ? "done" : "todo"} data-open={shown ? "true" : "false"}>
              <div className="setup-check-head">
                <span className="setup-check-mark" aria-hidden="true">
                  {done ? <CheckCircle2 size={22} /> : <Circle size={22} />}
                </span>
                <span className="setup-check-text">
                  <strong>{title}</strong>
                  <span className="setup-check-value">{valueOf(id, status)}</span>
                </span>
                <button type="button" className="btn-ghost setup-check-toggle" aria-expanded={shown} aria-controls={`setup-body-${id}`} aria-label={`${shown ? t("setup.hide") : done ? t("setup.change") : t("setup.set")}: ${title}`} onClick={() => toggle(id)}>
                  {shown ? t("setup.hide") : done ? t("setup.change") : t("setup.set")}
                </button>
              </div>
              {shown ? (
                <div className="setup-check-body" id={`setup-body-${id}`}>
                  {bodyOf(id, status)}
                </div>
              ) : null}
            </li>
          );
        })}
      </ul>
    );
  };

  return (
    <Modal label={t("modal.setup")} onClose={onFinish} className="setup-modal">
      <header className="setup-head">
        <div>
          <h2>{t("setup.title")}</h2>
          <p>{allSet ? t("setup.subtitle.done") : t("setup.subtitle")}</p>
        </div>
        <button type="button" className="btn-ghost icon-only" onClick={onFinish} aria-label={t("setup.close")} title={t("setup.close")}>
          <X size={18} aria-hidden="true" />
        </button>
      </header>
      <div className="setup-step">
        {body()}
        {notice ? (
          <p className="setup-notice" role="status">
            {notice}
          </p>
        ) : null}
        {actionError ? <ErrorPanel error={actionError} onRetry={() => setActionError(null)} /> : null}
      </div>
      <div className="setup-footer">
        <div className="bar-group bar-secondary">
          <button type="button" className={cardSet ? "btn-secondary" : "btn-ghost"} onClick={onFinish}>
            {cardSet ? t("setup.done") : t("setup.skip")}
          </button>
        </div>
        <div className="bar-group bar-primary">
          <button type="button" className="btn-primary" disabled={next.disabled} onClick={next.run}>
            {next.label}
          </button>
        </div>
      </div>
    </Modal>
  );
}
