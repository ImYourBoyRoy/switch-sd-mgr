// ./src/components/kit/Care.tsx
/**
 * The small pieces the card-care screens share (Make room, Card health, Backups and undo, the Waiting list, Clone): the screen head, a list section with its count, the
 * icon tile for a thing that is not an app or a game, the three-part message (what happened, what is still safe, what to do) and the timeline of changes. They only
 * lay out words and buttons the screen gives them; nothing here reads or writes a card.
 */
import { useContext, useId } from "react";
import type { ReactNode } from "react";
import type { LucideIcon } from "lucide-react";
import { t } from "../../i18n";
import { PageHeadingLevel } from "../ui";
import { PageBar } from "../shell/PageBar";

/**
 * The head of a card-care screen: the title, one line about it, and the page's actions on the right. On a page of its own it is the page bar (fixed above the
 * scrolling content; `PageBar`); inside a workspace that already has the page's bar (Games) it is a section head with an h2.
 */
export function ScreenHead({ title, subtitle, action }: { title: string; subtitle?: ReactNode; action?: ReactNode }) {
  if (useContext(PageHeadingLevel) === 1) return <PageBar title={title} context={subtitle} actions={action} />;
  return (
    <header className="care-head">
      <div className="care-head-copy">
        <h2>{title}</h2>
        {subtitle ? <p className="subtitle">{subtitle}</p> : null}
      </div>
      {action ? <div className="care-head-actions">{action}</div> : null}
    </header>
  );
}

/** A heading with its count, an optional line under it and the cards of that part of the screen. */
export function ListSection({ title, count, note, aside, children }: { title: string; count?: number; note?: ReactNode; aside?: ReactNode; children: ReactNode }) {
  const id = useId();
  return (
    <section className="hb-section" aria-labelledby={id}>
      <div className="hb-head">
        <h2 id={id}>{title}</h2>
        {count !== undefined ? <span className="hb-count num">{count}</span> : null}
        {aside ? <span className="hb-aside">{aside}</span> : null}
      </div>
      {note ? <p className="care-quiet">{note}</p> : null}
      {children}
    </section>
  );
}

export type IconTone = "neutral" | "accent" | "good" | "warn" | "danger";

/** The picture tile of a thing that is not an app or a game (a leftover, a finding, a step): an icon in a rounded square tinted by what it says. */
export function IconTile({ icon: Icon, tone = "neutral" }: { icon: LucideIcon; tone?: IconTone }) {
  return (
    <span className="icon-tile" data-tone={tone} aria-hidden="true">
      <Icon size={20} strokeWidth={2} />
    </span>
  );
}

/** Stat tiles in a row of two or three (the numbers of a screen). */
export function StatGrid({ columns = 3, children }: { columns?: 2 | 3; children: ReactNode }) {
  return (
    <div className="stat-grid" data-columns={columns}>
      {children}
    </div>
  );
}

/** The three-part message as a designed panel: what happened, what is still safe, what to do. A part that is missing is left out. */
export function ThreePart({ what, safe, next, tone = "neutral", wide }: { what?: ReactNode; safe?: ReactNode; next?: ReactNode; tone?: IconTone; /** Side by side on a wide screen (a finding card), instead of one under another. */ wide?: boolean }) {
  const parts: Array<{ key: "what" | "safe" | "next"; label: string; body: ReactNode }> = [];
  if (what) parts.push({ key: "what", label: t("error.what"), body: what });
  if (safe) parts.push({ key: "safe", label: t("error.safe"), body: safe });
  if (next) parts.push({ key: "next", label: t("error.next"), body: next });
  if (parts.length === 0) return null;
  return (
    <dl className="three-part" data-tone={tone} data-wide={wide ? "true" : undefined}>
      {parts.map((part) => (
        <div key={part.key} className="three-part-item" data-part={part.key}>
          <dt>{part.label}</dt>
          <dd>{part.body}</dd>
        </div>
      ))}
    </dl>
  );
}

/** A vertical timeline of things that happened, newest first: a dot on a line, what it was, when, and what can be done about it. */
export function Timeline({ label, children }: { label: string; children: ReactNode }) {
  return (
    <ol className="timeline" aria-label={label}>
      {children}
    </ol>
  );
}

export function TimelineEntry({ title, when, meta, status, action, tone = "neutral" }: { title: string; when: string; meta?: ReactNode; status?: ReactNode; action?: ReactNode; tone?: IconTone }) {
  return (
    <li className="timeline-entry" data-tone={tone}>
      <span className="timeline-dot" aria-hidden="true" />
      <div className="timeline-card">
        <div className="timeline-main">
          <p className="timeline-title">{title}</p>
          <p className="timeline-meta">
            <span>{when}</span>
            {meta ? <span>{meta}</span> : null}
          </p>
        </div>
        {status ? <span className="timeline-status">{status}</span> : null}
        {action ? <span className="timeline-action">{action}</span> : null}
      </div>
    </li>
  );
}
