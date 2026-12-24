// ./src/noZoom.ts
/**
 * An app is not a web page: its size does not change with Ctrl + mouse wheel, Ctrl and + / - / 0, a touchpad pinch or a double tap.
 * Layout already fits every window size the app allows, so a zoomed screen could only push buttons out of view.
 * `blockPageZoom()` runs once at start-up (see main.tsx) and returns a function that removes the listeners again.
 */
const ZOOM_KEYS = new Set(["+", "=", "-", "_", "0"]);

export function blockPageZoom(target: Window = window): () => void {
  const onWheel = (event: WheelEvent) => {
    if (event.ctrlKey || event.metaKey) event.preventDefault();
  };
  const onKey = (event: KeyboardEvent) => {
    if ((event.ctrlKey || event.metaKey) && ZOOM_KEYS.has(event.key)) event.preventDefault();
  };
  const onGesture = (event: Event) => event.preventDefault();

  // Not passive: a passive listener cannot cancel the zoom.
  target.addEventListener("wheel", onWheel, { passive: false });
  target.addEventListener("keydown", onKey);
  // Safari/WebKit pinch gestures.
  const gestures = ["gesturestart", "gesturechange", "gestureend"];
  for (const name of gestures) target.addEventListener(name, onGesture);

  return () => {
    target.removeEventListener("wheel", onWheel);
    target.removeEventListener("keydown", onKey);
    for (const name of gestures) target.removeEventListener(name, onGesture);
  };
}
