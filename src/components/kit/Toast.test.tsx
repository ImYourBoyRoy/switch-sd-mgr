// @vitest-environment jsdom
// ./src/components/kit/Toast.test.tsx
/** Toasts are polite and patient: they wait while someone reads (pointer over, or focus inside), scale with their text, and an error stays until it is dismissed. */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { Drawer, ToastProvider, toastTtl, useToast } from "./index";
import type { ToastInput } from "./index";

function Pusher({ toast }: { toast: ToastInput }) {
  const { push } = useToast();
  return (
    <button type="button" onClick={() => push(toast)}>
      push
    </button>
  );
}

function setup(toast: ToastInput) {
  render(
    <ToastProvider>
      <Pusher toast={toast} />
    </ToastProvider>,
  );
  fireEvent.click(screen.getByRole("button", { name: "push" }));
}

beforeEach(() => vi.useFakeTimers());
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe("toast timing", () => {
  it("goes away by itself after a few seconds", () => {
    setup({ text: "Saved." });
    expect(screen.getByText("Saved.")).toBeTruthy();
    act(() => void vi.advanceTimersByTime(6100));
    expect(screen.queryByText("Saved.")).toBeNull();
  });

  it("waits while the pointer is over it and goes after it leaves", () => {
    setup({ text: "Saved." });
    const toast = screen.getByText("Saved.").closest(".toast") as HTMLElement;
    act(() => void vi.advanceTimersByTime(3000));
    fireEvent.mouseEnter(toast);
    act(() => void vi.advanceTimersByTime(60_000));
    expect(screen.getByText("Saved.")).toBeTruthy();
    fireEvent.mouseLeave(toast);
    act(() => void vi.advanceTimersByTime(3100));
    expect(screen.queryByText("Saved.")).toBeNull();
  });

  it("waits while focus is inside it (the keyboard is reading too)", () => {
    setup({ text: "Saved.", actionLabel: "Open" });
    const toast = screen.getByText("Saved.").closest(".toast") as HTMLElement;
    const open = screen.getByRole("button", { name: "Open" });
    fireEvent.focus(open);
    act(() => void vi.advanceTimersByTime(60_000));
    expect(screen.getByText("Saved.")).toBeTruthy();
    fireEvent.blur(open, { relatedTarget: document.body });
    expect(toast.isConnected).toBe(true);
    act(() => void vi.advanceTimersByTime(6100));
    expect(screen.queryByText("Saved.")).toBeNull();
  });

  it("gives a long text more time, and keeps an error until it is dismissed", () => {
    expect(toastTtl({ text: "Short." })).toBe(6000);
    expect(toastTtl({ text: "x".repeat(200) })).toBeGreaterThan(6000);
    expect(toastTtl({ text: "Failed.", tone: "danger" })).toBe(0);
    expect(toastTtl({ text: "Failed.", tone: "danger", ttl: 3000 })).toBe(3000);
    setup({ text: "That did not work.", tone: "danger" });
    act(() => void vi.advanceTimersByTime(120_000));
    expect(screen.getByText("That did not work.")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: /dismiss|close/i }));
    expect(screen.queryByText("That did not work.")).toBeNull();
  });
});

describe("a locked drawer", () => {
  it("has no close button and ignores Escape and the background while a job runs, and closes normally otherwise", () => {
    const close = vi.fn();
    const { rerender } = render(
      <Drawer label="Working" onClose={close} locked>
        <p>busy</p>
      </Drawer>,
    );
    expect(screen.queryByRole("button", { name: /close/i })).toBeNull();
    fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
    fireEvent.mouseDown(document.querySelector(".drawer-overlay") as HTMLElement);
    expect(close).not.toHaveBeenCalled();
    rerender(
      <Drawer label="Working" onClose={close}>
        <p>done</p>
      </Drawer>,
    );
    fireEvent.click(screen.getByRole("button", { name: /close/i }));
    expect(close).toHaveBeenCalledTimes(1);
  });
});
