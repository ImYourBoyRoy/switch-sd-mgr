// ./src/components/kit/Panels.tsx
/**
 * The panels a card screen is made of: the summary panel at the top (coloured by mood), the stat tile (one area of the card: a status, a line, an
 * action), the step track (where a thing stands, in three boxes joined by arrows), the fold (a short title that opens a few plain lines) and the
 * filter chips (one tap narrows a list). All of them are plain blocks of text and buttons: nothing here reads or writes a card.
 */
import { createContext, useContext, useId, useState } from "react";
import type { ReactNode } from "react";
import { ArrowRight, ChevronDown, ChevronRight, CircleAlert, CircleArrowUp, CircleCheck, Info, OctagonAlert } from "lucide-react";
import type { LucideIcon } from "lucide-react";
import { CountUp } from "./CountUp";

/** How a panel feels: `behind` (something can be updated), `current` (all good), `attention` (something needs a look), `danger` (something is wrong), `neutral` (information only). */
export type Mood = "behind" | "current" | "attention" | "danger" | "neutral";

const MOOD_ICON: Record<Mood, LucideIcon> = { behind: CircleArrowUp, current: CircleCheck, attention: CircleAlert, danger: OctagonAlert, neutral: Info };

/** The icon in its rounded square, filled in the colour of the mood. */
export function MoodIcon({ mood, icon: Icon, size = "md" }: { mood: Mood; icon?: LucideIcon; size?: "md" | "lg" }) {
  const Glyph = Icon ?? MOOD_ICON[mood];
  return (
    <span className="mood-icon" data-mood={mood} data-size={size} aria-hidden="true">
      <Glyph size={size === "lg" ? 24 : 20} strokeWidth={1.75} />
    </span>
  );
}

export interface SummaryPanelProps {
  mood: Mood;
  /** Another icon than the mood's own. */
  icon?: LucideIcon;
  /** The one sentence (24 px). */
  title: string;
  /** What it means, in one or two lines. */
  children?: ReactNode;
  /** The one primary button (and, beside it, at most one quiet one). */
  action?: ReactNode;
  /** A small line under the text (when it was checked, why a button is unavailable). */
  note?: ReactNode;
  /** Stays on the sentence the shell reads out when the page opens (the `id` of the heading, for aria-labelledby). */
  id?: string;
  /** True while the card's saved answers are shown and the online check has not run: the panel is calmer. */
  stale?: boolean;
  /** A slimmer panel for a screen whose list needs the room (Games): smaller icon and sentence, less padding. */
  compact?: boolean;
}

/** The panel at the top of a screen: the card's one sentence, what it means, the one button. */
export function SummaryPanel({ mood, icon, title, children, action, note, id, stale, compact }: SummaryPanelProps) {
  const auto = useId();
  const headingId = id ?? auto;
  return (
    <section className="summary-panel" data-mood={mood} data-stale={stale ? "true" : undefined} data-compact={compact ? "true" : undefined} aria-labelledby={headingId}>
      <MoodIcon mood={mood} icon={icon} size={compact ? "md" : "lg"} />
      <div className="summary-copy">
        <h2 id={headingId}>{title}</h2>
        {children ? <div className="summary-text">{children}</div> : null}
        {note ? <p className="summary-note">{note}</p> : null}
      </div>
      {action ? <div className="summary-action">{action}</div> : null}
    </section>
  );
}

export interface StatTileProps {
  icon: LucideIcon;
  title: string;
  /** The status pill. */
  status?: ReactNode;
  /** One line about it (two at most). */
  line: ReactNode;
  /** A big short value ("3 updates", "23.0.1"), when one number says it best. */
  value?: ReactNode;
  /** One action (a secondary button), or two when one is a quiet jump. */
  action?: ReactNode;
  tone?: "good" | "accent" | "warn" | "danger" | "neutral";
  /** Where the tile leads. With it the whole tile is one target (its title is the button, the rest of the tile presses it) and its action buttons stay their own targets. */
  onOpen?: () => void;
}

const TileOpenContext = createContext<(() => void) | null>(null);

/** Gives the tile drawn inside it its page without that tile having to know the navigation (a tile that is built elsewhere, such as the games tile). */
export function TileTarget({ onOpen, children }: { onOpen: () => void; children: ReactNode }) {
  return <TileOpenContext.Provider value={onOpen}>{children}</TileOpenContext.Provider>;
}

/** One area of the card as a tile: a status mark and its name, one line, one action. A tile that leads somewhere is pressed as a whole. */
export function StatTile({ icon: Icon, title, status, line, value, action, tone = "neutral", onOpen }: StatTileProps) {
  const id = useId();
  const inherited = useContext(TileOpenContext);
  const open = onOpen ?? inherited;
  return (
    <article className="stat-tile" data-tone={tone} data-open={open ? "true" : undefined} aria-labelledby={id}>
      <header className="stat-head">
        <span className="tile-icon" aria-hidden="true">
          <Icon size={16} strokeWidth={1.75} />
        </span>
        <h3 id={id}>
          {open ? (
            <button type="button" className="stat-open" onClick={open}>
              {title}
            </button>
          ) : (
            title
          )}
        </h3>
        {status ? <span className="stat-status">{status}</span> : null}
      </header>
      {value ? <p className="stat-value">{typeof value === "string" && /^\d{1,6}$/.test(value) ? <CountUp value={Number(value)} /> : value}</p> : null}
      <p className="stat-line">{line}</p>
      {action ? <div className="stat-action">{action}</div> : null}
    </article>
  );
}

export interface Step {
  id: string;
  /** "On the card". */
  label: string;
  /** The big value ("23.0.1") or a plain sentence when nothing is known ("Not read yet"). */
  value: string;
  /** One quiet line under it. */
  sub?: string;
  /** `done` (reached), `current` (where the card is), `next` (the goal), `unknown` (not known yet). */
  state: "done" | "current" | "next" | "unknown";
}

/** Where a thing stands, in boxes joined by arrows: the card now, the newest it can use, the newest there is. */
export function StepTrack({ steps, label, quiet }: { steps: Step[]; label: string; /** Plain facts side by side: no boxes, no arrows. */ quiet?: boolean }) {
  return (
    <ol className="step-track" data-quiet={quiet ? "true" : undefined} aria-label={label}>
      {steps.map((step, index) => (
        <li key={step.id} className="step-cell" data-state={step.state}>
          <span className="step-label">{step.label}</span>
          <span className="step-value num">{step.value}</span>
          {step.sub ? <span className="step-sub">{step.sub}</span> : null}
          {!quiet && index < steps.length - 1 ? <ArrowRight className="step-arrow" size={18} aria-hidden="true" /> : null}
        </li>
      ))}
    </ol>
  );
}

/** A short title that opens a few plain lines. The title stays the same open or closed (unlike Disclosure's "Details"). */
export function Fold({ title, children, defaultOpen = false }: { title: string; children: ReactNode; defaultOpen?: boolean }) {
  const [open, setOpen] = useState(defaultOpen);
  const bodyId = useId();
  return (
    <div className="fold" data-open={open ? "true" : undefined}>
      <button type="button" className="fold-toggle" aria-expanded={open} aria-controls={bodyId} onClick={() => setOpen(!open)}>
        {open ? <ChevronDown size={16} aria-hidden="true" /> : <ChevronRight size={16} aria-hidden="true" />}
        {title}
      </button>
      {open ? (
        <div className="fold-body" id={bodyId}>
          {children}
        </div>
      ) : null}
    </div>
  );
}

export interface ChipChoice<T extends string> {
  id: T;
  label: string;
  count?: number;
}

/** One tap narrows a list: a row of chips with their counts, one chosen. A real radio group, so the arrow keys and a screen reader work. */
export function FilterChips<T extends string>({ choices, value, onChange, label }: { choices: Array<ChipChoice<T>>; value: T; onChange: (id: T) => void; label: string }) {
  return (
    <div className="chips" role="radiogroup" aria-label={label}>
      {choices.map((choice) => (
        <button key={choice.id} type="button" role="radio" aria-checked={value === choice.id} className="chip" onClick={() => onChange(choice.id)}>
          {choice.label}
          {choice.count !== undefined ? <span className="chip-count num">{choice.count}</span> : null}
        </button>
      ))}
    </div>
  );
}
