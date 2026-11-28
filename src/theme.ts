// ./src/theme.ts
/**
 * The colour theme. The person's choice is "system" (follow the operating system, the default), "light" or "dark".
 * The choice is kept on this computer; the page always carries one resolved theme in `data-theme` so the CSS has
 * exactly two palettes to design. `initTheme()` runs before the first paint (see main.tsx).
 */
export type ThemeChoice = "system" | "light" | "dark";
export type ResolvedTheme = "light" | "dark";

const KEY = "ssm.theme";

export function readThemeChoice(): ThemeChoice {
  try {
    const value = window.localStorage.getItem(KEY);
    if (value === "light" || value === "dark" || value === "system") return value;
  } catch {
    /* blocked storage: follow the system */
  }
  return "system";
}

export function systemTheme(): ResolvedTheme {
  return typeof window !== "undefined" && typeof window.matchMedia === "function" && window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
}

export function resolveTheme(choice: ThemeChoice): ResolvedTheme {
  return choice === "system" ? systemTheme() : choice;
}

export function applyTheme(choice: ThemeChoice): ResolvedTheme {
  const resolved = resolveTheme(choice);
  document.documentElement.dataset.theme = resolved;
  return resolved;
}

export function saveThemeChoice(choice: ThemeChoice) {
  try {
    window.localStorage.setItem(KEY, choice);
  } catch {
    /* not remembered */
  }
}

/** Applies the saved choice now and keeps following the system while the choice is "system". */
export function initTheme(): () => void {
  applyTheme(readThemeChoice());
  if (typeof window.matchMedia !== "function") return () => undefined;
  const query = window.matchMedia("(prefers-color-scheme: dark)");
  const onChange = () => {
    if (readThemeChoice() === "system") applyTheme("system");
  };
  query.addEventListener("change", onChange);
  return () => query.removeEventListener("change", onChange);
}
