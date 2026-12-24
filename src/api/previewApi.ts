// ./src/api/previewApi.ts
/**
 * The engine for the browser preview and `?mock=1`: the mock engine, with the demo scenarios the address can ask for (`&library=empty`, `&care=mixed`,
 * `&backups=none` ...). It lives in its own file, loaded only when the mock is wanted (see main.tsx), so the installed app never carries the mock engine.
 */
import type { GamesApi } from "./gamesApi";
import { countCalls } from "./callCount";
import { createMockApi } from "./mockApi";

export function createPreviewApi(): GamesApi {
  // In the browser preview the mock paces its scans so the loading scenes can be seen (tests build their own, unpaced mock).
  const search = typeof window === "undefined" ? "" : (window.location?.search ?? "");
  // `?mock=1&library=empty` starts the preview with no game folders at all (the centred "Add a folder" state); `&library=scanned` starts with the library already looked through.
  // `&library=unscanned` starts with one folder never looked through (Add games says which and offers to look through it); `&library=old` with a look-through a month ago.
  const unscanned = /[?&]library=unscanned\b/.test(search);
  const old = /[?&]library=old\b/.test(search);
  // `&care=current` shows a card with nothing to do; `&care=mixed` shows the state the owner's real card was in (Hekate's payload copies new, its menu and an old copy not).
  const care = /[?&]care=current\b/.test(search) ? "current" : /[?&]care=mixed\b/.test(search) ? "mixed" : "updates";
  const online = /[?&]online=limited\b/.test(search) ? "limited" : /[?&]online=offline\b/.test(search) ? "offline" : "ok";
  // `&keys=missing` (the console key file is not found), `&stops=system` (the firmware step stops after the files went on) and `&backups=none|nofit` show the calm and the refused states of plug in and go.
  const backups = /[?&]backups=none\b/.test(search) ? "none" : /[?&]backups=nofit\b/.test(search) ? "nofit" : /[?&]backups=verified\b/.test(search) ? "verified" : /[?&]backups=unchecked\b/.test(search) ? "unchecked" : undefined;
  // The Backups screen: `&emummc=none` (the card has no emuMMC partition: a restore is refused) and `&backupfree=low` (the computer is short of room for a backup).
  const noEmummc = /[?&]emummc=none\b/.test(search);
  const backupFreeBytes = /[?&]backupfree=low\b/.test(search) ? 40_000_000_000 : undefined;
  // `&gamescheck=good` makes Check my games find nothing wrong (the default finds one damaged add-on and one game missing a file).
  const gamesCheck = /[?&]gamescheck=good\b/.test(search) ? "good" : undefined;
  // `&health=nothashed` lists "Whether a game file is damaged" among the checks Card health could not run (where Check my games has its button).
  const healthNotHashed = /[?&]health=nothashed\b/.test(search);
  const engine = createMockApi({ paced: true, gamesCheck, healthNotHashed, libraryEmpty: /[?&]library=empty\b/.test(search), libraryScanned: unscanned || old || /[?&]library=scanned\b/.test(search) ? true : undefined, libraryUnscannedFolders: unscanned ? ["Old downloads"] : undefined, libraryAgeSeconds: old ? 30 * 86400 : undefined, careScenario: care, careOnline: online, careKeys: /[?&]keys=missing\b/.test(search) ? false : undefined, switch2Card: /[?&]card=switch2\b/.test(search), careSystemStops: /[?&]stops=system\b/.test(search) ? true : undefined, backups, careEmummc: noEmummc ? false : undefined, backupFreeBytes });
  // `&calls=1` counts what the screens really ask of the engine (after the shared store answered what it could): `window.__engineCalls.calls`, `.total()`, `.reset()`.
  if (!/[?&]calls=1\b/.test(search)) return engine;
  const counter = countCalls(engine);
  (window as unknown as { __engineCalls?: unknown }).__engineCalls = counter;
  return counter.api;
}
