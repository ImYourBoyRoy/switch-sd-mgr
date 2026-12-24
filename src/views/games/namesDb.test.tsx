// @vitest-environment jsdom
// ./src/views/games/namesDb.test.tsx
/**
 * The Game names database as a feature: its panel (what it is, how many and how fresh, one button, two switches; it lives in Settings), its one-line status in Games,
 * the emuMMC's own games in their own labelled section, the picture and name sources in the details panel, and the key file line in Settings.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { useState } from "react";
import type { ReactNode } from "react";
import { t } from "../../i18n";
import { GamesApiProvider } from "../../api/gamesApi";
import type { GamesApi } from "../../api/gamesApi";
import { createMockApi } from "../../api/mockApi";
import type { MockOptions } from "../../api/mockApi";
import { ToastProvider } from "../../components/kit";
import { GamesProvider } from "./GamesContext";
import { GamesWorkspace } from "./GamesWorkspace";
import type { GamesView } from "./GamesWorkspace";
import { NamesDbPanel, daysWords, namesLine, resultLine } from "./NamesDbPanel";
import { SettingsView } from "../SettingsView";
import { mapApp, mapNamesDb, mapNamesDbUpdate } from "../../api/realMap";

function Providers({ api, children }: { api: GamesApi; children: ReactNode }) {
  return (
    <GamesApiProvider api={api}>
      <ToastProvider>
        <GamesProvider>{children}</GamesProvider>
      </ToastProvider>
    </GamesApiProvider>
  );
}

function Host({ first }: { first: GamesView }) {
  const [view, setView] = useState<GamesView>(first);
  return <GamesWorkspace view={view} setView={setView} preselected={[]} setPreselected={() => undefined} />;
}

const mock = (options: MockOptions = {}) => createMockApi({ delayMs: 0, switch2Card: true, ...options });

beforeEach(() => {
  window.localStorage.clear();
  window.localStorage.setItem("ssm.selectedCard", "card-switch2");
});
afterEach(cleanup);

describe("the Game names panel", () => {
  it("says what the list is in one sentence, how big and how fresh it is, and offers one button and two switches", async () => {
    render(
      <Providers api={mock()}>
        <NamesDbPanel />
      </Providers>,
    );
    const panel = await screen.findByRole("region", { name: t("namesdb.title") });
    expect(within(panel).getByText(t("namesdb.what"))).toBeTruthy();
    expect(panel.textContent).toContain("A public list of game names and pictures. One download; nothing about you or your card is sent.");
    expect(panel.textContent).toContain("29,774 games and extras");
    expect(within(panel).getByRole("button", { name: t("namesdb.action.update") })).toBeTruthy();
    // "Keep it up to date" is on, "Also fetch pictures" is off: the owner's decision, and why the second is off is said next to it.
    expect((within(panel).getByRole("checkbox", { name: t("namesdb.keep") }) as HTMLInputElement).checked).toBe(true);
    expect((within(panel).getByRole("checkbox", { name: t("namesdb.pictures") }) as HTMLInputElement).checked).toBe(false);
    expect(panel.textContent).toContain("tells the picture website which game you view");
  });

  it("offers 'Get the list' when nothing is downloaded, and says what happened afterwards", async () => {
    // With "Keep it up to date" on, the app would fetch the first list by itself when it starts; this person turned that off.
    const api = mock({ namesDbEmpty: true });
    await api.namesDbSettings({ keepUpToDate: false });
    render(
      <Providers api={api}>
        <NamesDbPanel />
      </Providers>,
    );
    const get = await screen.findByRole("button", { name: t("namesdb.action.get") });
    expect(screen.getByText(/Not downloaded. One download of about 26 MB./)).toBeTruthy();
    fireEvent.click(get);
    expect(await screen.findByText(/Done. 29,774 games and extras are named./)).toBeTruthy();
    expect(screen.getByRole("button", { name: t("namesdb.action.update") })).toBeTruthy();
  });

  it("says when nobody answered and that the copy on this computer is still used", async () => {
    render(
      <Providers api={mock({ namesOffline: true })}>
        <NamesDbPanel />
      </Providers>,
    );
    fireEvent.click(await screen.findByRole("button", { name: t("namesdb.action.update") }));
    expect(await screen.findByText(t("namesdb.result.offline"))).toBeTruthy();
  });

  it("changes the two switches through the engine and shows them as the engine says", async () => {
    const api = mock();
    const settings = vi.spyOn(api, "namesDbSettings");
    render(
      <Providers api={api}>
        <NamesDbPanel />
      </Providers>,
    );
    const keep = (await screen.findByRole("checkbox", { name: t("namesdb.keep") })) as HTMLInputElement;
    fireEvent.click(keep);
    await waitFor(() => expect(settings).toHaveBeenCalledWith({ keepUpToDate: false }));
    await waitFor(() => expect((screen.getByRole("checkbox", { name: t("namesdb.keep") }) as HTMLInputElement).checked).toBe(false));
    fireEvent.click(screen.getByRole("checkbox", { name: t("namesdb.pictures") }));
    await waitFor(() => expect(settings).toHaveBeenCalledWith({ fetchPictures: true }));
    await waitFor(() => expect((screen.getByRole("checkbox", { name: t("namesdb.pictures") }) as HTMLInputElement).checked).toBe(true));
  });

  it("looks once when the app starts, quietly, and asks the engine to decide whether one is due", async () => {
    const api = mock();
    const update = vi.spyOn(api, "namesDbUpdate");
    render(
      <Providers api={api}>
        <NamesDbPanel />
      </Providers>,
    );
    await screen.findByRole("region", { name: t("namesdb.title") });
    await waitFor(() => expect(update).toHaveBeenCalledWith({ auto: true }));
    expect(update).toHaveBeenCalledTimes(1);
    // Nothing is said about a look that was not due.
    expect(document.querySelector(".names-db-result")?.textContent ?? "").toBe("");
  });

  it("words the dates and the results plainly", () => {
    expect(daysWords(0)).toBe("today");
    expect(daysWords(1)).toBe("yesterday");
    expect(daysWords(5)).toBe("5 days ago");
    expect(namesLine({ state: "not_downloaded", entries: 0, picturesListed: 0, picturesCached: 0, downloadMegabytes: 26, keepUpToDate: true, fetchPictures: false, autoCheckDue: true })).toContain("about 26 MB");
    expect(resultLine("not_due", null)).toBeNull();
    expect(resultLine("up_to_date", null)).toBe(t("namesdb.result.up_to_date"));
  });
});

describe("the Games screen of a card whose games live in the console's own storage", () => {
  it("shows the list's one-line status and the emuMMC's own games in their own labelled section, read only", async () => {
    render(
      <Providers api={mock()}>
        <Host first="card" />
      </Providers>,
    );
    expect(await screen.findByText("Harbor Lights")).toBeTruthy();
    expect(await screen.findByText(/Game names list: 29,774 names, checked/)).toBeTruthy();
    const section = await screen.findByRole("region", { name: t("emummc.title") });
    expect(section.textContent).toContain("The console does not use these games unless it starts from the emuMMC entry.");
    expect(within(section).getByText("Lantern Lake")).toBeTruthy();
    expect(within(section).getByText("Package Shelf")).toBeTruthy();
    expect(within(section).getAllByRole("button", { name: /^Open / })).toHaveLength(7);
    // Opening one shows its details with nothing that changes it.
    fireEvent.click(within(section).getByRole("button", { name: t("games.open", { name: "Lantern Lake" }) }));
    const dialog = await screen.findByRole("dialog");
    expect(dialog.textContent).toContain("Paper Lantern");
    expect(within(dialog).queryByRole("button", { name: t("drawer.action.removeAll") })).toBeNull();
    expect(within(dialog).queryByRole("button", { name: t("drawer.action.moveToCard") })).toBeNull();
  });

  it("has no emuMMC section on a card whose games are its emuMMC's", async () => {
    window.localStorage.setItem("ssm.selectedCard", "card-test");
    render(
      <Providers api={mock()}>
        <Host first="card" />
      </Providers>,
    );
    expect(await screen.findByText(/Game names list:/)).toBeTruthy();
    expect(screen.queryByRole("region", { name: t("emummc.title") })).toBeNull();
  });

  it("shows a game's big picture with where it came from, and the Lockpick advice for a main part that needs a newer key", async () => {
    render(
      <Providers api={mock()}>
        <Host first="card" />
      </Providers>,
    );
    fireEvent.click(await screen.findByRole("button", { name: t("games.open", { name: "Harbor Lights" }) }));
    const dialog = await screen.findByRole("dialog");
    expect(dialog.querySelector(".kit-art[data-size='lg'] img")).toBeTruthy();
    expect(within(dialog).getByText(t("drawer.icon.card"))).toBeTruthy();
    fireEvent.click(within(dialog).getByRole("button", { name: /close/i }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    fireEvent.change(screen.getByPlaceholderText(t("games.search.placeholder")), { target: { value: "Zephyr" } });
    fireEvent.click(await screen.findByRole("button", { name: t("games.open", { name: "Zephyr Zone" }) }));
    const second = await screen.findByRole("dialog");
    expect(second.textContent).toContain("Lockpick_RCM");
    expect(second.textContent).toContain("switch folder of the card");
  });
});

describe("Settings", () => {
  it("holds the Game names panel with its button and two switches, and shows the key file in use without a key", async () => {
    render(
      <Providers api={mock()}>
        <SettingsView
          themeChoice="system"
          setThemeChoice={() => undefined}
          setShowWalkthrough={() => undefined}
          uiSettings={{ theme: "dark", walkthrough_completed: true, payload_output_enabled: true, payload_naming_template: "{folder}/payload.bin", backup_before_config_apply: false }}
          saveUiSettings={async (settings) => ({ theme: "dark", walkthrough_completed: true, payload_output_enabled: true, payload_naming_template: "", backup_before_config_apply: false, ...settings })}
          pathConfig={null}
          choosePath={() => undefined}
          copyToClipboard={() => undefined}
          openPathInManager={() => undefined}
        />
      </Providers>,
    );
    expect(screen.queryByText(/Look up game and extra names online/)).toBeNull();
    const names = await screen.findByRole("region", { name: t("namesdb.title") });
    expect(within(names).getByRole("button", { name: t("namesdb.action.update") })).toBeTruthy();
    expect(within(names).getAllByRole("checkbox")).toHaveLength(2);
    const keys = await screen.findByRole("region", { name: t("settings.cards.title") });
    await waitFor(() => expect(keys.textContent).toContain("4D2B-A07E-91C3-5BF2"));
    expect(keys.textContent).toContain("key generation 12");
  });
});

describe("what the engine says about names, pictures and key gaps", () => {
  const app = { application_id: "0100000000001000", records: [{ title_id: "0100000000001800", version: 65536, kind: "patch", storage: "sd card", contents: [{ content_id: "a", size: 10, content_type: 5 }] }] };

  it("keeps where a name and a picture came from, and shows the engine's reason for a main part that cannot be read", () => {
    const fromDatabase = mapApp(app, { name: "Only The List Knows", name_source: "online", name_state: "known", icon_path: "/c/known/x.jpg", icon_source: "database" }, "data:image/jpeg;base64,AAAA");
    expect(fromDatabase).toMatchObject({ name: "Only The List Knows", nameSource: "online", iconSource: "database", iconUrl: "data:image/jpeg;base64,AAAA" });
    const fromCard = mapApp(app, { name: "Card Name", name_source: "control", icon_source: "card" }, "data:image/jpeg;base64,BBBB");
    expect(fromCard).toMatchObject({ nameSource: "card", iconSource: "card" });
    // No picture, no claim about where it came from.
    expect(mapApp(app, { name: "Card Name", name_source: "control", icon_source: "card" }, undefined).iconSource).toBeUndefined();
    const gap = mapApp(app, { name: "X", base_state: "needs_newer_key", base_reason: "Dump the keys again with Lockpick_RCM." }, undefined, null, true);
    expect(gap.problems).toEqual([{ code: "base_unreadable" }]);
    expect(gap.baseReason).toContain("Lockpick_RCM");
    // A game the card holds only an update of, with no key gap to explain it, is said as that and not as "extra without its game".
    expect(mapApp(app, { name: "X" }, undefined, null, false, true).problems).toEqual([{ code: "base_not_on_card" }]);
    expect(t("problem.base_unreadable")).toContain("Lockpick_RCM");
  });

  it("maps the database's status and a look's result in plain fields", () => {
    expect(mapNamesDb(null)).toMatchObject({ state: "not_downloaded", entries: 0, keepUpToDate: true, fetchPictures: false });
    expect(mapNamesDbUpdate({ result: "downloaded", status: { state: "ready", entries: 5 } })).toMatchObject({ result: "downloaded", changed: true, status: { state: "ready", entries: 5 } });
    expect(mapNamesDbUpdate({ result: "up_to_date" }).changed).toBe(false);
    expect(mapNamesDbUpdate({ result: "something new" }).result).toBe("offline");
  });
});
