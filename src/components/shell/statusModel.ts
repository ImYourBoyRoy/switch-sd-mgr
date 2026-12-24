// ./src/components/shell/statusModel.ts
/**
 * What the status bar says, as plain functions of what the app already holds: the chosen card, the look the shared store keeps for it (when it was read
 * and whether the online sources were asked), the waiting list and the background work. No engine call is made here: the store is only looked at.
 */
import { t } from "../../i18n";
import { formatBytes } from "../../api/format";
import type { CareStatusView } from "../../api/careTypes";
import type { CardInfo } from "../../api/types";
import type { DataStore, Entry } from "../../api/dataStore";
import { ageText } from "../../views/care/careModel";

/** The store keeps the card look under `care|card:LABEL|deep` (with the firmware read) or `|plain`, the key written by `cachedApi.ts`; a test proves the two agree. */
export function careKeys(label: string): string[] {
  const card = `card:${label}`.toLowerCase();
  return [`care|${card}|deep`, `care|${card}|plain`];
}

/** The newest look the store holds for this card, or null (no look yet, or the screens read the bare engine). */
export function newestLook(store: DataStore | null, label: string | null): Entry<CareStatusView> | null {
  if (!store || !label) return null;
  let found: Entry<CareStatusView> | null = null;
  for (const key of careKeys(label)) {
    const entry = store.peekEntry<CareStatusView>(key);
    if (entry && (!found || entry.at > found.at)) found = entry;
  }
  return found;
}

export interface StatusFacts {
  card: { name: string; space: string | null; lookOnly: boolean } | null;
  /** "Card read 3 minutes ago". */
  read: string;
  online: { text: string; tone: "ok" | "wait" | "off" } | null;
  /** What is going on in the background right now, in words (nothing: the bar says Ready). */
  background: string[];
}

export function onlineStatus(view: CareStatusView, elapsedSeconds: number): { text: string; tone: "ok" | "wait" | "off" } {
  const online = view.online;
  const age = ageText(online.age_seconds === null ? null : online.age_seconds + elapsedSeconds);
  switch (online.state) {
    case "checked":
      return { text: t("shell.status.online.checked", { age }), tone: "ok" };
    case "cached":
      return online.limited_until ? { text: t("shell.status.online.limited"), tone: "wait" } : { text: age ? t("shell.status.online.cached", { age }) : t("shell.status.online.none"), tone: "ok" };
    case "partial":
      return { text: t("shell.status.online.partial"), tone: "wait" };
    case "limited":
      return { text: t("shell.status.online.limited"), tone: "wait" };
    case "offline":
      return { text: t("shell.status.online.offline"), tone: "off" };
    default:
      return { text: t("shell.status.online.none"), tone: "off" };
  }
}

export function statusFacts(input: { card: CardInfo | null; look: Entry<CareStatusView> | null; now: number; waiting: number; namesBusy: boolean }): StatusFacts {
  const { card, look, now, waiting, namesBusy } = input;
  const elapsed = look ? Math.max(0, Math.round((now - look.at) / 1000)) : 0;
  const background: string[] = [];
  if (waiting > 0) background.push(t("shell.status.waiting", { count: waiting }));
  if (namesBusy) background.push(t("shell.status.names"));
  return {
    card: card
      ? {
          name: card.label,
          space: card.freeBytes !== null && card.sizeBytes > 0 ? t("card.switcher.freeOf", { free: formatBytes(card.freeBytes), total: formatBytes(card.sizeBytes) }) : card.sizeBytes > 0 ? formatBytes(card.sizeBytes) : null,
          lookOnly: !card.writable,
        }
      : null,
    read: look ? t("shell.status.read", { age: ageText(elapsed) }) : t("shell.status.read.none"),
    online: look ? onlineStatus(look.value, elapsed) : null,
    background,
  };
}
