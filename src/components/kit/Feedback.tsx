// ./src/components/kit/Feedback.tsx
/** Toasts, the three-part ErrorPanel (what happened / what is still safe / what to do) and the UndoBar. */
import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from "react";
import type { ReactNode } from "react";
import { CheckCircle2, Undo2, X } from "lucide-react";
import { hasString, t } from "../../i18n";
import type { StringKey } from "../../i18n";
import type { UiError } from "../../api/types";
import { Disclosure } from "./PlanReview";

export interface ToastInput {
  text: string;
  tone?: "good" | "danger" | "neutral";
  actionLabel?: string;
  onAction?: () => void;
  /** Milliseconds before it goes away; 0 keeps it until dismissed. */
  ttl?: number;
}

interface ToastItem extends ToastInput {
  id: number;
}

const ToastContext = createContext<{ push: (toast: ToastInput) => void } | null>(null);

export function ToastProvider({ children }: { children: ReactNode }) {
  const [items, setItems] = useState<ToastItem[]>([]);
  const counter = useRef(0);
  const dismiss = useCallback((id: number) => setItems((list) => list.filter((i) => i.id !== id)), []);
  const push = useCallback(
    (toast: ToastInput) => {
      counter.current += 1;
      const id = counter.current;
      setItems((list) => [...list.slice(-3), { ...toast, id }]);
      const ttl = toast.ttl ?? 6000;
      if (ttl > 0) window.setTimeout(() => dismiss(id), ttl);
    },
    [dismiss],
  );
  const value = useMemo(() => ({ push }), [push]);
  return (
    <ToastContext.Provider value={value}>
      {children}
      <div className="toast-region" role="status" aria-live="polite" aria-label={t("a11y.toast")}>
        {items.map((item) => (
          <div className="toast" data-tone={item.tone ?? "neutral"} key={item.id}>
            {item.tone === "good" ? <CheckCircle2 size={18} aria-hidden="true" /> : null}
            <span className="toast-text">{item.text}</span>
            {item.actionLabel ? (
              <button type="button" className="btn-ghost" onClick={() => { item.onAction?.(); dismiss(item.id); }}>
                {item.actionLabel}
              </button>
            ) : null}
            <button type="button" className="btn-ghost" aria-label={t("undo.bar.dismiss")} onClick={() => dismiss(item.id)}>
              <X size={16} aria-hidden="true" />
            </button>
          </div>
        ))}
      </div>
    </ToastContext.Provider>
  );
}

export function useToast() {
  const ctx = useContext(ToastContext);
  if (!ctx) throw new Error("ToastProvider is missing");
  return ctx;
}

/** The friendly three-part message for any error kind. Technical text only appears under Details. */
export function ErrorPanel({ error, onRetry, onAction }: { error: UiError; onRetry?: () => void; onAction?: (kind: UiError["kind"]) => void }) {
  const base = `error.${error.kind}`;
  const what = t(`${base}.what` as StringKey, error.subject ? { subject: error.subject } : undefined);
  const safe = t(`${base}.safe` as StringKey);
  const next = t(`${base}.next` as StringKey);
  const actionKey = `${base}.action`;
  const calm = error.kind === "cancelled" || error.kind === "busy" || error.kind === "protected";
  return (
    <section className="error-panel" data-tone={calm ? "calm" : "problem"} role="alert" aria-labelledby={`${base}-what`}>
      <div className="error-block" data-part="what">
        <h3>{t("error.what")}</h3>
        <p id={`${base}-what`}>{what}</p>
      </div>
      <div className="error-block" data-part="safe">
        <h3>{t("error.safe")}</h3>
        <p>{safe}</p>
      </div>
      <div className="error-block" data-part="next">
        <h3>{t("error.next")}</h3>
        <p>{next}</p>
      </div>
      <div className="error-actions">
        {hasString(actionKey) && onAction ? (
          <button type="button" className="btn-primary" onClick={() => onAction(error.kind)}>
            {t(actionKey)}
          </button>
        ) : null}
        {onRetry ? (
          <button type="button" className={hasString(actionKey) && onAction ? "btn-secondary" : "btn-primary"} onClick={onRetry}>
            {t("common.tryAgain")}
          </button>
        ) : null}
      </div>
      {error.kind === "helper_missing" && error.hint ? (
        <p className="job-note">
          {t("error.helper_missing.command")} <code>{error.hint}</code>
        </p>
      ) : null}
      {error.detail || error.hint ? (
        <Disclosure label={t("error.details")}>
          <pre className="details-box">{[error.detail, error.hint].filter(Boolean).join("\n")}</pre>
        </Disclosure>
      ) : null}
    </section>
  );
}

export function UndoBar({ message, onUndo, onDismiss }: { message: string; onUndo: () => void; onDismiss: () => void }) {
  return (
    <div className="undo-bar" role="status">
      <CheckCircle2 size={18} aria-hidden="true" />
      <span className="undo-bar-text">{message}</span>
      <button type="button" className="btn-secondary" onClick={onUndo}>
        <Undo2 size={16} aria-hidden="true" /> {t("undo.bar.action")}
      </button>
      <button type="button" className="btn-ghost" onClick={onDismiss} aria-label={t("undo.bar.dismiss")}>
        <X size={16} aria-hidden="true" />
      </button>
    </div>
  );
}

/** Dismisses itself after `ms` once mounted; used by short confirmations. */
export function useAutoDismiss(active: boolean, ms: number, onDismiss: () => void) {
  useEffect(() => {
    if (!active) return;
    const id = window.setTimeout(onDismiss, ms);
    return () => window.clearTimeout(id);
  }, [active, ms, onDismiss]);
}
