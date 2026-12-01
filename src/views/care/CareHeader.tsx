// ./src/views/care/CareHeader.tsx
/** The head of a card screen (Homebrew, System software): the name, one line about the card, Look again, and how fresh the online answers are. */
import type { ReactNode } from "react";
import { RefreshCw } from "lucide-react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import type { CardStatus, CareStatusView } from "../../api/careTypes";
import { formatBytes } from "../../api/format";
import { EmptyState, InlineLoader, Term } from "../../components/kit";
import { moodOf, onlineLine } from "./careModel";

/** "SWITCHTEST · Memory card · 238 GB, 120 GB free": which card this screen is about. */
export function cardLine(status: CardStatus | null, cardName: string, fallback: string): ReactNode {
  if (!status) return fallback;
  const kindText = status.card.kind === "switch_card" ? <Term glossary="glossary.card">{t("care.kind.memoryCard")}</Term> : t(`care.kind.${status.card.kind}` as StringKey);
  const size = [status.card.size_bytes > 0 ? formatBytes(status.card.size_bytes) : null, status.card.free_bytes !== null ? t("common.free", { size: formatBytes(status.card.free_bytes) }) : null].filter(Boolean).join(", ");
  return (
    <>
      {cardName} · {kindText}
      {size ? ` · ${size}` : ""}
      {status.card.is_main ? ` · ${t("care.lookOnly.short")}` : ""}
    </>
  );
}

export function CareHeader({ title, subtitle, lookAgain, working, loading, disabled, primary }: { title: string; subtitle: ReactNode; lookAgain: () => void; working: boolean; loading: boolean; disabled: boolean; /** The screen has a filled button of its own, so Look again steps back. */ primary: boolean }) {
  return (
    <header className="care-head">
      <div className="care-head-copy">
        <h1>{title}</h1>
        <p className="subtitle">{subtitle}</p>
      </div>
      <div className="care-head-actions">
        <button type="button" className={primary ? "btn-secondary" : "btn-primary"} onClick={lookAgain} disabled={disabled || working}>
          {working && !loading ? <InlineLoader hideLabel size="sm" /> : <RefreshCw size={16} aria-hidden="true" />} {t("care.lookAgain")}
        </button>
      </div>
    </header>
  );
}

/** How fresh the online answers are, in one calm line. */
export function CareFresh({ view }: { view: CareStatusView | null }) {
  const online = view ? onlineLine(view.online) : null;
  return (
    <div className="care-meta">
      {online ? (
        <span className="care-fresh" data-tone={online.tone}>
          {online.text}
        </span>
      ) : (
        <span />
      )}
    </div>
  );
}

/** What a screen says for a card that is not a Switch card with files to keep current (empty, to format, not open, a dongle): the same sentences as My SD. */
export function CardKindNote({ status, cardName, blank }: { status: CardStatus; cardName: string; /** What an empty card is told on this screen. */ blank: StringKey }) {
  const mood = moodOf(status);
  const title = mood === "blank" ? "care.hero.blank" : mood === "format" ? "care.hero.format" : mood === "closed" ? "care.hero.closed" : (`care.hero.other.${status.card.kind}` as StringKey);
  const body = mood === "blank" ? blank : mood === "format" ? "care.hero.format.detail" : mood === "closed" ? "care.hero.closed.detail" : "care.hero.other.detail";
  return <EmptyState title={t(title, { name: cardName })} body={t(body)} />;
}
