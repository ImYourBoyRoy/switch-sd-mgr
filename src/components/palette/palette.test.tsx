// @vitest-environment jsdom
// ./src/components/palette/palette.test.tsx
/**
 * The keyboard layer inside the real shell, against the mock engine: Ctrl+K opens the palette with focus in its box, typing finds a screen, Enter goes there and
 * closes it; "?" shows the shortcuts; "g" then a letter goes to a screen; single keys stay out of the way while someone types or a window is open; and a card
 * can be chosen from the palette, which only picks which card the screens show.
 */
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { t } from "../../i18n";
import { GamesApiProvider } from "../../api/gamesApi";
import type { GamesApi } from "../../api/gamesApi";
import { createMockApi } from "../../api/mockApi";
import { installDevTauriShim } from "../../api/devTauriShim";
import { ToastProvider } from "../kit";
import { GamesProvider } from "../../views/games/GamesContext";
import App from "../../App";

installDevTauriShim();

const shell = (api: GamesApi) =>
  render(
    <GamesApiProvider api={api}>
      <ToastProvider>
        <GamesProvider>
          <App />
        </GamesProvider>
      </ToastProvider>
    </GamesApiProvider>,
  );
const mock = () => createMockApi({ delayMs: 0, extraCards: true });
const press = (
  k: string,
  extra: KeyboardEventInit = {},
  target: Element | Document = document.body,
) => fireEvent.keyDown(target, { key: k, ...extra });
const openPalette = async () => {
  press("k", { ctrlKey: true });
  return screen.findByRole("dialog", { name: t("palette.title") });
};
const title = (screen_: string) => `${screen_} - ${t("app.name")}`;

beforeEach(() => {
  window.localStorage.clear();
  window.localStorage.setItem("ssm.selectedCard", "card-test");
});
afterEach(cleanup);

describe("the command palette", () => {
  it("opens with Ctrl+K, puts focus in its box, finds a screen by a few letters and goes there on Enter", async () => {
    shell(mock());
    await waitFor(() => expect(document.title).toBe(title("My SD")));
    const dialog = await openPalette();
    const box = within(dialog).getByRole("combobox");
    expect(document.activeElement).toBe(box);
    fireEvent.change(box, { target: { value: "backu" } });
    const options = within(dialog).getAllByRole("option");
    expect(options[0].textContent).toContain("Go to Backups");
    fireEvent.keyDown(box, { key: "Enter" });
    await waitFor(() =>
      expect(
        screen.queryByRole("dialog", { name: t("palette.title") }),
      ).toBeNull(),
    );
    await waitFor(() => expect(document.title).toBe(title("Backups")));
  });

  it("says before that it only moves around, finds screens by what a person wants to do, and says so when nothing matches", async () => {
    shell(mock());
    const dialog = await openPalette();
    expect(within(dialog).getByText(t("palette.safe"))).toBeTruthy();
    const box = within(dialog).getByRole("combobox");
    fireEvent.change(box, { target: { value: "firmware" } });
    expect(within(dialog).getAllByRole("option")[0].textContent).toContain(
      "Go to Firmware",
    );
    fireEvent.change(box, { target: { value: "hekate" } });
    expect(within(dialog).getAllByRole("option")[0].textContent).toContain(
      "Go to Boot menu",
    );
    fireEvent.change(box, { target: { value: "qqqzzz" } });
    expect(within(dialog).queryAllByRole("option")).toHaveLength(0);
    expect(within(dialog).getByText(/Nothing was changed/)).toBeTruthy();
  });

  it("closes on Escape and gives focus back to where it was", async () => {
    shell(mock());
    const nav = await screen.findByRole("navigation", { name: t("nav.main") });
    const mysd = within(nav).getByRole("button", { name: /^My SD/ });
    mysd.focus();
    const dialog = await openPalette();
    fireEvent.keyDown(within(dialog).getByRole("combobox"), { key: "Escape" });
    await waitFor(() =>
      expect(
        screen.queryByRole("dialog", { name: t("palette.title") }),
      ).toBeNull(),
    );
    expect(document.activeElement).toBe(mysd);
  });

  it("chooses a card from the palette, and that only picks which card the screens show", async () => {
    shell(mock());
    const dialog = await openPalette();
    const choices = within(dialog)
      .getAllByRole("option")
      .filter((o) => /^Show /.test(o.textContent ?? ""));
    expect(choices.length).toBeGreaterThan(0);
    fireEvent.click(choices[0]);
    await waitFor(() =>
      expect(window.localStorage.getItem("ssm.selectedCard")).not.toBe(
        "card-test",
      ),
    );
  });

  it("changes the colours from the palette", async () => {
    shell(mock());
    const dialog = await openPalette();
    fireEvent.click(
      within(dialog).getByRole("option", {
        name: new RegExp(t("palette.look.dark")),
      }),
    );
    await waitFor(() =>
      expect(document.documentElement.dataset.theme).toBe("dark"),
    );
  });
});

describe("the shortcuts", () => {
  it('shows every shortcut on "?" and closes on Escape', async () => {
    shell(mock());
    await screen.findByRole("navigation", { name: t("nav.main") });
    press("?", { shiftKey: true });
    const help = await screen.findByRole("dialog", { name: t("keys.title") });
    expect(within(help).getByText(t("keys.palette"))).toBeTruthy();
    expect(within(help).getAllByRole("term").length).toBeGreaterThan(10);
    fireEvent.keyDown(help, { key: "Escape" });
    await waitFor(() =>
      expect(
        screen.queryByRole("dialog", { name: t("keys.title") }),
      ).toBeNull(),
    );
  });

  it('goes to a screen with "g" then its letter, and shows what can come next while it waits', async () => {
    shell(mock());
    await waitFor(() => expect(document.title).toBe(title("My SD")));
    press("g");
    expect(
      await screen.findByText(t("keys.hint.waiting", { keys: "G" })),
    ).toBeTruthy();
    press("k");
    await waitFor(() => expect(document.title).toBe(title("Backups")));
    press("g");
    press("b");
    await waitFor(() => expect(document.title).toBe(title("Boot menu")));
  });

  it("stays out of the way while someone types in a field", async () => {
    shell(mock());
    await waitFor(() => expect(document.title).toBe(title("My SD")));
    const field = document.createElement("input");
    field.type = "text";
    document.body.appendChild(field);
    field.focus();
    press("g", {}, field);
    press("k", {}, field);
    expect(document.title).toBe(title("My SD"));
    field.remove();
  });

  it("stays out of the way while a window is open", async () => {
    shell(mock());
    await waitFor(() => expect(document.title).toBe(title("My SD")));
    press("?", { shiftKey: true });
    await screen.findByRole("dialog", { name: t("keys.title") });
    press("g");
    press("k");
    expect(document.title).toBe(title("My SD"));
  });
});
