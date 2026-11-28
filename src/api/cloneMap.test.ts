// ./src/api/cloneMap.test.ts
/** Tests for the clone plan mapping: the engine's JSON to the UI model, the request to the engine's field names, the errors in three parts. */
import { describe, expect, it } from "vitest";
import { t } from "../i18n";
import type { StringKey } from "../i18n";
import { mapClonePlan, toRustCloneRequest } from "./cloneMap";
import type { RustClonePlan, RustCloneRequest } from "./cloneMap";
import { mockClonePlan } from "./cloneMock";
import { mapCloneError } from "./errors";
import { buildCards } from "./mockData";

const GB = 1_000_000_000;

/** A small plan written the way the engine writes it (docs/API_SURFACE.md): one category of each kind that needs mapping. */
const engine: RustClonePlan = {
  version: 1,
  source: { kind: "card", label: "SWITCH SD", size_bytes: 512 * GB, is_main_card: true, has_emummc: true, emummc: { kind: "partition", raw_partition_bytes: 58 * GB, system_software: "23.5.0" }, used_bytes: 400 * GB, files: 9000 },
  destination: { kind: "size", label: null, size_bytes: 128 * GB, note: null },
  layouts: [
    {
      id: "A",
      name: "partition",
      label: "A card like yours",
      plain_summary: "The same layout as a Hekate-made card.",
      available: true,
      unavailable_reason: null,
      recommended: true,
      carries: ["The emuMMC"],
      does_not_carry: ["The console's own internal storage (it is never copied)"],
      fit: { needed_bytes: 460 * GB, free_bytes: 124 * GB, over_by_bytes: 336 * GB, fits: false, reason: "Too much space needed: the selection needs 460 GB but the new card has room for 124 GB, so it is over by 336 GB.", minimum_needed_bytes: 61 * GB },
      warnings: [],
      deselect_to_fit: [{ kind: "category", id: "games_on_card", label: "Games on the memory card", category: "games_on_card", frees_bytes: 264 * GB }],
    },
  ],
  categories: [
    { id: "homebrew_system", label: "Homebrew and system files", explanation: "x", bytes: 2 * GB, count: 2300, files: 2300, present: true, selectable: false, selected_by_default: true, selected: true, selected_bytes: 2 * GB, requires: [], carried_by: ["A", "B", "C"], items: [{ id: "folder:atmosphere", kind: "folder", label: "atmosphere", path: "atmosphere", bytes: GB, count: 10, selectable: true, skipped: false, children: [{ path: "atmosphere/contents", bytes: GB / 2, count: 4, skipped: false }] }], more: { count: 0, bytes: 0 } },
    { id: "emummc", label: "The emuMMC", explanation: "y", bytes: 58 * GB, count: 10, selectable: true, selected_by_default: true, selected: true, requires: [], carried_by: ["A", "B"], items: [{ id: "emummc_game:0100", kind: "emummc_game", label: "Game on console storage", application_id: "0100", bytes: 4 * GB, count: 1, selectable: true, skipped: false, details: { has_update: true, dlc_count: 2 } }] },
    { id: "games_on_card", label: "Games on the memory card", explanation: "z", bytes: 264 * GB, count: 26, selectable: true, selected_by_default: true, selected: true, requires: ["emummc"], carried_by: ["A", "B"], unavailable_reason: null, items: [{ id: "game:0100abcd", kind: "game", label: "Treasure Tides", application_id: "0100abcd", bytes: 5 * GB, count: 12, selectable: true, skipped: false }] },
  ],
  selection: { layout: null, viewed_layout: "A", keep: ["homebrew_system", "emummc", "games_on_card"] },
  deselect_to_fit: [{ kind: "game", id: "0100abcd", label: "Treasure Tides", category: "games_on_card", frees_bytes: 5 * GB }],
  executable: false,
  refusals: [{ code: "no_layout", message: "Choose how the new card is laid out." }, { code: "does_not_fit", message: "Too much space needed" }],
  plan_hash: "00aa11bb22cc33dd",
};

describe("clone plan mapping", () => {
  it("maps the engine's snake_case plan to the UI model", () => {
    const plan = mapClonePlan(engine);
    expect(plan.source).toMatchObject({ kind: "card", label: "SWITCH SD", isMainCard: true, hasEmummc: true, emummcKind: "partition", emummcBytes: 58 * GB, systemSoftware: "23.5.0" });
    expect(plan.destination).toMatchObject({ kind: "size", sizeBytes: 128 * GB });
    expect(plan.layouts[0]).toMatchObject({ id: "A", recommended: true, plainSummary: "The same layout as a Hekate-made card." });
    expect(plan.layouts[0].fit).toMatchObject({ neededBytes: 460 * GB, freeBytes: 124 * GB, overByBytes: 336 * GB, fits: false, minimumNeededBytes: 61 * GB });
    expect(plan.layouts[0].deselectToFit[0]).toEqual({ kind: "category", id: "games_on_card", label: "Games on the memory card", category: "games_on_card", freesBytes: 264 * GB });
    expect(plan.selection).toMatchObject({ layout: null, viewedLayout: "A" });
    expect(plan.executable).toBe(false);
    expect(plan.refusals.map((r) => r.code)).toEqual(["no_layout", "does_not_fit"]);
    expect(plan.planHash).toBe("00aa11bb22cc33dd");
  });

  it("keeps the facts a tile needs: locks, requirements, items and details", () => {
    const [brew, emummc, games] = mapClonePlan(engine).categories;
    expect(brew).toMatchObject({ selectable: false, carriedBy: ["A", "B", "C"], count: 2300 });
    expect(brew.items[0].children).toEqual([{ path: "atmosphere/contents", bytes: GB / 2, count: 4, skipped: false }]);
    expect(games.requires).toEqual(["emummc"]);
    expect(games.items[0]).toMatchObject({ kind: "game", applicationId: "0100abcd", selectable: true });
    expect(emummc.carriedBy).toEqual(["A", "B"]);
  });

  it("never lets a game on console storage inside the emuMMC be left out on its own, whatever the engine says", () => {
    const item = mapClonePlan(engine).categories[1].items[0];
    expect(item).toMatchObject({ kind: "emummc_game", selectable: false, hasUpdate: true, dlcCount: 2 });
  });

  it("treats a plan without a destination as unknown space (fits null), not as a yes or a no", () => {
    const raw = { ...engine, layouts: [{ ...engine.layouts[0], fit: { needed_bytes: 5 * GB, free_bytes: null, over_by_bytes: null, fits: null, reason: null } }], destination: { kind: "none" } };
    const plan = mapClonePlan(raw);
    expect(plan.layouts[0].fit).toMatchObject({ freeBytes: null, overByBytes: null, fits: null });
    expect(plan.destination.kind).toBe("none");
  });
});

describe("clone request", () => {
  it("leaves out everything that was not chosen so the engine's defaults apply", () => {
    expect(toRustCloneRequest({ source: "card:SWITCH SD", destination: { kind: "none" }, skipGames: [], skipFolders: [] })).toEqual({ source: "card:SWITCH SD" });
  });

  it("writes the field names of ClonePlanRequest: a card by `to`, a size by `to_size`, the left-out lists as skip_game and skip_folder", () => {
    expect(toRustCloneRequest({ source: "card:A", destination: { kind: "card", cardId: "card:B" }, layout: "B", keep: ["emummc"], skipGames: ["0100abcd"], skipFolders: ["roms"], marginPercent: 5, clusterKib: 32 })).toEqual({
      source: "card:A",
      to: "card:B",
      layout: "B",
      keep: ["emummc"],
      skip_game: ["0100abcd"],
      skip_folder: ["roms"],
      margin_percent: 5,
      cluster_kib: 32,
    });
    expect(toRustCloneRequest({ source: "card:A", destination: { kind: "size", bytes: 127_999_999_999.6 }, skipGames: [], skipFolders: [] })).toEqual({ source: "card:A", to_size: 128_000_000_000 });
  });

  it("is an empty keep list, not the defaults, when the person unticked everything they could", () => {
    expect(toRustCloneRequest({ source: "card:A", destination: { kind: "none" }, keep: [], skipGames: [], skipFolders: [] }).keep).toEqual([]);
  });
});

describe("clone errors", () => {
  it("gives the main card as a destination and the same card twice their own three-part sentences", () => {
    const main = mapCloneError({ code: "refused", message: "The main card (SWITCH SD) is never offered as a clone destination. It can be chosen only in an Advanced step.", hint: "choose another card" });
    expect(main.kind).toBe("clone_main_card");
    expect(main.detail).toContain("never offered as a clone destination");
    expect(mapCloneError({ code: "refused", message: "The destination is the same card as the source: a clone copies from one card to another." }).kind).toBe("clone_same_card");
    for (const kind of ["clone_main_card", "clone_same_card"]) {
      for (const part of ["what", "safe", "next"]) {
        const key = `error.${kind}.${part}` as StringKey;
        expect(t(key), key).not.toBe(key);
      }
    }
  });

  it("leaves every other failure to the usual mapping", () => {
    expect(mapCloneError({ code: "refused", message: "the image has no FAT32 data partition" }).kind).toBe("refused");
    expect(mapCloneError({ code: "not_found", message: 'No attached USB card has a partition labelled "X"' }).kind).toBe("card_removed");
    expect(mapCloneError({ code: "invalid_argument", message: "`x` is not a category" }).kind).toBe("invalid");
    expect(mapCloneError({ code: "busy", message: "busy" }).kind).toBe("busy");
    expect(mapCloneError({ code: "cancelled", message: "stopped" }).kind).toBe("cancelled");
  });
});

describe("the mock engine answers like the real one", () => {
  const cards = buildCards();
  const ask = (extra: Partial<RustCloneRequest>) => mapClonePlan(mockClonePlan({ ...extra, source: extra.source ?? "card-main" }, cards));

  it("describes a 512 GB card with an emuMMC: eight categories in screen order, three layouts, A suggested", () => {
    const plan = ask({});
    expect(plan.categories.map((c) => c.id)).toEqual(["homebrew_system", "settings", "emummc", "games_on_card", "saves_backups", "captures", "sysnand_sd_content", "other"]);
    expect(plan.layouts.map((l) => [l.id, l.recommended])).toEqual([["A", true], ["B", false], ["C", false]]);
    expect(plan.source).toMatchObject({ isMainCard: true, emummcKind: "partition" });
    expect(plan.executable).toBe(false);
    expect(plan.refusals.map((r) => r.code).sort()).toEqual(["no_destination", "no_layout"]);
    expect(plan.layouts[0].fit.fits).toBeNull();
  });

  it("says how far over a too-small destination is, with what to leave out, and is not executable", () => {
    const plan = ask({ to_size: 128 * GB, layout: "A" });
    const a = plan.layouts[0];
    expect(a.fit.fits).toBe(false);
    expect(a.fit.overByBytes).toBeGreaterThan(0);
    expect(a.fit.reason).toContain("Too much space needed");
    expect(a.deselectToFit.length).toBeGreaterThan(0);
    expect(plan.executable).toBe(false);
    expect(plan.refusals.map((r) => r.code)).toContain("does_not_fit");
  });

  it("is executable when a layout and a destination are chosen and it fits", () => {
    const plan = ask({ to_size: 1000 * GB, layout: "A" });
    expect(plan.executable).toBe(true);
    expect(plan.refusals).toEqual([]);
  });

  it("refuses the main card as a destination and the same card twice, with the engine's words", () => {
    expect(() => mockClonePlan({ source: "card-test", to: "card-main" }, cards)).toThrow(/never offered as a clone destination/);
    expect(() => mockClonePlan({ source: "card-test", to: "card-test" }, cards)).toThrow(/same card as the source/);
  });

  it("offers only the files-only layout for a card without an emuMMC", () => {
    const plan = mapClonePlan(mockClonePlan({ source: "card-test", to_size: 64 * GB }, cards));
    expect(plan.layouts.map((l) => [l.id, l.available])).toEqual([["A", false], ["B", false], ["C", true]]);
    expect(plan.layouts[0].unavailableReason).toBeTruthy();
    expect(plan.layouts.find((l) => l.recommended)?.id).toBe("C");
  });
});
