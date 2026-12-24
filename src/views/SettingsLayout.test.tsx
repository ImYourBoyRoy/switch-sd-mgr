// @vitest-environment jsdom
// ./src/views/SettingsLayout.test.tsx
/**
 * Settings as a two-column layout: a list of sections beside the groups, every setting on one row with its control, no wall of prose, the names database
 * switches kept here, and the Storage panel under Folders and storage.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { t } from "../i18n";
import { GamesApiProvider } from "../api/gamesApi";
import type { GamesApi } from "../api/gamesApi";
import { createMockApi } from "../api/mockApi";
import { ToastProvider } from "../components/kit";
import { SettingsView } from "./SettingsView";
import { GamesProvider } from "./games/GamesContext";
import type { UiSettings } from "../app-types";

const settings: UiSettings = { theme: "dark", walkthrough_completed: true, payload_output_enabled: true, payload_naming_template: "{folder}/payload.bin", backup_before_config_apply: false };

function show(api: GamesApi, extra: Partial<Parameters<typeof SettingsView>[0]> = {}) {
  return render(
    <GamesApiProvider api={api}>
      <ToastProvider>
        <GamesProvider>
          <SettingsView
            themeChoice="system"
            setThemeChoice={() => undefined}
            setShowWalkthrough={() => undefined}
            uiSettings={settings}
            saveUiSettings={async () => settings}
            pathConfig={{ workspace_root: "/w", data_root: "/home/you/switch-data", sd_root: "/s", rcm_root: "/r", custom_stuff_root: "/c", target_mode: "sd" }}
            choosePath={() => undefined}
            copyToClipboard={() => undefined}
            openPathInManager={() => undefined}
            {...extra}
          />
        </GamesProvider>
      </ToastProvider>
    </GamesApiProvider>,
  );
}

beforeEach(() => window.localStorage.clear());
afterEach(cleanup);

describe("Settings layout", () => {
  it("has a section list beside the groups, in the owner's order, and every group is a labelled region", async () => {
    show(createMockApi({ delayMs: 0 }));
    const nav = await screen.findByRole("navigation", { name: t("settings.nav") });
    const links = within(nav).getAllByRole("link").map((a) => a.textContent);
    expect(links).toEqual([t("settings.appearance.title"), t("settings.cards.title"), t("settings.names.group"), t("settings.updates.title"), t("settings.folders.title"), t("settings.about.title")]);
    for (const name of links) expect(screen.getByRole("region", { name: name ?? "" })).toBeTruthy();
    // The layout is one grid: the list and the groups are siblings, so the list sits beside the groups on a wide window.
    const layout = document.querySelector(".settings-layout") as HTMLElement;
    expect([...layout.children].map((c) => c.className)).toEqual(["settings-nav", "settings-main"]);
    // A jump scrolls to the group and marks the link.
    const target = document.getElementById("settings-folders") as HTMLElement;
    const scroll = vi.fn();
    target.scrollIntoView = scroll;
    fireEvent.click(within(nav).getByRole("link", { name: t("settings.folders.title") }));
    expect(scroll).toHaveBeenCalled();
    expect(within(nav).getByRole("link", { name: t("settings.folders.title") }).getAttribute("aria-current")).toBe("true");
  });

  it("puts a switch or a select on the same row as its label, with no long prose, and never the word Advanced", async () => {
    show(createMockApi({ delayMs: 0 }));
    await screen.findByRole("navigation", { name: t("settings.nav") });
    for (const input of screen.getAllByRole("checkbox")) {
      // The Game names panel keeps its own two switch rows (a label beside the switch); every other switch is a settings row.
      const row = input.closest(".setting-row, .switch-row") as HTMLElement;
      expect(row, "a switch sits in a row").toBeTruthy();
      if (row.classList.contains("setting-row")) expect(row.querySelector(".setting-copy, .setting-label")).toBeTruthy();
      else expect(row.textContent?.trim().length).toBeGreaterThan(0);
    }
    // A setting's hint is one short line.
    for (const hint of document.querySelectorAll(".setting-hint")) expect((hint.textContent ?? "").length, hint.textContent ?? "").toBeLessThan(110);
    expect(screen.queryByText(/advanced/i)).toBeNull();
    expect(screen.queryByText(/looking up games online/i)).toBeNull();
    // The theme is one small segmented control with three choices.
    const theme = screen.getByRole("radiogroup", { name: t("a11y.themeToggle") });
    expect(within(theme).getAllByRole("radio")).toHaveLength(3);
  });

  it("keeps the Game names panel here (its button and the update-automatically and pictures switches) and says 'Game names', never 'online'", async () => {
    const api = createMockApi({ delayMs: 0 });
    const change = vi.spyOn(api, "namesDbSettings");
    show(api);
    const keep = (await screen.findByRole("checkbox", { name: t("namesdb.keep") })) as HTMLInputElement;
    expect(keep.checked).toBe(true);
    fireEvent.click(keep);
    await waitFor(() => expect(change).toHaveBeenCalledWith({ keepUpToDate: false }));
    const pictures = screen.getByRole("checkbox", { name: t("namesdb.pictures") }) as HTMLInputElement;
    expect(pictures.checked).toBe(false);
    const group = screen.getByRole("region", { name: t("settings.names.group") });
    expect(within(group).getByRole("button", { name: t("namesdb.action.update") })).toBeTruthy();
    expect(group.textContent).toContain(t("settings.names.title"));
    expect(group.textContent?.toLowerCase()).not.toContain("online");
  });
});
