// ./src/components/kit/Dialogs.tsx
/** Accessible modal pieces: focus trap hook, ConfirmDialog (typed-name for destructive actions) and the side Drawer. */
import { useEffect, useId, useRef, useState } from "react";
import type { ReactNode, RefObject } from "react";
import { X } from "lucide-react";
import { t } from "../../i18n";

const FOCUSABLE = 'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

/** Traps Tab inside `ref`, closes on Escape, and returns focus to the opener on unmount. */
export function useFocusTrap(ref: RefObject<HTMLElement | null>, onClose: () => void, initial?: RefObject<HTMLElement | null>) {
  const closeRef = useRef(onClose);
  closeRef.current = onClose;
  useEffect(() => {
    const node = ref.current;
    if (!node) return;
    const opener = document.activeElement as HTMLElement | null;
    (initial?.current ?? node.querySelector<HTMLElement>(FOCUSABLE) ?? node).focus();
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.stopPropagation();
        closeRef.current();
        return;
      }
      if (event.key !== "Tab") return;
      const items = Array.from(node.querySelectorAll<HTMLElement>(FOCUSABLE));
      if (items.length === 0) return;
      const first = items[0];
      const last = items[items.length - 1];
      if (event.shiftKey && document.activeElement === first) {
        event.preventDefault();
        last.focus();
      } else if (!event.shiftKey && document.activeElement === last) {
        event.preventDefault();
        first.focus();
      }
    };
    node.addEventListener("keydown", onKey);
    return () => {
      node.removeEventListener("keydown", onKey);
      opener?.focus?.();
    };
  }, [ref, initial]);
}

export interface ConfirmDialogProps {
  title: string;
  body: string;
  confirmLabel: string;
  cancelLabel?: string;
  /** Destructive: the confirm button needs the exact name typed first and is never the default focus. */
  requireText?: string;
  /** What to ask the person to type (default: the name of the game). */
  typeLabel?: string;
  /** The confirm button is a danger button (never primary, never the default focus) without typing anything. */
  danger?: boolean;
  /** An extra tick that must be set before the confirm button works ("I know this replaces the emuMMC on this card"). */
  tickLabel?: string;
  /** More to read before deciding, for example the list of games. */
  children?: ReactNode;
  onConfirm: () => void;
  onCancel: () => void;
}

export function ConfirmDialog({ title, body, confirmLabel, cancelLabel, requireText, typeLabel, danger, tickLabel, children, onConfirm, onCancel }: ConfirmDialogProps) {
  const ref = useRef<HTMLDivElement>(null);
  const safeRef = useRef<HTMLButtonElement>(null);
  const [typed, setTyped] = useState("");
  const titleId = useId();
  useFocusTrap(ref, onCancel, safeRef);
  const [ticked, setTicked] = useState(false);
  const ready = (requireText === undefined || typed.trim().toLowerCase() === requireText.trim().toLowerCase()) && (tickLabel === undefined || ticked);
  return (
    <div className="kit-dialog-overlay">
      <div className="kit-dialog" role="alertdialog" aria-modal="true" aria-labelledby={titleId} ref={ref}>
        <h2 id={titleId}>{title}</h2>
        <p>{body}</p>
        {children}
        {requireText !== undefined ? (
          <label>
            {typeLabel ?? t("remove.type")}
            <input value={typed} onChange={(e) => setTyped(e.target.value)} placeholder={requireText} autoComplete="off" spellCheck={false} />
          </label>
        ) : null}
        {tickLabel !== undefined ? (
          <label className="kit-dialog-tick">
            <input type="checkbox" checked={ticked} onChange={(e) => setTicked(e.target.checked)} />
            {tickLabel}
          </label>
        ) : null}
        <div className="kit-dialog-actions">
          <button type="button" className="btn-primary" ref={safeRef} onClick={onCancel}>
            {cancelLabel ?? t("remove.keep")}
          </button>
          <button type="button" className={requireText !== undefined || tickLabel !== undefined || danger ? "btn-danger" : "btn-secondary"} disabled={!ready} onClick={onConfirm}>
            {confirmLabel}
          </button>
        </div>
      </div>
    </div>
  );
}

/**
 * The side panel: a header bar with the title and a close button, a scrolling body, and room for a footer bar that stays in view.
 * `locked` is for a job that must not be walked away from (files are going onto a card): there is no close button, Escape and a click on the
 * background do nothing, and the panel says it is busy.
 */
export function Drawer({ label, onClose, locked = false, children }: { label: string; onClose: () => void; locked?: boolean; children: ReactNode }) {
  const ref = useRef<HTMLElement>(null);
  const close = () => {
    if (!locked) onClose();
  };
  useFocusTrap(ref, close);
  return (
    <div className="drawer-overlay" role="presentation" onMouseDown={(e) => e.target === e.currentTarget && close()}>
      <aside className="drawer" role="dialog" aria-modal="true" aria-label={label} aria-busy={locked ? "true" : undefined} ref={ref}>
        <header className="drawer-bar">
          <h2>{label}</h2>
          {locked ? null : (
            <button type="button" className="btn-ghost icon-only" onClick={onClose} aria-label={t("drawer.close")}>
              <X size={18} aria-hidden="true" />
            </button>
          )}
        </header>
        <div className="drawer-body">{children}</div>
      </aside>
    </div>
  );
}

/** A dialog for the older tool screens: same look and the same keyboard rules (focus kept inside, Escape closes, focus returns). */
export function Modal({ label, onClose, className, children }: { label: string; onClose: () => void; className?: string; children: ReactNode }) {
  const ref = useRef<HTMLDivElement>(null);
  useFocusTrap(ref, onClose);
  return (
    <div className="modal-overlay">
      <div className={className ? `modal ${className}` : "modal"} role="dialog" aria-modal="true" aria-label={label} ref={ref}>
        {children}
      </div>
    </div>
  );
}
