// ./src/views/games/copyText.ts
/** Puts a text on the clipboard (a path on a folder row, a file's path in the Contents window). False when this window has no clipboard, so the screen can say so. */
export async function copyText(text: string): Promise<boolean> {
  try {
    if (typeof navigator === "undefined" || !navigator.clipboard) return false;
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    return false;
  }
}
