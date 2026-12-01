// ./src/views/system/systemModel.ts
/** The pure side of the System software screen: the one statement at the top (what is true and what it means), from the engine's own verdict code. */
import { t } from "../../i18n";
import type { CardStatus } from "../../api/careTypes";
import type { SystemFacts } from "../care/careModel";

export interface SystemHero {
  /** Drives the colour of the statement like My SD's moods. */
  mood: "behind" | "current" | "unknown";
  title: string;
  detail: string;
}

export function systemHero(status: CardStatus, facts: SystemFacts, fresh: boolean): SystemHero {
  const v = status.firmware.verdict;
  if (facts.placed !== null && facts.route === "folder") return { mood: "current", title: t("system.hero.placed", { version: facts.placed }), detail: facts.summary };
  if (v.code === "update_ready") return { mood: "behind", title: t("system.hero.ready", { version: v.wanted ?? v.recommended ?? "" }), detail: facts.summary };
  if (v.code === "up_to_date") return { mood: "current", title: t(fresh ? "system.hero.current" : "system.hero.current.saved"), detail: facts.summary };
  if (facts.getable) return { mood: "behind", title: t("system.hero.newest", { version: facts.getable }), detail: facts.summary };
  return { mood: "unknown", title: t("system.hero.unknown"), detail: facts.summary };
}
