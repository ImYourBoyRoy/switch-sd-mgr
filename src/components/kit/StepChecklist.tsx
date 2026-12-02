// ./src/components/kit/StepChecklist.tsx
/**
 * A list of independent things the person can tick or untick before anything is changed (the steps of "Make this card current", the games of a bulk
 * removal, the ideas of "Make room"). Every row is a real checkbox with its label, reachable and togglable by keyboard, with a focus ring and a target at
 * least 44 px high; a row can be locked on by something else (and says why in plain words instead of looking broken), can be left out for good (a
 * disabled, unticked row that says so), can carry a second control ("Leave this one alone") and details. While the plan behind the list is being worked
 * out again, one fixed line says "Choosing..." and the rows keep their place, so nothing jumps. The component only shows and reports clicks: the screen
 * decides what a tick means (it plans again) and whether the list can be confirmed.
 */
import { Link2, Lock } from "lucide-react";
import type { ReactNode } from "react";
import { t } from "../../i18n";

export interface ChecklistRow {
  id: string;
  /** The name a person reads ("Atmosphere", "Hero Hall"). */
  name: string;
  /** One plain line under the name (the version change, why it is not included). */
  sub?: ReactNode;
  /** The size or another short fact on the right. */
  meta?: string;
  checked: boolean;
  /** Something else needs this row: it stays ticked and this sentence says why. */
  locked?: string | null;
  /** The row is left out for good (not offered): the box is unticked and cannot be ticked; `sub` says why. */
  unavailable?: boolean;
  /** A control on the row's own line (for example "Leave this one alone"). */
  extra?: ReactNode;
  /** More about the row, under it (a "files" disclosure). */
  detail?: ReactNode;
}

export interface LinkedRow {
  id: string;
  name: string;
  /** Why it is not a choice of its own (it follows another row). */
  sub: string;
  detail?: ReactNode;
}

export interface StepChecklistProps {
  title: string;
  rows: ChecklistRow[];
  /** Rows that follow another row and are not a choice of their own (the Home Menu themes). Shown first, without a box. */
  linked?: LinkedRow[];
  onToggle: (id: string) => void;
  /** The plan behind the list is being worked out again: the status line says so, the rows stay where they are, and the caller keeps the confirm button off. */
  busy?: boolean;
  /** One plain sentence under the title. */
  hint?: string;
  /** Makes the checkbox's spoken name from a row's name ("Include Atmosphere"); the visible words are the row's name and its line. */
  pickLabel?: (name: string) => string;
  /** A prefix for the ids inside the list (two lists on one screen need two). */
  idPrefix?: string;
}

export function StepChecklist({ title, rows, linked = [], onToggle, busy = false, hint, pickLabel = (name) => t("care.choose.pick", { name }), idPrefix = "steps" }: StepChecklistProps) {
  const titleId = `${idPrefix}-title`;
  return (
    <section className="step-checklist" aria-labelledby={titleId} aria-busy={busy ? "true" : undefined} data-busy={busy ? "true" : undefined}>
      <div className="step-checklist-head">
        <h3 id={titleId}>{title}</h3>
        {/* One reserved line: the words appear and go without moving the rows. */}
        <span className="step-checklist-status" role="status" aria-live="polite">
          {busy ? t("care.choose.busy") : ""}
        </span>
      </div>
      {hint ? <p className="step-checklist-hint">{hint}</p> : null}
      <ul className="step-list">
        {linked.map((row) => (
          <li key={row.id} className="step-row" data-linked="true">
            <span className="step-link-mark" aria-hidden="true">
              <Link2 size={16} />
            </span>
            <span className="step-main">
              <span className="step-name">{row.name}</span>
              <span className="step-sub">{row.sub}</span>
              {row.detail}
            </span>
          </li>
        ))}
        {rows.map((row) => {
          const describedBy = [row.sub ? `${idPrefix}-${row.id}-sub` : "", row.locked ? `${idPrefix}-${row.id}-lock` : ""].filter(Boolean).join(" ") || undefined;
          return (
            <li key={row.id} className="step-row" data-checked={row.checked ? "true" : "false"} data-locked={row.locked ? "true" : undefined} data-unavailable={row.unavailable ? "true" : undefined}>
              <label className="step-check">
                <input type="checkbox" checked={row.checked} disabled={Boolean(row.locked) || row.unavailable === true} aria-label={pickLabel(row.name)} aria-describedby={describedBy} onChange={() => onToggle(row.id)} />
                <span className="step-main">
                  <span className="step-name">{row.name}</span>
                  {row.sub ? (
                    <span className="step-sub" id={`${idPrefix}-${row.id}-sub`}>
                      {row.sub}
                    </span>
                  ) : null}
                </span>
              </label>
              {row.meta ? <span className="step-meta num">{row.meta}</span> : null}
              {row.locked ? (
                <p className="step-lock" id={`${idPrefix}-${row.id}-lock`}>
                  <Lock size={14} aria-hidden="true" /> {row.locked}
                </p>
              ) : null}
              {row.extra ? <span className="step-extra">{row.extra}</span> : null}
              {row.detail ? <div className="step-detail">{row.detail}</div> : null}
            </li>
          );
        })}
      </ul>
    </section>
  );
}
