// ./src/views/games/cloneState.ts
/**
 * The pure rules of the "Clone to a new SD" screen, kept apart so they are unit tested: what the person chose becomes the engine request,
 * which tile is locked and why, when the Clone button is greyed out, how far over the space is and what one click on "Leave out X" does.
 * Nothing here writes anything; the plan is read-only and so is everything derived from it.
 */
import type { CardInfo, CloneCategory, CloneDeselect, CloneDestination, CloneLayout, CloneLayoutId, ClonePlan, CloneRequest, SpaceCheck } from "../../api/types";

export interface CloneChoices {
  source: string | null;
  destMode: "card" | "size";
  destCardId: string | null;
  /** The size typed for planning, in GB (decimal, as card makers count). */
  destGb: number | null;
  layout: CloneLayoutId | null;
  /** Per category: true carries it, false leaves it out; a missing id means the engine's default. */
  overrides: Record<string, boolean>;
  skipGames: string[];
  skipFolders: string[];
}

export const EMPTY_CHOICES: CloneChoices = { source: null, destMode: "card", destCardId: null, destGb: 256, layout: null, overrides: {}, skipGames: [], skipFolders: [] };

const REQUIRED = "homebrew_system";
const GB = 1_000_000_000;

/** Cards that can be copied from: the memory cards and the test card that have a name the engine can find. The main card is allowed. */
export function cloneSourceCards(cards: CardInfo[]): CardInfo[] {
  return cards.filter((c) => (c.role === "memory_card" || c.role === "test_card") && !c.id.startsWith("/dev/"));
}

/** The main card, whether or not the app may write it: a clone copies FROM it and never TO it. */
export const isMainCard = (c: CardInfo): boolean => c.isMain === true || c.reason === "main";

/** Cards that can be offered as the new card: writable ones only, never the main card (a clone erases its destination) and never the source itself. */
export function cloneDestinationCards(cards: CardInfo[], source: string | null): CardInfo[] {
  return cards.filter((c) => c.writable && !isMainCard(c) && c.id !== source);
}

export function cloneDestination(choices: CloneChoices): CloneDestination {
  if (choices.destMode === "card") return choices.destCardId ? { kind: "card", cardId: choices.destCardId } : { kind: "none" };
  const gb = choices.destGb;
  return gb !== null && Number.isFinite(gb) && gb >= 1 ? { kind: "size", bytes: Math.round(gb * GB) } : { kind: "none" };
}

/** Whether a category is carried according to the choices (before the engine confirms it). */
export function isKept(cat: CloneCategory, overrides: Record<string, boolean>): boolean {
  return cat.id === REQUIRED ? true : (overrides[cat.id] ?? cat.selectedByDefault);
}

/** The layout the categories describe: the chosen one, else the one the engine saw last, else nothing is known yet. */
function viewLayout(choices: CloneChoices, plan: ClonePlan | null): CloneLayoutId | undefined {
  return choices.layout ?? plan?.selection.viewedLayout;
}

/** The categories that are really carried: ticked, present, carried by the layout, and with what they require. */
export function keptCategories(plan: ClonePlan, choices: CloneChoices): Set<string> {
  const layout = viewLayout(choices, plan);
  const wanted = new Set(plan.categories.filter((c) => c.present && isKept(c, choices.overrides) && (c.id === REQUIRED || !layout || c.carriedBy.includes(layout))).map((c) => c.id));
  // `requires` is enforced here the way the engine enforces it: games on the card need the emuMMC.
  for (const c of plan.categories) if (wanted.has(c.id) && c.requires.some((r) => !wanted.has(r))) wanted.delete(c.id);
  return wanted;
}

/** The engine request for the choices. `keep` is sent only once the person has changed a tick; until then the engine's defaults apply. */
export function buildCloneRequest(choices: CloneChoices, plan: ClonePlan | null): CloneRequest | null {
  if (!choices.source) return null;
  const request: CloneRequest = {
    source: choices.source,
    destination: cloneDestination(choices),
    skipGames: [...choices.skipGames].sort(),
    skipFolders: [...choices.skipFolders].sort(),
  };
  if (choices.layout) request.layout = choices.layout;
  if (Object.keys(choices.overrides).length > 0 && plan) request.keep = [...keptCategories(plan, choices)].sort();
  return request;
}

/** One key per distinct request, to tell a plan that is still current from one the person has since changed. */
export const requestKey = (request: CloneRequest | null): string => (request ? JSON.stringify(request) : "");

export type TileState =
  | { kind: "required" }
  | { kind: "locked"; reason: string }
  | { kind: "free"; checked: boolean };

/** How a category tile behaves: always carried, locked (with the reason, in words) or a free tick. `names` turns ids into labels. */
export function tileState(cat: CloneCategory, plan: ClonePlan, choices: CloneChoices, needsText: (names: string) => string): TileState {
  if (!cat.selectable) return { kind: "required" };
  const layout = viewLayout(choices, plan);
  if (layout && !cat.carriedBy.includes(layout)) return { kind: "locked", reason: cat.unavailableReason ?? "" };
  const kept = keptCategories(plan, choices);
  const missing = cat.requires.filter((r) => !kept.has(r));
  if (missing.length > 0) return { kind: "locked", reason: needsText(missing.map((id) => plan.categories.find((c) => c.id === id)?.label ?? id).join(", ")) };
  return { kind: "free", checked: isKept(cat, choices.overrides) };
}

export function toggleCategory(choices: CloneChoices, cat: CloneCategory): CloneChoices {
  return { ...choices, overrides: { ...choices.overrides, [cat.id]: !isKept(cat, choices.overrides) } };
}

export const isFolderSkipped = (path: string, skipFolders: string[]): boolean => skipFolders.some((s) => path === s || path.startsWith(`${s}/`));

/** Ticks a folder or a game back on or leaves it out. A folder inside a folder that is already left out cannot be changed on its own. */
export function toggleFolder(choices: CloneChoices, path: string): CloneChoices {
  if (choices.skipFolders.includes(path)) return { ...choices, skipFolders: choices.skipFolders.filter((p) => p !== path) };
  if (isFolderSkipped(path, choices.skipFolders)) return choices;
  return { ...choices, skipFolders: [...choices.skipFolders.filter((p) => !p.startsWith(`${path}/`)), path] };
}

export function toggleGame(choices: CloneChoices, applicationId: string): CloneChoices {
  return { ...choices, skipGames: choices.skipGames.includes(applicationId) ? choices.skipGames.filter((g) => g !== applicationId) : [...choices.skipGames, applicationId] };
}

/** One click on "Leave out X to make it fit": a whole category is unticked, a game or a folder is left out. */
export function applyDeselect(choices: CloneChoices, d: CloneDeselect): CloneChoices {
  if (d.kind === "category") return { ...choices, overrides: { ...choices.overrides, [d.id]: false } };
  if (d.kind === "game") return choices.skipGames.includes(d.id) ? choices : { ...choices, skipGames: [...choices.skipGames, d.id] };
  return choices.skipFolders.includes(d.id) || isFolderSkipped(d.id, choices.skipFolders) ? choices : toggleFolder(choices, d.id);
}

/** The layout the screen talks about: the chosen one, else the one the plan describes. */
export function activeLayout(plan: ClonePlan, choices: CloneChoices): CloneLayout | undefined {
  const id = choices.layout ?? plan.selection.viewedLayout;
  return plan.layouts.find((l) => l.id === id);
}

/** How far over the space is, in bytes (0 when it fits or when nothing is known yet). */
export function overBy(layout: CloneLayout | undefined): number {
  if (!layout || layout.fit.fits !== false) return 0;
  return Math.max(0, layout.fit.overByBytes ?? (layout.fit.freeBytes === null ? 0 : layout.fit.neededBytes - layout.fit.freeBytes));
}

/** The numbers for the shared space bar; null while no destination size is known. */
export function spaceCheckOf(layout: CloneLayout | undefined): SpaceCheck | null {
  if (!layout || layout.fit.freeBytes === null) return null;
  return { storage: "card", neededBytes: layout.fit.neededBytes, freeBytes: layout.fit.freeBytes, overByBytes: overBy(layout), fits: layout.fit.fits === true, suggestions: [] };
}

/** What to leave out to fit the chosen layout: the layout's own list, else the plan's. */
export function suggestionsFor(plan: ClonePlan, layout: CloneLayout | undefined): CloneDeselect[] {
  return layout && layout.deselectToFit.length > 0 ? layout.deselectToFit : plan.deselectToFit;
}

/**
 * The engine's sentence for "does not fit" starts with what the bar already says ("Too much space needed: ... over by 4.3 GB."); what follows
 * (for example how much the emuMMC partition alone takes) is what is worth reading, so only that part is shown under the bar.
 */
export function reasonExtra(reason: string | null): string | null {
  if (!reason) return null;
  const rest = reason.replace(/^Too much space needed:.*?over by [\d.,]+ [A-Za-z]+\.\s*/, "");
  return rest.length > 0 ? rest : null;
}

export type ButtonReason = "checking" | "noDest" | "noLayout" | "over" | "refused" | "ready" | "error";

export interface CloneButton {
  enabled: boolean;
  reason: ButtonReason;
}

/**
 * The Clone button is greyed out whenever the engine says the plan is not executable, and also while the plan on screen is not the plan
 * for the current choices (it is being updated): an old "yes" never opens the button for new choices.
 */
export function cloneButton(plan: ClonePlan | null, state: { stale: boolean; loading: boolean; failed: boolean }): CloneButton {
  if (state.failed) return { enabled: false, reason: "error" };
  if (!plan || state.stale || state.loading) return { enabled: false, reason: "checking" };
  if (plan.executable) return { enabled: true, reason: "ready" };
  const codes = plan.refusals.map((r) => r.code);
  if (codes.includes("no_destination")) return { enabled: false, reason: "noDest" };
  if (codes.includes("no_layout")) return { enabled: false, reason: "noLayout" };
  if (codes.includes("does_not_fit")) return { enabled: false, reason: "over" };
  return { enabled: false, reason: "refused" };
}

/** The first choices: copy from the main card when it is there (the usual case), else the card being looked at; copy to the first card that may be written, else just plan a size. */
export function initialChoices(cards: CardInfo[], current: CardInfo | null): CloneChoices {
  const sources = cloneSourceCards(cards);
  // The card the person is looking at is the card they most likely want to copy; the main card is the next best source (it is only ever read).
  const source = (sources.find((c) => c.id === current?.id) ?? sources.find(isMainCard) ?? sources[0])?.id ?? null;
  const dests = cloneDestinationCards(cards, source);
  return { ...EMPTY_CHOICES, source, destMode: dests.length > 0 ? "card" : "size", destCardId: dests[0]?.id ?? null };
}

/** The five steps of a clone: the card to copy, where it goes, what to copy, the review (before) and the result (after). */
export const CLONE_STEPS = ["from", "to", "parts", "review", "result"] as const;
export type CloneStep = (typeof CLONE_STEPS)[number];

/** Why the next step is not open yet (a sentence key), or null when it is. Step 3 follows the engine: only an executable plan goes on to the review. */
export type NextBlock = "noSource" | "noDest" | ButtonReason;

export function nextBlock(step: CloneStep, choices: CloneChoices, button: CloneButton): NextBlock | null {
  if (step === "from") return choices.source ? null : "noSource";
  if (step === "to") return cloneDestination(choices).kind === "none" ? "noDest" : null;
  if (step === "parts") return button.enabled ? null : button.reason;
  return null;
}

/** The cards the person may pick as the new card, and the ones that are shown but never offered (the main card, which is never written to). */
export function destinationChoices(cards: CardInfo[], source: string | null): { offered: CardInfo[]; refused: CardInfo[] } {
  return { offered: cloneDestinationCards(cards, source), refused: cards.filter((c) => isMainCard(c) && c.id !== source) };
}

/** What the layout carries, in bytes: the ticked parts of the plan. */
export function copyBytes(plan: ClonePlan): number {
  return plan.categories.filter((c) => c.selected && c.present).reduce((sum, c) => sum + (c.selectedBytes > 0 ? c.selectedBytes : c.bytes), 0);
}
