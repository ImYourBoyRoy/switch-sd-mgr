// ./src/api/folderPicker.ts
/** Asks the user for a folder: the native dialog inside the app, a fixed demo folder in the browser/mock. */
import { shouldUseMock } from "./gamesApi";

export async function chooseFolder(): Promise<string | null> {
  if (shouldUseMock()) return "/mock/My new games folder";
  const { open } = await import("@tauri-apps/plugin-dialog");
  const picked = await open({ directory: true, multiple: false });
  return typeof picked === "string" ? picked : null;
}
