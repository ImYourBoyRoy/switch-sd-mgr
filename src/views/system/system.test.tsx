// @vitest-environment jsdom
// ./src/views/system/system.test.tsx
/**
 * The System software screen against the mock engine: the version on the card, the newest allowed one and who limits it, one button, the route found
 * from the card (offline emuMMC update, or the firmware folder for Daybreak), the steps to finish on the console, the same plan, work, result and Undo,
 * and a look-only main card. The engine's real checks are proven in Rust; this proves what the person sees.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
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
import { SystemSoftwareView } from "./SystemSoftwareView";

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
const view = (api: GamesApi, openHomebrew: () => void = () => undefined) =>
  render(
    <Providers api={api}>
      <SystemSoftwareView openHomebrew={openHomebrew} />
    </Providers>,
  );
const choose = (cardId: string) => window.localStorage.setItem("ssm.selectedCard", cardId);
const EMUMMC = t("care.action.updateEmummc", { version: "23.5.0" });
const FOLDER = t("care.action.getFirmware", { version: "23.5.0" });
const filled = () => [...document.querySelectorAll(".btn-primary")].map((b) => b.textContent?.trim());

beforeEach(() => window.localStorage.clear());
afterEach(cleanup);

describe("the facts", () => {
  it("says what is on the card, the newest version it may use and who limits it, and how the update reaches the console", async () => {
    choose("card-test");
    view(mock());
    expect(await screen.findByRole("heading", { level: 1, name: t("system.title") })).toBeTruthy();
    const facts = within(await screen.findByText(t("system.fact.card")).then((dt) => dt.closest("dl") as HTMLElement));
    // The emuMMC's own version has not been read yet: it says so and offers a closer look.
    expect(facts.getByText(t("system.fact.card.none"))).toBeTruthy();
    expect(facts.getByRole("button", { name: t("care.action.lookCloser") })).toBeTruthy();
    expect(facts.getByText(t("system.fact.newest"))).toBeTruthy();
    expect(facts.getAllByText("23.5.0").length).toBeGreaterThan(0);
    expect(facts.getByText(t("system.fact.newest.sub", { version: "23.5.0" }))).toBeTruthy();
    expect(facts.getByText(t("system.route.emummc"))).toBeTruthy();
  });

  it("reads the version inside the emuMMC on request and then says an update is ready", async () => {
    choose("card-test");
    view(mock());
    fireEvent.click(await screen.findByRole("button", { name: t("care.action.lookCloser") }));
    expect(await screen.findByRole("heading", { name: t("system.hero.ready", { version: "23.5.0" }) })).toBeTruthy();
    expect(screen.getByText("23.0.1")).toBeTruthy();
  });

  it("names the firmware folder and Daybreak for a card without an emuMMC, with the steps to finish on the console on the page", async () => {
    choose("card-test");
    view(mock({ careEmummc: false }));
    expect(await screen.findByText(t("system.route.folder"))).toBeTruthy();
    expect(screen.getByRole("heading", { name: t("care.review.firmware.title") })).toBeTruthy();
    for (const key of ["care.review.firmware.step1", "care.review.firmware.step2", "care.review.firmware.step3", "care.review.firmware.step4", "care.review.firmware.step5", "care.review.firmware.step6"] as const) {
      expect(screen.getByText(t(key))).toBeTruthy();
    }
  });

  it("says the same thing for an emuMMC card without Daybreak steps", async () => {
    choose("card-test");
    view(mock());
    expect(await screen.findByText(t("care.review.emummc.intro"))).toBeTruthy();
    expect(screen.queryByText(t("care.review.firmware.step4"))).toBeNull();
  });
});

describe("the one button", () => {
  it("is the only filled button, plans exactly the system software and writes nothing until it is confirmed (emuMMC route)", async () => {
    choose("card-test");
    const api = mock();
    const asked: CarePlanRequest[] = [];
    const original = api.carePlan.bind(api);
    api.carePlan = (request, onProgress) => {
      asked.push(request);
      return original(request, onProgress);
    };
    const make = vi.fn(api.careMakeCurrent.bind(api));
    api.careMakeCurrent = make;
    view(api);
    const button = await screen.findByRole("button", { name: EMUMMC });
    expect(filled()).toEqual([EMUMMC]);
    fireEvent.click(button);
    const title = t("care.change.emummc", { version: "23.5.0" });
    const dialog = await screen.findByRole("dialog", { name: title });
    expect(asked).toEqual([{ card: "card:SWITCHTEST", refresh: true, items: ["system_software"] }]);
    expect(await within(dialog).findByText(t("care.review.emummc.intro"))).toBeTruthy();
    expect(make).not.toHaveBeenCalled();
    fireEvent.click(within(dialog).getByRole("button", { name: title }));
    expect(await within(dialog).findByRole("heading", { name: t("care.done.headline") })).toBeTruthy();
    expect(within(dialog).getByText(t("care.done.emummc.next"))).toBeTruthy();
    expect(within(dialog).getByRole("button", { name: t("undo.bar.action") })).toBeTruthy();
    fireEvent.click(within(dialog).getByRole("button", { name: t("common.done") }));
    // The card now holds the newest system software: no button, and the page says so.
    await waitFor(() => expect(screen.queryByRole("button", { name: EMUMMC })).toBeNull());
    expect((await screen.findAllByText("23.5.0")).length).toBeGreaterThan(0);
  });

  it("puts the files in the firmware folder on a card without an emuMMC and then says they are ready (no button again)", async () => {
    choose("card-test");
    view(mock({ careEmummc: false }));
    fireEvent.click(await screen.findByRole("button", { name: FOLDER }));
    const title = t("care.change.firmware", { version: "23.5.0" });
    const dialog = await screen.findByRole("dialog", { name: title });
    fireEvent.click(await within(dialog).findByRole("button", { name: title }));
    expect(await within(dialog).findByRole("heading", { name: t("care.done.headline") })).toBeTruthy();
    fireEvent.click(within(dialog).getByRole("button", { name: t("common.done") }));
    expect(await screen.findByRole("heading", { name: t("system.hero.placed", { version: "23.5.0" }) })).toBeTruthy();
    expect(screen.queryByRole("button", { name: FOLDER })).toBeNull();
  });

  it("is look only on the main card: the banner says why and the button cannot be pressed", async () => {
    choose("card-main");
    view(mock());
    expect(await screen.findByRole("heading", { name: t("care.banner.title") })).toBeTruthy();
    const button = await screen.findByRole("button", { name: EMUMMC });
    expect(button.getAttribute("aria-disabled")).toBe("true");
    expect(filled()).toEqual([t("care.lookAgain")]);
  });

  it("says an empty card has no system software to update", async () => {
    choose("card-blank");
    view(mock());
    expect(await screen.findByText(t("care.hero.blank"))).toBeTruthy();
    expect(screen.getByText(t("system.blank.detail"))).toBeTruthy();
  });
});
