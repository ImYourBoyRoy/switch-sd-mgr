// ./src/views/games/updatePolicy.ts
/**
 * The saved "How updates work" settings, read the same way by Update my games and by the one-click update flow, and the three numbers the Update my
 * games screen, its tab and the sidebar badge are made from (so they always say the same thing: games, not packages).
 */
import type { Game, Plan } from "../../api/types";

const POLICY_KEY = "ssm.updatePolicy";
/** "Ask me before anything bigger than 2 GB": decimal gigabytes, like every size on screen. */
const BIG_BYTES = 2_000_000_000;

export interface Policy {
  extras: boolean;
  skipBig: boolean;
}

export function loadPolicy(): Policy {
  try {
    const raw = window.localStorage.getItem(POLICY_KEY);
    if (raw) return { extras: true, skipBig: true, ...(JSON.parse(raw) as Partial<Policy>) };
  } catch {
    /* default policy */
  }
  return { extras: true, skipBig: true };
}

export function savePolicy(policy: Policy): void {
  try {
    window.localStorage.setItem(POLICY_KEY, JSON.stringify(policy));
  } catch {
    /* not remembered */
  }
}

/** The options `planUpdates` takes for these settings; `includeBig` is the person's "include them" for this look. */
export function policyOptions(policy: Policy, includeBig = false): { extras: boolean; skipOverBytes: number | null } {
  return { extras: policy.extras, skipOverBytes: policy.skipBig && !includeBig ? BIG_BYTES : null };
}

/** How many different games have something newer in the folders: what the tab and the sidebar badge say. Left-out ones (too big, no room) still count: they are waiting, not gone. */
export function updateGamesFound(found: { plan: Plan; offers: Array<{ gameId: string }>; skippedBig?: number; skippedNoSpace?: { count: number } }): number {
  const games = new Set(found.offers.map((o) => o.gameId)).size;
  // An engine that lists no offers when everything was left out still says how many were.
  return games > 0 ? games : found.plan.items.length + (found.skippedBig ?? 0) + (found.skippedNoSpace?.count ?? 0);
}

/** How many different games the plan on screen will update (a game with an update and extras is one game, though the plan has a line for each). */
export function planGames(plan: Plan): number {
  return new Set(plan.items.map((item) => item.gameName)).size;
}

/** Games that run but whose update or extras the console only remembers ("Update archived"): a different thing from an update that is ready. */
export function archivedPartGames(games: readonly Game[]): number {
  return games.filter((g) => !g.archived && g.parts.some((p) => p.archived && (p.kind === "update" || p.kind === "extra"))).length;
}
