// ./src/views/care/CareHeader.tsx
/** The head of a card screen (Homebrew, Firmware): the page bar with Look again, and the freshness lines (the status bar says the same inside the app frame). */
import { withShortcut } from "../../lib/nativeKeys";
import { useEffect, useState } from "react";
import type { ReactNode } from "react";
import { RefreshCw } from "lucide-react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import type { CardStatus, CareStatusView } from "../../api/careTypes";
import { formatBytes } from "../../api/format";
import { Button, EmptyState, Term } from "../../components/kit";
import { PageBar, useInShell } from "../../components/shell";
import { ageText, moodOf, onlineLine } from "./careModel";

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

/** The page bar of a card screen: the name, one line about the card, and Look again on the right (the same place on every page). */
export function CareHeader({ title, subtitle, lookAgain, working, loading, disabled, primary }: { title: string; subtitle: ReactNode; lookAgain: () => void; working: boolean; loading: boolean; disabled: boolean; /** The screen has a filled button of its own (its panel's); then Look again steps back to outlined. Otherwise it is the one next step. */ primary: boolean }) {
  return (
    <PageBar
      title={title}
      context={subtitle}
      actions={
        <Button variant={primary ? "secondary" : "primary"} icon={<RefreshCw size={16} aria-hidden="true" />} busy={working && !loading} onClick={lookAgain} disabled={disabled || working} title={withShortcut(t("care.lookAgain"), "refresh")}>
          {t("care.lookAgain")}
        </Button>
      }
    />
  );
}

/** When each look first reached a screen: the ages below count from there, so a look kept by the shared store says how old it really is when it is shown again. */
const firstSeen = new WeakMap<object, number>();
function secondsSince(view: object): number {
  const first = firstSeen.get(view) ?? Date.now();
  firstSeen.set(view, first);
  return Math.max(0, Math.round((Date.now() - first) / 1000));
}

/**
 * How fresh the card's look and the online answers are, in calm lines with a small dot (the words carry the meaning, the dot only the mood). A look is kept and shown again
 * without reading the card again, so the ages are counted up to now ("Checked online 4 minutes ago"), and once it is older than a minute or two a second line says when the
 * card itself was read and that Look again reads it again.
 */
export function CareFresh({ view }: { view: CareStatusView | null }) {
  // Inside the application frame the status bar says this for every page, so the page itself does not repeat it.
  const inShell = useInShell();
  const [, tick] = useState(0);
  useEffect(() => {
    const timer = window.setInterval(() => tick((n) => n + 1), 30_000);
    return () => window.clearInterval(timer);
  }, []);
  if (!view || inShell) return null;
  const elapsed = secondsSince(view);
  const online = onlineLine({ ...view.online, age_seconds: view.online.age_seconds === null ? null : view.online.age_seconds + elapsed });
  return (
    <>
      <p className="care-fresh" data-tone={online.tone}>
        <span className="care-fresh-dot" aria-hidden="true" />
        {online.text}
      </p>
      {elapsed >= 90 ? (
        <p className="care-fresh" data-tone="ok">
          <span className="care-fresh-dot" aria-hidden="true" />
          {t("care.fresh.read", { age: ageText(elapsed) })}
        </p>
      ) : null}
    </>
  );
}

/** What a screen says for a card that is not a Switch card with files to keep current (empty, to format, not open, a dongle): the same sentences as My SD. */
export function CardKindNote({ status, cardName, blank }: { status: CardStatus; cardName: string; /** What an empty card is told on this screen. */ blank: StringKey }) {
  const mood = moodOf(status);
  const title = mood === "blank" ? "care.hero.blank" : mood === "format" ? "care.hero.format" : mood === "closed" ? "care.hero.closed" : (`care.hero.other.${status.card.kind}` as StringKey);
  const body = mood === "blank" ? blank : mood === "format" ? "care.hero.format.detail" : mood === "closed" ? "care.hero.closed.detail" : "care.hero.other.detail";
  return <EmptyState title={t(title, { name: cardName })} body={t(body)} />;
}
