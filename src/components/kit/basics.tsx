// ./src/components/kit/basics.tsx
/** Small building blocks: Badge, StorageChip, GameArt, Skeleton, EmptyState, Term (glossary tooltip). */
import { useId, useState } from "react";
import type { ReactNode } from "react";
import { Gamepad2, HardDrive, Smartphone } from "lucide-react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import type { StorageKind } from "../../api/types";

export type Tone = "good" | "info" | "warn" | "danger" | "neutral" | "accent";

export function Badge({ tone = "accent", icon, children }: { tone?: Tone; icon?: ReactNode; children: ReactNode }) {
  return (
    <span className="kit-badge" data-tone={tone}>
      {icon}
      {children}
    </span>
  );
}

export function StorageChip({ storage }: { storage: StorageKind | "both" }) {
  const key = `games.storage.${storage}` as StringKey;
  return (
    <Badge tone="neutral" icon={storage === "console" ? <Smartphone size={13} aria-hidden="true" /> : <HardDrive size={13} aria-hidden="true" />}>
      {t(key)}
    </Badge>
  );
}

export function GameArt({ url, name, size }: { url?: string; name: string; size?: "sm" | "md" | "lg" }) {
  return (
    <span className="kit-art" data-size={size}>
      {url ? <img src={url} alt="" loading="lazy" draggable={false} /> : <Gamepad2 size={32} aria-label={name} />}
    </span>
  );
}

export function Skeleton({ height = 120, label }: { height?: number; label?: string }) {
  return <div className="skeleton" role="status" aria-label={label ?? t("a11y.loading")} style={{ minHeight: height }} />;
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
