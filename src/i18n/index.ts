// ./src/i18n/index.ts
/**
 * Tiny translation helper. All user-facing text lives in src/locales/<lang>.json; components call
 * `t("key", { vars })`. Supports {placeholders} and `_one` plural variants selected by `count`.
 * A missing key renders the key itself (visible in tests) and is reported once in development.
 */
import en from "../locales/en.json";

export type StringKey = keyof typeof en;
type Vars = Record<string, string | number>;

const catalogs: Record<string, Record<string, string>> = { en };
let active = "en";
const warned = new Set<string>();

export function setLanguage(language: string) {
  if (catalogs[language]) active = language;
}

export function t(key: StringKey, vars?: Vars): string {
  const catalog = catalogs[active] ?? catalogs.en;
  let template = catalog[key];
  if (vars && typeof vars.count === "number" && vars.count === 1) {
    template = catalog[`${key}_one`] ?? template;
  }
  if (template === undefined) {
    if (!warned.has(key)) {
      warned.add(key);
      // eslint-disable-next-line no-console
      if (import.meta.env?.DEV) console.warn(`[i18n] missing string: ${key}`);
    }
    return key;
  }
  return template.replace(/\{(\w+)\}/g, (_, name: string) => String(vars?.[name] ?? `{${name}}`));
}

export function hasString(key: string): key is StringKey {
  return key in en;
}

/** Keys of a given prefix, in file order (used for lists such as onboarding steps). */
export function keysWithPrefix(prefix: string): StringKey[] {
  return Object.keys(en).filter((k) => k.startsWith(prefix)) as StringKey[];
}
