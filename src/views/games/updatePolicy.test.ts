// @vitest-environment jsdom
// ./src/views/games/updatePolicy.test.ts
/** The saved update settings reach the plan the same way from every screen, and the mock keeps big updates for the person's say-so. */
import { beforeEach, describe, expect, it } from "vitest";
import { createMockApi } from "../../api/mockApi";
import { loadPolicy, policyOptions, savePolicy } from "./updatePolicy";

beforeEach(() => window.localStorage.clear());

describe("update policy", () => {
  it("starts with extras on and a 2 GB question, and remembers a change", () => {
    expect(policyOptions(loadPolicy())).toEqual({ extras: true, skipOverBytes: 2_000_000_000 });
    savePolicy({ extras: false, skipBig: false });
    expect(policyOptions(loadPolicy())).toEqual({ extras: false, skipOverBytes: null });
  });

  it("includes the big ones once the person says so", () => {
    expect(policyOptions({ extras: true, skipBig: true }, true).skipOverBytes).toBeNull();
  });

  it("leaves updates over the limit out and counts them", async () => {
    const api = createMockApi({ delayMs: 0, extraCards: true });
    const all = await api.planUpdates("card-test");
    expect(all.plan.items.length).toBeGreaterThan(0);
    const smallest = Math.min(...all.plan.items.map((i) => i.sizeBytes));
    const limited = await api.planUpdates("card-test", [], { skipOverBytes: smallest });
    expect(limited.skippedBig).toBe(all.plan.items.filter((i) => i.sizeBytes > smallest).length);
    expect(limited.plan.items.length + (limited.skippedBig ?? 0)).toBe(all.plan.items.length);
  });

  it("leaves out the updates the card has no room for and counts them with the room they need (opt-in in the mock, like the engine)", async () => {
    const all = await createMockApi({ delayMs: 0 }).planUpdates("card-test");
    const sizes = all.plan.items.map((i) => i.sizeBytes);
    const biggest = Math.max(...sizes);
    // Room for everything but the biggest one.
    const free = sizes.reduce((sum, s) => sum + s, 0) - biggest;
    const api = createMockApi({ delayMs: 0, freeBytes: free, leaveOutNoRoom: true });
    const result = await api.planUpdates("card-test");
    expect(result.skippedNoSpace?.count).toBeGreaterThan(0);
    expect(result.plan.items.length + (result.skippedNoSpace?.count ?? 0)).toBe(all.plan.items.length);
    expect(result.plan.space?.fits).toBe(true);
    expect(result.skippedNoSpace?.bytes).toBe(sizes.reduce((sum, s) => sum + s, 0) - result.plan.bytesAdded);
    // With plenty of room nothing is left out, and the answer has the same shape.
    expect((await createMockApi({ delayMs: 0, leaveOutNoRoom: true }).planUpdates("card-test")).skippedNoSpace).toEqual({ count: 0, bytes: 0 });
    expect((await createMockApi({ delayMs: 0 }).planUpdates("card-test")).skippedNoSpace).toEqual({ count: 0, bytes: 0 });
  });
});
