// ./src/lib/pageFocus.ts
/** Focus helpers for the shortcuts: the screens own their inputs, so these find them in the page by the kit's own search box. */

const SEARCH_SELECTOR = ".kit-search input";

/** The search box of the screen being shown, or null when the screen has none. */
export function findSearchInput(): HTMLInputElement | null {
  for (const input of document.querySelectorAll<HTMLInputElement>(
    SEARCH_SELECTOR,
  )) {
    if (input.getClientRects().length > 0) return input;
  }
  return null;
}

/** Focus and select the screen's search box. Returns false when there is none. */
export function focusSearch(): boolean {
  const input = findSearchInput();
  if (!input) return false;
  input.focus();
  input.select();
  return true;
}

/** True for a field where a person is typing words, so single-key shortcuts must stay out of the way. */
export function isTypingTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  if (
    target.isContentEditable ||
    target instanceof HTMLTextAreaElement ||
    target instanceof HTMLSelectElement
  )
    return true;
  if (target instanceof HTMLInputElement)
    return ![
      "button",
      "checkbox",
      "radio",
      "range",
      "submit",
      "reset",
      "file",
      "image",
    ].includes(target.type);
  return [
    "textbox",
    "searchbox",
    "combobox",
    "listbox",
    "option",
    "menuitem",
    "spinbutton",
    "slider",
  ].includes(target.getAttribute("role") ?? "");
}

/** Another window is open on top (a drawer, a question, setup) other than the palette or the help window themselves. */
export function otherWindowOpen(): boolean {
  return (
    document.querySelector('[aria-modal="true"]:not([data-layer])') !== null
  );
}

/** Any window at all is open, the palette and help included. */
export function anyWindowOpen(): boolean {
  return document.querySelector('[aria-modal="true"]') !== null;
}

/** After a screen is chosen from the keyboard: put focus at the top of the new screen (the same place the "skip to the main content" link goes). */
export function focusMainView() {
  window.requestAnimationFrame(() =>
    document.getElementById("main-view")?.focus({ preventScroll: true }),
  );
}
