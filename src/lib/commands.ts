// ./src/lib/commands.ts
/**
 * What the command palette and the keyboard shortcuts can do. Every command only MOVES AROUND or changes how the app looks: it opens a screen, chooses which
 * card the screens show, picks the colours or opens help. None of them reads a card's files, writes anything or starts a job, so the palette is always
 * safe to open. (The one exception only READS: "Look again", F5, reads the screen shown again; reading changes nothing.) Anything that changes a card still goes
 * through its own screen, plan and review.
 */
import {
  Keyboard,
  MemoryStick,
  Monitor,
  Moon,
  RefreshCw,
  Search,
  ShieldCheck,
  Sun,
  type LucideIcon,
} from "lucide-react";
import type { ActiveTab } from "../app-types";
import type { CardInfo } from "../api/types";
import { t } from "../i18n";
import type { NavEntry } from "../views/games/GamesShell";
import type { ThemeChoice } from "../theme";
import { focusSearch } from "./pageFocus";
import { runPageRefresh } from "./nativeRefresh";

export type CommandGroup = "go" | "card" | "look" | "help";

export interface Command {
  id: string;
  group: CommandGroup;
  title: string;
  /** One quiet line under the title. */
  detail?: string;
  /** Extra words the search also reads ("firmware" finds the System screen even though it is not in its name). */
  keywords?: string;
  icon: LucideIcon;
  enabled: boolean;
  /** False for a command that exists only as a shortcut (opening the palette from the palette). */
  inPalette?: boolean;
  run: () => void;
}

export interface CommandContext {
  navEntries: readonly NavEntry[];
  activeTab: ActiveTab;
  goTo: (tab: ActiveTab) => void;
  /** The Waiting list only has a command while something waits. */
  waiting: number;
  cards: readonly CardInfo[];
  cardId: string | null;
  selectCard: (id: string) => void;
  refreshCards: () => void;
  themeChoice: ThemeChoice;
  setThemeChoice: (choice: ThemeChoice) => void;
  openHelp: () => void;
  openPalette: () => void;
  /** Opens the Games screen on the first window of "Check my games" (what it does and how long it takes). Nothing is read until Start is pressed there. */
  checkGames?: () => void;
}

/** Words the search also reads for a screen, so a person can type what they want to do and not only the name on the sidebar. */
const SCREEN_WORDS: Partial<Record<ActiveTab, string>> = {
  mysd: "home card overview themes my own files",
  homebrew: "apps hbmenu tools nro",
  boot: "hekate payload start menu entries",
  system: "firmware atmosphere update version",
  games: "install add remove nsp xci library",
  makeroom: "space free full clean up",
  cardhealth: "check problems repair scan",
  backups: "restore copy saved",
  clone: "copy card new card bigger",
  queue: "waiting jobs",
  settings: "colours theme folders keys setup",
  help: "activity log guide walkthrough",
};

const THEME_OPTIONS: {
  choice: ThemeChoice;
  icon: LucideIcon;
  title: "palette.look.system" | "palette.look.light" | "palette.look.dark";
  keywords: string;
}[] = [
  {
    choice: "system",
    icon: Monitor,
    title: "palette.look.system",
    keywords: "theme automatic computer",
  },
  {
    choice: "light",
    icon: Sun,
    title: "palette.look.light",
    keywords: "theme bright day",
  },
  {
    choice: "dark",
    icon: Moon,
    title: "palette.look.dark",
    keywords: "theme night",
  },
];

export function buildCommands(ctx: CommandContext): Command[] {
  const go: Command[] = ctx.navEntries.map((entry) => ({
    id: `go.${entry.id}`,
    group: "go",
    title: t("palette.go", { screen: t(entry.label) }),
    detail: ctx.activeTab === entry.id ? t("palette.here") : undefined,
    keywords: SCREEN_WORDS[entry.id],
    icon: entry.icon,
    enabled:
      entry.id !== "queue" || ctx.waiting > 0 || ctx.activeTab === "queue",
    run: () => ctx.goTo(entry.id),
  }));

  // One command per card, only when there is a choice. Choosing a card changes which card the screens show, nothing on the card.
  const cards: Command[] =
    ctx.cards.length > 1
      ? ctx.cards.map((card) => ({
          id: `card.${card.id}`,
          group: "card" as const,
          title: t("palette.card.use", { name: card.label }),
          detail: t("palette.card.detail"),
          keywords: "switch choose sd card",
          icon: MemoryStick,
          enabled: card.id !== ctx.cardId,
          run: () => ctx.selectCard(card.id),
        }))
      : [];

  const look: Command[] = THEME_OPTIONS.map((option) => ({
    id: `look.${option.choice}`,
    group: "look",
    title: t(option.title),
    keywords: option.keywords,
    icon: option.icon,
    enabled: ctx.themeChoice !== option.choice,
    run: () => ctx.setThemeChoice(option.choice),
  }));

  return [
    ...go,
    ...cards,
    {
      id: "card.refresh",
      group: "card",
      title: t("palette.cards.refresh"),
      detail: t("palette.cards.refreshDetail"),
      keywords: "plug in reload rescan detect",
      icon: RefreshCw,
      enabled: true,
      run: ctx.refreshCards,
    },
    {
      // F5 and Ctrl+R: the screen's own "Look again" when it has one, otherwise the same as looking for cards again. Both only READ; nothing is written.
      id: "page.refresh",
      group: "card",
      title: t("palette.page.refresh"),
      detail: t("palette.page.refreshDetail"),
      keywords: "look again reload refresh read again update the list",
      icon: RefreshCw,
      enabled: true,
      run: () => {
        if (!runPageRefresh()) ctx.refreshCards();
      },
    },
    ...look,
    ...(ctx.checkGames
      ? [
          {
            // Like every command here this only moves: it opens the Games screen on the window that says what the check does. The check starts from its own Start button.
            id: "card.checkGames",
            group: "card" as const,
            title: t("gcheck.palette"),
            detail: t("gcheck.palette.detail"),
            keywords: "check games damaged files bad broken verify integrity corrupt",
            icon: ShieldCheck,
            enabled: ctx.cardId !== null,
            run: ctx.checkGames,
          },
        ]
      : []),
    {
      id: "help.open",
      group: "help",
      title: t("palette.help.keys"),
      keywords: "shortcuts hotkeys cheat sheet",
      icon: Keyboard,
      enabled: true,
      run: ctx.openHelp,
    },
    {
      id: "palette.open",
      group: "help",
      title: t("keys.palette"),
      icon: Search,
      enabled: true,
      inPalette: false,
      run: ctx.openPalette,
    },
    {
      id: "search.focus",
      group: "help",
      title: t("keys.search"),
      icon: Search,
      enabled: true,
      inPalette: false,
      run: () => void focusSearch(),
    },
  ];
}
