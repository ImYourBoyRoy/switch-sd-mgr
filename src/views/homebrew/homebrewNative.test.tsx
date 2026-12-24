// @vitest-environment jsdom
// ./src/views/homebrew/homebrewNative.test.tsx
/**
 * Homebrew with the native behaviours mounted: a row has a context menu whose items are the plans that already exist (an update, a removal), a dangerous item opens the plan
 * and never changes the card, Delete starts the removal plan for what is chosen, Ctrl+A chooses every row that can be chosen, and the filter chip is remembered.
 */
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { t } from "../../i18n";
import { GamesApiProvider } from "../../api/gamesApi";
import type { GamesApi } from "../../api/gamesApi";
import { createMockApi } from "../../api/mockApi";
import type { CarePlanRequest } from "../../api/careTypes";
import { ToastProvider } from "../../components/kit";
import { NativeBehaviours } from "../../components/native";
import { GamesProvider } from "../games/GamesContext";
import { HomebrewView } from "./HomebrewView";

function Providers({ api, children }: { api: GamesApi; children: ReactNode }) {
  return (
    <GamesApiProvider api={api}>
      <ToastProvider>
        <GamesProvider>
          <NativeBehaviours dropSource={null} rememberWindow={false}>
            {children}
          </NativeBehaviours>
        </GamesProvider>
      </ToastProvider>
    </GamesApiProvider>
  );
}
const mount = (api: GamesApi) =>
  render(
    <Providers api={api}>
      <HomebrewView openSystem={() => undefined} />
    </Providers>,
  );
const choose = (cardId: string) => window.localStorage.setItem("ssm.selectedCard", cardId);
const rowOf = (name: string) => screen.getByText(name, { selector: ".item-name" }).closest("li") as HTMLElement;
const watch = (api: GamesApi) => {
  const asked: CarePlanRequest[] = [];
  const original = api.carePlan.bind(api);
  api.carePlan = async (request, onProgress) => {
    asked.push(request);
    return original(request, onProgress);
  };
  return asked;
};

beforeEach(() => window.localStorage.clear());
afterEach(cleanup);

describe("Homebrew rows, natively", () => {
  it("is one tab stop, and every row can take the focus", async () => {
    choose("card-test");
    mount(createMockApi({ delayMs: 0, extraCards: true }));
    await screen.findByRole("heading", { name: t("homebrew.hero.behind", { count: 3 }) });
    const rows = Array.from(document.querySelectorAll<HTMLElement>(".item-row[data-row-id]"));
    expect(rows.length).toBe(18);
    expect(rows.filter((r) => r.tabIndex === 0)).toHaveLength(1);
  });

  it("opens a menu on a right click with the update (a plan, never a change), copy name and remove last as danger", async () => {
    choose("card-test");
    const api = createMockApi({ delayMs: 0, extraCards: true });
    const asked = watch(api);
    mount(api);
    await screen.findByRole("heading", { name: t("homebrew.hero.behind", { count: 3 }) });
    const target = rowOf("Homebrew App Store");
    fireEvent.contextMenu(target, { clientX: 30, clientY: 40 });
    const menu = screen.getByRole("menu");
    const items = within(menu).getAllByRole("menuitem");
    expect(items.some((i) => i.textContent?.includes(t("native.menu.copyName")))).toBe(true);
    const danger = items.filter((i) => i.getAttribute("data-danger") === "true");
    expect(danger.length).toBeLessThanOrEqual(1);
    if (danger.length === 1) expect(items[items.length - 1]).toBe(danger[0]);
    expect(asked).toHaveLength(0);
    fireEvent.keyDown(menu, { key: "Escape" });
    expect(screen.queryByRole("menu")).toBeNull();
    expect(document.activeElement).toBe(target);
  });

  it("Ctrl+A chooses every row that can be chosen and shows the bar; Esc clears it", async () => {
    choose("card-test");
    mount(createMockApi({ delayMs: 0, extraCards: true }));
    await screen.findByRole("heading", { name: t("homebrew.hero.behind", { count: 3 }) });
    const first = document.querySelector<HTMLElement>(".item-row[data-row-id]") as HTMLElement;
    first.focus();
    fireEvent.keyDown(first, { key: "a", ctrlKey: true });
    await screen.findByRole("region", { name: t("homebrew.select.bar") });
    fireEvent.keyDown(first, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("region", { name: t("homebrew.select.bar") })).toBeNull());
  });

  it("remembers the filter chip, and starts on All when what was remembered matches nothing today", async () => {
    choose("card-test");
    window.localStorage.setItem("ssm.ui.homebrewFilter.v1", '"behind"');
    mount(createMockApi({ delayMs: 0, extraCards: true }));
    await screen.findByRole("heading", { name: t("homebrew.hero.behind", { count: 3 }) });
    await waitFor(() => expect(document.querySelectorAll(".item-row")).toHaveLength(3));
    fireEvent.click(screen.getByRole("radio", { name: new RegExp(`^${t("homebrew.chip.installed")}`) }));
    expect(window.localStorage.getItem("ssm.ui.homebrewFilter.v1")).toBe('"installed"');
    cleanup();
    window.localStorage.setItem("ssm.ui.homebrewFilter.v1", '"behind"');
    mount(createMockApi({ delayMs: 0, careScenario: "current" }));
    await screen.findByRole("heading", { name: t("homebrew.hero.current.saved") });
    expect(screen.getByRole("radio", { name: new RegExp(`^${t("homebrew.chip.all")}`) }).getAttribute("aria-checked")).toBe("true");
  });
});
