// @vitest-environment jsdom
// ./src/components/StarterSourcesModal.test.tsx
/** "Choose how to begin": says what will happen before, shows the result after, and shows a failure inside the dialog in three parts. */
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { t } from "../i18n";
import { StarterSourcesModal } from "./StarterSourcesModal";

afterEach(cleanup);

function show(extra: Partial<Parameters<typeof StarterSourcesModal>[0]> = {}) {
  const props = {
    open: true,
    close: vi.fn(),
    startFresh: vi.fn(),
    importLocal: vi.fn(async () => 3),
    useBundledDefaults: vi.fn(async () => 14),
    onScan: vi.fn(),
    ...extra,
  };
  render(<StarterSourcesModal {...props} />);
  return props;
}

describe("StarterSourcesModal", () => {
  it("uses the plain words from the string table, with one button for the starter sources", () => {
    show({ starterCount: 48 });
    expect(screen.getByText(t("starter.title"))).toBeTruthy();
    expect(screen.getByText(t("starter.use.body", { count: 48 }))).toBeTruthy();
    expect(screen.getAllByRole("button", { name: new RegExp(t("starter.use.title")) })).toHaveLength(1);
  });

  it("shows what was added and the next step, and scanning closes the dialog's work", async () => {
    const props = show();
    fireEvent.click(screen.getByRole("button", { name: new RegExp(t("starter.use.title")) }));
    expect(await screen.findByText("Added 14 sources.")).toBeTruthy();
    expect(screen.getByText(t("starter.done.next"))).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: t("starter.scan") }));
    expect(props.onScan).toHaveBeenCalled();
  });

  it("says one source in the singular", async () => {
    show({ useBundledDefaults: vi.fn(async () => 1) });
    fireEvent.click(screen.getByRole("button", { name: new RegExp(t("starter.use.title")) }));
    expect(await screen.findByText(t("starter.done_one"))).toBeTruthy();
  });

  it("shows a failure inside the dialog in three parts and stays open so the person can try again", async () => {
    const props = show({ useBundledDefaults: vi.fn(async () => Promise.reject({ code: "io", message: "Default sources file not found at /x", hint: null })) });
    fireEvent.click(screen.getByRole("button", { name: new RegExp(t("starter.use.title")) }));
    const alert = await screen.findByRole("alert");
    expect(within(alert).getByText(t("error.sources_failed.what"))).toBeTruthy();
    expect(within(alert).getByText(t("error.sources_failed.safe"))).toBeTruthy();
    expect(within(alert).getByText(t("error.sources_failed.next"))).toBeTruthy();
    expect(props.close).not.toHaveBeenCalled();
    fireEvent.click(within(alert).getByRole("button", { name: t("common.tryAgain") }));
    await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
    expect(screen.getByRole("button", { name: new RegExp(t("starter.use.title")) })).toBeTruthy();
  });

  it("says a file that is not a sources list is not one, and keeps the current list safe", async () => {
    show({ importLocal: vi.fn(async () => Promise.reject({ code: "invalid_argument", message: "expected value at line 1" })) });
    fireEvent.click(screen.getByRole("button", { name: new RegExp(t("starter.import.title")) }));
    const alert = await screen.findByRole("alert");
    expect(within(alert).getByText(t("error.sources_invalid.what"))).toBeTruthy();
    expect(within(alert).getByText(t("error.sources_invalid.safe"))).toBeTruthy();
  });

  it("does nothing when no file was chosen, and starting fresh just closes", async () => {
    const props = show({ importLocal: vi.fn(async () => null) });
    fireEvent.click(screen.getByRole("button", { name: new RegExp(t("starter.import.title")) }));
    await waitFor(() => expect(props.importLocal).toHaveBeenCalled());
    expect(screen.queryByText(/Added/)).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: new RegExp(t("starter.fresh.title")) }));
    expect(props.startFresh).toHaveBeenCalled();
  });
});
