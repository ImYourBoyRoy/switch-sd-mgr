// @vitest-environment jsdom
// ./src/api/realApi.check.test.ts
/** "Check my games" through the real adapter against a scripted Tauri `invoke`: the command and its arguments, the progress as the shared panel reads it, and the answer. */
import { beforeEach, describe, expect, it, vi } from "vitest";

type Handler = (args: Record<string, unknown>) => unknown;
const calls: Array<{ command: string; args: Record<string, unknown> }> = [];
let handlers: Record<string, Handler> = {};
let progressHandler: ((event: { payload: unknown }) => void) | null = null;

vi.mock("@tauri-apps/api/core", () => ({
  invoke: async (command: string, args: Record<string, unknown> = {}) => {
    calls.push({ command, args });
    const handler = handlers[command];
    if (!handler) throw { code: "internal", message: `no handler for ${command}`, hint: null };
    const result = handler(args);
    if (typeof result === "object" && result !== null && "__reject" in result) throw (result as { __reject: unknown }).__reject;
    return result;
  },
}));
vi.mock("@tauri-apps/api/event", () => ({
  listen: async (_name: string, cb: (event: { payload: unknown }) => void) => {
    progressHandler = cb;
    return () => {
      progressHandler = null;
    };
  },
}));

import type { JobProgress } from "./types";
import { UiErrorException } from "./gamesApi";
import { createRealApi } from "./realApi";

const callOf = (command: string) => calls.find((c) => c.command === command);
const RUST = {
  card: "SWITCHTEST",
  checked_at: "2026-12-23T10:00:00Z",
  scope: "all",
  overall: "problem",
  headline: "One game has a damaged file",
  games: [
    { application_id: "0100aaaa00000000", name: "Treasure Tides", version: "1.0.2", status: "damaged", storage: "memory card", files_checked: 3, files_total: 3, bytes_checked: 3_000_000, problems: [{ content_id: "0100aaaa0000b001", kind: "add_on", what: "does_not_match", bytes: 1000 }], what_happened: "w", still_safe: "s", what_to_do: "d" },
    { application_id: "0100bbbb00000000", name: null, version: null, status: "good", storage: "both", files_checked: 1, files_total: 1, bytes_checked: 5, problems: [] },
  ],
  totals: { games: 2, good: 1, damaged: 1, incomplete: 0, unreadable: 0, archived: 0, not_checked: 0, files: 4, bytes: 3_000_005 },
  unchecked: [],
};

beforeEach(() => {
  calls.length = 0;
  progressHandler = null;
  handlers = {};
});

describe("checkGames", () => {
  it("asks the engine to check the card by its name, all games when none are named, and maps the answer into the screens' shapes", async () => {
    handlers.cmd_games_check = () => RUST;
    const check = await createRealApi().checkGames("card:SWITCHTEST");
    expect(callOf("cmd_games_check")?.args).toEqual({ target: { image: "card:SWITCHTEST" } });
    expect(check).toMatchObject({ card: "SWITCHTEST", checkedAt: "2026-12-23T10:00:00Z", scope: "all", overall: "problem", totals: { good: 1, damaged: 1, notChecked: 0, bytes: 3_000_005 } });
    expect(check.games[0]).toEqual({ applicationId: "0100aaaa00000000", name: "Treasure Tides", version: "1.0.2", status: "damaged", storage: "card", filesChecked: 3, filesTotal: 3, bytesChecked: 3_000_000, problems: [{ contentId: "0100aaaa0000b001", kind: "add_on", what: "does_not_match", bytes: 1000 }], whatHappened: "w", stillSafe: "s", whatToDo: "d" });
    expect(check.games[1]).toMatchObject({ name: null, version: null, storage: "both", whatHappened: null });
  });

  it("sends only the games it was asked about", async () => {
    handlers.cmd_games_check = () => ({ ...RUST, scope: "some" });
    const check = await createRealApi().checkGames("card:SWITCHTEST", ["0100aaaa00000000"]);
    expect(callOf("cmd_games_check")?.args).toEqual({ target: { image: "card:SWITCHTEST" }, only: ["0100aaaa00000000"] });
    expect(check.scope).toBe("some");
    calls.length = 0;
    await createRealApi().checkGames("card:SWITCHTEST", []);
    expect(callOf("cmd_games_check")?.args).not.toHaveProperty("only");
  });

  it("streams bytes read of all bytes, the game in hand and the games done, in the numbers the shared progress panel reads", async () => {
    handlers.cmd_games_check = async () => {
      progressHandler?.({ payload: { stage: "check", message: "Checking Treasure Tides", done: 500, total: 2000, found: { games_done: 0, games_total: 2 } } });
      progressHandler?.({ payload: { stage: "check", message: "Checking Pony Valley", done: 1500, total: 2000, found: { games_done: 1, games_total: 2 } } });
      return RUST;
    };
    const events: JobProgress[] = [];
    await createRealApi().checkGames("card:SWITCHTEST", undefined, (e) => events.push(e));
    expect(events).toHaveLength(2);
    expect(events[0]).toMatchObject({ stage: "check", message: "Checking Treasure Tides", done: 500, total: 2000, found: { games_done: 0, games_total: 2, bytes: 500, bytes_total: 2000 } });
    expect(events[1].found).toEqual({ games_done: 1, games_total: 2, bytes: 1500, bytes_total: 2000 });
  });

  it("rejects a stopped check with the usual cancelled error, and any other refusal in its three parts", async () => {
    handlers.cmd_games_check = () => ({ __reject: { code: "cancelled", message: "stopped", hint: null } });
    await expect(createRealApi().checkGames("card:SWITCHTEST")).rejects.toMatchObject({ error: { kind: "cancelled" } });
    handlers.cmd_games_check = () => ({ __reject: { code: "busy", message: "another job", hint: null } });
    const failure = await createRealApi().checkGames("card:SWITCHTEST").catch((e: unknown) => e);
    expect(failure).toBeInstanceOf(UiErrorException);
    expect((failure as UiErrorException).error.kind).toBe("busy");
  });

  it("waits its turn behind other heavy work (the engine runs one thing at a time)", async () => {
    const order: string[] = [];
    let release: () => void = () => undefined;
    handlers.cmd_games_card_health = () => new Promise<unknown>((resolve) => (release = () => (order.push("health done"), resolve({ overall: "good", findings: [], not_checked: [] }))));
    handlers.cmd_games_check = () => (order.push("check starts"), RUST);
    const api = createRealApi();
    const health = api.cardHealth("card:SWITCHTEST");
    const check = api.checkGames("card:SWITCHTEST");
    await new Promise((r) => setTimeout(r, 20));
    expect(order).toEqual([]);
    release();
    await Promise.all([health, check]);
    expect(order).toEqual(["health done", "check starts"]);
  });
});
