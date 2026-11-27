// ./src/utils/diff.test.ts
/**
 * Verifies the pure configuration diff helpers used by the review UI.
 * Run with `npm run test:frontend`; the tests have no filesystem or Tauri side effects.
 */
import { describe, expect, it } from "vitest";
import { buildStructuredConfigChanges, buildTextDiff } from "./diff";

describe("buildTextDiff", () => {
  it("classifies unchanged, changed, added, and removed lines", () => {
    expect(buildTextDiff("same\nold", "same\nnew\nadded")).toEqual([
      { kind: "same", before: "same", after: "same" },
      { kind: "change", before: "old", after: "new" },
      { kind: "add", after: "added" },
    ]);
    expect(buildTextDiff("removed", "")).toEqual([
      { kind: "change", before: "removed", after: "" },
    ]);
  });
});

describe("buildStructuredConfigChanges", () => {
  it("returns only changed current keys in current section order", () => {
    const original = {
      path: "config.ini",
      sections: {
        system: {
          keep: { value: "1", value_type: "int", enabled: true },
          change: { value: "old", value_type: "string", enabled: true },
        },
      },
      sections_order: ["system"],
    };
    const current = {
      path: "config.ini",
      sections: {
        system: {
          keep: { value: "1", value_type: "int", enabled: true },
          change: { value: "new", value_type: "string", enabled: true },
          added: { value: "yes", value_type: "bool", enabled: true },
        },
      },
      sections_order: ["system"],
    };

    expect(buildStructuredConfigChanges(original, current)).toEqual([
      {
        section: "system",
        key: "change",
        previous: "old",
        next: "new",
        valueType: "string",
      },
      {
        section: "system",
        key: "added",
        previous: "",
        next: "yes",
        valueType: "bool",
      },
    ]);
  });
});
