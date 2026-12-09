// @vitest-environment jsdom
// ./src/views/own/own.test.tsx
/**
 * "Your own files" against the mock engine: the tile's plain line and its one next step, the plan before anything is written (counts by kind, what is
 * left out in three parts, the tick for files that differ), the work, the verified result with Undo, the card back as it was, the other direction
 * (keep what is on the card in the folder), and a card the app may not change. The engine's real checks are proven in Rust; this proves what the person sees.
 */
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { t } from "../../i18n";
import { GamesApiProvider } from "../../api/gamesApi";
import type { GamesApi } from "../../api/gamesApi";
import { createMockApi } from "../../api/mockApi";
import { ToastProvider } from "../../components/kit";
import { OwnFilesTile } from "./OwnFilesTile";

function Providers({ api, children }: { api: GamesApi; children: ReactNode }) {
  return (
    <GamesApiProvider api={api}>
      <ToastProvider>{children}</ToastProvider>
    </GamesApiProvider>
  );
}

const mock = () => createMockApi({ delayMs: 0, extraCards: true });
const tile = (api: GamesApi, card = "SWITCHTEST", canChange = true) =>
  render(
    <Providers api={api}>
      <OwnFilesTile cardRef={`card:${card}`} cardName={card} canChange={canChange} />
    </Providers>,
  );
const click = (name: string | RegExp) => fireEvent.click(screen.getByRole("button", { name }));

beforeEach(() => window.localStorage.clear());
afterEach(cleanup);

describe("the tile", () => {
  it("says in one plain line what is missing and offers one plain button to look at it, never a second filled button on the screen", async () => {
    tile(mock());
    await screen.findByText(t("ownfiles.pill.add", { count: 2 }));
    expect(screen.getByText(/puts 2 files on the card/i)).toBeTruthy();
    expect(screen.getByRole("button", { name: t("ownfiles.action.put") })).toBeTruthy();
    expect(document.querySelectorAll(".btn-primary")).toHaveLength(0);
    expect(screen.queryByText(/advanced/i)).toBeNull();
  });

  it("offers no change on a card the app may not change, only the way back into the folder", async () => {
    tile(mock(), "SWITCHTEST", false);
    await screen.findByText(t("ownfiles.pill.add", { count: 2 }));
    expect(screen.queryByRole("button", { name: t("ownfiles.action.put") })).toBeNull();
    expect(screen.getByRole("button", { name: t("ownfiles.action.save") })).toBeTruthy();
  });
});

describe("putting the files on the card", () => {
  it("shows the plan first, with the files by kind and what is left out in three parts, then writes, verifies and can undo", async () => {
    tile(mock());
    await screen.findByText(t("ownfiles.pill.add", { count: 2 }));
    click(t("ownfiles.action.put"));
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText(t("plan.eyebrow"))).toBeTruthy();
    expect(within(dialog).getByText(t("ownfiles.kind.theme"))).toBeTruthy();
    expect(within(dialog).getByText(t("ownfiles.kind.boot_picture"))).toBeTruthy();
    expect(within(dialog).getByText(t("ownfiles.leftout.title"))).toBeTruthy();
    expect(within(dialog).getByText(/boot menu's own file/i)).toBeTruthy();
    // Nothing is written before the confirm button.
    fireEvent.click(within(dialog).getByRole("button", { name: t("ownfiles.confirm", { count: 2 }) }));
    await screen.findByText(t("ownfiles.done.headline"));
    expect(screen.getByText(t("ownfiles.done.checked", { count: 2 }))).toBeTruthy();
    click(t("undo.bar.action"));
    await screen.findByText(t("ownfiles.undo.done"));
    expect(screen.getByText(t("ownfiles.undo.done.detail"))).toBeTruthy();
  });

  it("offers to replace the files that differ only as a tick, and plans again with it", async () => {
    tile(mock());
    await screen.findByText(t("ownfiles.pill.add", { count: 2 }));
    click(t("ownfiles.action.put"));
    const dialog = await screen.findByRole("dialog");
    const tick = within(dialog).getByRole("checkbox") as HTMLInputElement;
    expect(tick.checked).toBe(false);
    fireEvent.click(tick);
    await waitFor(() => expect((within(screen.getByRole("dialog")).getByRole("checkbox") as HTMLInputElement).checked).toBe(true));
    expect(within(screen.getByRole("dialog")).getByRole("button", { name: t("ownfiles.confirm", { count: 3 }) })).toBeTruthy();
  });
});

describe("keeping what is on the card", () => {
  it("adds the card's files to the folder without changing the card", async () => {
    tile(mock());
    await screen.findByText(t("ownfiles.pill.add", { count: 2 }));
    click(t("ownfiles.action.save"));
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText(t("ownfiles.save.reassure"))).toBeTruthy();
    fireEvent.click(within(dialog).getByRole("button", { name: t("ownfiles.save.confirm", { count: 2 }) }));
    await screen.findByText(t("ownfiles.save.done.headline"));
    expect(screen.getByText(t("ownfiles.save.done.detail", { count: 2 }))).toBeTruthy();
  });
});
