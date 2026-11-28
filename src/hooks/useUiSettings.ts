// src/hooks/useUiSettings.ts
// ./src/hooks/useUiSettings.ts
/** Owns persisted theme, walkthrough, payload, and backup preferences. */
import { useState, useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { UiSettings, ThemeMode } from "../app-types";
import { applyTheme, readThemeChoice, saveThemeChoice } from "../theme";
import type { ThemeChoice } from "../theme";

export function useUiSettings(addLog: (message: string, type?: "info" | "warn" | "error" | "success") => void) {
  const [themeChoice, setThemeChoiceState] = useState<ThemeChoice>(readThemeChoice);
  const [theme, setTheme] = useState<ThemeMode>(() => applyTheme(readThemeChoice()));
  const [uiSettings, setUiSettings] = useState<UiSettings>({
    theme: "dark",
    walkthrough_completed: true,
    payload_output_enabled: true,
    payload_naming_template: "{folder}/payload.bin",
    backup_before_config_apply: false,
    update_check: true,
  });
  const [showWalkthrough, setShowWalkthrough] = useState(false);
  const [walkthroughStep, setWalkthroughStep] = useState(0);

  const loadUiSettings = async () => {
    const settings = await invoke<UiSettings>("cmd_get_ui_settings");
    setUiSettings(settings);
    setShowWalkthrough(!settings.walkthrough_completed);
  };

  const saveUiSettings = async (partial: Partial<UiSettings>, message?: string) => {
    const saved = await invoke<UiSettings>("cmd_set_ui_settings", {
      update: {
        theme: partial.theme,
        walkthrough_completed: partial.walkthrough_completed,
        payload_output_enabled: partial.payload_output_enabled,
        payload_naming_template: partial.payload_naming_template,
        backup_before_config_apply: partial.backup_before_config_apply,
        update_check: partial.update_check,
      },
    });
    setUiSettings(saved);
    if (message) {
      addLog(message, "success");
    }
    return saved;
  };

  /** Light, dark, or follow the system (the default). Kept on this computer; light and dark are also saved with the workspace. */
  const setThemeChoice = async (choice: ThemeChoice) => {
    saveThemeChoice(choice);
    setThemeChoiceState(choice);
    setTheme(applyTheme(choice));
    if (choice !== "system") {
      try {
        await invoke<UiSettings>("cmd_set_ui_settings", { update: { theme: choice } });
      } catch {
        /* the choice still applies on this computer */
      }
    }
  };

  // Follow the system while the choice is "system".
  useEffect(() => {
    if (themeChoice !== "system" || typeof window.matchMedia !== "function") return;
    const query = window.matchMedia("(prefers-color-scheme: dark)");
    const onChange = () => setTheme(applyTheme("system"));
    query.addEventListener("change", onChange);
    return () => query.removeEventListener("change", onChange);
  }, [themeChoice]);

  return {
    theme,
    setTheme,
    uiSettings,
    setUiSettings,
    showWalkthrough,
    setShowWalkthrough,
    walkthroughStep,
    setWalkthroughStep,
    loadUiSettings,
    saveUiSettings,
    themeChoice,
    setThemeChoice,
  };
}
