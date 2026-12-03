// ./src/views/StoragePanel.tsx
/**
 * Storage (Settings, Folders and storage): what the app keeps on this computer, one ruled row each with its size and a safe "Free up". Freeing asks the
 * engine for a plan first (every path with its size and why, and what stays), shows it on the row, and removes exactly that when confirmed. The newest
 * saved copy of every card is always kept; the backups are shown with their sizes and an "Open folder", never freed. The retention settings (the
 * automatic run once a day, how long downloads stay, how many saved copies stay per card) sit under the list. The engine refuses anything outside
 * its own folders; this screen only asks and shows.
 */
import { useCallback, useEffect, useRef, useState } from "react";
import { FolderOpen } from "lucide-react";
import { t } from "../i18n";
import type { StringKey } from "../i18n";
import { formatBytes } from "../api/format";
import { toUiError, useGamesApi } from "../api/gamesApi";
import type { UiError } from "../api/types";
import type { FreeableId, StorageItem, StorageOutcome, StoragePlan, StorageSettings, StorageStatus } from "../api/storageTypes";
import { Button, Disclosure, ErrorPanel, SettingRow } from "../components/kit";

/** The saved-copy items ask how many of the newest copies of every card stay. */
const KEEP_CHOICES = [1, 2, 3, 5, 10, 20];
const DAY_CHOICES = [7, 14, 30, 60, 90];

const NAME = (id: string) => `storage.item.${id}.name` as StringKey;
const WHAT = (id: string) => `storage.item.${id}.what` as StringKey;

const isSaved = (id: string) => id === "undo_files" || id === "saved_runs";

/** What the engine's path is called to a person: the last part of it. */
const leaf = (path: string) => path.split(/[\\/]/).filter(Boolean).pop() ?? path;

interface Review {
  item: StorageItem;
  plan: StoragePlan;
  keep: number;
}

function ReviewBox({ review, busy, onKeep, onConfirm, onCancel }: { review: Review; busy: boolean; onKeep: (keep: number) => void; onConfirm: () => void; onCancel: () => void }) {
  const { item, plan, keep } = review;
  const saved = isSaved(item.id);
  return (
    <div className="storage-review" role="group" aria-label={t("storage.review.title", { name: t(NAME(item.id)) })}>
      {saved ? (
        <label className="storage-keep">
          {t("storage.review.keep")}
          <select value={keep} disabled={busy} onChange={(e) => onKeep(Number(e.target.value))}>
            {[...new Set([...KEEP_CHOICES, keep])]
              .sort((a, b) => a - b)
              .map((n) => (
                <option key={n} value={n}>
                  {n}
                </option>
              ))}
          </select>
        </label>
      ) : null}
      {plan.nothingToDo ? (
        <p className="storage-nothing">{t("storage.review.nothing")}</p>
      ) : (
        <p className="storage-summary">{t(plan.remove.length === 1 ? "storage.review.summary_one" : "storage.review.summary", { count: plan.remove.length, size: formatBytes(plan.bytes) })}</p>
      )}
      {saved ? <p className="storage-always">{t("storage.review.newest")}</p> : null}
      {plan.remove.length > 0 || plan.kept.length > 0 ? (
        <Disclosure label={t("storage.review.list")}>
          <ul className="storage-paths">
            {plan.remove.map((r) => (
              <li key={r.path} title={r.path}>
                <span className="storage-path">{leaf(r.path)}</span>
                <span className="num">{formatBytes(r.bytes)}</span>
                <span className="storage-why">{t("storage.review.goes")}</span>
              </li>
            ))}
            {plan.kept.map((k) => (
              <li key={k.path} title={k.path} data-kept="true">
                <span className="storage-path">{leaf(k.path)}</span>
                <span />
                <span className="storage-why">{k.why}</span>
              </li>
            ))}
          </ul>
        </Disclosure>
      ) : null}
      <div className="storage-review-actions">
        <Button variant="primary" disabled={busy || plan.nothingToDo} busy={busy} onClick={onConfirm}>
          {t("storage.review.confirm", { size: formatBytes(plan.bytes) })}
        </Button>
        <Button onClick={onCancel} disabled={busy}>
          {t("common.cancel")}
        </Button>
      </div>
    </div>
  );
}

function ItemRow({ item, open, reviewing, onFree, onOpenFolder }: { item: StorageItem; open: boolean; reviewing: boolean; onFree: () => void; onOpenFolder: () => void }) {
  return (
    <div className="storage-row" data-item={item.id}>
      <div className="storage-main">
        <p className="storage-name">{t(NAME(item.id))}</p>
        <p className="storage-what">{t(WHAT(item.id))}</p>
        {item.id === "backups" && item.biggest.length > 0 ? (
          <ul className="storage-biggest">
            {item.biggest.slice(0, 3).map((b) => (
              <li key={b.name}>
                <span className="storage-path">{b.name}</span>
                <span className="num">{formatBytes(b.bytes)}</span>
              </li>
            ))}
          </ul>
        ) : null}
      </div>
      <p className="storage-size num">{formatBytes(item.bytes)}</p>
      <div className="storage-actions">
        <button type="button" className="btn-ghost icon-only" title={t("storage.open")} aria-label={t("storage.open.named", { name: t(NAME(item.id)) })} onClick={onOpenFolder} disabled={!open}>
          <FolderOpen size={16} aria-hidden="true" />
        </button>
        {item.freeable ? (
          <Button size="sm" aria-label={t("storage.free.named", { name: t(NAME(item.id)) })} disabled={item.wouldFree === 0 || reviewing} onClick={onFree}>
            {t("storage.free")}
          </Button>
        ) : (
          <span className="storage-never">{t("storage.never")}</span>
        )}
      </div>
    </div>
  );
}

export function StoragePanel({ openPathInManager }: { openPathInManager: (path: string) => void }) {
  const api = useGamesApi();
  const [status, setStatus] = useState<StorageStatus | null>(null);
  const [error, setError] = useState<UiError | null>(null);
  const [review, setReview] = useState<Review | null>(null);
  const [busy, setBusy] = useState(false);
  const [done, setDone] = useState<{ id: FreeableId; outcome: StorageOutcome } | null>(null);
  const live = useRef(true);
  useEffect(() => {
    live.current = true;
    return () => {
      live.current = false;
    };
  }, []);

  const load = useCallback(() => {
    api.storageStatus().then(
      (found) => live.current && setStatus(found),
      (raw) => live.current && setError(toUiError(raw)),
    );
  }, [api]);
  useEffect(load, [load]);

  const plan = async (item: StorageItem, keep: number) => {
    setBusy(true);
    setError(null);
    setDone(null);
    try {
      const request = { item: item.id as FreeableId, ...(isSaved(item.id) ? { keep } : {}) };
      const found = await api.storagePlan(request);
      if (live.current) setReview({ item, plan: found, keep });
    } catch (raw) {
      if (live.current) setError(toUiError(raw));
    } finally {
      if (live.current) setBusy(false);
    }
  };

  const confirm = async () => {
    if (!review) return;
    setBusy(true);
    setError(null);
    try {
      const request = { item: review.item.id as FreeableId, ...(isSaved(review.item.id) ? { keep: review.keep } : {}) };
      const outcome = await api.storageFree(request, review.plan.planHash);
      if (!live.current) return;
      setDone({ id: request.item, outcome });
      setReview(null);
      load();
    } catch (raw) {
      if (live.current) setError(toUiError(raw));
    } finally {
      if (live.current) setBusy(false);
    }
  };

  const change = async (partial: Partial<Pick<StorageSettings, "autoFree" | "downloadsDays" | "keepPerCard">>) => {
    try {
      const next = await api.storageSettings(partial);
      if (live.current) setStatus((current) => (current ? { ...current, settings: next } : current));
      load();
    } catch (raw) {
      if (live.current) setError(toUiError(raw));
    }
  };

  if (!status) return error ? <ErrorPanel error={error} onRetry={load} /> : null;
  const { settings } = status;
  const freeable = status.items.reduce((n, i) => n + i.wouldFree, 0);
  return (
    <div className="storage-panel">
      <div className="storage-head">
        <h3 id="storage-title">{t("storage.title")}</h3>
        <p className="storage-total num">{t("storage.total", { size: formatBytes(status.totalBytes) })}</p>
      </div>
      {error ? <ErrorPanel error={error} onRetry={load} /> : null}
      <ul className="storage-list" aria-labelledby="storage-title">
        {status.items.map((item) => (
          <li key={item.id} className="storage-item">
            <ItemRow item={item} open={item.folder !== ""} reviewing={review?.item.id === item.id} onFree={() => void plan(item, settings.keepPerCard)} onOpenFolder={() => openPathInManager(item.folder)} />
            {review?.item.id === item.id ? <ReviewBox review={review} busy={busy} onKeep={(keep) => void plan(item, keep)} onConfirm={() => void confirm()} onCancel={() => setReview(null)} /> : null}
            {done?.id === item.id ? (
              <p className="storage-done" role="status">
                {done.outcome.failed.length > 0 ? t("storage.done.some", { size: formatBytes(done.outcome.freedBytes), count: done.outcome.failed.length }) : t("storage.done", { size: formatBytes(done.outcome.freedBytes) })}
              </p>
            ) : null}
          </li>
        ))}
      </ul>
      <p className="storage-foot">{freeable > 0 ? t("storage.foot.free", { size: formatBytes(freeable) }) : t("storage.foot.none")}</p>
      <div className="storage-settings">
        <SettingRow label={t("storage.auto")} hint={t("storage.auto.hint")}>
          <input type="checkbox" aria-label={t("storage.auto")} checked={settings.autoFree} onChange={(e) => void change({ autoFree: e.target.checked })} />
        </SettingRow>
        <SettingRow label={t("storage.days")}>
          <select aria-label={t("storage.days")} value={settings.downloadsDays} onChange={(e) => void change({ downloadsDays: Number(e.target.value) })}>
            {[...new Set([...DAY_CHOICES, settings.downloadsDays])]
              .sort((a, b) => a - b)
              .map((n) => (
                <option key={n} value={n}>
                  {t("storage.days.n", { count: n })}
                </option>
              ))}
          </select>
        </SettingRow>
        <SettingRow label={t("storage.keep")}>
          <select aria-label={t("storage.keep")} value={settings.keepPerCard} onChange={(e) => void change({ keepPerCard: Number(e.target.value) })}>
            {[...new Set([...KEEP_CHOICES, settings.keepPerCard])]
              .sort((a, b) => a - b)
              .map((n) => (
                <option key={n} value={n}>
                  {n}
                </option>
              ))}
          </select>
        </SettingRow>
      </div>
    </div>
  );
}
