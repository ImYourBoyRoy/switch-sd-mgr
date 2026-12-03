// ./src/components/kit/basics.tsx
/** Small building blocks: Badge, StorageChip, GameArt, EmptyState, Term (glossary tooltip). */
import { useId, useState } from "react";
import type { ReactNode } from "react";
import { Gamepad2, HardDrive, Smartphone } from "lucide-react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import type { StorageKind } from "../../api/types";
import { StatusPill } from "./StatusPill";
import type { PillTone } from "./StatusPill";

export type Tone = "good" | "info" | "warn" | "danger" | "neutral" | "accent";

/** A small named state: it is the status pill (a mark and words, tinted by tone) so every list says "Update ready", "Needs you" or "Up to date" the same way. */
const BADGE_TONE: Record<Tone, PillTone> = { good: "good", info: "accent", accent: "accent", warn: "warn", danger: "danger", neutral: "neutral" };

export function Badge({ tone = "accent", icon, children }: { tone?: Tone; icon?: ReactNode; children: ReactNode }) {
  const pill = BADGE_TONE[tone];
  // The three tones that mean good, look or stop carry their own mark; information has words only.
  return (
    <StatusPill tone={pill} icon={icon !== undefined ? icon : pill === "good" || pill === "warn" || pill === "danger" ? undefined : null}>
      {children}
    </StatusPill>
  );
}

/** Where a game lives: a small icon and a word, no box. */
export function StorageChip({ storage }: { storage: StorageKind | "both" }) {
  const key = `games.storage.${storage}` as StringKey;
  return (
    <span className="storage-label">
      {storage === "console" ? <Smartphone size={14} aria-hidden="true" /> : <HardDrive size={14} aria-hidden="true" />}
      {t(key)}
    </span>
  );
}

/**
 * The game's own icon, or (when it has none) a neutral tile with one simple glyph, never initials. The name is always written next to it, so the art is decorative.
 */
export function GameArt({ url, size }: { url?: string; /** Kept for callers: the tile shown without a picture is the same for every game. */ name?: string; size?: "sm" | "md" | "lg" | "fill" }) {
  return (
    <span className="kit-art" data-size={size} aria-hidden="true">
      {url ? <img src={url} alt="" loading="lazy" draggable={false} /> : <Gamepad2 size={size === "sm" ? 18 : 26} strokeWidth={1.5} />}
    </span>
  );
}

export function EmptyState({ icon, title, body, action }: { icon?: ReactNode; title: string; body?: string; action?: ReactNode }) {
  return (
    <div className="empty-kit">
      {icon ? <div className="empty-icon">{icon}</div> : null}
      <h2>{title}</h2>
      {body ? <p>{body}</p> : null}
      {action}
    </div>
  );
}

/** A plain word with a dotted underline; focus or hover shows its one-line friendly definition. */
export function Term({ term, glossary, children }: { term?: string; glossary: Extract<StringKey, `glossary.${string}`>; children: ReactNode }) {
  const [open, setOpen] = useState(false);
  const id = useId();
  return (
    <button type="button" className="term" aria-describedby={open ? id : undefined} onMouseEnter={() => setOpen(true)} onMouseLeave={() => setOpen(false)} onFocus={() => setOpen(true)} onBlur={() => setOpen(false)} onKeyDown={(e) => e.key === "Escape" && setOpen(false)}>
      {children ?? term}
      {open ? (
        <span id={id} role="tooltip" className="term-tip">
          {t(glossary)}
        </span>
      ) : null}
    </button>
  );
}
