// @vitest-environment jsdom
// ./src/views/homebrew/homebrew.test.tsx
/**
 * The Homebrew screen against the mock engine: what is on the card by what the card's files say (never "installed 0 of 48"), the sections a person
 * reads, one filled button, the same plan, work, result and Undo as My SD, a look-only main card, search, and where updates come from.
 */
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { t } from "../../i18n";
import { GamesApiProvider } from "../../api/gamesApi";
import type { GamesApi } from "../../api/gamesApi";
import { createMockApi } from "../../api/mockApi";
import type { MockOptions } from "../../api/mockApi";
import type { CarePlanRequest } from "../../api/careTypes";
import { ToastProvider } from "../../components/kit";
import { GamesProvider } from "../games/GamesContext";
import { HomebrewView } from "./HomebrewView";

function Providers({ api, children }: { api: GamesApi; children: ReactNode }) {
  return (
    <GamesApiProvider api={api}>
      <ToastProvider>
        <GamesProvider>{children}</GamesProvider>
      </ToastProvider>
    </GamesApiProvider>
  );
}

const mock = (options: MockOptions = {}) => createMockApi({ delayMs: 0, extraCards: true, ...options });
const view = (api: GamesApi, openSystem: () => void = () => undefined) =>
  render(
    <Providers api={api}>
      <HomebrewView openSystem={openSystem} />
    </Providers>,
  );
const choose = (cardId: string) => window.localStorage.setItem("ssm.selectedCard", cardId);
const section = async (name: string) => within(await screen.findByRole("region", { name }));

beforeEach(() => window.localStorage.clear());
afterEach(cleanup);

describe("what is on the card", () => {
  it("lists the card's homebrew by its own files in sections with real names and counts, and never a manifest count", async () => {
    choose("card-test");
    view(mock());
    expect(await screen.findByRole("heading", { level: 1, name: t("homebrew.title") })).toBeTruthy();
    // Atmosphere is behind and so are sys-patch and Ultrahand.
    const updates = await section(t("homebrew.section.updates", { count: 3 }));
    for (const name of ["Atmosphere", "sys-patch", "Ultrahand"]) expect(updates.getByText(name)).toBeTruthy();
    // Two have an unclear version (the versions cannot be put in order, or cannot be read); nothing is claimed.
    const look = await section(t("homebrew.section.unclear", { count: 2 }));
    expect(look.getByText("JKSV")).toBeTruthy();
    expect(look.getByText("sys-clk")).toBeTruthy();
    // Installed: Hekate, six apps that are up to date and one that is newer than the lists.
    expect((await section(t("homebrew.section.installed", { count: 8 }))).getByText("Checkpoint")).toBeTruthy();
    // On the card but in no list: said so.
    const byHand = await section(t("homebrew.section.byHand", { count: 1 }));
    expect(byHand.getByText("My Tool")).toBeTruthy();
    expect(byHand.getByText(t("homebrew.byHand.note"))).toBeTruthy();
    // Not on the card: can be added.
    const add = await section(t("homebrew.section.add", { count: 4 }));
    for (const name of ["sphaira", "Goldleaf", "Lockpick RCM", "Awoo Installer"]) expect(add.getByText(name)).toBeTruthy();
    expect(document.body.textContent).not.toMatch(/Installed \d+ of \d+/i);
  });

  it("has one filled button, 'Update 3 things', and the header's Look again steps back", async () => {
    choose("card-test");
    view(mock());
    await screen.findByRole("button", { name: t("homebrew.action.updateAll", { count: 3 }) });
    expect([...document.querySelectorAll(".btn-primary")].map((b) => b.textContent?.trim())).toEqual([t("homebrew.action.updateAll", { count: 3 })]);
    expect(screen.getByRole("button", { name: t("care.lookAgain") }).className).toContain("btn-secondary");
  });

  it("says a current card is current only after a check, and Look again is then the one next step", async () => {
    choose("card-test");
    view(mock({ careScenario: "current" }));
    expect(await screen.findByRole("heading", { name: t("homebrew.hero.current.saved") })).toBeTruthy();
    expect([...document.querySelectorAll(".btn-primary")].map((b) => b.textContent?.trim())).toEqual([t("care.lookAgain")]);
    fireEvent.click(screen.getByRole("button", { name: t("care.lookAgain") }));
    expect(await screen.findByRole("heading", { name: t("homebrew.hero.current") })).toBeTruthy();
  });

  it("narrows every section with the search box and says when nothing matches", async () => {
    choose("card-test");
    view(mock());
    await screen.findByRole("heading", { name: t("homebrew.hero.behind", { count: 3 }) });
    fireEvent.change(screen.getByRole("searchbox"), { target: { value: "ultra" } });
    await waitFor(() => expect(screen.queryByText("Checkpoint")).toBeNull());
    expect(screen.getByText("Ultrahand")).toBeTruthy();
    fireEvent.change(screen.getByRole("searchbox"), { target: { value: "zzzz" } });
    expect(await screen.findByText(t("care.apps.none"))).toBeTruthy();
  });

  it("says what an empty card is, and nothing about homebrew it does not have", async () => {
    choose("card-blank");
    view(mock());
    expect(await screen.findByText(t("care.hero.blank"))).toBeTruthy();
    expect(screen.queryByRole("button", { name: /^Update/ })).toBeNull();
  });
});

describe("changing the card from here", () => {
  it("plans exactly the things that are behind, writes nothing until it is confirmed, and ends with the result and an Undo", async () => {
    choose("card-test");
    const api = mock();
    const asked: CarePlanRequest[] = [];
    const original = api.carePlan.bind(api);
    api.carePlan = (request, onProgress) => {
      asked.push(request);
      return original(request, onProgress);
    };
    let wrote = 0;
    const originalMake = api.careMakeCurrent.bind(api);
    api.careMakeCurrent = (...args) => {
      wrote += 1;
      return originalMake(...args);
    };
    view(api);
    fireEvent.click(await screen.findByRole("button", { name: t("homebrew.action.updateAll", { count: 3 }) }));
    const dialog = await screen.findByRole("dialog", { name: t("homebrew.change.all") });
    expect(asked).toEqual([{ card: "card:SWITCHTEST", refresh: true, items: ["atmosphere", "sys_patch", "ultrahand_overlay"] }]);
    // Three things can be ticked, so the button counts what is ticked.
    const confirm = await within(dialog).findByRole("button", { name: t("care.confirm.update", { count: 3 }) });
    expect(wrote).toBe(0);
    fireEvent.click(confirm);
    expect(await within(dialog).findByRole("heading", { name: t("care.done.headline") })).toBeTruthy();
    expect(wrote).toBe(1);
    expect(within(dialog).getByRole("button", { name: t("undo.bar.action") })).toBeTruthy();
    fireEvent.click(within(dialog).getByRole("button", { name: t("common.done") }));
    // The page was read again from the card: nothing is behind now (the answer is the saved one, so it does not claim a fresh check).
    expect(await screen.findByRole("heading", { name: t("homebrew.hero.current.saved") })).toBeTruthy();
  });

  it("installs one thing from its own row through the same plan", async () => {
    choose("card-test");
    const api = mock();
    const asked: CarePlanRequest[] = [];
    const original = api.carePlan.bind(api);
    api.carePlan = (request, onProgress) => {
      asked.push(request);
      return original(request, onProgress);
    };
    view(api);
    fireEvent.click(await screen.findByRole("button", { name: `${t("care.action.install")} sphaira` }));
    await screen.findByRole("dialog", { name: t("care.change.install", { name: "sphaira" }) });
    expect(asked).toEqual([{ card: "card:SWITCHTEST", refresh: true, items: ["sphaira"] }]);
  });

  it("is look only on the main card: a banner says why once, the hero button is disabled and no row has a button", async () => {
    choose("card-main");
    view(mock());
    expect(await screen.findByRole("heading", { name: t("care.banner.title") })).toBeTruthy();
    const hero = await screen.findByRole("button", { name: t("homebrew.action.updateAll", { count: 3 }) });
    expect(hero.getAttribute("aria-disabled")).toBe("true");
    expect(screen.queryByRole("button", { name: `${t("care.action.install")} sphaira` })).toBeNull();
    expect(screen.queryByRole("button", { name: `${t("care.action.update")} sys-patch` })).toBeNull();
  });
});

describe("where updates come from", () => {
  it("says in plain words which places answer, how many apps each answered for and that nothing is downloaded before a plan is confirmed", async () => {
    choose("card-test");
    view(mock());
    // The places are one short fold, closed until asked.
    fireEvent.click(await screen.findByRole("button", { name: t("homebrew.where.title") }));
    const where = await section(t("homebrew.where.title"));
    expect(where.getByText(t("homebrew.where.startup"))).toBeTruthy();
    expect(where.getByText(new RegExp(t("homebrew.where.store.sub", { count: 518 })))).toBeTruthy();
    expect(where.getByText(t("homebrew.where.github"))).toBeTruthy();
    expect(where.getByText(t("homebrew.where.byHand.sub_one"))).toBeTruthy();
    expect(where.getByText(t("homebrew.where.safe"))).toBeTruthy();
  });
});
