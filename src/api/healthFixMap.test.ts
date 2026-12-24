// ./src/api/healthFixMap.test.ts
/** The engine's `fix_kind`, `fix_ids` and the card's removable empty folders, as the screens read them (docs/API_SURFACE.md, Card health). */
import { describe, expect, it } from "vitest";
import { mapFinding, mapHealth, mapSpaceReport, SAFE_FIX_ID } from "./realMap";
import type { RustFinding, RustHealth } from "./realMap";

const base: RustFinding = { code: "empty_folders", severity: "info", title: "x", what_happened: "a", still_safe: "b", what_to_do: "c" };

describe("mapping the fix a finding offers", () => {
  it("carries fix_kind and fix_ids through", () => {
    const archived = mapFinding({ ...base, code: "archived_entries", fix_kind: "archived_entries", fix_ids: ["0100aaaa00000000", "0100bbbb00000000"], count: 46, fix_count: 46 }, 0);
    expect(archived.fixKind).toBe("archived_entries");
    expect(archived.fixIds).toEqual(["0100aaaa00000000", "0100bbbb00000000"]);
    expect(archived.fixCount).toBe(46);
    expect(archived.fixId).toBeUndefined();
    expect(mapFinding({ ...base, fix_kind: "card_tidy", fix_count: 25 }, 1)).toMatchObject({ fixKind: "card_tidy", fixCount: 25, fixId: undefined, fixIds: undefined });
    expect(mapFinding({ ...base, code: "signature_patches", fix_kind: "static_patches" }, 2).fixKind).toBe("static_patches");
  });

  it("keeps the console clean-up for safe_fix (its own fix id) and offers nothing for a kind it does not know", () => {
    expect(mapFinding({ ...base, safe_fix: true, fix_kind: "console_tidy" }, 0)).toMatchObject({ fixKind: "console_tidy", fixId: SAFE_FIX_ID });
    // An engine from before fix_kind: safe_fix is the console clean-up.
    expect(mapFinding({ ...base, safe_fix: true }, 0)).toMatchObject({ fixKind: "console_tidy", fixId: SAFE_FIX_ID });
    expect(mapFinding({ ...base }, 0).fixKind).toBeUndefined();
    expect(mapFinding({ ...base, fix_kind: "something_new" }, 0).fixKind).toBeUndefined();
    expect(mapFinding({ ...base, fix_kind: "something_new", safe_fix: true }, 0).fixId).toBeUndefined();
    expect(mapFinding({ ...base, fix_kind: "archived_entries", fix_ids: [] }, 0).fixIds).toBeUndefined();
  });

  it("reads the card's removable empty folders, and says 0 for an engine that does not count them", () => {
    const report: RustHealth = { overall: "needs_attention", headline: "", findings: [], tidy: { empty_folders_found: 135, empty_folders_removable: 110, empty_folders_removable_on_card: 25, archive_markers: 0 } };
    expect(mapHealth(report).tidy).toEqual({ emptyFoldersFound: 135, emptyFoldersRemovable: 110, emptyFoldersRemovableOnCard: 25, archiveMarkers: 0 });
    const old: RustHealth = { ...report, tidy: { empty_folders_found: 135, empty_folders_removable: 110, archive_markers: 0 } };
    expect(mapHealth(old).tidy?.emptyFoldersRemovableOnCard).toBe(0);
    // Make room's row says where the others are removed.
    expect(mapSpaceReport(report, new Map(), { total: 1, free: 1 }).leftovers[0]).toMatchObject({ kind: "empty_folders", count: 135, removable: 110, removableOnCard: 25 });
  });
});
