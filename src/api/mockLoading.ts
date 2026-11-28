// ./src/api/mockLoading.ts
/**
 * Scripted "what a real scan reports" for the mock engine: progress, running counts and the things found along the way, so the loading
 * scenes can be seen in the browser preview (`?mock=1`) and in the loader gallery. A paced mock plays the beats about 50 ms apart; an
 * unpaced one (tests) emits the finished state once. All names are made up.
 */
import { t } from "../i18n";
import type { Discovery, DiscoveryResult, JobProgress } from "./types";

export interface Narration {
  emit: (progress: JobProgress) => void;
  /** Waits between beats (a no-op when `paced` is false). */
  step: () => Promise<void>;
  paced: boolean;
}

export interface Beat {
  message: string;
  /** Added to the running counts. */
  add?: Record<string, number>;
  discovered?: Discovery[];
}

const GAMES = ["Pocket Quest Heroes", "Skyway Racers", "Garden Friends", "Cafe Cuddles", "Super Space Trucks", "Dino Dig Deluxe", "Ocean Explorers", "Treasure Tides", "Pet Parade", "Hero Hall", "Volcano Run", "Bug Safari", "Pixel Pirates", "Moon Bakery", "Echo Valley", "Turbo Tadpoles", "Castle Cats", "Rocket Radio"];
const APPS = ["hbmenu", "Tinfoil", "JKSV", "Checkpoint", "Goldleaf", "DBI", "FTPD", "NX-Shell", "Awoo Installer"];
const PACKAGES: Array<[string, DiscoveryResult]> = [
  ["Atmosphere 1.12.2", "update"],
  ["Hekate 6.5.1", "current"],
  ["Tinfoil", "current"],
  ["JKSV", "update"],
  ["Checkpoint", "current"],
  ["Goldleaf", "missing"],
  ["Tesla Menu", "current"],
  ["sys-clk", "current"],
  ["ldn_mitm", "update"],
  ["FTPD", "current"],
  ["DBI", "missing"],
  ["NX-Shell", "current"],
];

/** Plays the beats: one event per beat when paced, one finished event otherwise. The counts are absolute, like the real events will be. */
export async function play(stage: string, beats: Beat[], narration: Narration): Promise<void> {
  const found: Record<string, number> = {};
  const apply = (beat: Beat) => {
    for (const [key, amount] of Object.entries(beat.add ?? {})) found[key] = (found[key] ?? 0) + amount;
  };
  if (!narration.paced) {
    beats.forEach(apply);
    narration.emit({ stage, message: beats[beats.length - 1]?.message ?? "", done: beats.length, total: beats.length, found: { ...found }, discovered: beats.flatMap((b) => b.discovered ?? []) });
    return;
  }
  for (const [index, beat] of beats.entries()) {
    apply(beat);
    narration.emit({ stage, message: beat.message, done: index + 1, total: beats.length, found: { ...found }, discovered: beat.discovered });
    await narration.step();
  }
}

/** Reading a card: start-up files, apps, games, saves, emuMMC, the rest. */
export function cardBeats(): Beat[] {
  const beats: Beat[] = [
    { message: t("loader.demo.startup"), add: { homebrew: 1 }, discovered: [{ id: "c-ams", label: "Atmosphere 1.12.2", kind: "homebrew" }] },
    { message: t("loader.demo.startup"), add: { homebrew: 1 }, discovered: [{ id: "c-hekate", label: "Hekate 6.5.1", kind: "homebrew" }] },
  ];
  APPS.forEach((name, i) => beats.push({ message: t("loader.demo.apps"), add: { homebrew: 1 }, discovered: [{ id: `c-app-${i}`, label: name, kind: "homebrew" }] }));
  GAMES.slice(0, 12).forEach((name, i) => beats.push({ message: t("loader.demo.games"), add: { games: 1 }, discovered: [{ id: `c-game-${i}`, label: name, kind: "game" }] }));
  for (let i = 0; i < 5; i += 1) beats.push({ message: t("loader.demo.saves"), add: { saves: 1 }, discovered: i === 4 ? [{ id: "c-saves", label: "5 saves", kind: "saves" }] : undefined });
  beats.push({ message: t("loader.demo.emummc"), add: { emummc: 1 }, discovered: [{ id: "c-emu", label: "emuMMC", kind: "emummc" }] });
  for (let i = 0; i < 3; i += 1) beats.push({ message: t("loader.demo.other"), add: { other: 1 } });
  return beats;
}

/** Looking through game files: titles arrive, some are updates or extra content. */
export function libraryBeats(): Beat[] {
  return Array.from({ length: 30 }, (_, i) => {
    const name = GAMES[i % GAMES.length];
    const kind = i % 7 === 3 ? "update" : i % 5 === 4 ? "extra" : "game";
    const key = kind === "update" ? "updates" : kind === "extra" ? "extras" : "games";
    return { message: t("loader.demo.folders"), add: { [key]: 1 }, discovered: [{ id: `l-${i}`, label: i < GAMES.length ? name : `${name} ${Math.floor(i / GAMES.length) + 1}`, kind }] };
  });
}

/** Checking packages for newer versions: each one settles as up to date, update available or not installed. */
export function updateBeats(): Beat[] {
  return PACKAGES.map(([label, result], i) => ({
    message: t("loader.demo.versions"),
    add: { [result === "current" ? "upToDate" : result === "update" ? "updates" : "missing"]: 1 },
    discovered: [{ id: `u-${i}`, label, result }],
  }));
}
