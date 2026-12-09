/** The pure side of the Firmware screen: the one statement at the top (what is true and what it means), from the engine's own verdict code, and the three steps. */
import { t } from "../../i18n";
import type { CardStatus } from "../../api/careTypes";
import type { Mood, Step } from "../../components/kit";
import type { SystemFacts } from "../care/careModel";

export interface SystemHero {
  /** Drives the colour of the panel like My SD's moods. */
  mood: Mood;
  title: string;
  detail: string;
}

export function systemHero(status: CardStatus, facts: SystemFacts, fresh: boolean): SystemHero {
  const v = status.firmware.verdict;
  if (facts.placed !== null && facts.route === "folder") return { mood: "current", title: t("system.hero.placed", { version: facts.placed }), detail: facts.summary };
  // Not read yet comes before everything else that needs the card's version: the one clear step is to read it (reading changes nothing), and then the page can say exactly what an update would do.
  if (facts.canLookCloser) return { mood: "neutral", title: t("system.hero.unknown"), detail: t("system.unread.detail") };
  if (v.code === "update_ready") return { mood: "behind", title: t("system.hero.ready", { version: v.wanted ?? v.recommended ?? "" }), detail: facts.line };
  if (v.code === "up_to_date") return { mood: fresh ? "current" : "neutral", title: t(fresh ? "system.hero.current" : "system.hero.current.saved"), detail: facts.line };
  if (facts.getable) return { mood: "behind", title: t("system.hero.newest", { version: facts.getable }), detail: facts.line };
  return { mood: "neutral", title: t("system.hero.unknown"), detail: facts.canLookCloser ? t("system.unread.detail") : facts.line };
}

/** On the card, then the newest this card may use, then (only when it is different) the newest released: each with its value and one quiet line, or a plain "not read yet". */
export function systemSteps(status: CardStatus, facts: SystemFacts): Step[] {
  const v = status.firmware.verdict;
  const have = status.firmware.installed;
  const usable = v.wanted ?? v.recommended;
  const onCard = have ?? (facts.placed ? t("system.fact.card.folder", { version: facts.placed }) : null);
  // The newest released is only worth a cell of its own when it differs from what this card may use (then it says who is holding it back).
  const releasedIsNews = v.official_latest !== null && (v.official_latest !== usable || v.stay_on !== null);
  const steps: Step[] = [
    {
      id: "card",
      label: t("system.fact.card"),
      value: onCard ?? t("system.step.unread"),
      state: onCard ? "current" : "unknown",
    },
    {
      id: "usable",
      label: t("system.fact.newest"),
      value: usable ?? t("system.step.unknown"),
      state: usable ? "next" : "unknown",
    },
    {
      id: "released",
      label: t("system.fact.released"),
      value: v.official_latest ?? t("system.step.unknown"),
      sub: v.stay_on !== null && v.official_latest !== null ? t("care.system.stayOn", { latest: v.official_latest, who: t(v.limited_by === "hekate" ? "care.row.hekate" : "care.row.atmosphere"), version: v.stay_on }) : undefined,
      state: v.official_latest ? "done" : "unknown",
    },
  ];
  return steps.filter((step) => step.id !== "released" || releasedIsNews || v.official_latest === null);
}
