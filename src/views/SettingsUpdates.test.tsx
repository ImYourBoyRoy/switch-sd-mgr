// @vitest-environment jsdom
// ./src/views/SettingsUpdates.test.tsx
/** The Updates section of Settings: the one update_check setting, a check on request, an install only with a click. */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { t } from "../i18n";
import { GamesApiProvider, UiErrorException } from "../api/gamesApi";
import type { GamesApi } from "../api/gamesApi";
import { createMockApi } from "../api/mockApi";
import { mapAppUpdate } from "../api/realApi";
import { SettingsView } from "./SettingsView";
import type { AppUpdateInfo } from "../api/types";
import type { UiSettings } from "../app-types";

const settings: UiSettings = { theme: "dark", walkthrough_completed: true, payload_output_enabled: true, payload_naming_template: "{folder}/payload.bin", backup_before_config_apply: false };
const portable = { kind: "portable" as const, canUpdateItself: true };

function show(api: GamesApi, opts: { ui?: UiSettings; save?: ReturnType<typeof vi.fn>; notice?: AppUpdateInfo | null } = {}) {
  const save = (opts.save ?? vi.fn(async () => settings)) as ReturnType<typeof vi.fn> & ((partial: Partial<UiSettings>) => Promise<UiSettings>);
  render(
    <GamesApiProvider api={api}>
      <SettingsView
        themeChoice="system"
        setThemeChoice={() => undefined}
        setShowWalkthrough={() => undefined}
        uiSettings={opts.ui ?? settings}
        setUiSettings={() => undefined}
        saveUiSettings={save}
        workspaceValidation={null}
        pathConfig={null}
        choosePath={() => undefined}
        loadWorkspaceValidation={() => undefined}
        wipeTargets={() => undefined}
        resetManifest={() => undefined}
        globalBlacklist=""
        setGlobalBlacklist={() => undefined}
        saveGlobalBlacklist={() => undefined}
        copyToClipboard={() => undefined}
        openPathInManager={() => undefined}
        availableUpdate={opts.notice ?? null}
      />
    </GamesApiProvider>,
  );
  return save;
}

const newer = (extra: Partial<AppUpdateInfo> = {}): Partial<AppUpdateInfo> => ({ newer: true, latestVersion: "7.1.0", ...extra });

beforeEach(() => window.localStorage.clear());
afterEach(cleanup);

describe("Settings: Updates", () => {
  it("shows the version, checks only on request, and installs with the version that was shown", async () => {
    const base = createMockApi({ delayMs: 0, appUpdate: newer({ notes: "Fixes." }) });
    const apply = vi.fn(base.applyAppUpdate);
    show({ ...base, applyAppUpdate: apply });
    expect(await screen.findByText(t("settings.updates.version", { version: "7.0.0" }))).toBeTruthy();
    expect(screen.queryByRole("button", { name: t("settings.updates.install") })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: t("settings.updates.check") }));
    expect(await screen.findByText(t("settings.updates.available", { version: "7.1.0" }))).toBeTruthy();
    expect(screen.getByText("Fixes.")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: t("settings.updates.install") }));
    expect(await screen.findByText(t("settings.updates.installed", { from: "7.0.0", to: "7.1.0" }))).toBeTruthy();
    expect(apply).toHaveBeenCalledWith("7.1.0", expect.any(Function));
    expect(screen.queryByRole("button", { name: t("settings.updates.install") })).toBeNull();
  });

  it("uses the quiet notice from the start-up check without asking again", async () => {
    const base = createMockApi({ delayMs: 0 });
    const notice: AppUpdateInfo = { state: "available", currentVersion: "7.0.0", latestVersion: "7.2.0", newer: true, hasChecksums: true, install: portable };
    show(base, { notice });
    expect(await screen.findByText(t("settings.updates.available", { version: "7.2.0" }))).toBeTruthy();
    expect(screen.getByRole("button", { name: t("settings.updates.install") })).toBeTruthy();
  });

  it.each([
    ["package", "Installed by your package manager.", "Update it with the package manager."],
    ["read_only", "This folder cannot be written.", "Copy the app to a folder you can write to."],
    ["unsupported_platform", "This system cannot update itself.", "Download the new version yourself."],
  ] as const)("for a %s install shows the reason and what to do instead of an Install button", async (kind, reason, whatToDo) => {
    show(createMockApi({ delayMs: 0, appUpdate: newer({ install: { kind, canUpdateItself: false, reason, whatToDo } }) }));
    fireEvent.click(await screen.findByRole("button", { name: t("settings.updates.check") }));
    expect(await screen.findByText(reason)).toBeTruthy();
    expect(screen.getByText(whatToDo)).toBeTruthy();
    expect(screen.queryByRole("button", { name: t("settings.updates.install") })).toBeNull();
  });

  it("will not install a release without checksums", async () => {
    show(createMockApi({ delayMs: 0, appUpdate: newer({ hasChecksums: false }) }));
    fireEvent.click(await screen.findByRole("button", { name: t("settings.updates.check") }));
    expect(await screen.findByText(t("settings.updates.noChecksums"))).toBeTruthy();
    expect(screen.queryByRole("button", { name: t("settings.updates.install") })).toBeNull();
  });

  it("says plainly when there is nothing newer, and when the build cannot check", async () => {
    show(createMockApi({ delayMs: 0 }));
    fireEvent.click(await screen.findByRole("button", { name: t("settings.updates.check") }));
    expect(await screen.findByText(t("settings.updates.current"))).toBeTruthy();
    cleanup();
    show(createMockApi({ delayMs: 0, appUpdate: { state: "unavailable" } }));
    fireEvent.click(await screen.findByRole("button", { name: t("settings.updates.check") }));
    expect(await screen.findByText(t("settings.updates.unavailable"))).toBeTruthy();
  });

  it("keeps the three-part message for a failed check or install (offline, checksum mismatch)", async () => {
    const base = createMockApi({ delayMs: 0, appUpdate: newer() });
    show({ ...base, checkAppUpdate: async () => Promise.reject(new UiErrorException({ kind: "update_offline", detail: "offline" })) });
    fireEvent.click(await screen.findByRole("button", { name: t("settings.updates.check") }));
    expect(await screen.findByText(t("error.update_offline.what"))).toBeTruthy();
    expect(screen.getByText(t("error.update_offline.safe"))).toBeTruthy();
    cleanup();
    show({ ...base, applyAppUpdate: async () => Promise.reject(new UiErrorException({ kind: "update_refused", detail: "checksum mismatch" })) });
    fireEvent.click(await screen.findByRole("button", { name: t("settings.updates.check") }));
    fireEvent.click(await screen.findByRole("button", { name: t("settings.updates.install") }));
    expect(await screen.findByText(t("error.update_refused.what"))).toBeTruthy();
  });

  it("binds 'check automatically' to the engine's update_check setting (on by default)", async () => {
    const save = show(createMockApi({ delayMs: 0 }));
    const box = (await screen.findByRole("checkbox", { name: t("settings.updates.auto") })) as HTMLInputElement;
    expect(box.checked).toBe(true);
    fireEvent.click(box);
    await waitFor(() => expect(save).toHaveBeenCalledWith({ update_check: false }));
  });

  it("moves the old browser-stored switch into update_check once, then forgets it", async () => {
    window.localStorage.setItem("ssm.updatePolicy", JSON.stringify({ extras: true, skipBig: true, auto: false }));
    const save = show(createMockApi({ delayMs: 0 }));
    await waitFor(() => expect(save).toHaveBeenCalledWith({ update_check: false }));
    expect(JSON.parse(window.localStorage.getItem("ssm.updatePolicy") ?? "{}")).toEqual({ extras: true, skipBig: true });
  });

  it("maps the engine's UpdateInfo", () => {
    expect(mapAppUpdate({ current: "1.0.0", latest: "1.1.0", newer: true, install: { kind: "read_only", can_update_itself: false, reason: "r", what_to_do: "w" } })).toMatchObject({ state: "available", currentVersion: "1.0.0", install: { kind: "read_only", canUpdateItself: false, reason: "r", whatToDo: "w" } });
    expect(mapAppUpdate(null).state).toBe("current");
  });
});
