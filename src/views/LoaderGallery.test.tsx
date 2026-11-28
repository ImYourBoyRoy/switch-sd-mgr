// @vitest-environment jsdom
// ./src/views/LoaderGallery.test.tsx
import { afterEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { t } from "../i18n";
import { cardBeats, updateBeats } from "../api/mockLoading";
import { GALLERY_STEP_MS, LoaderGallery, eventAt, stageBeats } from "./LoaderGallery";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe("loader gallery", () => {
  it("builds each event from the beats so far, with a total only when it should be known", () => {
    const beats = cardBeats();
    const known = eventAt(beats, 9, "card:read", true);
    expect(known.done).toBe(10);
    expect(known.total).toBe(beats.length);
    expect(known.discovered?.length).toBe(10);
    const unknown = eventAt(beats, 9, "card:read", false);
    expect(unknown.done).toBeUndefined();
    expect(unknown.total).toBeUndefined();
    expect(unknown.found).toEqual(known.found);
    expect(eventAt(updateBeats(), 2, "u", true).found).toBeTruthy();
    expect(stageBeats()).toHaveLength(40);
  });

  it("shows every scene and the skeleton rows, plays them over time, and switches all to the still look", () => {
    vi.useFakeTimers();
    const { container } = render(<LoaderGallery />);
    expect(screen.getByRole("heading", { level: 1, name: t("loader.gallery.title") })).toBeTruthy();
    expect(container.querySelectorAll(".live-loader").length).toBeGreaterThanOrEqual(6);
    expect(container.querySelectorAll(".sk-list").length).toBe(3);
    const before = container.querySelector(".live-loader .ll-count")?.textContent;
    act(() => {
      vi.advanceTimersByTime(GALLERY_STEP_MS * 12);
    });
    expect(container.querySelector(".live-loader .ll-count")?.textContent).not.toBe(before);
    expect([...container.querySelectorAll(".live-loader")].every((el) => el.getAttribute("data-motion") === "alive")).toBe(true);
    fireEvent.click(screen.getByRole("checkbox", { name: t("loader.gallery.reduced") }));
    expect([...container.querySelectorAll(".live-loader, .sk-list, .inline-loader")].every((el) => el.getAttribute("data-motion") === "still")).toBe(true);
  });

  it("can play with an unknown total: counters and discoveries, no percentage", () => {
    vi.useFakeTimers();
    const { container } = render(<LoaderGallery />);
    fireEvent.click(screen.getByRole("radio", { name: t("loader.gallery.mode.discovery") }));
    act(() => {
      vi.advanceTimersByTime(GALLERY_STEP_MS * 8);
    });
    const meters = [...container.querySelectorAll('.live-loader [role="progressbar"]')];
    expect(meters.length).toBeGreaterThan(0);
    expect(meters.every((m) => !m.hasAttribute("aria-valuenow"))).toBe(true);
  });
});
