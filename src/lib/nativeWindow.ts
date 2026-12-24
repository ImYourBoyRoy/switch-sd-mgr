// ./src/lib/nativeWindow.ts
/**
 * The window's size, remembered between runs: the size is written (a moment after the person stops dragging the edge) as logical pixels under `ssm.ui.windowSize.v1`, and put back on
 * the next start, never bigger than the screen and never smaller than the app's least. Uses only the Tauri window API in the web layer (no extra package); where there is no Tauri window
 * (the browser preview, the tests) it does nothing. A maximised or full-screen window is not remembered: that is the person's other habit, and the OS restores it.
 */
import { readRemembered, writeRemembered } from "./nativeStorage";

export interface WindowSize {
  width: number;
  height: number;
}

export const MIN_WINDOW: WindowSize = { width: 1180, height: 640 };
const NAME = "windowSize";

export function isWindowSize(value: unknown): value is WindowSize {
  if (typeof value !== "object" || value === null) return false;
  const { width, height } = value as Record<string, unknown>;
  return typeof width === "number" && typeof height === "number" && Number.isFinite(width) && Number.isFinite(height) && width > 0 && height > 0;
}

/** A remembered size made safe: at least the app's least, at most the screen (when the screen is known), whole pixels. */
export function fitWindowSize(size: WindowSize, screen: WindowSize | null, least: WindowSize = MIN_WINDOW): WindowSize {
  const cap = (value: number, min: number, max: number | undefined) => Math.round(Math.max(min, max === undefined ? value : Math.min(value, Math.max(min, max))));
  return { width: cap(size.width, least.width, screen?.width), height: cap(size.height, least.height, screen?.height) };
}

type Where = "tauri" | "none";
export function windowKind(): Where {
  if (typeof window === "undefined") return "none";
  return (window as unknown as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__ === undefined ? "none" : "tauri";
}

/** Puts the remembered size back. Resolves to true when it set one. */
export async function restoreWindowSize(): Promise<boolean> {
  if (windowKind() === "none") return false;
  const remembered = readRemembered<WindowSize | null>(NAME, null, (v): v is WindowSize | null => v === null || isWindowSize(v));
  if (!remembered) return false;
  try {
    const { currentMonitor, getCurrentWindow, LogicalSize } = await import("@tauri-apps/api/window");
    const window_ = getCurrentWindow();
    let screen: WindowSize | null = null;
    try {
      const monitor = await currentMonitor();
      if (monitor) screen = { width: monitor.size.width / monitor.scaleFactor, height: monitor.size.height / monitor.scaleFactor };
    } catch {
      screen = null;
    }
    const size = fitWindowSize(remembered, screen);
    await window_.setSize(new LogicalSize(size.width, size.height));
    return true;
  } catch {
    return false;
  }
}

/** Starts remembering the size as it changes. Resolves to the call that stops it. */
export async function watchWindowSize(delayMs = 600): Promise<() => void> {
  if (windowKind() === "none") return () => undefined;
  try {
    const { getCurrentWindow } = await import("@tauri-apps/api/window");
    const window_ = getCurrentWindow();
    let timer = 0;
    const save = async () => {
      try {
        if ((await window_.isMaximized()) || (await window_.isFullscreen())) return;
        const [inner, scale] = await Promise.all([window_.innerSize(), window_.scaleFactor()]);
        const size = { width: Math.round(inner.width / scale), height: Math.round(inner.height / scale) };
        if (isWindowSize(size)) writeRemembered(NAME, size);
      } catch {
        /* not remembered */
      }
    };
    const stop = await window_.onResized(() => {
      window.clearTimeout(timer);
      timer = window.setTimeout(() => void save(), delayMs);
    });
    return () => {
      window.clearTimeout(timer);
      stop();
    };
  } catch {
    return () => undefined;
  }
}

