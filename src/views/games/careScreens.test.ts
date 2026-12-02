// @vitest-environment jsdom
// ./src/views/games/careScreens.test.ts
/** The pure parts of the card-care screens: what Make room says it can free, and how Card health splits its findings into three numbers. */
import { describe, expect, it } from "vitest";
import type { Advice, HealthFinding } from "../../api/types";
import { splitFindings } from "./CardHealthView";
import { freeableBytes } from "./MakeRoomView";

const advice = (kind: Advice["kind"], savesBytes: number): Advice => ({ id: kind, kind, gameIds: [], savesBytes });
const finding = (id: string, severity: HealthFinding["severity"]): HealthFinding => ({ id, code: id, severity });

describe("Make room", () => {
  it("adds up what the ideas free, and leaves out the one that counts folders and the one that frees nothing", () => {
    expect(freeableBytes([advice("big_unplayed", 1000), advice("leftovers", 500), advice("duplicate", 250)])).toBe(1750);
    expect(freeableBytes([advice("folders", 4), advice("balance", 99)])).toBe(0);
    expect(freeableBytes([])).toBe(0);
  });
});

describe("Card health", () => {
  it("splits findings into passed, worth a look (notes, ideas, warnings) and to fix, keeping their order", () => {
    const split = splitFindings([finding("a", "warning"), finding("b", "ok"), finding("c", "problem"), finding("d", "advice"), finding("e", "info")]);
    expect(split.good.map((f) => f.id)).toEqual(["b"]);
    expect(split.look.map((f) => f.id)).toEqual(["a", "d", "e"]);
    expect(split.problems.map((f) => f.id)).toEqual(["c"]);
  });
});
