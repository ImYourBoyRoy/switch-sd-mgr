// ./src/lib/gamesIntent.test.ts
/** The request that moves the person to the Games screen with the Archived list on: taken once, heard by a screen that is already open, forgotten when nobody takes it. */
import { afterEach, describe, expect, it, vi } from "vitest";
import { requestGamesIntent, subscribeGamesIntent, takeGamesIntent, waitingGamesIntent } from "./gamesIntent";

afterEach(() => void takeGamesIntent());

describe("gamesIntent", () => {
  it("is taken once", () => {
    requestGamesIntent("archived");
    expect(waitingGamesIntent()).toBe("archived");
    expect(takeGamesIntent()).toBe("archived");
    expect(takeGamesIntent()).toBeNull();
  });

  it("is heard by a screen that is open, and by one that opens later", () => {
    const heard = vi.fn();
    const stop = subscribeGamesIntent(heard);
    requestGamesIntent("archived");
    expect(heard).toHaveBeenCalledTimes(1);
    stop();
    const late = vi.fn();
    const stopLate = subscribeGamesIntent(late);
    expect(late).toHaveBeenCalledTimes(1);
    stopLate();
  });

  it("is forgotten after a few seconds, so an old request never changes the screen by surprise", () => {
    requestGamesIntent("archived");
    expect(takeGamesIntent(Date.now() + 60_000)).toBeNull();
  });
});
