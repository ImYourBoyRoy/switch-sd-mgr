// @vitest-environment jsdom
// ./src/views/StoragePanel.test.tsx
/**
 * The Storage panel against the mock engine: every item with its size, a plan before anything is removed (nothing is freed until it is confirmed), the
 * saved copies' "keep the newest" with the newest of every card always kept, the backups shown and never offered for freeing, a stale list refused in three
 * parts, and the retention settings. The engine's own guards (only its folders, no links, no cards or keys) are proven in Rust.
 */
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { t } from "../i18n";
import { formatBytes } from "../api/format";
import { GamesApiProvider, UiErrorException } from "../api/gamesApi";
import type { GamesApi } from "../api/gamesApi";
import { createMockApi } from "../api/mockApi";
import { StoragePanel } from "./StoragePanel";

const show = (api: GamesApi, open: (path: string) => void = () => undefined) =>
  render(
    <GamesApiProvider api={api}>
      <StoragePanel openPathInManager={open} />
    </GamesApiProvider>,
  );
const rowOf = (id: string) => document.querySelector(`.storage-row[data-item="${id}"]`) as HTMLElement;
const ready = () => screen.findByRole("heading", { name: t("storage.title") });

afterEach(cleanup);

describe("Storage: what the app keeps", () => {
  it("lists every item with its size, a Free up on the ones that can be freed, and 'Never removed' on the backups", async () => {
    const api = createMockApi({ delayMs: 0 });
    const status = await api.storageStatus();
    show(api);
    await ready();
    expect([...document.querySelectorAll(".storage-row")].map((r) => r.getAttribute("data-item"))).toEqual(["downloads", "stage", "app_caches", "names_db", "undo_files", "saved_runs", "backups"]);
    for (const item of status.items) expect(within(rowOf(item.id)).getByText(formatBytes(item.bytes))).toBeTruthy();
    expect(within(rowOf("downloads")).getByRole("button", { name: t("storage.free.named", { name: t("storage.item.downloads.name") }) })).toBeTruthy();
    expect(within(rowOf("backups")).getByText(t("storage.never"))).toBeTruthy();
    expect(within(rowOf("backups")).queryByRole("button", { name: /^Free up/ })).toBeNull();
    // What takes the room in the backups is named, with its size.
    expect(within(rowOf("backups")).getByText(/BEFORE-firmware\.img/)).toBeTruthy();
    expect(screen.getByText(t("storage.total", { size: formatBytes(status.totalBytes) }))).toBeTruthy();
  });

  it("opens the folder of an item, backups included, and nothing else", async () => {
    const open = vi.fn();
    show(createMockApi({ delayMs: 0 }), open);
    await ready();
    fireEvent.click(within(rowOf("backups")).getByRole("button", { name: t("storage.open.named", { name: t("storage.item.backups.name") }) }));
    expect(open).toHaveBeenCalledWith(expect.stringContaining("switch-sd-backups"));
  });

  it("plans first: the review names the count and the size, nothing is freed until the confirm, then the size freed is said", async () => {
    const api = createMockApi({ delayMs: 0 });
    const free = vi.spyOn(api, "storageFree");
    show(api);
    await ready();
    fireEvent.click(within(rowOf("downloads")).getByRole("button", { name: /^Free up/ }));
    const review = await screen.findByRole("group", { name: t("storage.review.title", { name: t("storage.item.downloads.name") }) });
    const plan = await api.storagePlan({ item: "downloads" });
    expect(within(review).getByText(t("storage.review.summary", { count: plan.remove.length, size: formatBytes(plan.bytes) }))).toBeTruthy();
    expect(free).not.toHaveBeenCalled();
    fireEvent.click(within(review).getByRole("button", { name: t("storage.review.confirm", { size: formatBytes(plan.bytes) }) }));
    expect(await screen.findByText(t("storage.done", { size: formatBytes(plan.bytes) }))).toBeTruthy();
    expect(free).toHaveBeenCalledWith({ item: "downloads" }, plan.planHash);
    // The list was read again: nothing is left to free in the downloads.
    await waitFor(() => expect((within(rowOf("downloads")).getByRole("button", { name: /^Free up/ }) as HTMLButtonElement).disabled).toBe(true));
  });

  it("can be cancelled: nothing is removed", async () => {
    const api = createMockApi({ delayMs: 0 });
    const free = vi.spyOn(api, "storageFree");
    show(api);
    await ready();
    fireEvent.click(within(rowOf("stage")).getByRole("button", { name: /^Free up/ }));
    const review = await screen.findByRole("group", { name: /Prepared changes/ });
    fireEvent.click(within(review).getByRole("button", { name: t("common.cancel") }));
    expect(screen.queryByRole("group", { name: /Prepared changes/ })).toBeNull();
    expect(free).not.toHaveBeenCalled();
  });

  it("asks how many of the newest copies of every card to keep, plans again when that changes, and says the newest always stays", async () => {
    const api = createMockApi({ delayMs: 0 });
    const plan = vi.spyOn(api, "storagePlan");
    show(api);
    await ready();
    fireEvent.click(within(rowOf("undo_files")).getByRole("button", { name: /^Free up/ }));
    const review = await screen.findByRole("group", { name: /Undo files/ });
    expect(within(review).getByText(t("storage.review.newest"))).toBeTruthy();
    expect(plan).toHaveBeenLastCalledWith({ item: "undo_files", keep: 5 });
    const select = within(review).getByLabelText(t("storage.review.keep")) as HTMLSelectElement;
    fireEvent.change(select, { target: { value: "1" } });
    await waitFor(() => expect(plan).toHaveBeenLastCalledWith({ item: "undo_files", keep: 1 }));
    // With one kept per card, the newest copy of each card (and of the image files) is still in the list of what stays.
    fireEvent.click(await within(review).findByRole("button", { name: t("storage.review.list") }));
    expect(within(review).getAllByText(t("storage.review.goes")).length).toBeGreaterThan(3);
    expect(within(review).getAllByText("The newest copy of this card is always kept.").length).toBeGreaterThanOrEqual(2);
  });

  it("says in three parts that the list no longer matches when the folder changed, and removes nothing", async () => {
    const api = createMockApi({ delayMs: 0 });
    api.storageFree = () => Promise.reject(new UiErrorException({ kind: "storage_stale", detail: "stale" }));
    show(api);
    await ready();
    fireEvent.click(within(rowOf("downloads")).getByRole("button", { name: /^Free up/ }));
    const review = await screen.findByRole("group", { name: /Downloads/ });
    fireEvent.click(within(review).getByRole("button", { name: /^Free / }));
    expect(await screen.findByText(t("error.storage_stale.what"))).toBeTruthy();
    expect(screen.getByText(t("error.storage_stale.safe"))).toBeTruthy();
    expect(screen.getByText(t("error.storage_stale.next"))).toBeTruthy();
  });

  it("holds the retention settings: the automatic run, how long downloads stay, how many saved copies stay", async () => {
    const api = createMockApi({ delayMs: 0 });
    const change = vi.spyOn(api, "storageSettings");
    show(api);
    await ready();
    const auto = screen.getByRole("checkbox") as HTMLInputElement;
    expect(auto.checked).toBe(true);
    fireEvent.click(auto);
    await waitFor(() => expect(change).toHaveBeenCalledWith({ autoFree: false }));
    fireEvent.change(screen.getByLabelText(t("storage.days")), { target: { value: "14" } });
    await waitFor(() => expect(change).toHaveBeenCalledWith({ downloadsDays: 14 }));
    fireEvent.change(screen.getByLabelText(t("storage.keep")), { target: { value: "3" } });
    await waitFor(() => expect(change).toHaveBeenCalledWith({ keepPerCard: 3 }));
    expect((await api.storageStatus()).settings).toMatchObject({ autoFree: false, downloadsDays: 14, keepPerCard: 3 });
  });
});
