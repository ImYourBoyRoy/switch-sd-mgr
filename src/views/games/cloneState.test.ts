// ./src/views/games/cloneState.test.ts
/** Tests for the clone screen's rules: selection to request, locked tiles, the greyed-out Clone button, the over-space numbers and "Leave out X". */
import { describe, expect, it } from "vitest";
import { mapClonePlan } from "../../api/cloneMap";
import { mockClonePlan } from "../../api/cloneMock";
import { buildCards } from "../../api/mockData";
import type { CardInfo, ClonePlan } from "../../api/types";
import {
  CLONE_STEPS,
  EMPTY_CHOICES,
  activeLayout,
  applyDeselect,
  buildCloneRequest,
  cloneButton,
  cloneDestination,
  cloneDestinationCards,
  cloneSourceCards,
  destinationChoices,
  initialChoices,
  keptCategories,
  nextBlock,
  overBy,
  reasonExtra,
  requestKey,
  spaceCheckOf,
  suggestionsFor,
  tileState,
  toggleCategory,
  toggleFolder,
  toggleGame,
} from "./cloneState";
import type { CloneChoices } from "./cloneState";

const GB = 1_000_000_000;
const cards = buildCards();
const plan = (extra: Parameters<typeof mockClonePlan>[0] = { source: "card-main" }): ClonePlan => mapClonePlan(mockClonePlan(extra, cards));
const base: CloneChoices = { ...EMPTY_CHOICES, source: "card-main", destMode: "size", destGb: 128 };
const cat = (p: ClonePlan, id: string) => p.categories.find((c) => c.id === id)!;
const needs = (names: string) => `needs ${names}`;

describe("cards offered", () => {
  it("allows the main card as the source and never as the destination", () => {
    expect(cloneSourceCards(cards).map((c) => c.id)).toEqual(["card-test", "card-main"]);
    expect(cloneDestinationCards(cards, "card-test").map((c) => c.id)).toEqual([]);
    expect(cloneDestinationCards(cards, "card-main").map((c) => c.id)).toEqual(["card-test"]);
    expect(cloneDestinationCards(cards, null).some((c) => c.reason === "main")).toBe(false);
  });

  it("still never offers the main card as the new card when the app may write it", () => {
    const writableMain = cards.map((c) => (c.id === "card-main" ? { ...c, writable: true, reason: undefined, isMain: true } : c));
    expect(cloneDestinationCards(writableMain, "card-test").map((c) => c.id)).toEqual([]);
    expect(destinationChoices(writableMain, "card-test").refused.map((c) => c.id)).toEqual(["card-main"]);
  });

  it("starts from the card the person is looking at, to the first other card that may be written (else a size)", () => {
    const main = cards.find((c) => c.id === "card-main")!;
    const test = cards.find((c) => c.id === "card-test")!;
    // Looking at the test card: copy that one (there is no other writable card, so the new card is a size).
    expect(initialChoices(cards, test)).toMatchObject({ source: "card-test", destMode: "size", destCardId: null });
    // Looking at the main card: it is read only, copied onto the first card that may be written.
    expect(initialChoices(cards, main)).toMatchObject({ source: "card-main", destMode: "card", destCardId: "card-test" });
    // Nothing chosen (or a card that cannot be a source): the main card, as before.
    expect(initialChoices(cards, null)).toMatchObject({ source: "card-main", destMode: "card", destCardId: "card-test" });
    expect(initialChoices([main], main)).toMatchObject({ source: "card-main", destMode: "size", destCardId: null });
  });

  it("turns a size in GB into bytes and nothing into no destination", () => {
    expect(cloneDestination({ ...base, destGb: 128 })).toEqual({ kind: "size", bytes: 128 * GB });
    expect(cloneDestination({ ...base, destGb: null })).toEqual({ kind: "none" });
    expect(cloneDestination({ ...base, destGb: 0 })).toEqual({ kind: "none" });
    expect(cloneDestination({ ...base, destMode: "card", destCardId: "card-test" })).toEqual({ kind: "card", cardId: "card-test" });
    expect(cloneDestination({ ...base, destMode: "card", destCardId: null })).toEqual({ kind: "none" });
  });
});

describe("selection to request", () => {
  it("sends no keep list until a tick was changed, so the engine's defaults apply", () => {
    const request = buildCloneRequest({ ...base, layout: "A" }, plan());
    expect(request).toEqual({ source: "card-main", destination: { kind: "size", bytes: 128 * GB }, layout: "A", skipGames: [], skipFolders: [] });
    expect(request && "keep" in request).toBe(false);
  });

  it("sends nothing at all without a source", () => {
    expect(buildCloneRequest({ ...base, source: null }, null)).toBeNull();
  });

  it("sends the categories that are really carried once a tick was changed", () => {
    const p = plan();
    const choices = toggleCategory(base, cat(p, "saves_backups"));
    const keep = buildCloneRequest(choices, p)?.keep;
    expect(keep).toEqual(["captures", "emummc", "games_on_card", "homebrew_system", "other", "settings"]);
    expect(keep).not.toContain("saves_backups");
    expect(keep).not.toContain("sysnand_sd_content");
  });

  it("can carry the files of the console's own storage once the person ticks them", () => {
    const p = plan();
    const keep = buildCloneRequest(toggleCategory(base, cat(p, "sysnand_sd_content")), p)?.keep;
    expect(keep).toContain("sysnand_sd_content");
  });

  it("always keeps the homebrew and system files: the card does not start without them", () => {
    const p = plan();
    expect(keptCategories(p, { ...base, overrides: { homebrew_system: false } }).has("homebrew_system")).toBe(true);
  });

  it("drops the games on the card when the emuMMC is left out (games need the emuMMC that knows them)", () => {
    const p = plan();
    const choices = toggleCategory(base, cat(p, "emummc"));
    expect(buildCloneRequest(choices, p)?.keep).not.toContain("games_on_card");
    expect(buildCloneRequest(choices, p)?.keep).not.toContain("emummc");
  });

  it("never asks the files-only layout to carry what it cannot (no emuMMC, no games on the card)", () => {
    const p = plan();
    const choices = { ...toggleCategory(base, cat(p, "captures")), layout: "C" as const };
    const keep = buildCloneRequest(choices, p)?.keep;
    expect(keep).not.toContain("emummc");
    expect(keep).not.toContain("games_on_card");
    expect(keep).toContain("homebrew_system");
    // and the same ticks bring them back for a layout that does carry them
    expect(buildCloneRequest({ ...choices, layout: "A" }, p)?.keep).toContain("emummc");
  });

  it("carries the games and folders left out, sorted, so the same choices make the same request", () => {
    const a = buildCloneRequest({ ...base, skipGames: ["0100b", "0100a"], skipFolders: ["roms", "Music"] }, null);
    const b = buildCloneRequest({ ...base, skipGames: ["0100a", "0100b"], skipFolders: ["Music", "roms"] }, null);
    expect(a).toMatchObject({ skipGames: ["0100a", "0100b"], skipFolders: ["Music", "roms"] });
    expect(requestKey(a)).toBe(requestKey(b));
    expect(requestKey(null)).toBe("");
  });
});

describe("tiles", () => {
  it("shows the homebrew and system files as always copied", () => {
    const p = plan();
    expect(tileState(cat(p, "homebrew_system"), p, base, needs)).toEqual({ kind: "required" });
  });

  it("starts with the suggested ticks: everything but the console's own storage", () => {
    const p = plan();
    const on = p.categories.filter((c) => c.present && (tileState(c, p, base, needs) as { checked?: boolean }).checked).map((c) => c.id);
    expect(on).toEqual(["settings", "emummc", "games_on_card", "saves_backups", "captures", "other"]);
    expect(tileState(cat(p, "sysnand_sd_content"), p, base, needs)).toEqual({ kind: "free", checked: false });
  });

  it("locks the games on the card, with the reason, when the emuMMC is left out", () => {
    const p = plan();
    const choices = toggleCategory(base, cat(p, "emummc"));
    expect(tileState(cat(p, "emummc"), p, choices, needs)).toEqual({ kind: "free", checked: false });
    expect(tileState(cat(p, "games_on_card"), p, choices, needs)).toEqual({ kind: "locked", reason: "needs The emuMMC" });
  });

  it("locks what the chosen layout cannot carry, with the engine's reason", () => {
    const p = plan({ source: "card-main", layout: "C" });
    const choices = { ...base, layout: "C" as const };
    const state = tileState(cat(p, "emummc"), p, choices, needs);
    expect(state).toMatchObject({ kind: "locked" });
    expect((state as { reason: string }).reason).toMatch(/no emuMMC/);
    expect(tileState(cat(p, "games_on_card"), p, choices, needs)).toMatchObject({ kind: "locked" });
  });

  it("lists the games on console storage inside the emuMMC as items that can never be left out one by one", () => {
    const items = cat(plan(), "emummc").items;
    expect(items.length).toBeGreaterThan(0);
    expect(items.every((i) => i.kind === "emummc_game" && !i.selectable)).toBe(true);
  });
});

describe("leaving things out", () => {
  it("leaves a folder out, puts it back, and folds the folders inside it", () => {
    let c = toggleFolder(base, "roms/snes");
    expect(c.skipFolders).toEqual(["roms/snes"]);
    c = toggleFolder(c, "roms");
    expect(c.skipFolders).toEqual(["roms"]);
    expect(toggleFolder(c, "roms/gba").skipFolders).toEqual(["roms"]);
    expect(toggleFolder(c, "roms").skipFolders).toEqual([]);
  });

  it("leaves a game out and puts it back", () => {
    const c = toggleGame(base, "0100a");
    expect(c.skipGames).toEqual(["0100a"]);
    expect(toggleGame(c, "0100a").skipGames).toEqual([]);
  });
});

describe("the Clone button", () => {
  const settled = { stale: false, loading: false, failed: false };

  it("is greyed out whenever the engine says the plan is not executable, and says why", () => {
    expect(cloneButton(plan({ source: "card-main" }), settled)).toEqual({ enabled: false, reason: "noDest" });
    expect(cloneButton(plan({ source: "card-main", to_size: 1000 * GB }), settled)).toEqual({ enabled: false, reason: "noLayout" });
    expect(cloneButton(plan({ source: "card-main", to_size: 64 * GB, layout: "A" }), settled)).toEqual({ enabled: false, reason: "over" });
    expect(cloneButton(plan({ source: "card-main", to_size: 1000 * GB, layout: "A", keep: ["settings"] }), settled)).toEqual({ enabled: false, reason: "refused" });
  });

  it("is enabled only for an executable plan", () => {
    const p = plan({ source: "card-main", to_size: 1000 * GB, layout: "A" });
    expect(p.executable).toBe(true);
    expect(cloneButton(p, settled)).toEqual({ enabled: true, reason: "ready" });
  });

  it("stays grey while the plan on screen is not the plan for the current choices, and after a failure", () => {
    const p = plan({ source: "card-main", to_size: 1000 * GB, layout: "A" });
    expect(cloneButton(p, { ...settled, stale: true }).enabled).toBe(false);
    expect(cloneButton(p, { ...settled, loading: true }).enabled).toBe(false);
    expect(cloneButton(p, { ...settled, failed: true })).toEqual({ enabled: false, reason: "error" });
    expect(cloneButton(null, settled)).toEqual({ enabled: false, reason: "checking" });
  });
});

describe("over the space", () => {
  const over = plan({ source: "card-main", to_size: 128 * GB, layout: "A" });

  it("reads how far over the chosen layout is from the engine's numbers", () => {
    const layout = activeLayout(over, { ...base, layout: "A" });
    expect(layout?.id).toBe("A");
    expect(overBy(layout)).toBe(layout?.fit.overByBytes);
    expect(overBy(layout)).toBeGreaterThan(0);
  });

  it("is zero when it fits and when nothing is known yet", () => {
    const fits = plan({ source: "card-main", to_size: 1000 * GB, layout: "A" });
    expect(overBy(activeLayout(fits, { ...base, layout: "A" }))).toBe(0);
    expect(overBy(activeLayout(plan(), base))).toBe(0);
    expect(overBy(undefined)).toBe(0);
  });

  it("describes the space for the shared bar: needed against what the new card has room for, the overflow in red", () => {
    const layout = activeLayout(over, { ...base, layout: "A" });
    const check = spaceCheckOf(layout);
    expect(check).toMatchObject({ neededBytes: layout?.fit.neededBytes, freeBytes: layout?.fit.freeBytes, overByBytes: layout?.fit.overByBytes, fits: false, suggestions: [] });
    expect(spaceCheckOf(activeLayout(plan(), base))).toBeNull();
  });

  it("shows only what the engine adds after the sentence the bar already says", () => {
    const layout = activeLayout(over, { ...base, layout: "A" });
    expect(layout?.fit.reason).toContain("Too much space needed");
    expect(reasonExtra(layout?.fit.reason ?? null)).toMatch(/^The emuMMC partition alone takes/);
    expect(reasonExtra("Too much space needed: the selection needs 5.0 GB but the new card has room for 1.0 GB, so it is over by 4.0 GB.")).toBeNull();
    expect(reasonExtra("This card is too small for this layout: x")).toBe("This card is too small for this layout: x");
    expect(reasonExtra(null)).toBeNull();
  });
});

describe("Leave out X to make it fit", () => {
  const over = plan({ source: "card-main", to_size: 256 * GB, layout: "A" });
  const layout = activeLayout(over, { ...base, layout: "A" });

  it("offers the engine's suggestions for the chosen layout", () => {
    const list = suggestionsFor(over, layout);
    expect(list.length).toBeGreaterThan(0);
    expect(list.every((d) => d.freesBytes > 0)).toBe(true);
  });

  it("unticks a whole category", () => {
    const next = applyDeselect(base, { kind: "category", id: "games_on_card", label: "Games on the memory card", category: "games_on_card", freesBytes: 1 });
    expect(next.overrides).toEqual({ games_on_card: false });
    expect(next.skipGames).toEqual([]);
  });

  it("leaves one game or one folder out, once", () => {
    const game = applyDeselect(base, { kind: "game", id: "0100a", label: "G", category: "games_on_card", freesBytes: 1 });
    expect(game.skipGames).toEqual(["0100a"]);
    expect(applyDeselect(game, { kind: "game", id: "0100a", label: "G", category: "games_on_card", freesBytes: 1 }).skipGames).toEqual(["0100a"]);
    const folder = applyDeselect(base, { kind: "folder", id: "roms", label: "roms", category: "other", freesBytes: 1 });
    expect(folder.skipFolders).toEqual(["roms"]);
    expect(applyDeselect(folder, { kind: "folder", id: "roms", label: "roms", category: "other", freesBytes: 1 }).skipFolders).toEqual(["roms"]);
  });

  it("makes it fit: following the first suggestion shrinks what is needed by about what it said it frees", () => {
    const first = suggestionsFor(over, layout)[0];
    const choices = applyDeselect({ ...base, layout: "A" as const }, first);
    const request = buildCloneRequest({ ...choices, destGb: 256 }, over);
    const after = mapClonePlan(mockClonePlan({ source: request!.source, to_size: 256 * GB, layout: "A", keep: request!.keep, skip_game: request!.skipGames, skip_folder: request!.skipFolders }, cards));
    const a = after.layouts[0];
    const before = over.layouts[0];
    expect(a.fit.neededBytes).toBeLessThan(before.fit.neededBytes);
    expect(before.fit.neededBytes - a.fit.neededBytes).toBeGreaterThan(first.freesBytes * 0.9);
  });

  it("can follow the suggestions until the plan can be carried out", () => {
    let choices: CloneChoices = { ...base, layout: "A", destGb: 256 };
    let current = over;
    for (let i = 0; i < 4 && !current.executable; i += 1) {
      const next = suggestionsFor(current, activeLayout(current, choices))[0];
      if (!next) break;
      choices = applyDeselect(choices, next);
      const request = buildCloneRequest(choices, current)!;
      current = mapClonePlan(mockClonePlan({ source: request.source, to_size: 256 * GB, layout: "A", keep: request.keep, skip_game: request.skipGames, skip_folder: request.skipFolders }, cards));
    }
    expect(current.executable).toBe(true);
  });
});

describe("what a plan keeps", () => {
  it("counts a category as kept by the layout being viewed", () => {
    const p = plan();
    expect([...keptCategories(p, { ...base, layout: "C" })].sort()).toEqual(["captures", "homebrew_system", "other", "saves_backups", "settings"]);
    expect([...keptCategories(p, base)].sort()).toEqual(["captures", "emummc", "games_on_card", "homebrew_system", "other", "saves_backups", "settings"]);
  });
});

describe("the five steps of Clone card", () => {
  const button = (enabled: boolean, reason: "ready" | "over" | "checking" = enabled ? "ready" : "over") => ({ enabled, reason });
  const from = { ...EMPTY_CHOICES, source: "card-main" };

  it("keeps each step closed until what it needs is chosen, and the review closed until the engine says the plan can be carried out", () => {
    expect(nextBlock("from", EMPTY_CHOICES, button(false))).toBe("noSource");
    expect(nextBlock("from", from, button(false))).toBeNull();
    expect(nextBlock("to", { ...from, destMode: "card", destCardId: null }, button(false))).toBe("noDest");
    expect(nextBlock("to", { ...from, destMode: "card", destCardId: "card-test" }, button(false))).toBeNull();
    expect(nextBlock("to", { ...from, destMode: "size", destGb: null }, button(false))).toBe("noDest");
    expect(nextBlock("to", { ...from, destMode: "size", destGb: 256 }, button(false))).toBeNull();
    expect(nextBlock("parts", from, button(false, "over"))).toBe("over");
    expect(nextBlock("parts", from, button(false, "checking"))).toBe("checking");
    expect(nextBlock("parts", from, button(true))).toBeNull();
    expect(CLONE_STEPS).toEqual(["from", "to", "parts", "review", "result"]);
  });

  it("offers only other, writable cards as the new card and lists the main card apart as never written to", () => {
    const card = (id: string, label: string, writable: boolean, reason?: string): CardInfo => ({ id, label, role: "memory_card", sizeBytes: 1, freeBytes: 1, health: "ok", writable, reason });
    const cards = [card("a", "SWITCH SD", false, "main"), card("b", "SWITCHTEST", true), card("c", "NEWCARD", true)];
    expect(destinationChoices(cards, "b").offered.map((c) => c.id)).toEqual(["c"]);
    expect(destinationChoices(cards, "b").refused.map((c) => c.id)).toEqual(["a"]);
    // The main card as the source is the card being copied, not a refused destination.
    expect(destinationChoices(cards, "a").refused).toEqual([]);
    expect(destinationChoices(cards, "a").offered.map((c) => c.id)).toEqual(["b", "c"]);
  });
});
