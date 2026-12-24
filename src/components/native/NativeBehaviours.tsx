// ./src/components/native/NativeBehaviours.tsx
/**
 * The behaviours that make the app feel like a program and not a web page, mounted once around the screens:
 *  - the browser's own right-click menu is cancelled everywhere except in text fields, and a screen that has a context menu of its own shows it through this provider;
 *  - dropping files or a folder on the window (Tauri only; the browser preview has no such event and nothing here throws);
 *  - the content area comes back to where it was scrolled when a screen is shown again on the same card;
 *  - the window comes back at the size it was left at.
 * Everything here is quiet: it never writes to a card and never starts a job.
 */
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { ReactNode } from "react";
import { shouldUseMock } from "../../api/gamesApi";
import { recallScroll, rememberScroll, restoreScroll, scrollKey } from "../../lib/nativeScroll";
import { tauriDropSource } from "../../lib/nativeDrop";
import type { DropSource } from "../../lib/nativeDrop";
import { restoreWindowSize, watchWindowSize } from "../../lib/nativeWindow";
import { ContextMenu } from "./ContextMenu";
import { DropLayer } from "./DropLayer";
import { NativeContext } from "./NativeContext";
import type { NativeApi } from "./NativeContext";
import { compactGroups } from "./menuModel";
import type { MenuRequest } from "./menuModel";

export interface NativeBehavioursProps {
  children: ReactNode;
  /** The screen being shown (`activeTab`) and the card it shows: the content area's scroll position is remembered for each pair. Leave `screen` out to switch scroll memory off. */
  screen?: string;
  scope?: string | null;
  /** After a drop added a folder: show the games ("Look for games"). Without it the window offers only "Done". */
  onShowGames?: () => void;
  /** Where drops come from: the Tauri window by default, nothing in the browser preview. A test passes its own; `null` turns drops off. */
  dropSource?: DropSource | null;
  /** The element that scrolls the content. */
  scrollSelector?: string;
  /** Remember the window size (the installed app only). */
  rememberWindow?: boolean;
}

/** True where the browser's own menu is useful: a text field, where cut, copy and paste live. */
export function keepsBrowserMenu(target: EventTarget | null): boolean {
  return target instanceof Element && target.closest("input, textarea, select, [contenteditable='true'], [contenteditable='']") !== null;
}

function useScrollMemory(screen: string | undefined, scope: string | null | undefined, selector: string) {
  useLayoutEffect(() => {
    if (screen === undefined) return;
    const element = document.querySelector<HTMLElement>(selector);
    if (!element) return;
    const key = scrollKey(screen, scope);
    let armed = false;
    const onScroll = () => {
      if (armed) rememberScroll(key, element.scrollTop);
    };
    element.addEventListener("scroll", onScroll, { passive: true });
    const top = recallScroll(key);
    // A screen shown for the first time starts at its top; a screen shown again comes back to where it was left (once it is tall enough).
    if (top === 0) element.scrollTop = 0;
    const stop = restoreScroll(element, top, () => {
      armed = true;
    });
    return () => {
      stop();
      element.removeEventListener("scroll", onScroll);
    };
  }, [screen, scope, selector]);
}

export function NativeBehaviours({ children, screen, scope, onShowGames, dropSource, scrollSelector = ".main-content", rememberWindow = true }: NativeBehavioursProps) {
  const [request, setRequest] = useState<(MenuRequest & { restore: HTMLElement | null }) | null>(null);
  const current = useRef(request);
  useEffect(() => {
    current.current = request;
  }, [request]);

  // The rule: the browser's menu is cancelled except in text fields; a screen's own menu opens itself and cancels the event too.
  useEffect(() => {
    const cancel = (event: MouseEvent) => {
      if (keepsBrowserMenu(event.target)) return;
      event.preventDefault();
    };
    document.addEventListener("contextmenu", cancel);
    return () => document.removeEventListener("contextmenu", cancel);
  }, []);

  // The installed app is not a web page: the webview's own reload keys would throw the screen away. Look again (F5, Ctrl+R) is the shortcut layer's; whatever it leaves is swallowed here.
  useEffect(() => {
    if (shouldUseMock()) return;
    const swallow = (event: KeyboardEvent) => {
      if (event.defaultPrevented) return;
      if (event.key === "F5" || ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "r")) event.preventDefault();
    };
    window.addEventListener("keydown", swallow);
    return () => window.removeEventListener("keydown", swallow);
  }, []);

  const api = useMemo<NativeApi>(
    () => ({
      available: true,
      openMenu: (next) => setRequest({ ...next, restore: next.opener ?? (document.activeElement instanceof HTMLElement ? document.activeElement : null) }),
      closeMenu: () => setRequest(null),
    }),
    [],
  );
  const close = useCallback((restoreFocus: boolean) => {
    const open = current.current;
    setRequest(null);
    if (restoreFocus && open?.restore?.isConnected) open.restore.focus({ preventScroll: true });
  }, []);
  // A menu belongs to the screen it was opened on.
  useEffect(() => setRequest(null), [screen, scope]);
  const groups = useMemo(() => (request ? compactGroups(request.groups) : []), [request]);

  useScrollMemory(screen, scope, scrollSelector);

  useEffect(() => {
    if (!rememberWindow) return;
    let stop: (() => void) | null = null;
    let gone = false;
    void restoreWindowSize().then(() => watchWindowSize()).then((off) => {
      if (gone) off();
      else stop = off;
    });
    return () => {
      gone = true;
      stop?.();
    };
  }, [rememberWindow]);

  const source = dropSource === undefined ? (shouldUseMock() ? null : tauriDropSource) : dropSource;

  return (
    <NativeContext.Provider value={api}>
      {children}
      {request && groups.length > 0 ? <ContextMenu label={request.label} groups={groups} anchor={request.anchor} onClose={close} /> : null}
      {source ? <DropLayer source={source} onShowGames={onShowGames} /> : null}
    </NativeContext.Provider>
  );
}
