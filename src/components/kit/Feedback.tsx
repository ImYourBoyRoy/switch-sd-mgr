// ./src/components/kit/Feedback.tsx
/** Toasts, the three-part ErrorPanel (what happened / what is still safe / what to do) and the UndoBar. */
import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from "react";
import type { ReactNode } from "react";
import { ArrowRight, CheckCircle2, CircleAlert, OctagonAlert, ShieldCheck, Undo2, X } from "lucide-react";
import type { LucideIcon } from "lucide-react";
import { hasString, t } from "../../i18n";
import { motionAllowed } from "../../lib/motion";
import type { StringKey } from "../../i18n";
import type { UiError } from "../../api/types";
import { Button } from "./Button";
import { Disclosure } from "./PlanReview";

export interface ToastInput {
  text: string;
  tone?: "good" | "danger" | "neutral";
  actionLabel?: string;
  onAction?: () => void;
  /** Milliseconds before it goes away; 0 keeps it until dismissed. Left out: about 6 seconds, longer for a long text, and an error stays until dismissed. */
  ttl?: number;
}

interface ToastItem extends ToastInput {
  id: number;
  /** It is on its way out (a short fade); only ever set where motion is allowed. */
  leaving?: boolean;
}

/** How long a toast takes to fade away before it is removed (matches the fade in motion-overlays.css). */
const TOAST_LEAVE_MS = 160;

const ToastContext = createContext<{ push: (toast: ToastInput) => void } | null>(null);

/** How long a toast stays: reading time grows with the text (never under 6 seconds), and an error stays until it is dismissed. */
export function toastTtl(toast: ToastInput): number {
  if (toast.ttl !== undefined) return toast.ttl;
  if (toast.tone === "danger") return 0;
  return Math.max(6000, toast.text.length * 80);
}

/** One toast. The clock stops while the pointer is over it or focus is inside it, and picks up where it stopped. */
function ToastCard({ item, onDismiss }: { item: ToastItem; onDismiss: (id: number) => void }) {
  const ttl = toastTtl(item);
  const [paused, setPaused] = useState(false);
  const left = useRef(ttl);
  useEffect(() => {
    if (ttl <= 0 || paused) return;
    const startedAt = Date.now();
    const id = window.setTimeout(() => onDismiss(item.id), left.current);
    return () => {
      window.clearTimeout(id);
      left.current = Math.max(1000, left.current - (Date.now() - startedAt));
    };
  }, [ttl, paused, item.id, onDismiss]);
  return (
    // The pointer and focus handlers only stop a clock; they trigger no action, so the box needs no role of its own.
    // eslint-disable-next-line jsx-a11y/no-static-element-interactions
    <div
      className="toast"
      data-tone={item.tone ?? "neutral"}
      data-timed={ttl > 0 ? "true" : undefined}
      data-paused={paused ? "true" : undefined}
      data-leaving={item.leaving ? "true" : undefined}
      style={ttl > 0 ? ({ "--toast-ttl": `${ttl}ms` } as React.CSSProperties) : undefined}
      onMouseEnter={() => setPaused(true)}
      onMouseLeave={() => setPaused(false)}
      onFocus={() => setPaused(true)}
      onBlur={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget as Node | null)) setPaused(false);
      }}
    >
      {item.tone === "good" ? <CheckCircle2 size={18} aria-hidden="true" /> : null}
      <span className="toast-text">{item.text}</span>
      {item.actionLabel ? (
        <button type="button" className="btn-ghost" onClick={() => { item.onAction?.(); onDismiss(item.id); }}>
          {item.actionLabel}
        </button>
      ) : null}
      <button type="button" className="btn-ghost" aria-label={t("undo.bar.dismiss")} onClick={() => onDismiss(item.id)}>
        <X size={16} aria-hidden="true" />
      </button>
    </div>
  );
}

export function ToastProvider({ children }: { children: ReactNode }) {
  const [items, setItems] = useState<ToastItem[]>([]);
  const counter = useRef(0);
  const dismiss = useCallback((id: number) => {
    const remove = () => setItems((list) => list.filter((i) => i.id !== id));
    // With motion a toast fades out first (never longer than a blink); without it, it is simply gone.
    if (!motionAllowed()) return remove();
    setItems((list) => list.map((i) => (i.id === id ? { ...i, leaving: true } : i)));
    window.setTimeout(remove, TOAST_LEAVE_MS);
  }, []);
  const push = useCallback(
    (toast: ToastInput) => {
      counter.current += 1;
      const id = counter.current;
      setItems((list) => [...list.slice(-3), { ...toast, id }]);
    },
    [],
  );
  const value = useMemo(() => ({ push }), [push]);
  return (
    <ToastContext.Provider value={value}>
      {children}
      <div className="toast-region" role="status" aria-live="polite" aria-label={t("a11y.toast")}>
        {items.map((item) => (
          <ToastCard key={item.id} item={item} onDismiss={dismiss} />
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

const PART_ICON: Record<"what" | "safe" | "next", LucideIcon> = { what: CircleAlert, safe: ShieldCheck, next: ArrowRight };

/** The three parts of an error as a designed panel: a title, then what happened, what is still safe and what to do, each with its own mark. `calm` is for things that are not a fault (stopped, busy, protected). */
export function ErrorParts({ what, safe, next, calm, id, children }: { what: ReactNode; safe: ReactNode; next: ReactNode; calm: boolean; id?: string; children?: ReactNode }) {
  const parts: Array<{ key: "what" | "safe" | "next"; label: string; body: ReactNode }> = [
    { key: "what", label: t("error.what"), body: what },
    { key: "safe", label: t("error.safe"), body: safe },
    { key: "next", label: t("error.next"), body: next },
  ];
  return (
    <section className="error-panel" data-tone={calm ? "calm" : "problem"} role="alert" aria-labelledby={id}>
      <p className="error-title">
        {calm ? <CircleAlert size={18} aria-hidden="true" /> : <OctagonAlert size={18} aria-hidden="true" />}
        {t(calm ? "error.title.calm" : "error.title.problem")}
      </p>
      <div className="error-blocks">
        {parts.map((part) => {
          const Icon = PART_ICON[part.key];
          return (
            <div className="error-block" data-part={part.key} key={part.key}>
              <span className="error-icon" aria-hidden="true">
                <Icon size={18} />
              </span>
              <div>
                <h3>{part.label}</h3>
                <p id={part.key === "what" ? id : undefined}>{part.body}</p>
              </div>
            </div>
          );
        })}
      </div>
      {children}
    </section>
  );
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
    <ErrorParts what={what} safe={safe} next={next} calm={calm} id={`${base}-what`}>
      <div className="error-actions">
        {hasString(actionKey) && onAction ? (
          <Button variant="primary" onClick={() => onAction(error.kind)}>
            {t(actionKey)}
          </Button>
        ) : null}
        {onRetry && error.kind !== "no_emummc" ? (
          <Button variant={hasString(actionKey) && onAction ? "secondary" : "primary"} onClick={onRetry}>
            {t("common.tryAgain")}
          </Button>
        ) : null}
      </div>
      {(error.kind === "helper_missing" || error.kind === "helper_outdated") && error.hint ? (
        <p className="job-note">
          {t("error.helper_missing.command")} <code>{error.hint}</code>
        </p>
      ) : null}
      {error.detail || error.hint ? (
        <Disclosure label={t("error.details")}>
          <pre className="details-box">{[error.detail, error.hint].filter(Boolean).join("\n")}</pre>
        </Disclosure>
      ) : null}
    </ErrorParts>
  );
}

/** The line that keeps "Undo" in sight after a change: what was done, a clear Undo button, and a way to dismiss it. */
export function UndoBar({ message, onUndo, onDismiss }: { message: string; onUndo: () => void; onDismiss: () => void }) {
  return (
    <div className="undo-bar" role="status">
      <span className="undo-bar-icon" aria-hidden="true">
        <Undo2 size={18} />
      </span>
      <span className="undo-bar-text">
        <strong>{t("care.done.undoTitle")}</strong>
        {message}
      </span>
      <Button icon={<Undo2 size={16} aria-hidden="true" />} onClick={onUndo}>
        {t("undo.bar.action")}
      </Button>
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
