// src/hooks/useSources.ts
// ./src/hooks/useSources.ts
/** The two ways the first-run setup begins a list of release sources: the starter set and a file the person already has. */
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";

/** The readable text of whatever a command rejected with (the engine's errors are objects with a message). */
function errorText(error: unknown): string {
  if (typeof error === "object" && error !== null && "message" in error) {
    return String((error as { message: unknown }).message);
  }
  return String(error);
}

export function useSources(addLog: (message: string, type?: "info" | "warn" | "error" | "success") => void) {
  /**
   * Fills the list with the starter set; resolves with how many sources it now holds. A failure is logged and thrown again, so the dialog
   * that asked can show it in three parts (Activity keeps a record, but it is never the only place the person hears about it).
   */
  const restoreDefaultSources = async (): Promise<number> => {
    try {
      const count = await invoke<number>("cmd_restore_default_sources");
      addLog(`Added ${count} starter source(s).`, "success");
      return count;
    } catch (error) {
      addLog(`Could not set up the starter sources: ${errorText(error)}`, "error");
      throw error;
    }
  };

  /** Asks for a sources file and imports it; resolves with how many sources it held, or null when no file was chosen. Failures are logged and thrown again. */
  const importSourcesFromFile = async (): Promise<number | null> => {
    try {
      const selected = await open({
        multiple: false,
        filters: [{ name: "JSON", extensions: ["json"] }],
      });
      if (!selected) {
        return null;
      }
      const count = await invoke<number>("cmd_import_sources_file", {
        path: selected as string,
      });
      addLog(`Imported ${count} source(s) from file.`, "success");
      return count;
    } catch (error) {
      addLog(`Could not import the sources file: ${errorText(error)}`, "error");
      throw error;
    }
  };

  return { restoreDefaultSources, importSourcesFromFile };
}
