// @vitest-environment jsdom
// ./src/views/games/libraryNative.test.tsx
/**
 * The folder manager with the native behaviours mounted: the rows are walked with the arrow keys, a row has a context menu, and Delete only opens the existing remove question.
 */
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { t } from "../../i18n";
import { GamesApiProvider } from "../../api/gamesApi";
import { createMockApi } from "../../api/mockApi";
import { ToastProvider } from "../../components/kit";
import { NativeBehaviours } from "../../components/native";
import { GameLibraryView } from "./GameLibraryView";
import { GamesProvider } from "./GamesContext";

const mount = () =>
  render(
    <GamesApiProvider api={createMockApi({ delayMs: 0 })}>
      <ToastProvider>
        <GamesProvider>
          <NativeBehaviours dropSource={null} rememberWindow={false}>
            <GameLibraryView openAdd={() => undefined} />
          </NativeBehaviours>
        </GamesProvider>
      </ToastProvider>
    </GamesApiProvider>,
  );

beforeEach(() => window.localStorage.clear());
afterEach(cleanup);

describe("the folder manager, natively", () => {
  it("walks the folder rows with the arrow keys, opens a menu with the remove last, and Delete only asks", async () => {
    mount();
    fireEvent.click(await screen.findByRole("button", { name: t("library.folders.manage") }));
    const rows = await screen.findAllByRole("listitem").then((all) => all.filter((r) => r.classList.contains("fm-row")));
    expect(rows.length).toBeGreaterThan(1);
    expect(rows.filter((r) => r.tabIndex === 0)).toHaveLength(1);
    rows[0].focus();
    fireEvent.keyDown(rows[0], { key: "ArrowDown" });
    expect(document.activeElement).toBe(rows[1]);

    fireEvent.contextMenu(rows[1], { clientX: 20, clientY: 20 });
    const menu = screen.getByRole("menu");
    const items = within(menu).getAllByRole("menuitem");
    expect(items[items.length - 1].getAttribute("data-danger")).toBe("true");
    expect(items.some((i) => i.textContent?.includes(t("native.menu.copyPath")))).toBe(true);
    fireEvent.keyDown(menu, { key: "Escape" });

    fireEvent.keyDown(rows[1], { key: "Delete" });
    expect(await screen.findByRole("alertdialog")).toBeTruthy();
    expect(screen.getAllByRole("listitem").filter((r) => r.classList.contains("fm-row"))).toHaveLength(rows.length);
  });
});
