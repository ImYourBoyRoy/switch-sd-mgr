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
const filled = () => [...document.querySelectorAll(".btn-primary")].map((b) => b.textContent?.trim());
const UPDATE = t("care.action.update");
const READ = t("care.action.readSystem");
/** The card's own version is read only when asked: "Read it", then the page names the change and offers the one Update. */
const readIt = async () => {
  fireEvent.click(await screen.findByRole("button", { name: READ }));
  await screen.findByRole("heading", { name: t("system.hero.ready", { version: "23.5.0" }) });
};
const open = (name: string) => fireEvent.click(screen.getByRole("button", { name }));

beforeEach(() => window.localStorage.clear());
afterEach(cleanup);

describe("the three steps", () => {
  it("says in plain words that the card's version has not been read, with one clear action, and shows what is newest", async () => {
    choose("card-test");
    view(mock());
    expect(await screen.findByRole("heading", { level: 1, name: t("system.title") })).toBeTruthy();
    // Not "Not read" and a stray "Look closer": a sentence, and Read it as the one filled button.
    expect(await screen.findByRole("heading", { name: t("system.hero.unknown") })).toBeTruthy();
    expect(screen.getByText(t("system.unread.detail"))).toBeTruthy();
    expect(screen.queryByRole("button", { name: t("care.action.lookCloser") })).toBeNull();
    expect(filled()).toEqual([READ]);
    const steps = within(screen.getByRole("list", { name: t("system.steps.label") }));
    const cells = steps.getAllByRole("listitem").map((li) => li.textContent ?? "");
    expect(cells).toHaveLength(3);
    expect(cells[0]).toContain(t("system.fact.card"));
    expect(cells[0]).toContain(t("system.step.unread"));
    expect(cells[1]).toContain(t("system.fact.newest"));
    expect(cells[1]).toContain("23.5.0");
    expect(cells[1]).toContain(t("system.fact.newest.sub", { version: "23.5.0" }));
    expect(cells[2]).toContain(t("system.fact.released"));
    // The first step is a dashed "unknown" box; the newest usable one is the goal.
    expect(steps.getAllByRole("listitem").map((li) => li.getAttribute("data-state"))).toEqual(["unknown", "next", "done"]);
  });

  it("reads the version inside the emuMMC on request and then says an update is ready, with the one Update button", async () => {
    choose("card-test");
    view(mock());
    await readIt();
    expect(screen.getAllByText("23.0.1").length).toBeGreaterThan(0);
    expect(screen.queryByRole("button", { name: READ })).toBeNull();
    expect(filled()).toEqual([UPDATE]);
    const cells = within(screen.getByRole("list", { name: t("system.steps.label") })).getAllByRole("listitem");
    expect(cells.map((li) => li.getAttribute("data-state"))).toEqual(["current", "next", "done"]);
    // The long sentence is in the panel, not on the button.
    expect(screen.getByText(t("system.panel.emummc"))).toBeTruthy();
  });

  it("says what the firmware step does in two short folds, closed until asked: what happens, and what is checked before and after", async () => {
    choose("card-test");
    view(mock());
    await screen.findByRole("heading", { name: t("system.hero.unknown") });
    expect(screen.queryByText(t("care.review.emummc.intro"))).toBeNull();
    expect(screen.queryByText(t("care.review.firmware.checks"))).toBeNull();
    open(t("system.fold.what"));
    expect(screen.getByText(t("care.review.emummc.intro"))).toBeTruthy();
    expect(screen.getByText(t("system.route.emummc.sub"))).toBeTruthy();
    expect(screen.queryByText(t("care.review.firmware.step4"))).toBeNull();
    open(t("system.safe.title"));
    expect(screen.getByText(t("care.review.firmware.checks"))).toBeTruthy();
    expect(screen.getByText(t("care.review.undo"))).toBeTruthy();
    expect(screen.getByRole("button", { name: t("system.fold.what") }).getAttribute("aria-expanded")).toBe("true");
  });

  it("names the firmware folder and Daybreak for a card without an emuMMC, with the steps to finish on the console in the fold", async () => {
    choose("card-test");
    view(mock({ careEmummc: false }));
    await screen.findByRole("heading", { level: 1, name: t("system.title") });
    fireEvent.click(await screen.findByRole("button", { name: READ }));
    await screen.findByRole("button", { name: UPDATE });
    expect(screen.getByText(t("system.panel.folder"))).toBeTruthy();
    open(t("system.fold.what"));
    expect(screen.getByText(new RegExp(t("system.route.folder")))).toBeTruthy();
    for (const key of ["care.review.firmware.step1", "care.review.firmware.step2", "care.review.firmware.step3", "care.review.firmware.step4", "care.review.firmware.step5", "care.review.firmware.step6"] as const) {
      expect(screen.getByText(t(key))).toBeTruthy();
    }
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
    await readIt();
    const button = await screen.findByRole("button", { name: UPDATE });
    expect(filled()).toEqual([UPDATE]);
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
    await waitFor(() => expect(screen.queryByRole("button", { name: UPDATE })).toBeNull());
    expect((await screen.findAllByText("23.5.0")).length).toBeGreaterThan(0);
  });

  it("puts the files in the firmware folder on a card without an emuMMC and then says they are ready (no button again)", async () => {
    choose("card-test");
    view(mock({ careEmummc: false }));
    fireEvent.click(await screen.findByRole("button", { name: READ }));
    fireEvent.click(await screen.findByRole("button", { name: UPDATE }));
    const title = t("care.change.firmware", { version: "23.5.0" });
    const dialog = await screen.findByRole("dialog", { name: title });
    fireEvent.click(await within(dialog).findByRole("button", { name: title }));
    expect(await within(dialog).findByRole("heading", { name: t("care.done.headline") })).toBeTruthy();
    fireEvent.click(within(dialog).getByRole("button", { name: t("common.done") }));
    expect(await screen.findByRole("heading", { name: t("system.hero.placed", { version: "23.5.0" }) })).toBeTruthy();
    expect(screen.queryByRole("button", { name: UPDATE })).toBeNull();
  });

  it("is look only on the main card: the banner says why, reading is still allowed, and the Update cannot be pressed", async () => {
    choose("card-main");
    view(mock());
    expect(await screen.findByRole("heading", { name: t("care.banner.title") })).toBeTruthy();
    // Reading changes nothing, so it is offered; after it the Update is there but unavailable and points at the banner.
    await readIt();
    const button = await screen.findByRole("button", { name: UPDATE });
    expect(button.getAttribute("aria-disabled")).toBe("true");
    expect(document.getElementById(button.getAttribute("aria-describedby") ?? "")?.textContent).toBe(t("care.why.main"));
    expect(filled()).toEqual([t("care.lookAgain")]);
  });

  it("says an empty card has no system software to update", async () => {
    choose("card-blank");
    view(mock());
    expect(await screen.findByText(t("care.hero.blank"))).toBeTruthy();
    expect(screen.getByText(t("system.blank.detail"))).toBeTruthy();
  });
});
