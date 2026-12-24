# Design: My SD (looking after the whole card)

> Kid friendly, mother approved. This is a **design document**: it changes no code. It replaces the older tool screens
> (Dashboard, Updates, Apps, App Store, Sources, Config, Firmware, SSH and friends) with one easy way of looking after
> a memory card, and it moves the logic those screens run in the web view into the Rust engine. Read
> [PRODUCT_DESIGN.md](PRODUCT_DESIGN.md) (the contract), [UX.md](UX.md) (words and rules), [ARCHITECTURE.md](ARCHITECTURE.md)
> and [API_SURFACE.md](API_SURFACE.md) first. Status: **Phase 1 (card truth)**, **Phase 2 (My SD)** and **Phase 7 (game library)** are built; Phase 3 is built and has focused real-card add/replace/verify/undo proof on `SWITCHTEST` (2026-11-29), while the large Atmosphere/Hekate update and console boot remain open. The frontend audit was mock-browser only; see [UX_AUDIT.md](UX_AUDIT.md) and [BRAND_GUIDE.md](../BRAND_GUIDE.md) for the accepted compact Games direction and its limits. Written 2026-11-28 after the
> owner ran the real app.

## 0. What the owner asked for, in one page

1. **One simple "My SD" screen** for the selected card: every app and package (installed, not installed, out of date), the system
   software (is it out of date?), and the games that are missing content compared with the person's game library. **Install all /
   Update all**, and install or update one thing. It replaces the six-tab tool area.
2. **"Make this card current"**: one button, one sentence before ("This updates 3 things and adds 1, 48 MB, and switches off 2 themes
   because the firmware changes"), one result after, one **Undo**. Things that are missing or out of date are handled for the
   person, including clean-ups that break after a system update (themes). No checklist of manual steps.
3. **Every attached card is scanned.** Switch cards (Atmosphere, Hekate, emuMMC) are recognised and a blank card is offered for
   preparing. Updating all cards is one action. The main card is never written (section 4.3 says exactly how).
4. **Game library**: choose the game folders, scan, see a visual list (cover, name, base version, update version, extra-content
   count) that copes with hundreds of games, with game-manager tools (consolidate, rename, find what is missing, convert, install).
5. **Remote management** of a Switch and an **RCM payload launcher** are assessed for feasibility (section 11).
6. **Loading states** that are tasteful and purposeful instead of a grey block; **real app icons** instead of emoji; a **real public
   catalogue** (the Homebrew App Store) next to the built-in list, with every install tracked by where it came from; **firmware computed
   by the engine for the selected card**, never from a hard-coded list.

## 1. Problem statement and audit of the legacy screens

### 1.1 Why the old screens fail the contract

The game screens (My Games, Add games, Make room, Card health, Clone, Backups, Waiting list) were rebuilt on the engine and the design
system. Everything under "Homebrew and tools", plus "Firmware", is the first version of the app and was only re-skinned. It has
four structural problems, and each one is visible to the owner:

- **Two ideas of "the card".** The game screens choose a card by label (`card:SWITCHTEST`, remembered in the browser as
  `ssm.selectedCard`). The legacy screens use one mounted folder, `pathConfig.sd_root`, which defaults to the workspace's own `SD`
  folder (in a development run that is `target/debug/SD`). Choosing a card in the selector changes nothing on the Dashboard.
- **Install state lives in the workspace, not on the card.** `configs/manifest.lock` records what the *workspace* installed
  (`cmd_get_atmosphere_version` reads it first and only says "detected" when it is missing). A fresh card, a card another tool
  touched and a card plugged into a second computer all read as "0 installed".
- **Logic runs in the web view.** `FirmwareView.tsx` calls `fetch("https://api.github.com/...")` on open (a hidden network call that the
  contract forbids), parses releases, compares versions and carries a hard-coded list of archive.org links that already stops at
  22.5.0 while the newest official firmware is 23.5.0 (NinUpdates, 2026-11-10). Its compatibility check reads
  `minAtmosphere` and `minHekate`, which no code ever fills in, so the verdict is always "review the release notes yourself".
- **Hard-coded English everywhere.** The views are written in raw JSX text; only Settings, Sources and the new game screens go through `t()`.

### 1.2 The audit (what was found in the code on 2026-11-28)

"`t()` calls" counts calls to the translation function in the file. "Webview logic" means decisions or network calls made in
TypeScript that belong to the engine.

| Screen (file, lines) | `t()` calls | Hard-coded English (examples) | Webview logic and state | Contract breaks | Fate |
| --- | --- | --- | --- | --- | --- |
| Dashboard (`DashboardView.tsx`, 499) | 0 | "Switch environment manager", "Clean setup + maintenance", "Detected storage targets", "Reset manifest" | Stats (`total`, `installed`, `updateCount`) are computed from the workspace manifest, not the card; "highlight" button logic; path compares with a regex | Says 0 installed after a scan of a card that has everything; no reaction to the chosen card; two "Run post-install actions" buttons; a red **Reset manifest** on the front page; jargon ("RCM Loader Drive", "Boot Bin"); `style={{...}}` layout and colours | **Replaced by My SD** |
| Updates (`UpdatesView.tsx`, 312) | 0 | "Batch install preview", "Install order: Atmosphere -> Hekate -> everything else" | Timeline state (`isNext`, `isDone`) derived in the view; icon lookup by guessing file names (`matchedIcon`); three copies of the same icon component across Updates, Apps and Catalog | A card per package (hundreds of boxes), "Order #1000", raw ids ("sys_patch") shown to the person; emoji in names; icons fetched as a JSON array of bytes and base64-encoded in JS | **Replaced by My SD** (its best ideas are carried forward, section 2) |
| Apps (`AppsView.tsx`, 302) | 3 | "Uninstall", "Select all" | Installed list from the NRO scanner of the *workspace* SD | Deletes through a different path than the installer; no per-card view | **Merged into My SD** (row actions) |
| App Store / Catalog (`CatalogView.tsx`, 263) | 0 | "Catalog browser..." | Filters the same 48 internal sources | Not a catalogue of anything but the internal list; no real icons | **Merged into My SD** ("Browse more apps") |
| Sources (`SourcesView.tsx`, 210) | 15 | few | Editing raw source definitions | Raw JSON, ids and repo names on a main path | **Moves to Advanced** as "Catalogue sources" |
| Config (`ConfigView.tsx`, 416) | 0 | all labels | Edits `switch_configs.json` templates and previews diffs in the view | Looks unfinished; raw keys; nobody should need it | **Rebuilt, rarely needed** (section 6.4) |
| Firmware (`FirmwareView.tsx`, 633) | 0 | all labels and the six-step checklist | `fetch` to GitHub, version sorting, compatibility maths, hard-coded `DEFAULT_FIRMWARES` (7 archive.org URLs, newest 22.5.0), custom-URL box | Hidden network call; hard-coded versions; downloads into the **workspace** `SD/firmware`, not the selected card; a six-step manual checklist ("temporarily disable Switch themes"); a free URL field | **Replaced by the Firmware row of My SD** plus a detail drawer |
| SSH (`RemoteView.tsx`, 622) | 0 | all | SFTP browser in the view; `confirm()` and `prompt()` | An SSH **password** field kept in React state (the contract says never a password); browser dialogs; raw IP form | **Moves to Advanced** as "Remote Switch" (section 11) |
| Utilities (`UtilitiesView.tsx` 39, `utilities/` 1,400+) | 0 | all (eight sub-tabs: Preflight, Logo, Security shield, Benchmark, Emulation doctor, RCM guide, Sysmodules, Backup) | Several run in the engine, the rest compose in the view | A tile grid of eight unrelated tools; the RCM "guide" is text only | **Preflight and Sysmodules fold into My SD**; the rest become Advanced > Tools |
| Logs (`LogsView.tsx`, 63) | 0 | headings | none | Fine as an Advanced page | **Stays, in Advanced** |
| Help (`HelpView.tsx`, 83) | 1 | all | none | Static English | Rewritten with `t()` |

Whole-app findings behind the table:

- `configs/sources.defaults.json` holds 48 entries, all `github_release`; **44 of them carry an emoji in `name`** ("🌍 Atmosphere CFW"). That
  is where the emoji and globe icons come from.
- **The legacy install path never checks the main card.** The refusal of the card labelled `SWITCH SD` lives in the raw writer and the games
  commands (`target.refuse_main`, `platform/mod.rs`). `core/transaction` and `commands/updates.rs`, which write files into `sd_root`, have no
  label check. Any new writing path must call the same guard (section 4.3).
- `cmd_get_icon` returns `Vec<u8>`, which Tauri turns into a JSON array of numbers, which JavaScript then base64-encodes byte by byte. The game
  screens' `cmd_games_icon` already returns a data URL; one icon path is enough.
- The Boot Bin path is built from raw strings and a drive-letter fix written for Windows (`normalize_drive_path`); display text must come from
  one engine function that formats paths for the platform it runs on.
- Hekate's version is read from the **file name** `hekate_ctcaer_X.bin` (`core/preflight.rs`), which breaks the rule "identify by what it is,
  never by name". Atmosphere's version "cannot be read from the card" (same file). Both can be read from the files themselves (section 8).
- The skeleton (`.skeleton`) is one flat grey block that pulses its opacity. It tells the person nothing and looks broken (section 12.2).
- Two icon caches exist: game icons (JPEG, `~/.cache/switch-sd-mgr/icons`, 99 files on the owner's computer) and homebrew icons read out of NRO files
  (`<data folder>/cache/icons`). Neither knows about the other.

## 2. What the earlier Updates design did well (carry forward)

Three generations exist. Findings from `git log -- src/views/UpdatesView.tsx` and the retired Python app, which still sits in the git-ignored
`Reference/` folder (its web page is `Reference/web/templates/index.html`).

**Generation 1: the Python v6 dashboard (`Reference/`).** Four tabs only (Dashboard, Sources, Config manager, Settings), and the Dashboard *is*
the update page:

- A row of four numbers (Total, Installed, Pending, Updates available) and **one big "Check for Updates" button with "Last checked: ..."**.
- Then sections **in the order the person cares about**: *Updates Available* (with **Update All**), *Up to Date* (a collapsed line of small
  badges: "Up to Date (23 packages)"), *Not Yet Installed* (with **Install All**), *Installed Packages* (collapsible), and a separate RCM section.
- A real batch job with a status, a **Cancel** and a per-package cancel; a "custom files" widget that said whether the person's own files were in sync.
- Failure was a result per package, not a dead screen.

**Generation 2: the first Tauri Updates page (commit 90d24e6, 2026-05-30).** Added the phased order (**Core first**: Atmosphere, then Hekate, then
everything else), phase chips with counts, status pills (update available, not installed, up to date), and `local -> remote` version text.

**Generation 3: the page before the flat redesign (commit a828d18, 2026-11-27).** Added the **install timeline** (done, next, installing,
queued nodes), a real icon per package read from the NRO files, per-card in-flight states ("Installing...", the engine's progress message inside
the card), grouped sections ("Core first", "Updates available", "Ready to install", "Installed / current", "Needs attention"), a result per package
and the verbs **Install / Update / Reinstall** on the card.

What to keep, in plain terms:

| Keep | Why | Where it lives in the new design |
| --- | --- | --- |
| Sections ordered by what the person must do: needs attention, update ready, not installed, up to date (collapsed) | The person reads top down and stops when done | My SD list order (section 5.2) |
| **One "Check" button with "Last checked: 3 minutes ago"** | Honest about freshness | The header of My SD |
| **Update All / Install All** next to the section they act on | Obvious scope | Section buttons and the one big **Make this card current** |
| **Core first** (Atmosphere before Hekate before the rest), shown, not just obeyed | The person sees why the order is what it is | The "Start-up files" group is always first; the review lists steps in order |
| Up to date = a quiet collapsed line, not hundreds of boxes | 30 of 48 things are fine; they must not shout | "23 things are up to date" disclosure |
| Real icons from the app files themselves | Recognition at a glance | Icon policy, section 12.3 |
| Per-item progress inside the row, a Cancel that says it is safe | Calm progress | Row states in 12.2 |
| `old -> new` version text | The smallest honest "before and after" | Row text "1.12.1 to 1.12.2" |

What to drop: the **Order #1000** field, raw ids, a card per package, phase badges as decoration, the timeline as a separate panel (the order is part of
the review and the row list), and every English literal.

## 3. Target information architecture

```
Sidebar (top to bottom)
  Card selector (all cards, one line each: name, kind, "Look only", state dot)
  My SD                 (default)   "Is my card up to date? Make it current."
  My Games                          "What games are on my card?"
  Game library                      "Where are my game files? What is missing?"   (replaces the folder half of Add games)
  Make room                         "I am running out of space"
  ---  More
  Card health                       "Is my card OK?"
  Clone to a new SD                 (unchanged, plan only)
  Backups and undo                  (now also lists card-care changes)
  Waiting list                      (now also runs "make current" jobs)
  ---  Advanced (collapsed group, one line each)
  Remote Switch                     files and installs over the network, rarely needed (section 11)
  Boot a payload                    send a payload to a Switch in RCM from this computer (section 11)
  Card settings                     the rebuilt Config manager (section 6.4)
  Catalogue sources                 where apps come from (the old Sources, made plain)
  Tools                             logo, hosts shield, speed test, emulation doctor, background modules
  Logs
  ---  pinned to the bottom
  Settings, Help
```

Survives, merged or removed:

| Old | After |
| --- | --- |
| Dashboard | **Removed.** My SD is the front page. Detected storage targets are the card selector. |
| Updates | **Removed.** Replaced by My SD. |
| Apps | **Merged** into My SD (installed apps are rows; Uninstall is a row action). |
| App Store (Catalog) | **Merged**: "Browse more apps" opens a drawer over the real catalogue (section 9). |
| Sources | Moves to **Advanced > Catalogue sources**. |
| Config | Moves to **Advanced > Card settings**, rebuilt. |
| Firmware (Firmware) | **Merged**: a row in My SD, with a detail drawer. |
| SSH | Moves to **Advanced > Remote Switch**, rebuilt on FTP first. |
| Utilities | Preflight and Sysmodules fold into My SD; the rest become **Advanced > Tools**. |
| Add games | The folder and scan half becomes **Game library**; the wizard stays as the **Add games** flow opened from the library, My Games and My SD. |
| Update my games | **Removed as a screen**: "games missing content" is a section of My SD and a filter in Game library; the engine (`library_plan`, policy in PRODUCT_DESIGN 9.1) is unchanged. |

Rules: a person who never opens Advanced never meets a path, a repository name, an id or a version-picker. The card selector stays the one place a card is
chosen, and *every* screen reads it (no `sd_root` for anything the person sees).

## 4. Cards: scan all, recognise, prepare, update all

### 4.1 Scan every attached card

`care_cards` (new, read-only, cheap: a directory listing and four small header reads per card, target under 300 ms a card) lists every removable disk the
platform layer already finds (`cmd_games_cards` today) and classifies each by **what is on it**, never by its label alone:

| `kind` | How it is recognised | Plain words | Offered |
| --- | --- | --- | --- |
| `switch_card` | An `atmosphere/` or `bootloader/` folder, an `emuMMC/` folder or a 0xE0 partition, `hbmenu.nro` | "Switch card" | Make current, look at games, health |
| `blank` | A readable FAT32 volume with nothing but operating-system folders (what `preflight` already calls "virgin"; `check_volume`) | "Empty card" | **Set up as a Switch card** |
| `needs_format` | No partition, a file system the console cannot start from (NTFS, exFAT for a CFW card), or unreadable | "This card needs formatting first" | Explains how; **no formatting in this app yet** (the formatter belongs to Clone, PRODUCT_DESIGN 9.2) |
| `data_card` | A readable card with files but no Switch folders | "A card with your own files" | Look only, unless the person says it is a Switch card |
| `rcm_loader` | The existing layout detection (`rcm_loader` role) | "Payload dongle" | Boot a payload (Advanced) |

Each card also reports: `writable` (and the plain reason when not), free and total space, and `facts`: whether Atmosphere, Hekate, an emuMMC and a
`firmware/` folder are present, and the last time this app looked. The selector shows one line per card. Polling stays at the current 5 s for the list;
`care_status` is run on demand and cached for 30 s like card health.

### 4.2 Why a card can legitimately show "not installed"

The status of a thing is a property of **the card in front of the person**, not of the computer. The test card `SWITCHTEST` was prepared as an emuMMC and
games lab card. If it carries no Atmosphere or Hekate files, then "Atmosphere: not on this card" is the *truth*, not an error, while the main card has
them. The screen therefore never shows red for "not installed". It shows a neutral "Not on this card" with an **Install** button (enabled on a writable
card, disabled with a reason on a look-only card). Two details keep that honest:

- The detection reads the card (section 8). It never consults the workspace manifest to decide what is installed.
- The wording says where: "Atmosphere is not on SWITCHTEST", not "Atmosphere is not installed".

### 4.3 Update all cards, and the main card

The safety rule (AGENTS.md) is unchanged: **nothing is ever written to the card labelled `SWITCH SD`**, whatever its letter case; the engine refuses it
in the plan, the build and the apply. "Update all cards" therefore means:

1. **Every writable card is planned and, after one review, updated** one after the other (the Waiting list runs one heavy job at a time). Downloads
   are shared: a file fetched for card 1 is reused for card 2 from the download cache, checked again by hash.
2. **The main card is shown, read, and planned, but not written.** Its row says "Look only: we never change this card" and shows what is out of
   date ("3 things are ready"). In place of **Make current** it offers **Save the update to a folder**: the engine builds the same staged files into a folder
   the person picks (`care_export`), with a short plain note ("Copy everything in this folder onto the root of your card, then plug it in and press Look
   again"). After the person copies by hand, **Look again** reads the card and shows "Now up to date". This is the long-standing "copy `sd/` onto the card"
   flow of the original updater, made safe and checked.
3. The summary line says it plainly: "Updated 2 cards. Your main card was not changed: its update is saved in Documents/SD update."

A product-level decision remains open (PRODUCT_DESIGN section 10, item 1): an ordinary person's *only* card is their main card. The proposal in
question 1 of section 19 is to keep the hard rule for the label `SWITCH SD` (the owner's own card) and let any other card become writable once the
person has marked it ("this is a card I want this app to change", stored with its disk signature).

### 4.4 A blank card

**Set up as a Switch card** is a normal care plan whose "installed" list is empty: Atmosphere, Hekate, the starter apps, the `firmware/` folder if wanted,
the recommended settings. It is *file-level only* (the card is already a FAT32 volume the computer has mounted). It does not create an emuMMC (that is a
console-side step in Hekate), does not partition, and does not format; it says so in one sentence and links to Help. A card that needs formatting gets the
`needs_format` explanation instead of a plan.

**Built (2026-12-10).** `carecurrent::make_plan` and `carewrite::WritableCard::open` accept a `blank` card (nothing on it but the operating system's own folders, `cardfacts::classify`); every other kind is refused as before, and the main card stays refused by `guard` whatever its kind. The plan for a blank card is the ordinary plan with `include_missing_startup` and `include_recommended` on: no theme clean-up (nothing to switch off), no firmware step, every row an install. Planning writes nothing; the apply, verify and Undo are the Make-current ones (`carewrite`: identity check, old-bytes check, journal, undo file). The scenario `care-set-up` (generated blank card, fake sources) proves plan, build, apply, verify, the next plan having nothing to add, and an Undo that returns the blank baseline. **Not proven on a real blank card** (the test card `SWITCHTEST` is not blank, and agents do not blank it): the owner runs it from the app on a spare card (`docs/TESTING.md`).

## 5. The My SD screen

### 5.1 Principles

- One card, one page, one primary button. The primary button is always the next obvious step: **Make this card current**, or (nothing to
  do) **Look again**. **Set up this card** is the primary button on an empty (`blank`) card that may be written (never the main card): it opens the same plan, review and Undo as Make this card current, with Atmosphere, Hekate and the recommended apps ticked (2026-12-10, section 4.4). On a card that may not be written an empty card says so and Look again is its primary.
- Rows are things, not packages: a name, a small real icon, "what it is" in a few words, the version and one status word with a mark.
- Everything not needing attention is quiet and collapsed. Nothing red unless something is truly wrong.
- Every screen string goes through `t()` (keys under `care.*`); every error is the three-part message.

### 5.2 Groups and rows

| Group (plain title) | Rows | Source of truth |
| --- | --- | --- |
| **Start-up files** | Atmosphere, Hekate | The card's own files (section 8) against the latest release |
| **Firmware** | One row: the console software on the card's emuMMC | `firmware_status` for the card against `firmware_latest` (section 8.4) |
| **Apps** | Every installed app, overlay and background module, then "Recommended for you" (not installed), then "Browse more apps" | The card's manifest, the app files, the catalogue |
| **Games** | One line: "7 updates and 3 extra packs are ready in your library" (with a link to the list) | `library_plan` for the card |
| **Card checks** | One line: "Card health: Healthy" or the top finding | `card_health` |

Row status words (never colour alone): **Up to date**, **Update ready** (with "1.12.1 to 1.12.2"), **Not on this card**, **Newer than the list**, **Can't tell the
version** (a calm grey; the row offers **Look closer**), **Installed by hand** (found on the card but not recorded; offers **Keep an eye on this** which adopts it
into the card's manifest with its origin).

Order inside the list: needs a look, update ready, not on this card (only the recommended set, at most 12 rows by default), up to date (collapsed).
A search box and a filter menu ("Update ready", "Not on this card", "Apps I added myself") sit in one quiet toolbar, as in My Games.

### 5.3 Wireframes

Widths are about 90 columns. `[ ]` is a button, `(*)` a mark. Words are the copy; keys are in `en.json` when built.

**A. One card with updates (the common case)**

```
+-- My SD ------------------------------------------------------------------------------------+
| SWITCHTEST   Switch card, 58 GB, 41.2 GB free            Last checked 3 minutes ago [Look again]|
|                                                                                              |
|  This card is 5 things behind.                                                               |
|  Updates 4 and adds 1 (96 MB, fits). Switches off 2 Home Menu themes because the system      |
|  software changes. Nothing else changes.                          [ Make this card current ] |
|                                                                                              |
|  START-UP FILES                                                                              |
|  [A] Atmosphere        1.12.1  ->  1.12.2        Update ready                      [Update]  |
|  [H] Hekate            6.5.5                       Up to date                                |
|                                                                                              |
|  FIRMWARE                                                                             |
|  [S] Console software  23.0.1  ->  23.5.0        Update ready          Details...  [Update]  |
|      Atmosphere 1.12.2 supports up to 23.5.0, so this is safe once Atmosphere is updated.    |
|                                                                                              |
|  APPS                                          [Search apps        ] [Filter v]              |
|  [ ] sys-patch         1.6.2   ->  1.6.3         Update ready                      [Update]  |
|  [ ] Ultrahand         2.5.3   ->  2.5.4         Update ready                      [Update]  |
|  [ ] Sphaira                                      Not on this card                 [Install] |
|  v 21 apps are up to date                                                                    |
|  Recommended for you (4 more)            Browse more apps (518 available)...                 |
|                                                                                              |
|  GAMES                                                                                       |
|  7 updates and 3 extra packs are ready in your game library.            [ See the games ]    |
|                                                                                              |
|  CARD CHECKS     Healthy. Nothing to fix.                                                    |
+----------------------------------------------------------------------------------------------+
```

The review that **Make this card current** opens is the usual PlanReview (section 7.4).

**B. All cards**

```
+-- My SD ------------------------------------------------------------------------------------+
| 3 cards found                                                      [ Update all cards (2) ]  |
|                                                                                              |
|  SWITCHTEST   Switch card   58 GB     5 things behind                     [ Make current ]   |
|  NEWCARD      Empty card    128 GB    Not set up yet                      [ Set up ]         |
|  SWITCH SD    Switch card   512 GB    Look only. 3 things are ready.   [ Save update to folder ]|
|               We never change this card.                                                     |
|                                                                                              |
|  Update all cards: updates SWITCHTEST and sets up NEWCARD. Your main card is not changed.    |
|  Total download 212 MB, shared between the cards.                                            |
+----------------------------------------------------------------------------------------------+
```

Pressing a row opens that card's page (A). **Update all cards** opens one review listing each card's plan.

**C. A blank card**

```
+-- My SD ------------------------------------------------------------------------------------+
| NEWCARD   Empty card, 128 GB, 127 GB free                                     [Look again]   |
|                                                                                              |
|  This card is empty. Set it up as a Switch card?                                             |
|  Adds Atmosphere 1.12.2, Hekate 6.5.5 and 12 starter apps (88 MB, fits).                     |
|  It does not make an emuMMC; you do that on the console, and Help shows how.   [ Set up card ]|
|                                                                                              |
|  What is included            (v)                                                              |
|    Start-up files  Atmosphere, Hekate                                                        |
|    Starter apps    Sphaira, Ultrahand, sys-patch, Checkpoint ... (12)      [Choose apps...]  |
|                                                                                              |
|  Not what you wanted? [Use this card for my own files]  (we will not offer to set it up again)|
+----------------------------------------------------------------------------------------------+
```

A `needs_format` card shows the same frame with one calm paragraph: "This card is not set up in a way the console can start from. Format it as FAT32 with
your computer's disk tool, then press Look again. (Formatting inside this app is coming with Clone.)" and the single button **Look again**.

**D. Nothing needs doing**

```
+-- My SD ------------------------------------------------------------------------------------+
| SWITCHTEST   Switch card, 58 GB, 41.2 GB free            Last checked just now  [Look again] |
|                                                                                              |
|  Your card is up to date.                                                                    |
|  Atmosphere 1.12.2, Hekate 6.5.5, firmware 23.5.0 and 26 apps are current.            |
|  Your games have everything your library has.                                                |
|                                                                                              |
|  v Show everything on this card (28)                                                         |
|  Recommended for you (3 more)            Browse more apps (518 available)...                 |
+----------------------------------------------------------------------------------------------+
```

The primary button is the quiet **Look again**; there is no loud call to action when there is none.

**E. Working (looking, then making current)**

```
Looking (first load, or Look again)
+-- My SD ------------------------------------------------------------------------------------+
| SWITCHTEST   Switch card, 58 GB                           Looking at your card...            |
|  Reading start-up files   done                                                               |
|  Reading apps             21 of 28                                                           |
|  Checking for newer versions   12 of 48                                                      |
|  -- the groups below fill in row by row as answers arrive; rows keep their final height --  |
|  [A] Atmosphere        1.12.1                    checking...                                 |
|  [H] Hekate            6.5.5                     Up to date                                  |
|  [ ] ################        ####                  ######      (quiet skeleton rows)           |
+----------------------------------------------------------------------------------------------+

Making current
+-- Making your card current -------------------------------------------------------[ Stop ]-+
|  Step 2 of 5: Updating Hekate (3 of 4 things done)                                           |
|  [====================------]  62 MB of 96 MB    about 40 seconds left                       |
|  Please keep the card plugged in. You can keep using the app.                                |
|   (ok) Atmosphere 1.12.2            (..) Hekate 6.5.5       ( ) sys-patch    ( ) Ultrahand   |
+----------------------------------------------------------------------------------------------+
```

After: "Done. 4 things updated, 1 added. Your card is checked." with an **Undo** bar and the row list re-read from the card. The
"Stop" button says in its tooltip that it is safe.

### 5.4 Behaviour details

- **Freshness is shown, never hidden.** The cached look is shown at once with its age; a refresh runs in the background and rows settle one at a time. The
  catalogue and release checks need the network and say so ("Checked online 3 minutes ago"); offline, rows keep what the card shows and the status
  becomes "Can't check online right now" (calm, three parts).
- **Pinned and ignored.** Any row can be set to "Leave this one alone" (stored per card in the manifest). Left-alone things never appear in a plan and are
  counted as "1 left alone".
- **Individual actions** (Install, Update, Uninstall) are the same engine plan with a single item and the same review, so there is exactly one way to change a
  card. Uninstall of an app deletes only files recorded for it (section 10) and says which.
- **Look-only cards** show the same page, with one banner that says why (UX audit finding 43, built 2026-11-30): the one change button in the hero is disabled and points at the banner, and the rows and areas carry no change buttons at all, so nothing pretends to work; **Save the update to a folder** is the action.
- **Keyboard and screen readers:** the group titles are headings, each row is a list item with a button group, status is words plus a mark, the review is the
  shared dialog.

## 6. The Game library screen

### 6.1 Folders

A library is one or more **game folders**, listed once and used everywhere a folder is needed (Add games, Update my games' sources, Game library, the Library
tools, and even the firmware and homebrew-package folders: a folder has a **purpose**).

```
+-- Game library -----------------------------------------------------------------------------+
|  Your game folders                                                       [ Add a folder ]    |
|  /home/me/Shares/Games/Switch   412 games, 38 updates, 61 extras   checked 2 hours ago   (...)|
|  /media/usb/Switch2             118 games                          [Can't reach right now]    |
```

- Empty state: the **Add a folder** button is centred in the page with one sentence ("Tell us where your game files are. We only read them."), no other control.
- `library.json` gains a `purpose` per folder (`games` by default; `firmware`, `apps` and `themes` for the other screens that need a folder) so *one* list of
  places serves every area. Existing files keep working (the field defaults).
- A folder shows its state in words (reachable or not, last scan, counts), a menu (Rescan, Pause, Remove from list: "your files are not deleted").
- Scan is one primary button, **Look for games**. It streams: rows appear while the scan is running (section 12.2), progress says "Looked at 140 of 530",
  Cancel is safe, a stopped scan resumes (the index is saved every 25 packages; this is already how `library-scan` works).

### 6.2 The list

Grouped by game: one row per **game**, not per file. A row:

```
[cover] Pokemon Quest                  Base 1.0.0   Update 1.0.4   Extra: 3 of 5     3 files      [Details]
        Game Freak                      ok           ok            2 missing                      [Add to card v]
```

- **Cover** is the game's own icon from its control data (the engine already reads it for packages: `title-info`), neutral tile when missing.
- **Columns:** name (maker under it), base version, update version when present, extra content count (have/known), size, state tags: *Complete*, *Missing
  update*, *Missing extra content*, *Damaged*, *Not on any card*, *On SWITCHTEST*.
- **Search and filter** in one toolbar: search by name or id; filter menu with live counts: On the selected card / Not on it / Missing an update / Missing extra
  content / Damaged / Duplicates / In folder X; sort: Name, Newest, Size.
- **Groups:** A/B/C headers (sticky) and a "Group by" menu: None, Letter, Folder, Status. Collapsible groups, remembered.
- **Detail drawer:** artwork, versions found (every package with its folder), what the library is missing for this game (update, extras), what the *card* has
  and lacks, and the actions below.
  *(Built for the card's own Game details panel, 2026-11-28: the parts of a game with every extra on its own row, see docs/UX.md 3.2a and docs/API_SURFACE.md "Parts of a game and names of extras". The library's drawer can reuse `GameParts` and the same `title_names` lookup.)*

### 6.3 Library tools (game-manager abilities)

Every tool is plan then confirm, writes only inside the person's own library folders (or the card through the existing install pipeline), and says what it will
touch first. None changes a package's bytes except Convert, which is byte-exact by hash.

| Tool | What it does | Feasibility and lawfulness |
| --- | --- | --- |
| **Find what's missing** | Per game: newest update and extra content the **library** has but the card lacks (exists today: `library_plan`), and optionally what exists **online** (titledb `versions.json`, MIT, metadata only, opt-in) but the library lacks | Engine exists for the first; the online second opinion is a P2 in PARITY. Never downloads games; it only says a newer version exists |
| **Tidy names** | Rename files to `Name [TitleID][vVersion].ext` from the content meta (never from the old name) | Rename only; plan lists every old and new path; written as a journal so **Undo** restores names |
| **Consolidate folders** | Find the same content in several folders (by content ids from the headers) and offer to keep one copy in a chosen folder | Copy then verify by hash, then (only if the person ticks it) remove the duplicate; hash check is the existing byte-exact rule |
| **Find damaged files** | `package-verify` across the library | Exists per package; add a bulk, resumable run |
| **Install to the card** | The existing Add games wizard, opened with the selected games | Proven path |
| **Convert** | NSP <-> NSZ and XCI <-> XCZ: compress or decompress, then verify every inner NCA against its content id | Feasible in Rust: the reader (`core/ncz.rs`) exists, a writer (zstd, NCZ section table) is new work. **Byte-exact for the NCAs**, not for the container. XCI -> NSP is *not* offered: it needs tickets the cartridge does not carry and a rebuilt container |
| **Install to the Switch** | Send to a console running Sphaira/DBI (section 11) | Later; needs the remote work first |

Lawfulness note, stated in Help in plain words: the app reads, organises, verifies and installs the person's own files. It never fetches game content, and it
refuses what it cannot prove (a copy made for another console, a damaged package). The online catalogue of versions is metadata.

### 6.4 Config manager, rebuilt

Config manager becomes **Advanced > Card settings**: a short list of the settings people actually change (Atmosphere `system_settings.ini`, `exosphere.ini`,
Hekate boot entries and the emuMMC pointer), each a labelled control with a plain sentence, a "Recommended" button and the diff-before-save PlanReview, plus
one "Edit as text" disclosure for the power user. Every write goes through the same care plan (so it has Undo and the main-card refusal). The raw template
editor and its diff modals stay as a disclosure, rewritten with `t()`. It must look finished: the same list rows, no boxes in boxes, no raw keys by
default.

## 7. "Make this card current": the plan and apply model

### 7.1 The pipeline (same shape as every write in the product)

| Step | Engine command | Writes | Notes |
| --- | --- | --- | --- |
| **Plan** | `care_plan` | nothing | Reads the card, the catalogue, the library. Returns parts, steps, sizes, downloads, space, refusals, warnings, `plan_hash`. |
| **Build** | `care_build` (confirm = `plan_hash`) | **only a staging folder on this computer** | Downloads each file, checks size and SHA-256 (the digest GitHub computed, the catalogue's `md5` as a second check only when it is all there is), unpacks with the existing safe archive code, merges configs, never touches the card. Returns `stage_id`. |
| **Apply** | `care_apply` (confirm = `stage_id`) | the card's files, through the transaction journal | Copies staged files to the card with the same old-state backup the legacy transaction keeps (replaced files saved to `~/switch-sd-backups/care/<id>/`), an undo record, and a journal that resumes after a power cut. Refuses the main card and anything that is not USB or removable (the same card guard as the raw writer). |
| **Finish** | inside apply | the card's files | Writes the card's manifest, runs the clean-ups (7.3), and writes libget records for catalogue installs (section 10). Safe to repeat. |
| **Verify** | `care_verify` (also runs after apply) | nothing | Re-reads the card and compares with the plan; the screen shows what it found. |
| **Undo** | `care_undo` (confirm = undo id) | the card's files | Puts back the saved files and removes what was added; refuses when the card moved on (files changed since) and says which. |

Games are a *second part* of the same plan, using the **existing** pipeline untouched: `library_plan` actions become queue steps (install-plan, build a
delta, apply with the Rust writer, finish) in the Waiting list. Default policy matches PRODUCT_DESIGN 9.1: updates and extra content for games already on the
card; never new games, never removals, never downgrades. The person sees them as one line in the same review.

### 7.2 What the plan computes

1. **Facts**: for each thing the card has (section 8) and each thing the person wants (the starter set, anything in the manifest, anything the person ticked).
2. **Targets**: the latest release from each thing's recorded origin (section 9), cached with its age.
3. **Verdicts**: current, behind (with the versions), not present, newer than the list, unknown version.
4. **Order**: core first (Atmosphere, then Hekate), then firmware, then apps, then game updates, then clean-ups. Atmosphere and Hekate are brought up *before*
   the firmware because they must support it (8.4).
5. **Space and fit** on the card (the same space bar as Add games), with the largest pieces named when it does not fit.
6. **Clean-ups** that the plan *causes* (7.3), listed in the sentence.
7. **Refusals and warnings** in the engine's plain voice: "Atmosphere 1.12.2 supports up to 23.5.0, so firmware 24.0.0 is not offered yet."

### 7.3 Automatic clean-ups after changes that can break things

The engine already knows these (`preflight`, `contents`, `ovlcheck`); the plan turns them from findings into steps, each reversible, each named in the review:

| When the plan changes... | The engine does | How it can be reversed |
| --- | --- | --- |
| firmware (or Atmosphere to a version that supports a newer system) | **Switches off Home Menu themes** (`contents::quarantine` for applet mods; the theme guard is checked first) | `contents::restore`; the result says "Your themes are saved. Switch them back on from Card settings once you have checked they work." |
| Atmosphere | Removes the old `atmosphere` files the release lists as stale (`clean_paths` in the source definition), keeps the person's `config/` and `hosts` | Backup folder of the apply |
| Atmosphere or firmware, with static sigpatches present | Warns, and offers to replace them with sys-patch (never silently) | Backup |
| Hekate | Keeps only the newest payload in the root, replaces `bootloader/update.bin`, keeps `hekate_ipl.ini` and `bootloader/ini/` | Backup |
| any | Overlays marked incompatible with Atmosphere 1.10+ are listed and updated if a newer version exists; otherwise left and named | n/a |

Nothing in this table deletes the person's own files; the backup of every replaced or removed file is part of the undo record.

### 7.4 What the person sees

The review (PlanReview) has the sentence, then a compact "Step by step" list in the real order (the old timeline, as text), the space bar, the notes ("Good to
know", "This can't be done yet"), and the primary **Make this card current**. After the work the result is the UndoBar ("Changed your mind? Undo.") and the
re-read My SD. An error is the three-part message with the safe state ("Your card was not changed. The files are in your downloads folder.").

### 7.5 Safety with the main card

Repeating the rule where it is easiest to break: `care_apply`, `care_undo` and `care_finish` call the same guard as `apply_delta` (`target.refuse_main`, USB or
removable only, identity of the card recorded at plan time and compared at apply time). The legacy installer path is **removed** with the legacy screens so no
second, unguarded writer survives. A test writes a plan against a fake main card and expects "protected" at every step.

## 8. Reading the card: versions from the files themselves

All of this is read-only and works with no network, no keys and no workspace.

### 8.1 Atmosphere: `atmosphere/package3`

The header of `package3` carries the release (`ExternalPackageHeader` in `fusee/program/source/fusee_external_package.hpp` of the Atmosphere source: magic
`PK31`, then `supported_hos_version`, `release_version`, `git_revision`). **Verified on 2026-11-28 against a real card's file** (the copy under
`scratch/ws-rcm/SD/atmosphere/package3`, 8 MiB; a file copy, not a card):

| Offset | Size | Field | Bytes seen | Meaning |
| --- | --- | --- | --- | --- |
| 0x00 | 4 | magic | `PK31` | package3 |
| 0x34 | 4 (LE) | `supported_hos_version` | `00 00 05 17` = 0x17050000 | firmware **23.5.0** (major 0x17, minor 5, micro 0) |
| 0x38 | 4 (LE) | `release_version` | `00 02 0c 01` = 0x010c0200 | Atmosphere **1.12.2** (major 1, minor 0x0c, micro 2) |
| 0x3C | 4 (LE) | `git_revision` | `03 37 3f 4e` = 0x4e3f3703 | commit starting `4e3f370` (the 1.12.2 release commit) |

So one 64-byte read gives "Atmosphere 1.12.2, supports firmware up to 23.5.0". A file that is not `PK31` (a very old Atmosphere) reads as "older Atmosphere, version
unknown" and is always offered an update. The latest Atmosphere's own support is **machine readable from its source**: `ATMOSPHERE_TARGET_FIRMWARE_CURRENT` in
`libraries/libvapours/include/vapours/ams/ams_target_firmware.h` (it reads `23_5_0` at release 1.12.2) and `ATMOSPHERE_RELEASE_VERSION_*` in `ams_api_version.h`; the
release notes say the same in prose ("Basic support was added for 23.5.0."). The engine reads the header at the release's tag; the prose is only a cross-check.
(Today `core/firmware.rs::support_notes` scrapes prose; it stays as the fallback.)

### 8.2 Hekate: the payload's own version block

Hekate stamps its payload with an `ipl_ver_meta_t` (`bootloader/main.c`: magic `BL_MAGIC` "ICTC", then the version as `'0'+major`, `'0'+minor`, `'0'+hotfix`, a
release byte); `is_ipl_updated` in the same file reads it at `PATCHED_RELOC_SZ (0x94) + sizeof(boot_cfg_t)`. **Verified on the same real card copy:**
`bootloader/update.bin` and `hekate_ctcaer_6.5.5.bin` are byte-identical, and at 0x118 hold `49 43 54 43 36 35 35 31` = "ICTC6551" = Hekate **6.5.5**. The reader
checks `bootloader/update.bin` first, then any `hekate_ctcaer_*.bin` in the root, and uses a file name only as a hint when no file has the block (and says "version
from the file name"). Presence checks stay: `bootloader/sys/nyx.bin`, `bootloader/update.bin`. The latest Hekate's supported firmware is on its release page
("Latest HOS supported: 23.5.0").

### 8.3 Other things on the card

| Thing | How the version is found |
| --- | --- |
| Homebrew `.nro` | The NRO's own NACP (`core/nro_scanner.rs` already reads title, author, version and the icon) |
| Sysmodules, overlays | The card's manifest first; otherwise a hash of the main file against the release asset's file (so "installed by hand" can still be matched) |
| Anything we installed | The card's manifest (section 10) |
| Firmware | The card's emuMMC (`firmware_status`, needs keys and raw read access) |

### 8.4 Firmware: three numbers, computed by the engine for the selected card

| Number | Where it comes from | Never from |
| --- | --- | --- |
| `installed` | The selected card's emuMMC (`firmware_status`). A card with no emuMMC has **no visible version** (the console's own storage cannot be read from the card): the row says "This card has no emuMMC, so the console's own firmware can't be seen from here" and shows only what Atmosphere on the card supports. | The workspace, a setting, the last download |
| `official_latest` | NinUpdates' public feed for the Switch (`yls8.mtheall.com/ninupdates/feed.php`: items titled "Switch 23.5.0", dated 2026-11-10 when checked) | A constant in the program |
| `supported_max` | The **lower** of: what the card's Atmosphere supports (8.1), what the latest Atmosphere release supports (8.1, source header), what the latest Hekate supports | A constant in the program |
| `recommended` | The newest version that is `<= min(official_latest, supported_max)` **and** has a verified source (9.4) | |

Verdict in words: "Up to date", "Update ready: 23.0.1 to 23.5.0", "A newer firmware (24.0.0) is out, but Atmosphere does not support it yet. Stay on 23.5.0 for
now." The last case is the most important sentence the screen can say, and it never appears when it is not true.

Where the files go: the engine resolves the **selected card** to its mount point, refuses the main card and any card that is not mounted writable, and
puts the verified files in the card's `firmware/` folder (the folder Daybreak reads) in the same care plan, after Atmosphere and Hekate and before the theme
clean-up. The next step ("Open Daybreak on your console and choose Install") is one sentence after the result, not a six-step checklist. Installing straight into
an emuMMC through the delta writer is the designed next step (PRODUCT_DESIGN 8.1, "Firmware: install through the delta writer"). The legacy download into the
workspace folder is removed.

## 9. Data sources and the catalogue

### 9.1 Research notes

| Source | What it is | Findings (checked 2026-11-28) | Use |
| --- | --- | --- | --- |
| **Homebrew App Store, official CDN** `https://switch.cdn.fortheusers.org/repo.json` | The package list the console's Homebrew App Store reads (libget "repo") | **518 packages**, last modified 2026-11-25, 159 entries updated in 2026; includes Hekate 6.5.5 (12/11/2026), Sphaira 1.1.1, Ultrahand 2.5.4, Goldleaf 1.2.1; no Atmosphere. Entry fields: `name`, `title`, `author`, `category` (game, tool, emu, advanced, theme, ...), `version`, `license`, `description`, `details`, `changelog`, `url` (project page), `binary` (path of the main file), `md5`, `filesize`, `extracted`, `updated`, `app_dls`, `screens`. Per package: `/packages/<name>/icon.png`, `/packages/<name>/info.json`, `/packages/<name>/manifest.install`, `/zips/<name>.zip` (all answered 200). | **Primary public catalogue** |
| `https://switchbru.com/appstore/repo.json` | The Homebrew App Store's own mirror | Same format, **395 packages, last modified 2026-06-16**: stale next to the CDN. `access-control-allow-origin: *` | Fallback mirror only |
| **libget** (fortheusers, GPLv3) | The package manager behind the store | A repo serves `repo.json`; `zips/<name>.zip` holds the files plus `info.json` and `manifest.install`; installed state is kept under a `.get/packages` folder; `manifest.install` lines start `U:` (replaced on every update) or `G:` (kept once installed: user changes survive) | The tracking model to be compatible with (section 10) |
| **GitHub Releases** | Where Atmosphere and 20 of the 48 starter apps (not in the store) are published | The 48 built-in entries are all `github_release`; 28 of 48 also appear in the store by name; Atmosphere, DBI, Lockpick_RCM, sys-patch, Awoo and 15 more do not | Origin kind for everything the store lacks |
| **Atmosphere source** | `ams_target_firmware.h` and `ams_api_version.h` at the release tag | Machine-readable supported firmware and release number | Firmware logic (8.4) |
| **NinUpdates** | Public reports of Nintendo's update servers | RSS feed lists Switch 23.5.0 (2026-11-10); source code on GitHub (yellows8/ninupdates); no documented API | Newest official firmware |
| **blawar/titledb** (MIT) | Metadata only: `versions.json` per title id, `cnmts.json`, region name files (`US.en.json`: about 90 MB, 26 MB gzipped, keyed by shop id with `id` and `name`) | Not downloaded by default; **the names file is used (2026-11-28) only when the person turns on "Look up game and extra names online"**, as one conditional gzip request on `raw.githubusercontent.com` cached three days (`core/titlenames.rs`) | Names of extras (the card stores none); optional "what exists online" for the library |
| Firmware ZIPs | Mirrors of the official system update | The program's current default repository (`THZoria/NX_Firmware`) shows no licence text, no statement of origin, and a file listing that includes key files; the archive.org links in the view are unreviewed | See 9.4: **no mirror is baked in; the person or the owner picks one** |

Licensing and etiquette:

- The catalogue lists **other people's software**; each package carries its own licence in the `license` field (in the CDN list 147 GPLv3, 103 `n/a`, 91 GPLv2, 62
  MIT, and a long tail of "none" and blanks). The app is a download manager (like the store's own client): it downloads the package the person asks for, shows its
  licence and project page in the detail, and never repackages. Packages with `n/a` or `none` get a calm line "No licence stated", and the person decides.
- Catalogue access is polite: one `repo.json` request per refresh with `If-None-Match`/`If-Modified-Since`, a refresh at most every six hours unless the person
  presses Look again, an identifying but generic user agent, and no data about the card or the person ever sent.
- GitHub's unauthenticated API allows 60 requests an hour; 48 sources checked one by one would exhaust it. The engine uses `ETag` conditional requests (a 304 does not
  count), a cache, and the catalogue for anything the store carries.

### 9.2 One catalogue, several origins

The catalogue is the merge of **origins**, each with a trust label:

| Origin kind | Examples | Version check | Install | Trust label |
| --- | --- | --- | --- | --- |
| `builtin` | The reviewed starter list (`sources.defaults.json`, cleaned: no emoji, a `group`, a `purpose`) | GitHub release tag | Release asset | "Recommended" |
| `appstore` | The CDN repo | `repo.json` `version` and `updated` | `zips/<name>.zip` + `manifest.install` | "From the Homebrew App Store" |
| `github` | Anything the person adds (`owner/repo`) | Release tag | Release asset (pattern) | "From GitHub: owner/repo" |
| `file` | A zip in a library folder with purpose `apps` | Hash | Unzip | "From your own file" |

One canonical id per app: a built-in entry that matches a store package (by repository URL, then by name) is **one row** that lists both origins and prefers the one it
was installed from. Versions in the store are free text (78 of 395 mirror entries are not plain numbers, for example a date), so the engine compares with a tolerant
comparer (numbers when both are numbers, otherwise "different from installed, check date") and never claims "newer" it cannot prove.

### 9.3 Browsing

"Browse more apps" is a virtualised list over the catalogue (518 rows now, more later): icon, name, one-line description, author, category, licence word, an
install button; search and category filter; a detail drawer with the store's `details`, `changelog`, screenshots count, project link and licence. Nothing in it is
fetched until the drawer is opened, except the first `repo.json`.

### 9.4 Firmware sources

Firmware bytes are the legally sensitive part, so the engine takes no side: `firmware_sources` is a **configured list** (empty on first run), each entry a GitHub
release feed, a folder, or a URL template the person typed, with the origin shown to them ("Using your folder /home/me/firmware" or "Using THZoria/NX_Firmware, which
nobody here has reviewed: [Use it] [Choose another]"). The owner decides the shipped default (section 19, question 7). Every source is verified the same way:

1. SHA-256 of the archive against the digest the host published, when there is one;
2. every NCA's SHA-256 prefix against its own content id (this is the check `fwinstall` already performs: "Package NCAs whose SHA-256 does not match their own content id");
3. the system update's version (from its meta) must equal the version asked for;
4. optionally (to be confirmed against NinUpdates' per-version report) the update's content ids against the public report for that version.

A firmware version that fails any step is not placed on the card.

## 10. Install tracking: where did this come from?

Each card carries its own record, so a card is self-describing on any computer: `switch/switch-sd-mgr/installed.json` on the card (inside the `switch/` folder
the homebrew world already uses; a location to be confirmed on a test card before building).

```json
{ "version": 1,
  "tool": "switch-sd-mgr 7.1.0",
  "items": {
    "atmosphere": {
      "origin": { "kind": "github", "repo": "Atmosphere-NX/Atmosphere" },
      "version": "1.12.2", "installed_at": "2026-11-28T18:02:11Z",
      "asset": { "name": "atmosphere-1.12.2-...zip", "sha256": "..." },
      "files": [ { "path": "atmosphere/package3", "sha256": "...", "mode": "U" } ],
      "left_alone": false },
    "checkpoint": {
      "origin": { "kind": "appstore", "repo": "https://switch.cdn.fortheusers.org", "name": "Checkpoint" },
      "version": "3.8.0", "installed_at": "...", "asset": { "name": "Checkpoint.zip", "md5": "..." },
      "files": [ { "path": "switch/Checkpoint/Checkpoint.nro", "sha256": "...", "mode": "U" } ] } } }
```

- **Updates come from the same place.** A plan for `checkpoint` reads `origin`; it never silently moves an app to another source. Moving is an explicit
  row action ("Get this from GitHub instead").
- **`mode`** is the libget idea: `U` files are replaced on update, `G` files (configs, the person's own settings) are written once and kept. Configs are `G` by default.
- **Uninstall** removes only the recorded files whose hash still matches (a file the person edited is kept and listed), then empty folders.
- **For store installs we also write libget's own records** (`info.json` and `manifest.install`, from the package) in the place the console's Homebrew App Store reads
  (location to be confirmed on a test card), so the store on the console and this app agree about what is installed. Where the location is not confirmed this step is
  skipped and the plan says nothing about it.
- **Migration:** the legacy workspace `configs/manifest.lock` (logical `sd/...` paths) is read once when a card is first looked at: a lock entry whose files all exist on
  the card with matching hashes is adopted into the card's record (origin from the lock's `source_repo`); the lock is then never read for decisions again.
- **Installed by hand:** items found on the card and matched to the catalogue by hash or NACP name but not in the record are shown as "Installed by hand" until the
  person chooses **Keep an eye on this**.

## 11. Remote management and the RCM payload launcher: feasibility

### 11.1 RCM payload launcher ("Boot a payload")

**Goal.** With a Switch in RCM connected by USB, the person picks a payload (Hekate, Atmosphere's `fusee.bin`, a custom `.bin`) and the computer sends it. The
product today only *copies* payloads into a dongle folder (`rcm_root`, "Boot Bin"), which is the part the owner found confusing.

**What exists in Rust.** `tegra-rcm` 0.7.1 (the `switcheroo` project, released 2024-07-16): Linux and macOS through `rusb`, Windows through the `libusbk` crate; its README says Windows is
work in progress; Linux uses raw `usbfs` ioctls (its dependency list names `nix` with `ioctl`), which is how the oversized control request of the bootROM exploit is sent. **Its licence
is GPL-2.0-or-later, and this project is MIT**: adding it as a dependency would make the shipped program GPL. Options: (a) write the small, public protocol client ourselves behind `platform/`
(the exploit is public and documented; the work is the device wait, the payload header and the intermezzo, about a few hundred lines) using `rusb` (MIT) or `nusb` (MIT or
Apache-2.0, 0.2.9, Windows, macOS, Linux); (b) keep it out of the product and only guide.

| Platform | What is needed | Risk |
| --- | --- | --- |
| Linux | The USB id `0955:7321` must be openable by the user: a udev rule (the helper install already writes one for card reads; it grows a second line, `TAG+="uaccess"`) | Low. The oversized control transfer needs usbfs access, not libusb alone |
| macOS | `rusb` works; no driver | Low to medium; untested here |
| Windows | The Switch in RCM shows as an unknown "APX" device. Tools for this (TegraRcmSmash, TegraRcmGUI) install a **libusbK** driver for it; WinUSB cannot send the oversized request | **High**: a driver install (admin, Zadig-style) the app must not do silently; signed-driver and antivirus friction; `tegra-rcm`'s Windows path is "WIP". Ship Windows as "Guide only" until a lab proves it |

Scope proposal: **Phase 10, Linux first**, behind a build feature. Plain words: "Put your Switch in RCM, connect it, choose Hekate, press **Send**." The send step writes
nothing on any card and needs no password after the one-time rule. Risks to state: only works on units with the unpatched Tegra X1; a wrong payload can leave the console
at a black screen (hold power to restart); legal/policy risk is the exploit itself is public (CVE-2018-6242). The app only sends payloads the person picked from a folder; it never
fetches a payload for them except Hekate and Atmosphere from the care flow.

### 11.2 Remote management of a Switch

| Route | How it works | PC side in Rust | Switch side | Verdict |
| --- | --- | --- | --- | --- |
| **FTP over the network** | A homebrew FTP server on the console; recommend one maintained Switch 1 server after checking its current upstream release, keep other servers as compatibility cases | `suppaftp` client; pure TCP, no device driver | One short instruction, address and **Connect**; credentials last only for the session | **Owner selected FTP first on 2026-11-29.** Build a concise connection-first page and file browser with upload/download; review any overwrite/delete by exact name. Files only, no raw or emuMMC writes. The owner accepts temporary unencrypted FTP. Game installs remain on the local card engine. |
| **SSH/SFTP** | The existing `RemoteView` (crate `ssh2`) | Exists | No SSH server was found in the owner's Switch 1 homebrew folders | Retire the Switch-facing SSH screen and its remote install/config-edit claims. Keep SSH only if a separate non-Switch use case is established later. |
| **MTP over USB (Haze, shipped in the Atmosphere pack, `switch/haze.nro`)** | The console appears as a portable device | Windows and macOS file managers and Linux's gvfs already mount it | Haze | **Do not write an MTP client.** Treat an OS-mounted Haze as just another folder the app can read and (for files) write: "Switch over USB" appears as a mounted target. A Rust MTP client needs libusb access to a device Windows already owns |
| **USB install protocols** (DBI backend, Tinfoil, Goldleaf) | A USB bulk protocol the console app speaks | `nusb`/`rusb`; the reference DBI backend is a Python script, which we would re-implement in Rust | Needs the app running and, on Windows, a WinUSB/libusbK driver | **Later (Phase 12+)**: highest effort, driver risk, and it adds nothing the offline install does not do better |

What "install to the Switch" can honestly mean in this product: (1) send *files* (homebrew, themes, the firmware folder) over FTP or an MTP-mounted folder, and (2) hand packages to
a console-side installer app. Neither replaces writing the card directly, which stays the product's strength.

## 12. Visual language

Everything reuses `src/styles/tokens.css` (the two designed palettes, the type, space, radius and motion scales); nothing here adds a colour outside it, and
`npm run styles:check` stays the gate. New skeleton colours are two new tokens (`--skeleton`, `--skeleton-sheen`) in `tokens.css`.

### 12.1 Density and spacing

Rows are `--row-h` (3.5 rem) with 12 px vertical padding, hairlines between rows, group titles in `--text-section`, one filled primary per screen section (UX 8.3). The My SD
page is one reading column up to 60 rem (wider than the 46 rem flow measure because rows hold a version column), the list scrolls in the page, the header and the "Make current"
sentence stay at the top. A group of rows is never inside a bordered box; the tile style (a bordered card) exists only for the card list in the all-cards view.

### 12.2 Loading and progress: purposeful, not a grey block

The old `.skeleton` is one rounded grey rectangle pulsing its opacity. Replace it with **structure-matching skeletons plus words**:

| Area | What the person sees | Behaviour |
| --- | --- | --- |
| **Scanning a card** | The My SD page with its real header, then group titles in place; under each, rows built from the real row grid (a 2.5 rem icon square, a 12 rem and a 6 rem text bar, a 5 rem status bar). A line says what is happening in words: "Reading start-up files ... Reading apps, 21 of 28 ... Checking for newer versions, 12 of 48". | Rows resolve in place, top to bottom, with a 120 ms fade; **row heights never change**, so the page never jumps. A determinate bar appears only when a total is known. |
| **Scanning a library** | A counting header ("Looked at 140 of 530 files, 118 games found") and one chip per folder with its own count; the list below **fills while it scans**, newest group at the end; the first screenful appears within a second | Cancel is always visible and says it is safe; "You can keep using the app." Honest time: the cold 530-package scan over a network share took 64 s (docs/LIBRARY.md), so the estimate is shown only once it is stable |
| **Checking for updates** | Each row shows a tiny "checking..." mark in the status column, then settles; the header counts "checked 12 of 48"; offline resolves to "Can't check online right now" calmly, per row | Network calls run in parallel (limit 4) and stream results through events, so the screen never waits for the slowest one |
| **Making current** | The working panel (wireframe E): the step in words, a real byte bar, per-item ticks | Progress comes from the engine's progress events with plain sentences |

The motion itself: a single soft **sheen** (a low-contrast band sliding across the bars with `transform: translateX`, 1.6 s, one `animation` property), two tokens for its
colours, and nothing else moving. No spinners inside a row, no bouncing, no pulsing opacity of whole panels.

`prefers-reduced-motion: reduce`: no sheen, no sweep, no fade; the skeleton bars are static (`--skeleton`), progress widths change without a transition, and every
loading state still shows its words and counts (they carry the information). Rule enforced by the style check: any `animation` or `transition` outside
`@media (prefers-reduced-motion: no-preference)` fails `styles:check`. Loading regions use `aria-busy="true"` and a polite live region that announces changes at most every
few seconds ("Reading apps, 21 of 28").

> **Update (2026-11-28):** the owner asked for richer, progress-driven loading animations, so the "one sheen, nothing else moving" rule above is superseded by the loading system built in `src/components/kit` and described in `docs/UX.md` 8.8 (scenes for a card, a library, update checks and staged jobs, skeleton rows from the real rows, an inline ring, a gallery at `?mock=1&gallery=1`). The reduced-motion contract and the style-check rule in this section are unchanged and now enforced by `npm run styles:check`.

### 12.3 Icon policy

- **No emoji and no globe, anywhere.** Names in the catalogue are plain text (the 44 emoji names are cleaned at the source and the engine strips any emoji from a display name).
- **Real icons, in this order:** (1) the icon inside an installed `.nro` (the card's own file, no network; `nro_scanner` already extracts it), (2) the catalogue icon
  (`packages/<name>/icon.png`, fetched when a row is first shown, cached), (3) for games the Control NCA icon (existing), (4) a **neutral monogram tile**: the first letter in
  `--text` on `--art-bg`, the same size as a real icon, no colour per app. Atmosphere and Hekate use the monogram tile in the "Start-up files" group (no logos are shipped or fetched).
- UX.md 8.3 and 8.5 say a game with no picture gets a neutral tile with a glyph "never initials". That stays for **games**. The monogram is the rule for **apps and packages only**,
  small, and only until a real icon exists (question 6).
- **One icon cache and one command.** `icon_get { kind, key }` returns a data URL (or the bytes as a binary response, not a JSON array) from
  `<cache folder>/switch-sd-mgr/icons/{games,apps,catalog}/`; entries are keyed by content (title id and control hash; NRO hash; catalogue name and `updated`), written once, and
  checked by size. The old `cmd_get_icon` and the three copies of the React icon component are deleted. Icons load for visible rows only, six at a time.

## 13. Accessibility and reduced motion

All of UX section 6 applies, plus: group titles are real headings; the row's status is text; **Make this card current** is the only primary; the review and the working panel
are the shared dialog and live region; every dialog restores focus; the loading states announce words, not "loading"; targets are 44 px for the primary and 40 px for rows;
the page works at 200 percent text and at 800 px (the card list stacks, the version moves under the name); reduced motion is section 12.2; colour is never the only signal
(each status has a mark and a word); keyboard: `/` focuses search, Enter on a row opens its detail, the review is reachable by Tab from the header sentence.

## 14. Performance: hundreds of items

| Concern | Plan |
| --- | --- |
| Game list of hundreds or thousands | The existing hand-windowed list and grid (a test already keeps 1500 games under 60 DOM nodes) with `rem` heights; group headers are rows in the same windowing, so grouping costs nothing extra |
| Search and filter | The engine sends **light rows** (id, name, versions, counts, size, flags; about 200 bytes each, 2,000 games is 400 KB) once; search, filter and sort run in the view over those rows; details load on open |
| Scan speed | The engine's scan is unchanged (headers only; 530 packages cold 64 s, warm 30 s over a share) but **streams**: an event per batch of 25 rows (the index is already flushed every 25) so the list fills while it runs; the warm path is dominated by walking and `stat`; add a `quick` pass that trusts `(path, size, mtime)` and defers the walk of a source that answered recently |
| Memory | The library index is held once in the engine, keyed by its modification time; the view holds light rows only |
| Catalogue (518 now) | One `repo.json` parsed in Rust (1.7 MB); the engine returns pages of 100 rows and a search over name, title and description; `details` and `changelog` (the heavy text) are sent only for the open item |
| Icons | Visible rows only, six at a time, data URLs cached in memory by key; a missing icon becomes the monogram immediately so the row never waits |
| Several cards | `care_cards` is cheap and polled; `care_status` runs per selected card and is cached 30 s; "update all" plans cards one at a time (a plan reads a card and the catalogue; the catalogue answer is shared) |
| Updates check | At most four parallel requests, conditional requests, a six-hour cache, a hard overall time limit with a calm "Couldn't check 3 of 48 right now" result |
| UI freeze | All work stays off the UI thread as today; the view never loops over thousands of rows in render without windowing |

Targets, added to PRODUCT_DESIGN section 6 when built: My SD shows the cached look in under 200 ms and the fresh card facts in under 1.5 s; a 2,000-game library list scrolls at 60 fps on the laptop; typing in search
updates in under 50 ms.

## 15. Engine commands: one engine, three faces

New names follow the existing pattern: MCP tool = `games` subcommand with dashes = `cmd_` Tauri command. A test (`every_capability_exists_on_all_three_faces`) and `clihelp.rs` rows are part of
each phase. **WRITES** tools need `--allow-write`, a `confirm`, and `--allow-root` for any path.

| MCP tool (CLI `games ...`) | Tauri command | Reads / writes | Purpose |
| --- | --- | --- | --- |
| `care_cards` | `cmd_care_cards` | reads | Every attached card, classified (4.1) |
| `care_status` | `cmd_care_status` | reads (network optional) | One card's groups, rows and verdicts |
| `care_plan` | `cmd_care_plan` | reads | The plan (7.2) for one card; `care_plan_all` for several |
| `care_build` | `cmd_care_build` | WRITES a staging folder | Download, verify, stage (7.1) |
| `care_apply` | `cmd_care_apply` | WRITES the card's files | Apply staged files, finish, write manifests (never the main card) |
| `care_verify` | `cmd_care_verify` | reads | Compare the card with the plan |
| `care_undo` | `cmd_care_undo` | WRITES the card's files | Put back an apply |
| `care_export` | `cmd_care_export` | WRITES a chosen folder | Save the update to a folder (look-only cards, main card) |
| `catalog_refresh` | `cmd_catalog_refresh` | network, writes the cache | Refresh the origins (conditional requests) |
| `catalog_list` / `catalog_item` | `cmd_catalog_list` / `cmd_catalog_item` | reads | Paged search; one item's detail |
| `catalog_sources_get` / `catalog_sources_set` | `cmd_catalog_sources_*` | reads / writes the sources file | Advanced > Catalogue sources |
| `icon_get` | `cmd_icon_get` | reads (cache; network for a catalogue icon) | One icon, as a data URL |
| `firmware_latest` | `cmd_firmware_latest` | network, cached | Official latest, Atmosphere and Hekate support, the recommended version |
| `firmware_status` (extended) | `cmd_games_firmware_status` | reads | Adds `source` and whether the card has an emuMMC |
| `firmware_fetch` | `cmd_firmware_fetch` | WRITES staging, verified | Download and verify a version (9.4); placing it on the card is part of `care_apply` |
| `library_folders_get` / `library_folders_set` | `cmd_library_folders_*` | reads / writes the library file | Folders with a purpose (6.1) |
| `library_list` | `cmd_library_list` | reads | Light game rows for the Library list |
| `library_game` | `cmd_library_game` | reads | One game's detail (versions, what is missing, where) |
| `library_tidy_plan` / `library_tidy_apply` | `cmd_library_tidy_*` | reads / WRITES the library folders | Rename and consolidate with undo |
| `library_convert_plan` / `library_convert_apply` | `cmd_library_convert_*` | reads / WRITES a new file | NSP and NSZ, XCI and XCZ (later) |
| `rcm_status`, `rcm_payloads` / `rcm_send` | `cmd_rcm_*` | reads / sends over USB | Phase 10 |
| `remote_ftp_ls`, `remote_ftp_get` / `remote_ftp_put`, `remote_ftp_delete` | `cmd_remote_ftp_*` | network / WRITES remote files | Phase 11 |

Existing commands that stay: all `cmd_games_*`, the queue, clone plan, app update. `care_*` jobs run in the Waiting list so the one-heavy-job rule holds. Progress uses the existing
`games://progress` events with plain sentences, plus `care://item` events (`{ id, state, message }`) so a row can show its own progress.

### 15.1 JSON sketches

`care_cards` result:

```json
{ "cards": [
  { "id": "card:SWITCHTEST", "label": "SWITCHTEST", "device": "/dev/sdb", "kind": "switch_card",
    "role": "test_card", "writable": true, "writable_reason": null,
    "total_bytes": 58000000000, "free_bytes": 41200000000,
    "facts": { "atmosphere": "1.12.1", "hekate": "6.5.5", "emummc": "partition", "firmware_folder": true },
    "looked_at": "2026-11-28T18:02:11Z" },
  { "id": "card:NEWCARD", "label": "NEWCARD", "kind": "blank", "writable": true,
    "total_bytes": 128000000000, "free_bytes": 127000000000, "facts": {} },
  { "id": "card:SWITCH SD", "label": "SWITCH SD", "kind": "switch_card", "role": "main_card",
    "writable": false, "writable_reason": "main_card",
    "facts": { "atmosphere": "1.12.1", "hekate": "6.5.4", "emummc": "partition", "firmware_folder": false } } ] }
```

`care_status { target }` result (abridged):

```json
{ "card": "card:SWITCHTEST", "checked_at": "2026-11-28T18:02:11Z", "online": { "state": "ok", "checked_at": "2026-11-28T17:59:00Z" },
  "summary": { "behind": 5, "not_present": 1, "unknown": 0, "left_alone": 0, "plan_hint": "make_current" },
  "groups": [
    { "id": "core", "items": [
      { "id": "atmosphere", "name": "Atmosphere", "kind": "cfw", "status": "behind",
        "installed": { "version": "1.12.1", "read_from": "package3_header" },
        "latest": { "version": "1.12.2", "origin": { "kind": "github", "repo": "Atmosphere-NX/Atmosphere" }, "supports_system": "23.5.0" },
        "icon": { "kind": "monogram", "letter": "A" } },
      { "id": "hekate", "name": "Hekate", "status": "current", "installed": { "version": "6.5.5", "read_from": "payload_header" } } ] },
    { "id": "system", "items": [
      { "id": "system_software", "status": "behind", "installed": { "version": "23.0.1", "read_from": "emummc" },
        "latest": { "official": "23.5.0", "supported_max": "23.5.0", "recommended": "23.5.0", "source": "ninupdates" } } ] },
    { "id": "apps", "items": [ { "id": "sys_patch", "name": "sys-patch", "status": "behind",
        "installed": { "version": "1.6.2", "read_from": "manifest" }, "latest": { "version": "1.6.3", "origin": { "kind": "github" } },
        "icon": { "kind": "nro", "key": "a1b2..." } } ], "counts": { "current": 21, "behind": 2, "not_present": 4 } },
    { "id": "games", "summary": { "updates": 7, "extras": 3, "library_scanned_at": "2026-11-28T12:00:00Z" } },
    { "id": "checks", "summary": { "overall": "good" } } ] }
```

`care_plan { target, options: { items?: [ids], include_games: true, include_recommended: false, leave_alone: [ids] } }` result:

```json
{ "plan_hash": "9f3c...", "card": "card:SWITCHTEST", "executable": true,
  "sentence": { "key": "care.plan.sentence", "updates": 4, "adds": 1, "bytes": 96000000, "themes_switched_off": 2 },
  "steps": [
    { "order": 1, "id": "atmosphere", "action": "update", "from": "1.12.1", "to": "1.12.2", "bytes": 38000000, "origin": { "kind": "github", "repo": "Atmosphere-NX/Atmosphere" } },
    { "order": 2, "id": "hekate", "action": "none" },
    { "order": 3, "id": "system_software", "action": "update", "from": "23.0.1", "to": "23.5.0", "bytes": 0, "note": "files_to_firmware_folder" },
    { "order": 4, "id": "cleanup.themes", "action": "quarantine", "count": 2 } ],
  "games": { "updates": 7, "extras": 3, "queue_job": "library_plan:..." },
  "downloads": [ { "url_host": "github.com", "name": "atmosphere-...zip", "bytes": 38000000, "sha256": "..." } ],
  "space": { "needed_bytes": 96000000, "free_bytes": 41200000000, "over_by_bytes": 0, "fits": true },
  "refusals": [], "warnings": [ { "code": "static_patches", "message": "..." } ],
  "card_identity": { "label": "SWITCHTEST", "disk_signature": "0x...", "size": 58000000000 } }
```

`firmware_latest` result:

```json
{ "checked_at": "2026-11-28T18:00:00Z", "offline": false,
  "official": { "version": "23.5.0", "published": "2026-11-10", "source": "ninupdates_feed" },
  "atmosphere": { "release": "1.12.2", "supports_up_to": "23.5.0", "read_from": "ams_target_firmware.h@1.12.2" },
  "hekate": { "release": "6.5.5", "supports_up_to": "23.5.0", "read_from": "release_notes" },
  "recommended": "23.5.0", "reason": "official latest is supported by the latest Atmosphere and Hekate" }
```

`catalog_item` result (abridged): `{ "id": "checkpoint", "name": "Checkpoint", "author": "FlagBrew", "category": "tool", "license": "GPLv3", "description": "Save Manager",
"origins": [ { "kind": "appstore", "version": "3.8.0", "updated": "2021-11-13", "bytes": 3557192 }, { "kind": "github", "repo": "FlagBrew/Checkpoint", "version": "v3.9.5" } ],
"project_url": "https://github.com/FlagBrew/Checkpoint", "icon": { "kind": "catalog", "key": "checkpoint@2021-11-13" } }`.

## 16. Migration and removal list

Nothing is removed until the replacement exists and its tests pass (phase 9 does the removals together, so there is never a gap).

| Remove or move | Replacement |
| --- | --- |
| `views/DashboardView.tsx`, `UpdatesView.tsx`, `AppsView.tsx`, `CatalogView.tsx`, `FirmwareView.tsx` | `views/care/` (My SD) |
| `views/RemoteView.tsx` | Advanced > Remote Switch (FTP first) |
| `views/ConfigView.tsx` | Advanced > Card settings (rebuilt) |
| `views/SourcesView.tsx` | Advanced > Catalogue sources |
| `views/UtilitiesView.tsx` and the eight sub-tabs | My SD (preflight, background modules) and Advanced > Tools |
| `hooks/useUpdates.ts`, `useSources.ts`, `useConfigs.ts`, `useSsh.ts`, `useWorkspace.ts`, the `ProgressPanel` | Care state (`useCare`) over the engine; the shared `JobProgress` |
| `cmd_get_icon`, `cmd_get_installed_homebrew` (view-driven), `cmd_download_firmware` (workspace target), `cmd_get_atmosphere_version`, `cmd_get_hekate_version` | `icon_get`, `care_status`, `firmware_fetch` + `care_apply` |
| The workspace `manifest.lock` as a source of truth; `pathConfig.sd_root` as "the card" | The card's own record; the card selector |
| `DEFAULT_FIRMWARES`, `fetch` to GitHub in the view | `firmware_latest`, `firmware_sources` |
| Emoji in `configs/sources.defaults.json` (44 of 48 names) | Plain names, `group`, `purpose` fields; the engine strips emoji from display names |
| The two "post-install" buttons and **Reset manifest** on the front page | The care plan's finish step; "Forget what this app knows about this card" in Card settings |
| Hard-coded strings in the views above (well over a hundred literals) | `t()` keys under `care.*`, `catalog.*`, `library.*`, `remote.*`, `rcm.*`; a unit test fails on any JSX text literal in `src/views` outside an allow-list that shrinks to empty in phase 9 |
| English `title` and `aria-label` attributes | The same keys |
| Docs: UX 1 (information architecture) and 8.7 ("what remains"), PRODUCT_DESIGN 4 (product map), README command table, in-app Help | Updated in the phase that changes them |

## 17. Test plan

- **Engine unit tests, no private data.** Fake cards built in temp folders: a `switch_card` (synthetic `package3` with `PK31` and the three fields at 0x34, 0x38, 0x3C; a
  synthetic Hekate payload with "ICTC" and four version bytes at 0x118), a `blank` card (only OS junk), `needs_format`, `data_card`, a main card. Golden tests assert the readers return
  1.12.2 / 23.5.0 / 6.5.5 from the byte layouts verified above, and that a damaged or short file gives "version unknown", not a panic.
- **Replay test with the real header bytes** (the 64 bytes of the verified `package3` and the 0x120 bytes of the Hekate payload are small and not secret; they can live in the test as
  hex).
- **Guards.** A plan, build, apply, finish and undo against a fake main card each return `protected`; the apply refuses when the card identity changed since the plan; a card that is not
  USB or removable is refused; "update all cards" skips the main card with `skipped: look_only`.
- **Plan correctness.** Table-driven: behind, ahead, unknown, left-alone, pinned, offline, firmware newer than Atmosphere supports (must say "stay on"), firmware equal, no emuMMC,
  space exceeded, themes present with and without the guard sysmodule (the clean-up appears exactly when it should).
- **Apply and undo on a temp folder card** with a fake writable root: files placed, manifest written, backup made, undo restores byte for byte, a file edited since refuses the undo and
  names it; interruption injected at every journal checkpoint (the transaction journal already has this style of test).
- **Network behaviour with recorded fixtures.** A trimmed CDN `repo.json`, a NinUpdates feed, the two Atmosphere headers: a conditional request returns 304, offline degrades per
  row, a malformed feed does not change the recommended version, GitHub rate limiting gives the calm "couldn't check" result, and **no network call happens unless Look again or a
  setting asks for it** (a test with a request counter).
- **Version comparer.** Free-text versions from the real store (dates, `1.0b`, `n/a`): never "newer" without proof.
- **Parity.** The three-faces test and `clihelp.rs` rows for every new command; MCP schema enums; `WRITES` descriptions.
- **Front end.** Mock engine (`mockApi`) extended with three cards, a blank card, a look-only card and a slow network; component tests for each wireframe state (A to E); a
  no-hard-coded-strings test over `src/views`; a11y: `jsx-a11y` clean, names and roles on rows and the working panel; 1,500 and 5,000 row lists stay under a DOM-node budget; reduced motion
  (the style check forbids animation outside `no-preference`; a test sets `matchMedia` and asserts static skeletons); icon fallbacks (no network, 404, bad image) produce the monogram.
- **Screenshots** in light and dark at 1280x800, 900x600 and 600 wide, with text at 200 percent, with the `gui-dev` preview in mock mode (as UX 8.6 did).
- **Hardware labs** (`.claude/skills/card-lab/SKILL.md`): on `SWITCHTEST` only, plan then apply a small care plan (one app update), verify, then the person checks the console; then
  an undo; then a Hekate update and a theme quarantine with the person confirming the Home Menu; the firmware-folder placement with Daybreak on the console is the person's check.
  Windows and macOS stay "compiled only" until a lab says otherwise. RCM: a Linux lab with a real unit in RCM.
- **CI gates stay**: `make ci` on the build server, one agent at a time.

## 18. Phased build plan

Each phase is sized for **one agent** (the laptop has 16 GB and runs one agent at a time; builds and tests run on the Remote_Build server). Order is by owner value. Every phase
ends with `make ci` green, the docs rows (ARCHITECTURE index, API_SURFACE, UX, PARITY) updated and no hard-coded strings in anything it adds.

| # | Phase | Delivers | Done when | Main risks |
| --- | --- | --- | --- | --- |
| **1** | **Card truth (engine, read-only)** *(built 2026-11-28, section 22)* | `core/cardfacts.rs` (package3 and Hekate readers, classification), `care_cards`, `care_status` for the core group and the firmware row (installed from the card, latest from NinUpdates and the Atmosphere header, cached), per-card manifest *reader* (with the legacy lock migration), CLI + MCP + Tauri, help rows | Fake-card tests and the real-header replay tests pass; `care_cards` and `care_status` on the real `SWITCHTEST` (read-only) answer with the right facts, the main card is listed look-only; no network without a Look; docs updated | The manifest's location on the card is unconfirmed; the emuMMC firmware read needs the card's read access (use the same helper rule); NinUpdates feed format is an unversioned RSS page (fixture and a calm fallback) |
| **2** | **My SD screen, read-only** *(built 2026-11-28, section 24)* | The new `views/care/` page (wireframes A, C, D, E-looking), card selector reads `care_cards`, skeleton system and tokens, one icon path (`icon_get`, NRO icons and monograms), `care.*` strings, sidebar rewired; the old screens are moved under Advanced, still working | All five states shown on the mock engine and on the real `SWITCHTEST`; the owner sees the card's real versions; reduced motion tested; the no-literal-strings test passes for the new files | Scope creep into the writes; the icon cache change touches both old and new screens |
| **3** | **Make this card current (one card, files)** *(built; focused real-card labs 2026-11-29)* | `care_plan`, `care_build`, `care_apply`, `care_verify`, `care_undo`, the review, the working panel, theme and stale-file clean-ups, the card's manifest writer, main-card guard | On `SWITCHTEST`: add, replace an existing file, verify, exact undo and refuse a changed file; 404-file hashes matched before/after. Remaining acceptance: a large Atmosphere/Hekate update, theme quarantine and owner-checked console boot. | Per-file flush time at large file counts; config merges; the user's files and themes must be preserved |
| **4** | **Real catalogue and tracking** | `catalog_*`, the CDN origin merged with the built-in list, canonical ids, tolerant version comparer, Browse more apps drawer, origin tracking in the manifest, libget records (once the location is confirmed), clean names | The merged list shows 500+ apps with origin and licence; an update uses the recorded origin; an app can be installed from the store on `SWITCHTEST` | Licence variety; free-text versions; GitHub rate limits; the libget record location |
| **5** | **All cards, blank card, Update all** | `care_plan_all`, the all-cards page (wireframe B), blank card setup (C), `needs_format` text, "Save the update to a folder" for look-only cards, the queue integration | Two writable cards updated from one review with shared downloads; the main card is never written and its folder export works; blank-card setup produces a card that scans as `switch_card` | Disk label handling when two cards share a label; export folder instructions must be exact |
| **6** | **Firmware** | `firmware_latest`, `firmware_sources` (empty default), `firmware_fetch` with the four checks, placement in `firmware/` as a care step, the "stay on 23.5.0" sentence, removal of the workspace download | A plan on `SWITCHTEST` names the right recommended version without any constant; a verified firmware lands in the card's `firmware/` folder only; Daybreak on the console accepts it (owner check) | Which mirror to trust (question 7); content-id cross-check against NinUpdates is unverified |
| **7** | **One Games workspace** *(merge direction accepted 2026-11-30)* | Keep the current compact library/list foundation; bring installed titles and source folders into one workspace with clear **On your card** and **In your folders** views; group base/update/extra content and show missing-update/DLC actions beside each title | A person can compare installed titles with local/share packages without guessing which screen to open; large libraries stay virtualized and the page has one vertical scroll owner | Do not make a long scrolling dashboard; compare a read-only scan with the exact source baseline before promising complete coverage |
| **8** | **Library tools** | `library_tidy_*` (rename, consolidate with undo), bulk verify, optional online versions (titledb, opt-in), duplicate report | Rename and consolidate on a temp library are reversible and byte-checked; the online check says only "exists" | Destructive potential in consolidate (copy, verify, then delete only on a ticked option) |
| **9** | **Remove the legacy screens, finish Config** | Delete the files in section 16, Card settings rebuilt, Catalogue sources, Tools page, Help rewritten, string allow-list empty, docs and sidebar final | Legacy folder gone; the policy and parity tests green; nothing in `src/views` has a literal | Losing a rarely used utility by accident: each one is mapped in section 3 first |
| **10** | **RCM payload launcher (Linux first)** | `rcm_*`, an own small implementation in `platform/`, a udev addition, the Boot a payload page, Windows as a guide | A lab with a real unit boots Hekate from the computer on Linux | Licence (do not link GPL `tegra-rcm`), hardware needed, Windows driver |
| **11** | **Remote Switch (FTP)** | `remote_ftp_*` on `suppaftp`, a connection-first browse/transfer page in Advanced, retire the Switch-facing SSH screen | Connect to the selected FTP server, browse, upload a theme and download a save; review delete/overwrite by exact file name | Server differences; per-session credentials; live console transfer proof |
| **12** | **Convert NSP and NSZ (later)** | `library_convert_*` with the NCZ writer | Round trip is byte-exact per NCA on the real library samples | Effort; the container is not byte-identical, which the screen says |

**Recommended first phase: Phase 1, "Card truth".** It is the cause of the owner's loudest complaint (the app does not know what is on the selected card), it is read-only (no card is
written, no lab needed), it already proves the two byte-level readers on real data, and every later screen and plan depends on it. Phase 2 follows immediately and gives the owner something
to look at in the same week.

## 19. Questions for the owner (with a recommended default so work can proceed)

1. **Main card and ordinary users.** Keep the hard rule for the label `SWITCH SD`, and let any other card be written only after the person marks it ("this is a card I want this app to change")?
   *Default: yes. Main card gets "Save the update to a folder".*
2. **Where the card's own record lives.** `switch/switch-sd-mgr/installed.json` on the card? *Default: yes, confirmed on `SWITCHTEST` first.*
3. **Is the Homebrew App Store catalogue acceptable as the public catalogue**, with licences shown and nothing repackaged? *Default: yes, CDN primary, the switchbru.com mirror as fallback.*
4. **Should store installs also write libget's records** so the console's store agrees? *Default: yes once the location is confirmed on a test card.*
5. **Which apps are in the "Recommended" starter set** (the 48 reviewed entries today, fewer on a blank card)? *Default: Atmosphere, Hekate, Sphaira, Ultrahand, sys-patch, Checkpoint or JKSV, ftpd, Lockpick_RCM, Daybreak (ships with Atmosphere); the rest are Browse.*
6. **Monograms for apps.** UX says "never initials" for games. OK to use a small neutral monogram for apps only? *Default: yes, apps only.*
7. **Firmware bytes.** No default mirror baked in (the person picks a folder or a source; the app verifies)? Or the owner names one reviewed source to ship? *Default: none baked in; folder or typed source; the four checks always run.*
8. **Theme clean-up.** When firmware changes, switch off Home Menu themes automatically (saved, reversible)? *Default: yes, always shown in the sentence.*
9. **"Update all" on games.** Include game updates and extra content in **Make this card current** by default, or keep games as a second button? *Default: included for games already on the card (PRODUCT_DESIGN 9.1 rules), shown as one line, untick-able.*
10. **Library folder purposes.** One folder list for games, firmware, apps and themes? *Default: yes.*
11. **RCM.** Build our own small payload sender (MIT-clean, Linux first), or guide only? *Default: build it in Phase 10, Linux first, Windows guide-only until a lab.*
12. **Remote Switch.** FTP first, no own MTP client (use the OS-mounted Haze folder)? *Owner selected FTP first on 2026-11-29; yes.*
13. **Online checks.** Is it fine that Look again contacts GitHub, the App Store CDN and NinUpdates, with nothing about the card or the person sent, and that the person can switch each off? *Default: yes, disclosed in Settings and Help.*
14. **Naming.** "My SD" for the page and "Game library" for the library? *Default: yes.*
15. **Switch remote protocol.** Keep the Switch-facing SSH page or replace it with FTP? *Owner selected FTP on 2026-11-29; retire Switch-facing SSH. Do not store FTP credentials.*

## 20. Sources (public documentation only)

- Homebrew App Store: https://github.com/fortheusers/hb-appstore (GPLv3), libget: https://github.com/fortheusers/libget and its wiki "Overview & Glossary"; repository lists
  https://switch.cdn.fortheusers.org/repo.json and https://switchbru.com/appstore/repo.json (fetched and counted 2026-11-28; per-package paths `packages/<name>/icon.png`, `info.json`,
  `manifest.install`, `zips/<name>.zip`).
- Atmosphere: https://github.com/Atmosphere-NX/Atmosphere (release 1.12.2, changelog "Basic support was added for 23.5.0"); source files `fusee/program/source/fusee_external_package.hpp`,
  `libraries/libvapours/include/vapours/ams/ams_target_firmware.h`, `ams_api_version.h`.
- Hekate: https://github.com/CTCaer/hekate (release 6.5.5, "Latest HOS supported: 23.5.0"; `bootloader/main.c` `ipl_ver` and `is_ipl_updated`, `bootloader/main.h` `PATCHED_RELOC_SZ`).
- NinUpdates: https://yls8.mtheall.com/ninupdates/reports.php and its RSS feed `feed.php`; source https://github.com/yellows8/ninupdates.
- Titles metadata: https://github.com/blawar/titledb (MIT).
- RCM: crate `tegra-rcm` (https://docs.rs/crate/tegra-rcm/latest, https://lib.rs/crates/tegra-rcm; repository budde25/switcheroo; GPL-2.0-or-later), `libusbk` crate, TegraRcmSmash
  (https://github.com/rajkosto/TegraRcmSmash) and TegraRcmGUI (https://github.com/eliboa/TegraRcmGUI) for the Windows driver approach, crate `nusb` (https://lib.rs/crates/nusb).
- Remote: crate `suppaftp` (https://lib.rs/crates/suppaftp); Sphaira https://github.com/NaGaa95/sphaira, DBI https://github.com/rashevskyv/dbi, sys-ftpd-light https://github.com/cathery/sys-ftpd-light
  (the ports and menu paths come from community pages and must be checked against each project's own README before the phase starts).
- Earlier designs: `git log -- src/views/UpdatesView.tsx` (commits 90d24e6, a828d18, ca267f6) and the git-ignored `Reference/` folder (Python v6).

## 21. Owner decisions (2026-11-28) — these replace the defaults in section 19 wherever they differ

1. **Main card.** *(Lifted by the owner on 2026-12-03, section 42.)* `SWITCH SD` will be written by the product in the future: it is the card to be maintained. The refusal in the code stays **only while we are testing** and is lifted deliberately later (a clearly named unlock, never by accident, with the same plan, backup and undo rules as any card). Until the owner says the testing phase is over, no agent or lab writes to it. Design every write path so the guard is one switch (one function), not scattered checks. The "Save the update to a folder" idea for the main card is only the interim behaviour.
2. **Card record.** Keep the card's own install record on the card (`switch/switch-sd-mgr/installed.json`, confirm the location on `SWITCHTEST` first).
3. **Catalogue.** The Homebrew App Store catalogue is accepted if its licence and format allow it (check licence text per package, show it, repackage nothing). Store installs also write libget records so the two agree.
4. **Starter set.** All 48 apps of the default pack are the owner's recommended starters.
5. **Icons.** Pull the icon from the app itself (the NRO's own icon, cached) everywhere it can be; a neutral monogram only when the app has no icon to read.
6. **Firmware.** Healthy public sources are fine. Use the firmware source the project already used before (the git repository referenced in `core/firmware.rs` and `FirmwareView.tsx`, `THZoria/NX_Firmware`), and keep the four verification checks; never download or keep key files from a listing. No hard-coded version lists: the latest version and what Atmosphere/Hekate support come from the engine.
7. **Themes.** Quarantine Home Menu themes automatically so the console does not hit boot problems after a firmware change, and tell the person **in advance** (before the change, in the plan sentence) that the theme has to be removed first.
8. **Games in 'Make this card current'.** Included when game updates are available from a configured library source.
9. **RCM.** Build our own small payload sender (reference open-source ones), **dynamic**: it recognises whether the console is currently in RCM mode and reacts when that changes. Keep a **payload library** (a collection of payloads the person can pick from). Windows needs a driver: either embed/offer the driver or direct the person to it with a short plain guide, as other tools do.
10. **Remote Switch.** The console can be connected to the computer in USB mode and controlled over FTP; payloads can be sent to it. FTP first.
11. **SSH.** Remove password storage as the default; a password may be remembered only if the person chooses to (opt-in, in the operating system's keychain, never in plain files or logs).

## 22. Phase 1, "Card truth", as built (2026-11-28)

**Status.** Built, read-only, in the engine only (no screen yet). Three commands on all three faces with the same JSON: `care_cards`, `care_status` and `firmware_latest` (MCP tools,
`switch-sd-mgr games care-cards`, `care-status`, `firmware-latest`, Tauri `cmd_care_cards`, `cmd_care_status`, `cmd_firmware_latest`; JSON in API_SURFACE "Card care"). Nothing in it writes a
card or a device; the network is used only with `refresh` (conditional requests through the approved-host downloader, cached in `care-online.json`, offline falls back to the cache and says so).

| Piece | Where | What it does |
| --- | --- | --- |
| The one write switch | `core/guard.rs` | `main_card_write_allowed()` (a testing lock, `true` = locked, flipped by the owner later; a test fails until it is changed on purpose) and the helpers built on it (`refuses_label`, `refuses_write`, `refuse_folder_on_main_card`). Every write path asks it: the delta apply gates (`platform::select_card_target`), the card side installer (`sdinstall`), the API target and delta checks, the clone destination, the setup report's `writable`, and the older file-level writers (install into a card folder, firmware download, boot logo, config saves, creation, defaults and backups, custom files and post-install, homebrew removal, sysmodule toggle, wipe and restore of the card folder). The lock is **not lifted** and **no write path was added** |
| Card facts | `core/cardfacts.rs` | classification by content; `package3` and Hekate readers; firmware folder, signature patches, themes, background modules, emuMMC |
| Version truth | `core/cardfacts.rs`, `core/fwverdict.rs` | Atmosphere from the `package3` header, Hekate from the payload's `ICTC` block (verified bytes in docs/FORMATS.md); the verdict is a pure function with no version list |
| Online facts | `core/careonline.rs`, `core/firmware.rs` | NinUpdates feed, Atmosphere's source headers at the release tag, Hekate's release notes, the firmware source's catalogue (key files filtered out, nothing downloaded) |
| Card records | `core/cardrecord.rs` | reads `switch/switch-sd-mgr/installed.json` (format defined in docs/FORMATS.md, no writer) and libget's `switch/.get` |
| The status | `core/care.rs` | `care_cards`, `care_status` (with `issues`, three plain parts each), `firmware_latest` |

**What differs from sections 4, 8 and 15 as written, and why**

1. **`care_cards` has a sixth kind, `not_mounted`.** A card whose file system is not open on the computer was neither "needs format" nor readable; guessing would be wrong. `needs_format` is reserved for "no file system" and "blank on a non-FAT32 file system". A card with Nintendo's own `Nintendo/` or `switch/` folders and no CFW is `switch_card` with that evidence (a stock Switch card), which section 4.1's table did not say.
2. **`supported_max` is the lower of the LATEST Atmosphere's and the LATEST Hekate's support, not also the card's own Atmosphere** (section 8.4 listed three). With the card's old Atmosphere in the minimum, the verdict could never say "update ready" for a card whose Atmosphere is the thing about to be updated. The card's own support is reported separately (`supported_now`) and drives `start_up_update_first` and the `atmosphere_too_old_for_firmware` problem.
3. **NinUpdates lists a `Switch 2 X.Y.Z` item beside every `Switch X.Y.Z` item** (links `sys=bee` and `sys=hac`), only the newest few updates, and sent no `ETag` or `Last-Modified`. The reader takes only titles that are exactly `Switch` and a version, and relies on the cache and a short request count rather than validators for that source.
4. **Atmosphere's support is read from `ams_api_version.h`** (`ATMOSPHERE_SUPPORTED_HOS_VERSION_*`, the very numbers `package3` carries) **and cross-checked against `ams_target_firmware.h`** (`ATMOSPHERE_TARGET_FIRMWARE_CURRENT`); the lower wins when they differ. The design named only the second.
5. **libget's folder is `switch/.get`** (seen on the real `SWITCH SD`: `repos.json`, an empty `packages/`, `tmp/`), not a root `.get`. The record layout inside `packages/` is still unverified because the real card has no installs. `switch/switch-sd-mgr/installed.json` is still unconfirmed on a card that holds one (nothing writes it yet).
6. **`firmware_status` for the card is split in two**: the version inside the emuMMC and the firmware folder need keys and read access, so they are read only with `deep` and each says why it could not be read; everything else works without keys.
7. **The firmware source (owner decision 6) is `THZoria/NX_Firmware`'s stable releases.** The repository's file tree (not its releases) also holds `prod.keys`, `PRODINFO.bin` and `certificat.pem`; any such name is filtered from every listing and never downloaded (`firmware::is_key_file_name`). Its archives carry the digest GitHub computed (the six newest checked all had one); the four verification checks of 9.4 are Phase 6 (`firmware_fetch`), built: see section 28.

**Not in this phase.** The catalogue reader (`repo.json`, section 9: it needs a paged cache, origin merging and the tolerant version comparer, so it belongs to Phase 4); the legacy lock migration (the care status never reads `configs/manifest.lock`); any writer of the card's record; `care_plan`, `care_build` and everything after it; the `icon_get` command.

**Known wrong firmware destination, recorded for the write phase (removed in Phase 6, section 28).** `cmd_download_firmware` (and the older `firmware download`) still unpacks into the workspace folder `SD/firmware`, not the selected card, and replaces that folder's contents. Fixing it is a write and was **not** done here (it is behind the main-card guard now, which is all this phase changed). Phase 6 removes it: the verified files go to the selected card's `firmware/` folder through the care plan.

**What should change in the design** (recommendations, not done): (a) define `supported_max` as in point 2 in section 8.4, and have the "stay on" sentence name who limits (Atmosphere or Hekate), as the engine does; (b) add `not_mounted` to the kind table of 4.1 and show it as "Open this card on your computer, then look again"; (c) the `Switch 2` rows of the feed mean section 9.1's "items titled Switch 23.5.0" needs the exact-title rule; (d) section 10's libget location should read `switch/.get`; (e) the care status should show `online.state` and its age in My SD (the data is there: `online.message`); (f) the testing lock deserves its own unlock procedure in section 7.5 (one constant, one test, plus a lab on the owner's own card) before Phase 5's "Save the update to a folder" is dropped for the main card.

## 23. Phase 7, "Game library screen", as built (2026-11-28)

**Status.** Built on all three faces and in the app. The owner's real Add games screen showed what was wrong with the first library UI: both folders read "0 game files",
the scan loader said "530 of 530" while every counter stayed at 0, the current item was a raw path, and the choosing step listed one row per FILE (an update was a
second line of its game, names still carried `[0100...][v0]`, sizes were per file, covers were missing). This phase replaces both with one per-GAME model.

| Piece | Where | What it does |
| --- | --- | --- |
| Streaming scan | `core/library.rs` (`scan_with`, `ScanFound`, `ScanDiscovery`, `NameReading`) and `api::library_scan` | Progress events carry `found` (`games`, `updates`, `extras`, `damaged`) and `discovered` (name, kind, version; a short friendly name, never a path); the walk of a share reports files seen; events are throttled (every inspected package, otherwise about every 150 ms); the index is flushed every 25 packages. Once per base or update package it also reads the game's name, maker, version label and artwork from the Control content into `IndexedControl` (a sidecar of the index: `INDEX_VERSION` did not change, an older index just gets its names on the next scan) |
| Folder purpose | `LibrarySource.purpose` | `games` (default for an older file), `firmware`, `apps`, `themes`; only `games` folders are scanned. Removing a folder from the list also takes its games out of the saved index |
| The game model | `core/gamelibrary.rs` | One entry per game, light rows with tags, a card comparison, search, filters with live counts, sort, grouping, paging; `library_folders` counts the saved index per folder |
| Faces | MCP tools, `games library-folders`, `library-list`, `library-game`, `library-select`; Tauri `cmd_games_library_folders`, `cmd_games_library_list`, `cmd_games_library_game`, `cmd_games_library_select` | The same JSON (docs/API_SURFACE.md "Game library") |
| Screens | `views/games/GameLibraryView.tsx`, `LibraryFolders.tsx`, `LibraryRows.tsx`, `LibraryToolbar.tsx`, `LibraryDrawer.tsx`, `AddPicker.tsx`, `AddGamesView.tsx` | docs/UX.md 3.2b and 3.3 |
| Mock | `src/api/mockLibrary.ts`, `mockApi.ts` | 500+ games (`?mock=1`; 24 in tests), streaming in order, folders you can add, pause and remove, a card that holds some of it. `?mock=1&library=empty` shows the centred empty state |

**The "0 game files" bug.** A folder's count was `lastScan.find(label)?.files_found`, where `lastScan` was a variable kept in the web view's memory and set only when a scan
finished in THAT session, while the wizard read the folder list once when it opened. So every folder said 0 until a scan had finished and the screen had been reopened,
and the saved index (which already held 137 and 393 packages for the owner's two folders) was never consulted. The counts now come from the engine's saved index
(`library_folders`), so they are right before any scan, and the list refreshes while a scan runs. The loader's "530 of 530 with zeros" was the real adapter forwarding only
`done`/`total` and dropping `found`/`discovered`, and the raw path was the engine's `current` used as the message.

**Differences from section 6 as written, and why.**
1. Search, filter, sort and paging run in the **engine** (`library_list`), not in the view as section 14 first said: the view asks again (debounced) and the engine keeps the
   grouped library in memory until the index file changes, so typing never re-reads the index. The view windows the rows it gets (up to 5,000 per call).
2. "Missing update" and "Missing extra content" are defined from what the files and the card can prove: an extra that says it needs a newer game than the library holds, a card
   update newer than the library's, extras only the card has. "What exists online" is phase 8 (opt-in titledb).
3. "Not on any card" is "Not on SWITCHTEST" (the card being looked at): the library compares with one card, named, and reads its inventory once per 30 seconds.
4. The Add games step is kept (opened from the library) and its first step no longer edits folders.

**Not verified on the real share.** The first scan after this change reads about 102 Control NCAs (the 102 packages of the owner's saved index that hold a base game or an update: 57 base and 52 update titles; the
add-on-only packages carry no Control content) over the network, once; a warm rescan reads nothing again. Scan speed over the share, the icons the real packages hold and the
names they give are unverified until the owner runs it (`cargo test real_library_index -- --ignored --nocapture` groups the saved index without touching the share).

## 24. Phase 2, "My SD screen, read-only", as built (2026-11-28)

**Status.** Built on the mock engine and the real adapter; nothing writes a card. The legacy screens moved under **Advanced** (still working; Phase 9 deletes them).

| Piece | Where | What it does |
| --- | --- | --- |
| The page | `src/views/care/` (`MySdView`, `CareRows`, `CareIcon`, `CareGames`, `AllCards`, `careModel`, `useCare`) | Wireframes A (things to update), C (blank card), D (nothing to do), E (looking), the look-only main card, and B as "All cards" (what is ON each card, from `care_cards`). One primary button, **Look again**; **Make this card current** and every Update / Install are present and unavailable with one plain sentence ("coming next", or "we never change the main card"); the plan is a preview sentence only. The first look uses no network (the engine's cache with its age); Look again asks. "Look closer" reads the console software of the emuMMC (`deep`) |
| Rate-limit robustness | `core/careonline.rs`, `core/downloader/mod.rs` | The "GitHub is limiting requests from this computer" failure of Phase 1: GitHub's web feeds (`releases.atom`) and raw files first, its API second; 429 and exhausted-403 are never retried and are remembered as "try again at HH:MM" (`Retry-After`, `X-RateLimit-Reset`) in the cache; no request to a limited host until then; an answer under two minutes old is not asked again; the verdict works from the last good cache and says so; `GITHUB_TOKEN` only to GitHub's hosts |
| The catalogue reader | `core/catalog.rs` | `repo.json` of the Homebrew App Store (CDN, mirror as second choice), tolerant version comparer (never "newer" without proof), starter list without emoji merged by canonical id (repository address, then name), paged rows for `catalog_list` |
| The apps group | `core/careapps.rs`, `core/care.rs` | `care_status.cards[].apps`: installed from the card's own files (record, libget, NRO NACP, module title ids), latest from the catalogue or the app's own release, state and plain reason per app (docs/API_SURFACE.md "Card care") |
| Icons | `icon_get`, `core/nro_scanner.rs::read_nro` | The icon inside the app's own file (read-only, cached by file identity), the store's picture only after a Look again, a letter for apps only |
| Progress | `care_status`, `installed_titles` | `care_status` reports cards read, app files seen and each online lookup; `installed_titles` reports the console's list, each name and the remembered names (My Games fills in as it goes) |

**Differences from sections 5 and 12 as written, and why.** (1) "Browse more apps" is a disabled line with the catalogue count: the drawer is Phase 4. (2) The Games group shows the library's size and compares with the card only on request (the comparison reads the card's game list, which takes a while, so opening the page never starts it). (3) The all-cards view lists what is ON each card but not each card's number of things behind (that needs a status per card; Phase 5). (4) `catalog_refresh` and `catalog_item` are folded into `catalog_list { refresh }`; the engine keeps the long texts out of the list. (5) Engine findings (`issues`) are shown in the engine's English for the few that need attention; the page's own words all come from `en.json`.

**Not verified on real hardware.** The look at the real `SWITCHTEST` and `SWITCH SD` through the GUI (only the mock engine and unit tests ran); the NRO icon read and NACP versions on real app files; the libget record layout; the CDN and `releases.atom` formats beyond the documented fields (parsed tolerantly, tested on trimmed copies); how the real GitHub answers a limited request (headers per its documentation); the staged My Games read against the real 30-second name read.

## 25. Phase 3, "Make this card current (one card, files)", as built (2026-11-28)

**Status.** Built on all three faces and in the app: `care_plan`, `care_build`, `care_apply`, `care_verify`, `care_undo` and `care_runs` (MCP tools, `switch-sd-mgr games care-*`, Tauri `cmd_care_*`; JSON in
docs/API_SURFACE.md "Card care, writing"), the My SD actions (Make this card current, Update, Install, Update all, the plan panel, the staged work, the result with Undo, the bar for a stopped change). Every card write
was exercised on **temporary folders only**; no real card, device or mounted card folder was written by the builder. The lab on `SWITCHTEST` (below) is the next step and is run by the lead with the owner's go.

| Piece | Where | What it does |
| --- | --- | --- |
| The gate | `core/carewrite.rs` `WritableCard::open`, `core/api.rs` `open_writable` | The only way to write: asks `core/guard.rs` (the main card by role and by folder, one switch) and refuses a card that is not a Switch card or not open. Every writing function takes a `&WritableCard`; the API opens the gate in exactly one place. `tests/repo_policy.rs` `every_care_write_entry_point_takes_the_main_card_guard` fails if a public writer function does not take the proof, if an API entry forgets the gate, if the gate stops asking the guard, or if anything else opens it |
| The plan | `core/carecurrent.rs` | From the care status of one card: what is behind (or missing, when asked), the origin of each newest version (the record's origin, else the origin the version was compared with), what proves each download, the Home Menu themes switched off first (named in the sentence, owner decision 7), what was left out and why, the space, the plan hash. Saved under its hash |
| The build | `core/carestage.rs` | Downloads through the approved-host downloader behind the `Sources` trait; refuses what cannot be proven (size, SHA-256 or the store's MD5, the whole zip, no published checksum); safe unpack; exact file list with final hashes; config merges; the person's own settings kept; stale files proven by the install record; the card's new record. Writes only on this computer |
| The writer | `core/carewrite.rs` | Journal on the card, saved old files and run record on this computer, temporary name then rename, resume after a stop, exact undo, verify |
| Faces | `core/mcp.rs`, `commands/care.rs`, `gamescli.rs`, `clihelp.rs` | Six tools (three write tools need `--allow-write` and a `confirm`), six Tauri commands, six `games` commands, help rows and a parity test |
| Screen | `src/views/care/` (`CareChange`, `CareReview`, `CareRunsBar`, `useCareChange`), `src/api/` (`carePlan`, `careMakeCurrent`, `careUndo`, `careRuns`, `careVerify`), `src/styles/care-change.css` | docs/UX.md 3.1c |

**Decisions where the design left room, and why.**
1. *Confirm is the plan hash, for the build and the apply.* The design (7.1) said the apply's confirm is the stage id; here the stage is keyed by the plan hash (`stage_id` is the same value), so one token carries the
   whole chain. The plan is saved under its hash and the build and apply work from the saved plan, so what was shown is what runs. The build re-reads the card and refuses when the bytes the plan relied on changed; the
   apply re-checks every file's old hash against the stage, so no step trusts an earlier one.
2. *Backups live on this computer* (`~/switch-sd-backups/care/<run>/`, as 7.1 says); the journal lives on the card (`switch/switch-sd-mgr/journal/`, as the task and the design's "journal that resumes after a power cut"
   ask). A run stopped by a crash can be finished or put back on the same computer; another computer sees only the journal ("stopped before it finished"). The record `installed.json` goes through the same journal, so an undo puts the old record back too.
3. *Stale files are decided at build, not at plan.* The new file list is only known after the download, so the plan counts the files the record names (`recorded_files`) and the build lists the exact removals; the result
   shows them. Only files the install record proves old (byte for byte what was installed, not shared with another item, not the person's settings, not `G`) and an older Hekate payload (by its own `ICTC` block) are removed, each saved first.
   A card with no record (installed by hand) gets overwrites only.
4. *A download with no published checksum is left out* of the plan (`unproven`), unless the person accepts it (`allow_unproven`, part of the plan hash). GitHub's `digest` is the usual proof; the store's MD5 is the proof for a store
   package; its `filesize` is shown but not enforced (it is not documented as the zip's size).
5. *Themes:* switched off (the folder moved to `atmosphere/contents_quarantine`, nothing deleted) when Atmosphere is updated, or with `themes: always`; the theme guard module does not stop it (a warning says so).
   An existing saved copy of a theme refuses the plan instead of overwriting it. The firmware is a plan line only (`action: none`): its download and the firmware folder are Phase 6.
6. *Games* are one line ("not part of this"): the library and the waiting list are untouched.
7. *libget records are not written* (layout unverified); only `installed.json`.
8. *A handled error rolls back at once;* only a kill leaves a stopped run. The undo of a half undone run is finished by running undo again (`undoing`).
9. *The Boundary hooks are a test seam* (`Hooks`): production passes none; the tests stop a run at every boundary exactly as a kill would.

**Tests that carry the proof (all on temporary folders, no network).** `core/carewrite.rs`: apply and exact undo (every file and folder equal to the original), a card changed after the plan refused before any write and an undo refused
when the card moved on, **a kill at every boundary of a run (24 in the standard scenario) then resume gives the same card as an uninterrupted run and a rollback gives exactly the original**, a stopped undo finished by a second undo, a handled error rolled back at once,
the gate for every kind of card, a stage for another card or without room, a stopped run blocking another plan, a read-only file, path traversal in a manifest (`..`, absolute, drive, `Nintendo/`), a symbolic link in the way, a tampered stage,
FAT names. `core/carestage.rs`: a wrong checksum, a wrong size, a missing checksum, a truncated zip, the proven-download reuse, zip-slip entries (`..`, nested, absolute, backslash, drive, console data), names that differ only by case,
names over 255, stale files only when the record proves them, an older Hekate payload by its block, the person's settings kept and merged, a switched-off module kept off, no space. `core/carecurrent.rs`: a deterministic plan hash,
themes first and named, refusal of the main card / a non-Switch card / a stopped run, unproven downloads, the build refusing a changed card. Front end: `careChange.test.tsx`, `realApi.test.ts`, `care.test.tsx`.

**Not verified.** Everything on a real card: the rename-over-existing behaviour and read-only attributes on a real FAT volume, the throughput of a journal flush per file on a card, the real GitHub and store downloads end to end
(the fake source stands in; `digest` presence on the real Atmosphere and Hekate assets is checked by the lab), the real zip layouts of Atmosphere and Hekate against the archive rules, the `installed.json` location, the console starting
from the updated card, and the Home Menu with the themes off.

**Risks.** (a) A journal flush per file makes a big update slow on a slow card (about a thousand files for Atmosphere); the lab measures it. (b) The archive rules are the shipped `configs/config.json` defaults copied into the code; a release
that puts a new top-level folder in its zip has that folder skipped (the build lists only what it kept). (c) The "keep the person's settings" list is short (`hekate_ipl.ini`, `bootloader/ini`, `bootloader/res`, `atmosphere/hosts`, and merged `.ini`
files under `config/` and `atmosphere/config/`); another settings file in a release would be replaced (it is saved, and undo restores it). (d) The undo needs this computer's saved files. (e) Two apps in one plan that ship the same
file: the later one wins and the earlier one stops owning it.

### 25a. Correctness follow-up from the first read-only lab run (2026-11-28)

The lead's read-only run on `SWITCHTEST` found two kinds of wrong claim, and the rules below replace what section 25 said.
1. *Identity by the package's files.* An app is recognised by the files its package puts on the card, not by a program's own label. Ultrahand's zip carries `Ultrahand-Reload.nro` and `ovlmenu.ovl`; both were on the card
   byte for byte, and the nro's NACP label (1.0.1) was never bumped, so it was shown as behind and its second file as a separate app "added by hand". `carecontent::refine_apps` claims every file of a known package and shows one row.
2. *Currency by content.* The plan stages each candidate and compares by hash (section 25 "The plan"); identical means "already current (files identical)". pad-macro 2.0.0 to 2.0.1 and ezRemote 1.0.14 to 1.14 were number-only
   claims; the files decide. The comparer says `different` (not "behind") when two version strings cannot be ordered (different segment counts, shared prefix differs).
3. *The person's files are theirs.* `decide()` in `core/carestage.rs` is the one per-file rule: new file, identical (skip), differing settings (`config/**`, `*.ini`, `*.json`, `*.cfg`, `*.conf`, `*.txt`, `G` mode) are
   kept unless the install record proves they are byte-for-byte what the previous install wrote; programs are replaced. The old merge of `.ini` files is gone (it replaced `config/ultrahand/themes/ultra*.ini`).
4. *Safe by default for programs (second lab finding).* The plan wanted to "update" Overlay Loader by replacing `atmosphere/contents/420000000007E51A/exefs.nsp` and adding `example.ovl`. The card runs ppkantorski's
   nx-ovlloader+ (needed by Ultrahand 2.5.4), the store's Overlay Loader is WerWolv's stock build of the **same title id folder**: a file path cannot tell them apart, and replacing it could break the overlays or the boot.
   `decide()` now replaces a differing program file only when (a) the install record proves the card's bytes are what this app installed, or (b) a trusted comparable version proves the card's is older (a readable version of the same
   scheme: the file's own label, the record, the Homebrew App Store's record; Atmosphere's `package3` and Hekate's `ICTC` for those two), or (c) there is no such file (an install). Otherwise it is kept and the plan says
   `different_build` ("Your card has a different build of X ... so it is kept", three parts). Boot files (`atmosphere/contents/**`, `bootloader/**`, `sept/**`, `atmosphere/*.bin|*.kip|package3`, root `*.bin`) are replaced only
   for Atmosphere or Hekate themselves with a proven older version, or when the record proves the bytes are the app's own, or (2026-12-19) for an app whose older version came from the card's own content (the module's
   own `toolbox.json`, or its files byte for byte: `Facts.trusted_version`; a record's version is not enough, since it says what was installed, not the bytes now) or whose differing file is exactly an older remembered version's own bytes (`StageItem.proven_files`). The person can also choose "Use the newest build" (`replace`),
   which forces the replacement with the usual saved copies and Undo; a file's date is shown as a clue (`clue`) and decides nothing. A sysmodule's own title or version read from a label or a title id is never trusted. On an **update**, a file the card lacks is added only when
   the install record shows the package newly introduced it (a path the record lists and the card lacks was removed by the person); with no record nothing missing is added (sample files such as `example.ovl` are never re-created);
   a fresh install adds everything. The numbers shown come from the staged package: the real size of each download (measured while staging, cached with the file list) replaces the host's or the store's hint, and a plan
   says "estimate" only when some item was not staged. A card version that cannot be read reads "version not readable, newest X".
5. *A fresh install must build (third lab finding).* The build was hard-wired offline and the plan staged only things already installed, so no install could ever be built. Now `care_build` downloads by default (`offline` opts out), checks every download against the proof saved in the plan, and the plan stages small installs (under 20 MB) so they show their files and real size. Real store layout checked on SWITCHTEST (read-only, staging on this computer only): Tegra Explorer's zip holds `TegraExplorer.bin` at its root with `manifest.install` saying `U: TegraExplorer.bin`, so the install creates `TegraExplorer.bin` at the card root (plus `switch/switch-sd-mgr/installed.json`); `info.json` is skipped. `carestage::tests::real_store_zips_unpack_into_the_expected_card_paths` (`#[ignore]`, needs the network) prints the layout of three more store zips.
6. *Say before, in files.* Each step lists its exact net files (collapsed), an "already current" note names what was left out for being identical, "Update all" counts what really changes (the page reads the status again
   after a plan that found nothing to change), and a plan with nothing to change has no confirm button.

### Lab plan for `SWITCHTEST` (follow `.claude/skills/card-lab/SKILL.md`; the lead runs it, with the owner's go; never the main card)

1. **Look first, read-only.** `switch-sd-mgr cards`, then `games care-cards` and `games care-status --card card:SWITCHTEST --refresh` (the versions of Atmosphere, Hekate and the apps on the card, the record, the themes). Note the free space
   and copy nothing off the card. Make a cold copy of the card's small folders (`atmosphere`, `bootloader`, `switch`, `config`) to `scratch/` for comparison (the card's console data is not needed).
2. **Plan one small thing.** `games care-plan --card card:SWITCHTEST --only <one app that is behind> --refresh`. Read the steps, the proof (`sha256` expected), the host, the size and the refusals. Check the plan names no theme step
   (Atmosphere is not in it). Save the `plan_hash`.
3. **Build, then check the staging.** `games care-build --card card:SWITCHTEST --confirm <plan_hash>`: read `ops` (the exact files, replaced or created) and confirm nothing was written to the card (`diff` against the copy).
4. **Apply with the undo record.** `games care-apply --card card:SWITCHTEST --confirm <plan_hash>`; note the `undo_id`. Then `games care-verify --card card:SWITCHTEST` (every file against its hash, `now_current`), `sync`, unmount
   and eject the card (`udisksctl unmount -b /dev/sdX1`, `udisksctl power-off -b /dev/sdX`).
5. **The owner checks the console.** Start the console from the card; the app updated must start (or show its new version); report. Then plug the card back in.
6. **Undo test.** `games care-undo --card card:SWITCHTEST --confirm <undo_id>`; compare the small folders with the copy from step 1: byte for byte equal, and no `switch/switch-sd-mgr` folder left behind (the app created it).
7. **Hekate and a theme.** Plan Hekate with `--themes always` on a card that has a theme folder (add a test theme if there is none: a folder under `atmosphere/contents/0100000000001000/`): the sentence must name it. Build, apply, verify. The owner
   starts the console and checks the Home Menu starts; the theme is in `atmosphere/contents_quarantine`. Then undo and check the theme is back.
8. **Crash test (optional, with the owner).** Start an apply and pull the card (or kill the process) part way; plug it in again: `care-runs` shows the stopped run; `care-apply` with the same plan finishes it, or `care-undo` with its run id
   puts the card back; verify.
9. **Record.** What the lab proves goes into docs/FORMATS.md ("The care journal ...": the record location, the timing of the flushes, whether the rename replaced the old file) and Todos.md; then decide the libget records follow-up.

## 26. Lab result: the care writer on a real card (2026-11-29)

SWITCHTEST (vfat through the OS mount): Tegra Explorer was added, verified and undone; a second lab replaced an existing file, verified and exactly undid it, and refused a file whose bytes no longer matched its record. Final cleanup matched all 404 file hashes and the tree to the original capture. Focused file-writer behavior is proven. Large Atmosphere/Hekate updates, theme quarantine, flush timing at scale and a console boot after update remain open; see `Todos.md` ("Care writer proven on a real card").

## 27. Owner decisions, round 2 (2026-11-30)

1. **Switch remote = FTP only.** No SSH for the Switch. The legacy SSH screen (`RemoteView.tsx`, `hooks/useSsh.ts`) and its Tauri commands (`commands/ssh.rs`, removed 2026-12-02) are gone; the FTP remote page replaces it.
2. **Firmware is dynamic and safe.** Use the firmware source the old utility used (the git repository referenced in `core/firmware.rs`), never key files, and recommend the newest official version that the latest Atmosphere and the latest Hekate both support (already computed by `care_status`). Download, verify and place it in the selected card's `firmware/` folder. No emuMMC is assumed: not every card has one.
3. **Blank card setup and updating cards are important** (phase 5): prepare a naked card, then update every writable card from one review.
4. **Install targets:** firmware and games can go to an SD card or to a connected Switch (files over FTP; installing into the console over USB or network needs a server on the console such as DBI or Sphaira, to be assessed after FTP works).
5. **XCI/XCZ install like NSP/NSZ.** An XCI can hold a firmware update, a base game, a game update and DLC in any combination: show the parts, let the person tick what to install, and offer to place the firmware part into `firmware/`.
6. **Library tools belong in NXVault** (rename, consolidate, convert, generic backup libraries). This app reads NXVault's library index and shares the title-database cache through a documented JSON format and keeps the Game library screen for compare and install. Reconsider full integration only if the owner later asks.
7. **Order of work:** land and gate current changes; UX audit and a visual-consistency pass (including removing the legacy screens and SSH); a model-driven MCP test and staged progress on CLI and MCP; the many-file install lab and an Atmosphere/Hekate update lab with the owner at the console; the shared title database (latest versions, what is missing); firmware; blank card and all-cards update; XCI parts; FTP and the RCM payload sender with a payload library; the NXVault hand-off.

## 28. Phase 6, "Firmware fetch and placement", as built (2026-11-30; real-card lab still to do with the owner)

**Status.** Built on all three faces and in the app; exercised on generated cards and temporary folders only (no real card, no real 340 MB download in any test; one real ranged read of the release's central directory and one content-meta file was used to learn its layout, `docs/FORMATS.md`). The lab on `SWITCHTEST` is the next step and is run by the owner session: `lab-run care-firmware --target card:SWITCHTEST --real --yes` (`docs/TESTING.md`).

| Piece | Where | What it does |
| --- | --- | --- |
| The source | `core/firmware.rs`, `core/careonline.rs` | The stable releases of `THZoria/NX_Firmware` (owner decision 6 and 27.2): `Firmware.<version>.zip` with GitHub's `digest` and `size`; the repository's file tree is never listed, so `prod.keys`, `PRODINFO.bin` and `certificat.pem` are never seen; `is_key_file_name` also refuses such a name inside a zip |
| The target | `care_status` / `firmware_latest` (unchanged) | `verdict.recommended`: the newest version that is at most `min(official, latest Atmosphere supports, latest Hekate supports)` and has a published SHA-256. Nothing is hard-coded; `carecurrent::FirmwareOffer` carries that release into the plan |
| The four checks (9.4) | `core/carefirmware.rs` | `firmware_fetch` (and the build): (1) the SHA-256 equals the digest GitHub published and the size its reported size; (2) the zip is complete and every entry reads with a good CRC; (3) only `<32 hex>.nca` / `.cnmt.nca` at the top, a plausible count, no key-like name anywhere, no path that leaves the folder, no link or folder, **and every file's own SHA-256 starts with its name** (design check 2 of 9.4, which the real release was checked against); (4) it fits the card. Anything unproven is refused and thrown away |
| The pipeline | `core/carecurrent.rs`, `core/carestage.rs`, `core/carewrite.rs` | `only: [system_software]` plans a step `system / place` (never by default: 340 MB), themes switched off first, the Daybreak steps in the plan (`firmware`); the build downloads (reusing a proven copy), proves, unpacks streaming into the stage, decides the operations (older `.nca` removed after being saved, same-name files replaced, anything else in `firmware/` untouched); the apply is the same journaled, old-bytes-checked, undoable writer, which now **reads every file back by hash** before it takes its real name; verify reports the item |
| Faces | `core/mcp.rs`, `commands/care.rs`, `clihelp.rs`, `docs/API_SURFACE.md` | `firmware_fetch` (MCP with `--allow-write`, `games firmware-fetch`, `cmd_firmware_fetch`; `confirm` is the version); `care_plan` accepts `only: [system_software]` everywhere |
| Screen | `src/views/care/` | The Firmware row has "Get firmware 23.5.0 ready on this card" (a card this app may change, a recommended version that is not already installed or ready); the review says where the files go, that nothing on the console changes until Daybreak and the steps; the stage strip names Downloading, Checking and Placing with the engine's bytes or files; the result repeats the steps with an Undo; the row then says it is ready |
| Removed | | `FirmwareView.tsx`, `commands/firmware.rs` (`cmd_download_firmware`, `cmd_get_atmosphere_version`, `cmd_get_hekate_version`), `firmware download`: the workspace download is gone |

**Decisions where the design left room.** (1) Firmware is planned only when named, because a plan that silently adds a 340 MB download to "Make this card current" would surprise. (2) A `.nca` already in `firmware/` that the new release does not have is replaced (saved first, undo puts it back): an older set beside the new one would confuse Daybreak; non-`.nca` files and folders are never touched. (3) The plan's digest fingerprints the folder by names and sizes and the build and apply compare bytes, so planning never reads 340 MB. (4) No ranged resume: the downloader writes a temporary name and renames, so an interrupted download is never used, and a proven copy is reused by digest. (5) Themes are switched off first for a firmware plan, like an Atmosphere update (owner decision 7). (6) The Daybreak words ("Preserve settings", "Install (FAT32 + exFAT)") are the owner's; they are unverified against Daybreak's own screens.

**Not verified.** The real download and the real write; the FAT behaviour for files this size; the time; the readback is an operating-system read, not the card's cells; Daybreak accepting the folder; the native window.


## 29. Owner decision, round 3 (2026-12-01): plug in and go

The target is **plug in and go**. For a card that HAS an emuMMC the firmware is updated OFFLINE INTO THE emuMMC by this tool, as part of the same one- or two-click "Make this card current" flow that already updates the homebrew of the whole card; the person puts the card back in the Switch, boots and plays. The Daybreak `firmware/` folder placement (section 28) is only for cards and consoles WITHOUT an emuMMC and for people who want the files only (`firmware-place`). Whether a card has an emuMMC is **discovered** (the emuMMC partition, type 0xe0, and `emuMMC/emummc.ini`), never asked.

1. **Route by discovery.** The Firmware step of the care plan chooses its route: emuMMC present -> `emummc` (offline install through the delta writer, `emummc_firmware`, `core/emmcfw.rs`); no emuMMC -> `folder` (the `firmware/` folder for Daybreak, `firmware_place`). The row says what will happen in plain words for the route chosen: "Update this card's emuMMC to 23.5.0, offline" or "Get 23.5.0 ready for Daybreak".
2. **One review, one confirm, safe order.** Homebrew and firmware are shown together in one plan and confirmed once. The order is fixed by the verdict `care_status` already computes (`start_up_update_first`): Atmosphere and Hekate (and the apps) are applied first, the emuMMC firmware last, because a card whose Atmosphere does not support the new firmware must never get the firmware first; if the firmware step stops, the card still starts on the old firmware with the new Atmosphere. Each step stays individually undoable: the card files by `care_undo` (a run id), the emuMMC by applying its undo file (`apply_delta` with `undo_confirm`).
3. **Games stay in the same plug-in session** (the game library and the waiting list are unchanged; they use the same card selection).
4. **Safety is unchanged.** The emuMMC write is the delta writer that is proven on `SWITCHTEST` (label and identity checks, the old bytes of every range, an undo file first, read-back); the main card is refused; what cannot be proven (the boot image packages of the emuMMC) is refused in three parts and the person is offered the Daybreak route instead.

### 29.1 Status of the pieces (2026-12-01)

| Piece | Status |
| --- | --- |
| `firmware_place`, the one command for the Daybreak route (empty folder runs through, a folder that holds anything is refused in three parts unless `overwrite` / `--force`, every file saved first, `dry_run` / `--plan-only`) | built on all three faces, gated on generated cards; real-card lab open |
| `emummc_firmware`, the offline emuMMC install as a delta (read-only plan, delta build, `apply_delta`, read-back, undo file) | built on all three faces; the install writes are the ones proven on an image copy; **not run against a real card or an image copy by this session** (no keys or images on the build server); owner lab in `docs/TESTING.md` |
| Boot image package discovery (which of 0819/081a or 081b/081c this emuMMC uses, by byte equality of the boot partition with the registered package, never by a hardware name) | built; unit-tested on its decision logic only; the byte comparison itself needs a real image |
| The care plan choosing the route and the one-confirm flow in "Make this card current" | see `Todos.md` for what is built |

## 30. `emummc_restore`: put a card's emuMMC back from a backup image (2026-12-01)

**Why.** The owner's test card was updated to firmware 23.5.0 by hand and has a backup image of its emuMMC partition from before (21.2.0). To test `emummc_firmware` on the real card the card has to be rolled back first, and "restore my emuMMC backup" is a product feature in its own right. It needed a path that is undoable and needs no sudo beyond the existing helper, so it is a delta through the one card writer (section 29.1), not a `dd`.

**What it does** (`core/emmcrestore.rs`, `api::emummc_restore`, `games emummc-restore`, MCP `emummc_restore`, `cmd_emummc_restore`; the contract is in `docs/API_SURFACE.md`):

| Step | Rule |
| --- | --- |
| Target | `card:LABEL` (never the main card, also for a plan) or the path of an image-file COPY. For a card the window is the ONE type-0xE0 partition of its MBR; none means a file-based emuMMC (refused, `Todos.md`), several is refused. Partition-based only; no keys are needed. |
| Image | A regular file of exactly the partition's size (a raw dd of it). A `.sha256` file next to it is checked against the image's hash (match, mismatch, unreadable, absent; the first two bad states refuse). The backup is only ever read; restoring a backup onto itself is refused. |
| Plan (read-only) | Streams the card's partition and the image side by side (two reader threads, 4 MiB chunks, about 16 MiB in flight), hashes the whole image on the way and merges the differing 4 KiB pages into ranges (identical stretches up to 64 KiB between two differing pages are written with them; no range exceeds 64 MiB). Progress is bytes done and total, one event per 512 MiB. The plan reports the areas, the bytes to write, how long the compare took, and (only when the keys are found, never required, never printed) the firmware version of the card and of the image. `plan_hash` is a digest of the card's identity, the window, the image's SHA-256 and every range with its hashes. |
| Confirm | A write needs `confirm` = `plan_hash`. The plan is made again for the write and must give the same hash, so a card or image that changed in between refuses. A card that already holds the image is `nothing_to_do` (success, exit 0, no confirm). |
| Build | A delta file under `~/switch-sd-backups/deltas/` holds the image's bytes of every range and the card's old hashes (each range's new bytes are hashed as they are copied and must equal what the plan saw). Needs room for the delta and the undo file (checked). |
| Apply | The one card writer (`apply_delta`: label and identity checks, the old bytes of every range, an undo file with the card's current bytes of every range written first, read-back). For an image copy: `apply_delta_to_file` with the same gates relaxed to a regular file. |
| Verify | A fresh reader (cache dropped) reads every written range back from the card and from the image and both must equal the plan's hash. The whole partition is NOT compared again (too slow); the ranges verified are reported. |
| Undo | `delta-undo <undo_file> --card LABEL --yes` for a card, `delta-apply <undo_file> --test-image <copy> --yes` for a copy; the result names the command. |

**Decisions where the design left room.** (1) The restore replaces everything the backup replaces: saves, installed games and updates made in the emuMMC since the backup are lost, and the plan's `warning` says so before anything is written. (2) Ranges are page based with a small bridge, not one range per differing chunk, so a card that is nearly the same costs little to write and the undo file stays small. (3) An image-file copy whose first 4 KiB differ from the backup is refused: the start of a file is its identity for the writer and the undo (`first_sector_sha256`), so the undo could not be applied. A card is not affected, its identity is the disk's MBR outside the window. (4) The partition must start on a 4 KiB boundary (the delta format's ranges are page aligned); every Hekate card does, any other layout is refused with the reason. (5) The compare runs twice for a real write (once for `--plan-only`, once for the write) because a confirmation must bind to what is on the card at write time; a cache of the first answer was left out on purpose.

**Facts learned.** The test card's emuMMC partition starts at sector 0x3a28000 and its `emummc.ini` says `sector=0x3a30000`, exactly 16 MiB later, so the GPP of a raw partition copy is 24 MiB in (`docs/FORMATS.md`).

**Rehearsal on a real-size image copy (2026-12-01, `~/switch-sd-backups/rehearsal/emummc-delta-lab.img`, a copy of the 21.2.0 backup; no card touched; the CI binary, a debug build).** (1) The first plan said `nothing_to_do`: the copy matched the backup byte for byte after a full compare of 31305236480 bytes (712 s), and both showed firmware 21.2.0, the `.sha256` file matched the image's computed hash (`7ed26149...9b3e`). (2) `emummc-firmware --confirm 23.5.0` brought the copy to 23.5.0 (98 s); its SHA-256 is `f4451a7a...c9bf`. (3) The restore plan found 134 areas, 301010944 bytes (a firmware update wrote 453 ranges and 295882752 bytes; bridging small gaps makes fewer, slightly larger ranges), card 23.5.0, image 21.2.0, plan_hash `044aa02ebf7703f8`. (4) `--confirm 044aa02ebf7703f8` wrote it (the whole command 688 s, of which the compare was 643 s; the delta build, the write with the undo file and the read-back of all 134 areas took the rest), and the read-back said every area equals the image. The copy's SHA-256 was then `7ed26149...9b3e`, the backup's, and a second plan said `nothing_to_do` after another full compare (788 s). (5) `delta-apply <undo_file> --test-image <copy> --yes` wrote 134 ranges back and verified them in 26 s, and the copy's SHA-256 was `f4451a7a...c9bf` again, exactly the 23.5.0 state. The copy was then restored to the backup again and left identical to it. The backup image was only read. **Compare speed:** about 24 s per GiB (a full compare of the 29.2 GiB partition took 475 to 790 s, depending on how much of the two files was in the cache) on this laptop with the debug build, copy and image on the same SSD, one reader thread each plus the image hash; a release build is faster, and a real card is limited by its USB reader (a card at 40 MB/s needs about 13 minutes). The memory use stayed near 100 MB.

**Not proven.** The card itself: the MBR window of the real card, the writer's identity gates on `SWITCHTEST` for these ranges, the time of the compare over USB, booting the restored emuMMC on the console. A file-based emuMMC (refused). The compare reads both sides fully twice for a write (plan, then write); a cached compare is open in `Todos.md`.

## 31. File-based emuMMC: the NAND behind one interface (2026-12-01)

**Why.** The owner's second card, `SWITCH2` (256 GB, another console), keeps its emuMMC as FILES on the card's FAT partition (Hekate's file-based emuMMC), not on a type 0xE0 partition. Until now every emuMMC command discovered and wrote only the partition layout, so My Games said the card was unplugged and nothing could be updated or restored on it. The product contract is unchanged: the same plan, build, apply, finish, verify, undo, on either layout.

**Layouts** (`core/nandstore.rs`; `docs/FORMATS.md` has the byte facts):

| Layout (`kind` in `care_status`) | Plain words | Where the NAND bytes are | Written how |
| --- | --- | --- | --- |
| `partition` (`raw_based`) | "on its own partition" | the card's type 0xE0 partition; the GPP is `emummc_gpp_offset(sector)` into the device | the elevated delta writer (`cardapply`, the passwordless helper or the OS prompt) |
| `files` (`file_based`) | "stored as files on the card" | `emuMMC/<name>/eMMC/BOOT0`, `BOOT1` and the numbered parts `00`, `01`, ... on the FAT partition | patched in place through the card's normal mount by `core::filebased`: no administrator rights, no helper |
| image file | an image copy | one file, GPP at a given offset (24 MiB for a partition image) | the delta writer on a regular file (rehearsals, CI) |
| backup set | a per-partition SysNAND backup | `BOOT0`, `BOOT1` and `partitions/<NAME>`, with a partition table made in memory | not at all (read only); USER is usually missing, and is then simply not found |

**The interface.** `NandStore` is the logical device the `nand.rs` readers are written for: `len`, `gpp_offset`, `read_at`, and (only for files and images) `write_at`, `sync`, `writable`. `SplitImage` is the one `Read + Seek` view over any store, so the partition table, BIS, the FAT of SYSTEM and USER, the firmware version, the content database, `nand-info` and `nand-diff` read a file-based emuMMC unchanged. For a file-based emuMMC the logical device is BOOT0, BOOT1, then the parts joined: exactly the layout of a partition-based emuMMC at sector 0, so the GPP is at `GPP_OFFSET` (8 MiB) and the firmware, install and move code that already works on `(image, base)` works on it as it is. The firmware install's writes into BOOT0 and BOOT1 are ordinary writes into the first 8 MiB of that device.

**Discovery** (`nandstore::discover`, `cards::locate_nand`): from `emuMMC/emummc.ini` (`enabled`, `sector`, `path`, `id`, `nintendo_path`) and the MARKERS in the folder it names, never from a folder name. `raw_based` means the partition at `sector` (the card must have one); `file_based` (or an `eMMC` folder with neither marker) means files; both markers, a path that is not on the card, a partition that is not there and a part set that does not prove are `Broken` with an exact reason; no ini and no partition is `Absent`. A path from the card's own files that leaves the card (`..`, a drive, a leading slash) is never followed. A card that carries Switch files but no partition is raised from role `other` to `switch_card` (`cards::fill_roles`), so the screens treat it as a Switch card.

**The segment rule.** The numbered parts are one GPP stream cut into equal segments. The segment size is the length of part `00` and is never assumed (Hekate writes 0xFE000000, other tools differ). Every part but the last must equal it, the last must be non-empty and no longer, the numbers run from `00` with no gap and all have the same width, every length is a whole number of 512-byte sectors, BOOT0 and BOOT1 are exactly 4 MiB each, and every file is a plain file (a link is refused). Anything else is refused by name (`gap`, `wrong_size`, `part_size`, `part_names`, `boot_missing`, `boot_size`, `no_parts`, `not_regular`). A read or write that spans two parts is split at the boundary.

**Pairing with the Nintendo folder.** Each emuMMC is bound to the folder its own ini names (`nintendo_path`, else `<path>/Nintendo`), whether or not it exists yet. `sdstorage::nintendo_dir` no longer falls back to the card's root `Nintendo` folder (which belongs to the console's own storage) when the declared one is missing: on `SWITCH2` the declared `emuMMC/SD00/Nintendo` does not exist, and reading the root folder with this emuMMC's keys would have mixed two systems. The care facts report `nintendo_present`.

**Write discipline** (`core/filebased.rs`; the same engine, `deltaapply::apply_delta`, runs it). The delta's target records `source: "split_files"` and `layout: { kind, segment, file_sizes }` (every file's length in order), so a delta built for one set is never applied to another: any part added, removed or resized is `layout_mismatch`. The gates, all before the first byte: the delta names a label that is not the main card's (the built-in label and the caller's, through `core::guard`); the disk is attached over USB and does not also carry the main card's label; its memory-card partition is mounted; the files now are the set the delta was built for; the delta's data hashes to its manifest; the identity (logical size, first sector) matches; every range holds exactly the old bytes (or all hold the new bytes: already applied). Then the undo file (the same format with old and new swapped) is written, flushed and re-parsed, the ranges are written (`write_at` refuses anything past the end of a file, so nothing can grow or shrink; `sync` checks every size), and a fresh reader with its cache dropped reads every range back. The elevated step refuses a file-based delta, and the files of a set are never opened as a plain image (`check_image_target`, `Image::open_rw`, `fwinstall::apply`, `apply_delta_to_file` on one part all refuse in words); a COPY of a file-based emuMMC (a rehearsal or a test) is applied with `apply_to_set`, which still refuses a copy on the main card.

**Restore.** `emummc-restore` onto a card whose emuMMC is files compares the joined files with the backup image read 16 MiB in (the partition image begins with 16 MiB the console never reads, then BOOT0), so the same compare, delta, apply and read-back run; the image must be 16 MiB longer than the files. `--card` also accepts the path of a copy of the files (a part file or the `eMMC` folder). `emummc-firmware`, the install and move deltas, `care_status` (`facts.emummc`: `kind`, `files`, `problem`, `nintendo_present`, `can`) and the care plan's emuMMC route use the same discovery; a file-based emuMMC whose parts add up takes the offline route, one that does not goes to the firmware folder and the screen says why.

**Errors.** A card with no emuMMC of either kind is `no_emummc` ("has no emuMMC"); one that has an emuMMC that cannot be used is `emummc_unusable` ("has an emuMMC that cannot be used: <the exact reason>"); neither is "the card was unplugged" (`src/api/errors.ts`, tested on both sides). Each has what happened, what is still safe and what to do.

**Proven by CI** (`make ci`): the split reader at segment boundaries (a read across two parts, the last short part, a gap and a wrong-size part refused, writes across boundaries that never grow a file); discovery from the ini and markers; and the lab scenario `emummc-files` (`core/labemummc.rs`), which generates a valid encrypted NAND of 89 MiB as BOOT0, BOOT1 and 23 parts of 4 MiB, reads it through the files exactly as from one image, refuses a gap, a short middle part and a missing BOOT1, builds a delta on an overlay over the files (boot-region writes and new files in SYSTEM and USER that cross part boundaries), applies it through the file writer, reads it back through the encrypted file systems, checks the result equals the same changes written directly to the NAND, undoes it to the exact SHA-256 of every file, restores a backup image onto a copy of the files and undoes that too.

**Not proven.** Nothing has written a REAL file-based card: the owner must lab it on a card they choose (never the main card; `docs/TESTING.md`). The firmware plan on files (`emmcfw::plan`, the boot package discovery, the content database) needs real firmware and the console keys, which CI does not have; the lab's boot-region and encrypted-file-system writes are firmware-shaped, not a firmware. Reading SWITCH2's own NAND needs that console's BIS keys. The USER partition of a real file-based emuMMC has not been read by this app; the games list for it follows from the partition reader but has not been run on SWITCH2. The per-partition backup set is read only: its write path (restoring one partition) is not built.

## 32. The boot menu (2026-12-01)

**Why.** A card made for a test console had no Hekate boot entries for SysNAND CFW or the original firmware, so the owner could not boot that side to update it. The Boot menu is its own sidebar destination between Homebrew and Firmware: it reads Hekate's menu in plain words and adds, renames, reorders, sets the default, sets the waiting time, picks a picture for and removes entries, with the normal plan, apply and undo. The look of the menu (Nyx background, icons, colours) is the next feature and out of scope here (`Theming_Engine_Todo.md`).

**Design as built.** One engine (`core/bootini.rs`, `core/bootmenu.rs`, behind `core::api`), three faces with the same JSON (MCP `boot_menu_*`, `games boot-menu-*`, `cmd_boot_menu_*`; `docs/API_SURFACE.md`), and one screen (`src/views/boot`).
* **Read.** `bootini` keeps the file as its own lines (text and exact line ending each), so an unedited file writes back byte for byte (property-style tests over thousands of random awkward files) and an edit touches only the lines it is about. `bootmenu::status` names each entry's kind from its keys (a payload, `stock=1`, `emummcforce=1`, `emummc_force_disable=1` with a package3), reads its caption (the `{...}` line directly above it), whether it is the default (`autoboot` and `autoboot_list`, counted the way Hekate counts), the waiting time, whether every file it points to is on the card (package3, payload, picture, kips) and, from the card facts the care status already computes (`CardFacts`; nothing is rediscovered), whether the card has the emuMMC an emuMMC entry asks for and whether `emummc.ini` has it switched on.
* **Plan.** One change per plan: `add` (three templates), `rename`, `caption`, `move_up`/`move_down`, `set_default`/`clear_default`, `wait`, `icon`, `remove`. The plan is read-only, says in plain words what changes and what stays (`lines.kept`, `removed`, `added`), lists the menu as it will be, and carries the warnings and refusals in three parts. The default follows its own entry: moving or removing entries rewrites `autoboot` so it still points at the same entry (and removing the default clears it, with a warning). `plan_hash` covers the card, the change and the old and new hash of every file.
* **Apply.** The plan's bytes become one `Put` per file for the one care writer (`carewrite::apply`: journal on the card, the old file copied and hash-checked on this computer first, a temporary name then a rename, an undo record), with the old file's hash as the identity check. `boot_menu_apply` plans again first and refuses (nothing written) when the hash differs: the file was edited, the emuMMC went. A stopped run is finished from its saved plan. After the write the files are read back: each hash against the plan, and that the lines the plan did not mean to change are still exactly what they were (`verified`). Undo is `carewrite::undo_run`, byte for byte; it refuses, naming the file, when the card moved on.
* **Refusals.** An emuMMC entry on a card with no usable emuMMC; an emuMMC or SysNAND entry on a card with no `atmosphere/package3`; the original firmware as the default (it can burn fuses: the app never offers it, and adding it always carries the warning "Starting the original firmware after an update you may want to roll back can burn fuses..."); removing the last entry; a waiting time of 0 (it hides the menu, and then no entry can be chosen) or over 20; a name that is empty, long, taken or has brackets; a picture that is not a `bootloader/res/*.bmp` the card has; the main card (`guard`), a card that is not a Switch card; a file that is not UTF-8 text. The stock template also writes `emummc_force_disable=1` (the README requires it when an emuMMC is enabled), and the emuMMC template also needs package3 (it would not start without it).
* **Screen.** The kit of phase A and B: a summary panel (the entry that starts by itself, or what needs a look), entry rows (the card's own `bootloader/res` picture through `icon_get kind=boot`, else a monogram; a kind pill; "Starts by itself" or "Will not start"; move up and down as plain buttons; Change), a "Needs a look" list in three parts, a Starting-and-waiting card, "Add a way to start your console" with the three templates in plain words (why one is not available is written under it), a step track and two folds. Every change is the same drawer: "Before you confirm", the work, "After: done and checked" with Undo. A card with no Hekate is a calm explanation with a way to Homebrew, not an error; a look-only card has no buttons.

**Proven by CI.** Unit tests (parser round trips, awkward inputs, every refusal, the default following its entry, the plan hash, the stage), the fake-card lab scenario `boot-menu` (seven changes applied through the one gate and read back with only the menu file differing, a stale plan refused, an undo out of order refused, every undo returning the baseline), the MCP/Tauri/CLI parity tests, and the front-end tests against the mock engine.
**Real-card lab on `SWITCHTEST` (2026-12-02 UTC, by the agent, by label, never the main card; nothing was started on a console):** the file's SHA-256 before was `15462c0ae3f99c0df065b11caa418d6511f4784e0261f44ce8a69d87a8cb30c1` (486 bytes, mixed line endings). `games boot-menu-status` read the two entries (`CFW - emuMMC` as `emummc_cfw`, number 1; `CFW - SysNAND` as `sysnand_cfw`, number 2, the hand-added entry, kept), their captions and pictures, `autoboot=0`, wait 3, the emuMMC as a usable partition and Atmosphere 1.12.2, no problems. `boot-menu-plan --action wait --seconds 4` wrote nothing (hash unchanged) and said 23 of 24 lines stay, 1 removed, 1 added (`plan_hash boot-a7eed6d2783b4e8ee62e5d5a`). `boot-menu-apply` wrote one file through the care writer and read it back (`verified.ok`, `unknown_content_preserved`; the new file's SHA-256 `878db768...`; a diff against the saved old file showed exactly `bootwait=3` to `bootwait=4`, the CRLF kept). `boot-menu-undo` (run `20261202-015003-boot-a7e`) put it back: the file's SHA-256 is again `15462c0a...`, 486 bytes, byte-identical to the recorded hash.
**Proven on the real test card** (`SWITCHTEST`): the lab above. **Not proven:** nothing was started on a console; that Hekate shows, orders and starts the entries as the file says is its own documented behaviour, and that a stock entry or a SysNAND entry boots a console is for the owner to check.

## 33. Plug in and go, audited and finished (2026-12-02)

**The audit first (2026-12-02, from the code, not from the notes).** The owner's vision (section 29) was already mostly in the engine. What each part was before this pass and what was missing:

| | Before | Gap found | Now |
| --- | --- | --- | --- |
| (a) one confirm for homebrew, start-up files and the emuMMC firmware, in the right order | `care_plan` (route by discovery) -> `care_build` -> `care_apply` already put the card's files on first and the emuMMC last, in all three faces; the GUI's "Update all" and the Firmware button already went through it | **Safety:** `care_undo` put back only the card's files, so the result's Undo could leave OLD Atmosphere files with the NEW firmware, the one state that may not start. **Order shown:** the review listed the emuMMC step BEFORE the apps although it is applied after them. **Messages:** a failure of the emuMMC step after the files went on was a plain error whose "Try again" repeated a plan whose files were already on the card (and was refused as "the card changed"); a failure of the read-back after the writer began said "the emuMMC is exactly as it was" (untrue). **Keys:** the GUI process looked for `prod.keys` in its working folder, not in the workspace Settings reports, and the plan downloaded 340 MB before it found out the keys were missing | The apply and the undo are ordered and recorded in one place (`emummc_after_files`, `undo_in_order` in `core/api.rs`), each with its failure handling; the plan lists the emuMMC step last; the stopped-step errors tell the truth; the keys are found in the app's workspace and checked before anything is downloaded |
| (b) progress for long steps | The firmware stage strip (download, check, place, bytes or files); the emuMMC steps had no stage names and no clock, and Stop was offered by a regex on stage names that did not know them | A read of the emuMMC (minutes, no counts, not interruptible) offered a Stop that did nothing | A shared stage strip (`components/kit/StageStrip`): stage in words, the engine's bytes, a clock, "about N minutes left" only when the counts allow a guess, and a sentence for each step that cannot be stopped |
| (c) a visible Undo for the emuMMC step | The result named the undo file and a `delta-undo` command; the undo file was listed in Backups and undo under a generic line | No button in the result; the run's own Undo did not know the emuMMC | The result's Undo and the My SD "can be undone" bar put both back (emuMMC first); Backups and undo names the emuMMC changes by what they were |
| (d) a GUI for `emummc_restore` | The engine, the CLI, the MCP tool and `cmd_emummc_restore`; no API method, no screen, no way to list backups | Everything on the GUI side | `emummc_backups` (all three faces), the Games API methods, the **Put my emuMMC back** screen |
| (e) the Daybreak `firmware/` route | Built, labelled and run on `SWITCHTEST` (section 28) | Nothing | Unchanged; the routing sentence is still found from the card |
| (f) keys | `find_keys` looked in the environment, `<cwd>/keys`, the card and `~/.switch`; Settings looked in the workspace and every plugged-in card | A GUI started from another folder planned an emuMMC update and failed after the download | The desktop app tells the engine its workspace once at start (`keyfile::set_workspace_hint`); a missing key file is a plan refusal in three parts before anything is downloaded; the path is in no answer |

### 33.1 The flow, as built

1. **Plan (read-only).** "Update all" on My SD (or the Firmware button, which names `system_software`) asks `care_plan`. The card's route is discovered: an emuMMC partition (or a file-based emuMMC that can take a system update) takes the offline route, anything else the `firmware/` folder. The review is ONE "Before you confirm": the sentence (what is updated, what is added, the firmware "inside this card's emuMMC, offline", the size), the themes that are switched off first, the steps **in the order they are applied (themes, start-up files, apps, the emuMMC last)**, what is left out and why (the key file, a missing verified copy, a folder that is not empty), the warnings (`emummc_update_order`: "if it stops, the card still starts on the old firmware with the new start-up files"), the space check, what stays, and that Undo is available. A card whose Atmosphere and Hekate cannot start the new software and that does not update them in this plan gets a refusal `update_startup_first`, so the new software never goes in first.
2. **One confirm.** `care_build` downloads and proves the files, reads the card's emuMMC (read-only) and prepares the delta; `care_apply` then applies the card's files through the journaled writer and, only after they are in place and read back, the emuMMC delta through the one card writer (label and identity checks, old bytes of every range, an undo file written first, read-back).
3. **Result.** The card's files, the firmware as its own row (read back: every changed area, the version, the boot packages), the console steps (none for the emuMMC route beyond "put the card back and start it through Hekate"), and one Undo.
4. **Undo.** `care_undo` for a run with an emuMMC step: **the emuMMC first** (its saved original bytes through the card writer), then the card's files. If the emuMMC cannot be put back (the console used the card since, or the saved bytes are gone from this computer) **nothing is changed**: the files stay as the update left them and the error says so in three parts, because old files with the new firmware is the one state an Undo must never create. If the files then cannot be put back, the emuMMC stays on its older version (which still starts with the newer files) and the error says that.

### 33.2 What happens when something stops (the answer the code gives; `core/api.rs` tests)

| Stops at | The card's files | The emuMMC | What the person sees | What Undo does |
| --- | --- | --- | --- | --- |
| Planning, downloading, proving, the read of the emuMMC, preparing the delta | untouched | untouched | the engine's three parts (Stop is offered only while files are got and checked; the emuMMC read cannot be interrupted, and says so) | nothing to undo |
| The card's files (disk full, a changed file, a pulled card) | the writer puts them back at once, or leaves a journal that Finish or Put the card back handles (the bar on My SD) | untouched | as before this pass | the files, as before |
| The emuMMC step **before the writer begins** (the card changed, the helper is missing, no keys) | updated | exactly as it was (no undo file exists; the run's record says `not_changed`) | "The card's files were updated, but the firmware could not be put into the emuMMC: ..." with what is still safe; the button is **Plan the firmware again** (a new review of the firmware alone, one more confirm), never a repeat of the same plan | the files (the record says there is nothing to put back in the emuMMC) |
| The emuMMC **after the writer began** (the read-back failed) | updated | may hold the new bytes; the original bytes are saved | "...written into the emuMMC, but it could not be checked afterwards", "Do not start this emuMMC yet", Undo | the emuMMC first, then the files |
| A crash or power cut during the emuMMC write | updated | possibly half written; the record (`writing`) names the undo file | the bar on My SD says the step was stopped while writing, do not start the emuMMC, Undo | the emuMMC from the undo file, then the files; no undo file means the writer never began |

The record is `<backups>/<run>/emummc.json` (`state`: `writing`, `applied`, `not_changed`, `undone`), saved **before** the card writer starts, and `care_runs` carries it so every face and the app can say that a run included the firmware.

### 33.3 Progress, time and Stop

The strip has the stages Downloading, Checking, Placing (the card's files) and, on the emuMMC route, Updating the emuMMC. Reading the emuMMC and preparing its change (`emummc_read`, `emummc_prepare`, read-only, no counts) belong to Checking; only the writing and the read-back (`emummc_write`, `emummc_verify`) are Updating the emuMMC. The strip shows the engine's bytes, how long the stage has run and, when the counts allow a guess (at least 3 percent done and 20 seconds in), "about N minutes left"; it never goes back a stage. Stop is offered only where the engine looks for it: while files are got and checked. A Stop that still arrives while the emuMMC is being read (the engine cannot look for it there) is honoured at the end of the build, before anything is applied (`care_build` answers `cancelled`, the card untouched); the writer's own first step is named `apply_check` so that no screen offers a Stop that the writer would ignore (every `OperationGuard` resets the stop request, so an ignored Stop would otherwise have let the write go ahead). The read of the emuMMC "only reads your card, so nothing is at risk, but it can't be stopped part-way"; putting files on the card and writing the emuMMC "can't be stopped part-way, every changed area is saved first". The restore's compare (`compare`, bytes) and build (`build`, bytes) can be stopped; its writer and read-back (`restore_write`, `restore_verify`) cannot.

### 33.4 Put my emuMMC back (the restore screen)

`emummc_backups` (read-only; `games emummc-backups [--card card:LABEL] [--folder DIR]`, MCP, `cmd_emummc_backups`) lists the `*.img` files of the backups folder (`~/switch-sd-backups`), newest first, with their size, date, whether a `.sha256` sits next to them and, with a card, whether each has exactly the size of that card's emuMMC partition. The screen lists them, picks the newest that can fit as the one primary button ("Compare with this backup"), and has a secondary button per row. The comparison is the engine's read-only dry run (about 24 s per GiB measured on a laptop with an image copy; a card over USB is limited by its reader), the review says how many places differ and how much would be written, what the checksum file said, that everything done in the emuMMC since the backup is replaced, how long the comparison took, and that the write compares once more first (the confirmation is bound to what is on the card at write time; a cached compare is an open item). The confirm button asks for the card's name to be typed. The work is four stages (Comparing, Preparing, Writing, Checking), the result says how many places were read back and matched the backup, and Undo applies the restore's undo file (also listed in Backups and undo as "The emuMMC put back from a backup"). A card with no emuMMC, a main card, no backup, or no backup of the right size each get a calm sentence and no button.

### 33.5 Not proven, and decisions for the owner

* **Not proven on hardware:** the combined confirm (files then emuMMC) on a real card; the combined Undo on a real card; the new screens in the native window (they were run against the mock engine and the unit-tested engine pieces only); a console boot after a combined run. The pieces were proven separately on `SWITCHTEST` on 2026-12-01 (section 30 and `Todos.md`).
* **Not unit-tested against a real emuMMC:** the real `SystemEmummc` step (it needs keys and a card); the order, the records, the error wording and the undo refusals are tested with the card writer replaced by a fake that records what it was asked. There is no generated emuMMC image with BIS-encrypted storage for CI to run the delta route on (open since section 29.1).
* **The restore compares twice** (the plan, then again before the write): 2 x the compare time. A bounded cache of the plan's compare, keyed by the card's identity, is the obvious next step and is the owner's call (it trades speed for a weaker binding between what was shown and what is written).
* **Decision:** the restore's typed confirmation uses the card's name (`SWITCHTEST`). If the owner wants a fixed word instead, it is one string.
* **Decision:** an emuMMC undo from Backups and undo, by itself, puts the emuMMC back and leaves the card's files updated (the safe direction). Only the run's own Undo (the result, the bar on My SD) puts both back.

## 34. Choosing what a change does: the selection and "leave this one alone" (2026-12-02)

Owner request: "we should be able to select and deselect tasks and so forth." The engine already planned any subset (`items`, `leave_alone`); this section is the rest.

* **The review is a checklist** (docs/UX.md 3.1d). Each thing that is behind (Atmosphere, Hekate, each app, the firmware on an emuMMC card) is a real checkbox, ticked by default. Unticking asks for the same read-only plan again with the ticked ids; the plan, its hash and every number follow, and only the plan on screen can be confirmed. The engine lists what can be ticked as `choices` (docs/API_SURFACE.md), so the screen decides nothing about what is a choice or what is locked.
* **Dependencies are engine rules, not screen rules.** The themes step follows Atmosphere (not a choice). On the emuMMC route the firmware pulls in the start-up files that cannot start it (a plan that cannot is refused as `update_startup_first`), because the apply order is files first, emuMMC last and old start-up files with a new emuMMC is the one state this product never builds (section 33). The Daybreak route only gets files ready on the card, so it keeps its warning. Tests: `core/carecurrent.rs` (`every_thing_that_is_behind_is_a_choice...`, `the_system_software_pulls_in...`).
* **Leaving a thing out of one plan is not leaving it alone.** `leave_alone` in a plan is forgotten. `care_leave_alone` writes `left_alone` into the card's install record (the flag the plan already honoured, now settable on every face), through the journaled writer with an Undo. A left-alone thing is counted apart from "behind" (`apps.counts.left_alone`, `left_alone` on the item), so My SD and Homebrew stop counting it, and no plan includes it, even when asked for by name, until `stop`. An item the record does not know gets a bare entry that holds only the flag, and the entry is removed when the flag is cleared, so the record never claims to know something it does not.
* **Decisions for the owner.** (1) The firmware can be left alone for good too (`system_software` in the record); it then stops counting as an update on My SD. (2) Pulling in the start-up files is automatic for the emuMMC route (the plan says so in a warning and the row is locked); the alternative is a refusal that asks the person to tick them. (3) The re-plan after a tick asks the online sources again (conditional requests, the same as the first plan); a tick never reads or writes the card.
* **Not proven:** a real card (the record write is unit tested on temporary folders with the same journaled writer as every care change; the pure rule is tested on strings); the native window; Windows and macOS.

## 35. Hekate as one truthful status, the choice when versions cannot be ordered, one set of tidy numbers (2026-12-02)

Owner feedback from the real card **SWITCH2** (read only, nothing was written to it): the Homebrew screen said Hekate 6.5.5 was up to date while My SD said an update was ready and Card health said the card "holds more than one copy of Hekate"; six apps under "Worth a look" said "no update is claimed"; and the same empty folders were 218, 21 and 218/21 on three screens.

### 35.1 What was really on SWITCH2 (evidence; docs/FORMATS.md "Hekate's files and their versions")

| File | What it really is |
| --- | --- |
| `bootloader/update.bin` and `atmosphere/reboot_payload.bin` | One payload (identical SHA-256), 135 120 bytes, version stamp 6.5.5, dated 2025-12-31 (an unset clock). Not byte for byte the release's 110 208-byte payload: it is the running image Hekate saved itself when it was started over RCM and found itself newer than the card's copy (`is_ipl_updated` in Hekate's `bootloader/main.c`). Hekate copies only itself, never the rest of its folder. |
| `hekate_ctcaer_6.3.1.bin` (main folder) | The Hekate 6.3.1 release's payload, byte for byte. |
| `bootloader/sys/nyx.bin` | Nyx **1.7.0** (stamp `1700` at 0x9C): byte for byte the file of Hekate 6.3.0 and 6.3.1. Hekate 6.5.5 expects Nyx 1.9.5 and prints "Old Nyx GUI found! ... Update bootloader folder!" when it finds an older one: that is the owner's warning. |
| the other 13 files of `bootloader/` | All 14 files of the Hekate **6.3.1** release zip match byte for byte (14 of 14; against 6.5.5 only 8 of 14 do: `nyx.bin`, `res.pak`, both `.bso` files, `emummc.kipm` and `sc7exit_b01.bin` differ). The person's own `hekate_ipl.ini`, `nyx.ini`, picture and payloads are theirs. |

So the card's Hekate was really 6.3.1 with new payload copies on top, and the status "6.5.5, up to date" came from reading only the first payload.

### 35.2 The rule: when Hekate is "up to date" (`core/carehekate.rs`, one status for every screen)

`care_status` judges every copy that matters (`start_up.hekate.set`) and the row is **current only when all of these hold**; otherwise it is **behind** and `set.old` names each old file in plain words:

1. every Hekate payload copy has the newest release's version stamp: `bootloader/update.bin`, `atmosphere/reboot_payload.bin` when it is a Hekate payload (another payload there is the person's own: never touched, never judged) and every `hekate_ctcaer_*.bin` in the main folder (an old copy counts as old: the plan removes it, saved first);
2. Nyx carries the Nyx version the newest release ships (its name says it: "hekate v6.5.5 and Nyx v1.9.5"; read from the release's name, its zip's name or its notes);
3. when the release's file list was remembered by an earlier plan (`care-packages.json`), every other file the release owns under `bootloader/` is there and byte for byte the release's (`proof: files`; otherwise `proof: versions`). The person's `hekate_ipl.ini`, `ini/`, `res/` and `payloads/` are never judged.

What cannot be compared never makes a card old and never claims a proof: a Nyx with no readable stamp, or a release that does not name its Nyx, leaves `menu_checked: false` and the row is judged by the rest. With no newest release (offline, nothing cached) the row is `latest_unknown` and `set.state` is `not_checked`, yet a copy lower than another copy on the card is still named. `installed` is the **lowest** payload version (what the card's Hekate really is) and so is what `supports_up_to` and the firmware dependency rule use: a card whose Hekate files are 6.3.1 is not "safe for 23.5.0". The My SD tile, the Homebrew list, the plan and the findings (`hekate_behind` says which files are old; `hekate_stale_payloads` stays only for a card that cannot be compared) all read this one status.

### 35.3 The update plan replaces the whole set

An update of Hekate now (a) replaces every changed file of `bootloader/` (it is proven older, even when the payload Hekate starts from already says 6.5.5: `StageItem.proven_older`), (b) puts the release's own payload as `bootloader/update.bin`, `hekate_ctcaer_<version>.bin` and, **when the card's `atmosphere/reboot_payload.bin` is a Hekate payload**, there too (the person restarts into Hekate from Atmosphere; any other payload is theirs and is left), (c) removes the stale `hekate_ctcaer_*.bin` of an older version in the same plan, every removed or replaced file saved first and undone by the same Undo, and (d) keeps what the release does not own: `bootloader/hekate_ipl.ini`, `nyx.ini`, `ini/`, `res/` (the person's icons), `payloads/` and the Home Menu themes. Atmosphere's own update no longer replaces a Hekate restart copy with Atmosphere's stock payload.

### 35.4 Versions that cannot be put in order (the comparer, then the choice)

The comparer (`catalog::compare_versions`) understands a leading `v`, `nxt-`, `version ` and `release-`, a date before a version (`20241005-1.2.3`; two dates order by the date), dotted numbers of any length compared one by one with a missing part as 0 (`1.0.13` before `1.14`, and a three-part version before a later four-part one) and a `-fix`/`-hotfix`/`-patch` tail, which is after the same numbers without one (`2.0.1` before `2.0.1-fix`). The old "two schemes never decide" rule is gone: the content proof (identical files make an app current) already guards against a wrong claim. What it still cannot order (`1.3` and `1.3b`, free text, a version that cannot be read: Overlay Loader, Breeze-Beta) is **the person's choice, not a dead end**: the row has "Update to {version}" (both versions known) or "Reinstall the current version" (the installed one cannot be read). It plans exactly that app as `unordered`: never ticked by Update everything (it is listed unticked with the reason), ticked when pressed on its row, the same hash-checked download and Undo, every program file that differs replaced (boot modules too: the person asked for exactly this version), their settings never.

### 35.5 One set of tidy numbers; the Make room bar

The three numbers were one count seen three ways: the header added the archive markers to the empty folders ("Remove 218 empty folders"), the Leftovers row and the Card health button used the length of the 20-line sample plus its "... and N more" line (21), and Card health's text used the real count of one storage. Now the engine says it once: every finding carries `count` (the real number) and, for empty folders, `fix_count` (the console storage's folders are removed; the memory card's are found and left alone), and `tidy = { empty_folders_found, empty_folders_removable, archive_markers }` is the one set every screen reads. When only some can be removed one short sentence says which ("218 of the 230 can be removed here. The other 12 are on the memory card and stay as they are."). The Leftovers row of Make room has the action. The ticked-games bar always has the same two parts (what is ticked, the button), so the button no longer jumps when a box is ticked (the bar's only child used to be pushed to the right edge).

### 35.6 Not proven, and decisions for the owner

* **Not proven:** nothing was written to SWITCH2 or any card; the plan was exercised on generated cards shaped like SWITCH2 (`core/carecurrent.rs` tests), not on the real files, and not on a console. That Hekate 6.5.5 stops warning once the folder is the 6.5.5 release is taken from its source and from the evidence above, not from a boot. The release file list is remembered only after a plan has been made once, so before that `proof` is `versions` (Nyx's stamp and the payload stamps are enough to name the owner's case).
* **Decision:** a root `hekate_ctcaer_*.bin` older than the release counts as an old file (the owner asked that it be tidied). If the owner keeps an old root payload on purpose, "leave this one alone" on Hekate keeps it.
* **Decision:** Hekate's own payload copy written by Hekate (not byte for byte the release's) is replaced by the release's file by the update. It is the same version, so this changes nothing Hekate does.
* **Decision:** when the release's Nyx version is unknown (only the Homebrew store answered), the menu is not compared and the row can say current by the payload stamps alone; the proof then says `versions`.

## 36. Where a card's games live, and what the app may do with them (2026-12-02)

Owner feedback from the real card **SWITCH2** (read only; nothing was written to it): "the game is confusing", 25 games all "On the console", most "Unnamed game" with 0 B, buttons to move and remove games on a card that is not an emuMMC card, and a Card health that said "has something to fix" with 0 checks passed. This section is what the card really holds, the one rule that came out of it and how each screen follows it.

### 36.1 What SWITCH2 really holds (evidence; `docs/FORMATS.md` "SWITCH2, read again")

| Part | What the app found |
| --- | --- |
| The "No GPT found" error | A bug in this app, not in the card. The Clone screen read the emuMMC through its first part file at offset 0, but that file opens as BOOT0, BOOT1 and then the GPP, so the GPT sits 8 MiB (`GPP_OFFSET`) further in. `nand-info`, `card-health` and the games commands already used the right offset; `core/clonescan.rs` had a hard-coded 0 (`nand_source` now decides it in one place, and `core/nandstore.rs` has a regression test of the real layout: parts of 4 261 412 864 bytes, a short last part, BOOT0 and BOOT1 of 4 MiB, part `00` starting with 512 zero bytes and the GPT header 512 bytes in). |
| The emuMMC | A real, readable file-based emuMMC (8 parts, 31 268 536 320 bytes, `SYSTEM` and `USER` open with the card's own keys). Its registry lists 25 applications: 7 with files in its own storage (six games and the Tinfoil installer, about 24 GB) and 18 recorded only as stored on the memory card (Pokémon Violet's update is one of those records too). The folder those 18 would be in (`emuMMC/SD00/Nintendo`) is not on the card, so they have no files, no names and 0 B: exactly the "Unnamed game, 0 B" rows. It is a copy of the console's own storage made when those games were installed (its SD seed is the console's). Its firmware is **20.5.0**: the SystemVersion archive cannot be opened (a system file needs key generation 0x13, and the card's key file stops at 0x12, so the keys are older than the firmware inside), but the console's own content list (`nand::read_system_update_version`, the SystemUpdate meta of save `…0120`, which needs only the BIS keys) names it, and the screens say where the version came from. The card's Atmosphere 1.9.5 supports up to 20.5.0. |
| The games | 394 game files (177.6 GB) in the card's root `Nintendo/Contents/registered`, installed by the console itself (SysNAND). They are NAX0-wrapped with the console's SD seed, and the key file on the card carries that seed as `sd_seed` (the same bytes the emuMMC's NAND holds; proved by the header MAC of all 394 files). Read from the files alone they are 18 games with 18 updates and 121 extras, every one named from its Control content, each with its real size. One game's main part (its Meta file) needs a newer key than the key file has, so it is listed by its update and extras only and says so. |

### 36.2 The rule (`core/cardgames.rs`, `facts.games` in every card status)

* `home` is `emummc` when the card's usable emuMMC has its own Nintendo folder; `sysnand` when the card has game files of its own in the root `Nintendo` folder and no emuMMC that owns them (no usable emuMMC, or one whose declared Nintendo folder is not there); `unknown` when the card has neither. A usable emuMMC with no game files anywhere is `emummc` (a new one).
* `can_list` is true when either place can be read; `can_change` (move, remove a game, remove its update or its extras, put a half done move right, tidy the console storage) only when `home` is `emummc`; `can_install` (add games) when the emuMMC is usable. `why` gives the refusal in three plain parts: "These games live in your console's own storage." / "This app can show them but cannot change them, and nothing on the card was touched." / "Use the console's Manage Software to remove or update them."
* The reason is not caution but fact: the console's registry (which titles exist, their updates, their saves) lives in its internal storage, which the app cannot reach from the SD, and a file deleted from the card without updating that registry leaves the console confused.
* One engine, three faces: the same refusal comes from `uninstall_plan`, `uninstall_bulk_plan` and its build, `move_plan`/`move_build`, `move_repair_plan`/`move_repair_build`, `fix_plan`/`fix_build` and `library_plan` (Update my games) on a card whose games the app cannot change (`Target::require_can_change`, the code `refused`); image files and folders are rehearsals and are never refused.
* `GET`s still work: `installed_titles` on such a card reads the card's own files (`core/sysnand.rs`): a size is the real size of the files of each title (never 0 B when files exist), the title, update and extras come from each Meta NCA's own content list, names and icons from the Control content as always. A game whose name cannot be read says `name_state: not_known` with `name_reason` in plain words and points to the Game names database; the hook for it is one function, `titlenames::resolve_known_game(title_id, names, icon_dir)` (name and picture from local caches only; the database will fill them there and nowhere else).

### 36.3 Keys (`core/keyfile.rs`, one rule)

`resolve_for_card(workspace, card_root)`: the environment variable (the person said so), then the card's OWN `switch/prod.keys` (it is its console's), then the app's keys folder, then `~/.switch`. Another card's keys are never used for a card, and the answer says which it was (`facts.keys_source`: `card_file`, `workspace`, `environment`, `home_folder`). `facts.console_fingerprint` is a code (until 2026-12-02 32 bits, `4D2B-A07E`; now 64 bits, `4D2B-A07E-91C3-5BF2`, section 37.4: the first eight bytes of a SHA-256 over device-unique key material, `device_key` else the BIS keys, ignoring zero or missing ones) shown so two consoles can be told apart; it is never the key and cannot give it back. The desktop commands no longer fill in a keys path from the workspace or from other cards: a `card:LABEL` is read with its own keys by the engine.

### 36.4 Card health says only what it knows (`core/cardhealth.rs`, `core/healthfiles.rs`)

* A check that could not run is **never a finding**. The report has `unchecked` (three plain parts each, with what the person can do) beside `findings`; `not_checked` keeps the old one-line form. The page order is a short headline, the numbers (passed, worth a look, to fix), what needs a look, what passed (every check that ran and found nothing is listed, so "Checks passed" is not 0), then "Could not check".
* "This memory card does not belong to this console storage" is a Problem only when the card's `Contents/private` and the emuMMC's token were both read and differ. A missing Nintendo folder or token is "could not check" with the plain reason ("the emuMMC's own game folder (emuMMC/SD00/Nintendo) is not on the card").
* `overall` is `problem` only when a finding is a Problem; `needs_attention` for a warning; `good` otherwise (the headline then says "Everything the app could check is fine." when some checks could not run); `not_checked` when nothing passed and something could not be checked. The sidebar chip follows it: only a real problem says "Has a problem" and `not_checked` says "Not checked yet".
* "The console's lists do not agree" (newest patch v589824/v65536/v786432, version list v0): the reader is right and the finding was wrong. The version list is the console's own reminder of the update numbers it learned from the eShop; a game updated by another tool keeps 0 there while the update is installed and runs (docs/FORMATS.md: "avm version list"). It is no longer a finding; other disagreements still are.
* A card whose games live in the console's own storage is checked from its own files (`healthfiles::analyze`): passed (every file opens, every part a game's own list names is there, room left), a real Problem only for a part that is really missing, and "could not check" for the console's own list ("The console keeps its list of installed games in its own storage...") and for lists that need a newer key file. It offers no fix and no suggestion to remove a game.

### 36.5 What each screen does

* **Games:** one sentence on top ("These games live in your console's own storage. This app can show them but cannot change them. Use the console's Manage Software."), what the app can still do, and which keys it read them with. No Select, no move, no removal of a game, its update or its extras, no archived clean-up, no "Update my games" tab. Add games stays when the card has a usable emuMMC.
* **Make room:** the space map and the numbers, a note that the games cannot be removed here, no "ideas", no removal.
* **Card health:** as above.
* **Mock:** `?mock=1&card=switch2` (and `createMockApi({ switch2Card: true })`) is a card shaped like SWITCH2; screenshots in `scratch/ui-review/capabilities/` (git-ignored).

### 36.6 Not proven, and decisions for the owner

* **Not proven:** nothing was written to SWITCH2 or any card. The SD reader was run read-only on the real files (18 games named, 394 headers opened) and exercised on generated cards; the new health and games rules are proven on generated data and the mock, not on a console. The Game names database does not exist yet; only the hook does. The emuMMC's firmware (20.5.0) was read from the console's content list, not from its SystemVersion archive (the keys are too old for that).
* **Decision:** the emuMMC on SWITCH2 holds 6 games and Tinfoil in its own storage (about 24 GB). They are not shown while the card's games live in the console's own storage. Keep them hidden, list them in their own section, or let the Games screen offer a switch between "the console's own storage" and "the emuMMC"?
* **Decision:** with the SysNAND games, should Add games stay available (it adds to the emuMMC, which the owner says is stale)? Today it does, because the emuMMC is usable.
* **Decision (answered 2026-12-02):** the owner has three consoles and wants keys never mixed: `console_fingerprint` is now 64 bits (section 37.4).
* **Answered by section 37:** the emuMMC's games are listed in their own section, "In the emuMMC on this card", read only.

## 37. Names and pictures from the card first, the Game names database as a feature, the emuMMC's own games, one key file per console (2026-12-02)

Owner feedback after section 36: "we aren't looking up games online, it's downloading the blawar database": that is a feature of its own, with the latest list kept up to date automatically; "the icon area is terrible, way under developed"; "why don't we know most of the games". This section is what was built; the evidence is in `docs/FORMATS.md` ("Names and pictures from the card first").

### 37.1 The card's own names and pictures, kept per console
`core/titleinfo.rs` already read every game's Control content (name, maker, display version, the 256x256 picture); on SWITCH2 all 18 games and the 7 emuMMC titles get all of it from the card alone. New: what a Control said is kept in `<cache>/controls/<console code>/` (key: game, version, Control content id; the raw `control.nacp`), so the next look needs no decryption (9.9 s to 0.7 s on SWITCH2). A game whose main part needs a newer key says which part and which key, with the Lockpick_RCM advice in the same words as Card health (`sysnand.key_gaps`, `base_state`: `present`, `needs_newer_key`, `not_on_card`, `base_reason`); the name and picture come from its update's Control when the base cannot be read. A game with an update and extras but no main part and no key gap is said as that ("The card holds this game's update and extras but not the game itself"), never as "extra without its game".

### 37.2 The Game names database (`core/namesdb.rs`)
A first-class feature, not a Settings toggle. One sentence everywhere: "A public list of game names and pictures. The app downloads it as one file and nothing about you or your card is sent." The My SD panel shows what it is, how many titles, the day this computer got the list and when it was last checked, ONE primary button ("Get the list" / "Update the list") and two switches; Games has a one-line status with an "Update" button; Settings only points to the panel (the old "Look up game and extra names online" toggle is retired; its `online_names` parameters are accepted and ignored). Rules:
* **Keep it up to date: on by default** (owner's decision). The app asks the engine once when it starts (`names_db_update { auto: true }`): the engine looks only when the switch is on and the last look is more than a day old (an hour after a failed look), never blocks a screen, and says nothing when nothing was due.
* **Cheap and safe.** One conditional request (`ETag`): an unchanged list costs a few hundred bytes and 0.8 s and is never downloaded twice; the whole list (26 MB on the wire) comes only when it changed. A new list is parsed and sanity-checked (the expected JSON, at least 1 000 titles, not less than half of the old one) BEFORE it atomically replaces the old copy; offline or damaged answers keep the old copy and are said plainly.
* **The card wins.** A name or picture the card gave is never replaced; the list names only what the card could not (and extras, which the card never names).
* **Pictures from the list: off by default** ("Also fetch pictures for games the card cannot show": fetching an image tells the image host which game is looked at). Only for a game with no picture from the card, only from `img-eshop.cdn.nintendo.net` (added to the approved hosts; the list's 64-digit hash is the only part used), once, kept as `icons/known/<title id>.jpg`; the monogram stays only as the honest fallback. Refused in three plain parts while the switch is off.
* **Three faces.** MCP tools and `games` commands `names_db_status`, `names_db_update`, `names_db_settings` (a write tool for the app's own settings file, values `on`/`off`), `names_db_pictures`, and the Tauri commands `cmd_names_db_*`; the same JSON (docs/API_SURFACE.md).

### 37.3 The emuMMC's own games (`emummc_games`)
On a SysNAND card whose emuMMC works, the six games and Tinfoil in the emuMMC's own storage (SWITCH2: Portal, Pokémon Violet, Don't Starve Together, Game Party: 15 in 1, Portal 2, Stardew Valley and Tinfoil) are listed in their own labelled section, "In the emuMMC on this card", with one line: the console does not use these games unless it is started from the emuMMC entry. Read only; nothing on a SysNAND card is changed. They are read apart (lazily, after the card's own games; about 5 to 30 s because the emuMMC's registry is read) with no progress events on the games channel.

### 37.4 One key file per console
The console code is now 64 bits (`B855-E5CA-D04A-26CD`; `facts.console_fingerprint`, `keys_status.console_fingerprint`), never the key. The Games header says which key file a card is read with ("Read with the key file on this card (console …)" or "Using the key file in the app's workspace (console …), because this card has none of its own"); with no usable key at all the engine's error is in three parts and points to Lockpick_RCM and the card's `switch/prod.keys`. Settings has a "Key file" card (source, console code, newest key generation; never a key). Another card's keys are still never used for a card.

### 37.5 The icon area
Rows are taller (4 rem) with a 3 rem picture; the details panel has an 8 rem picture with its source ("Picture from the card" / "from the Game names list"), maker, display version, size and where it lives, and says where a name came from when the card could not give it; real pictures sit on a fine ring. The monogram tile remains only for a game with no picture from either source.

### 37.6 Not proven, and decisions
* **Not proven:** the GUI itself was not run against SWITCH2 (the Tauri app was not started); the screens are proven on the mock engine (`?mock=1&card=switch2`), the engine on SWITCH2 through the command line, read only. Picture fetching from the image host was proven with a fake source and not run against the real host (the switch is off by default). The release build's timings were not measured (the 15 s and 36 s figures are debug builds).
* **Decision:** the first list is fetched automatically when the app first starts (the switch is on by default), about 26 MB: say so in the first-run walkthrough, or ask first?
* **Decision:** `US.en.json` only (English names). A different region or language is the same schema; add a choice only if a person needs it.
* **Decision:** the emuMMC section is read each time the Games screen opens on a SysNAND card (5 to 30 s, no cache); keep it, or cache its result per card until a change is applied?

## 38. Backups: one screen, a repository tied to the card and the console, and the guards of a restore (2026-12-02)

Owner words: the backup and put back "would be the same tab"; make sure these "are not going to risk damaging an sd, lose the data"; "undo doesn't make a lot of sense, and I don't love the idea of an 'undo'"; "make a backup, have a repository for the backup, make sure it tracks the sd, maybe the console ID or whatever from the prod.keys unless that's all zeros"; the user "should be made aware if they are restoring an emuMMC to an sd that doesn't have that partition or doesn't have that same console ID"; making a partition is "a whole other task". The owner has three consoles, so a backup is tied to a console.

### 38.1 What was built
* **One screen, "Backups"** (sidebar, Card care; the entries "Backups and undo" and "Put my emuMMC back" are gone). Top: one sentence ("Your emuMMC on SWITCHTEST has no backup yet", "Last backup: Dec 1, 2026, not checked yet", "..., verified") and one primary button, "Back up my emuMMC". Then the repository: every backup as a row (date, the card and console it came from, how the emuMMC is kept, size, firmware, whether it was read back) with Verify and Restore…, an "Add a record" for a backup made without one, the folder and "Open folder". Last, "Saved copies": the old undo list in plain words ("Before the update to your card's files, Dec 1") with a quiet "Put it back". No headline about Undo anywhere.
* **Engine, three faces:** `emummc_backup_plan` (read-only), `emummc_backup` (`confirm` = the plan hash), `emummc_backup_verify`, `emummc_backup_record`, and `emummc_backups` extended (`docs/API_SURFACE.md`); `emummc_restore` gained the guard.
* **The backup** only reads the card (any Switch card, the main card included, because nothing is written to it) and writes only on this computer: copied to `<name>.img.part` and hashed in the same pass, renamed, `.sha256` and the record written, then the finished image is read back from the repository's disk and compared with the hash before the record says `verified_at`. A stop or a failed read-back deletes what was made. It refuses to start unless 15 GiB stays free afterwards (or the free space cannot be read) and refuses a folder on a memory card. The format is in `docs/FORMATS.md`.
* **The guard of a restore** (shown in the review and enforced by the engine; the table is in `docs/API_SURFACE.md`): `match` is as before; `different_card`, `different_console` and `unknown` need the card's name typed AND one more tick ("I know this replaces the emuMMC on this card") and the review names both consoles and both cards in one sentence; `missing`, `size_differs` and `type_differs` refuse in three parts before anything is compared. The identity is decided again when the write runs.
* **The "Back up first" notice** in the review of the emuMMC firmware update and of a restore: "No backup of this emuMMC yet" with a button to the Backups screen (it never blocks), or "Backed up on <date>". "This emuMMC" means the same card (disk signature, volume serial, size, partition) and the same console code, the same kind and size, not damaged.

### 38.2 Safety reasoning (red team)
* **A backup that cannot be trusted is worse than none.** The copy is hashed as it is written, read back from disk (with the cache dropped), and deleted when it does not match; a later Verify that finds a difference marks the record (`check_failed_at`), the list shows it as damaged, it never counts as "a backup of this emuMMC", and Restore is not offered on it.
* **The identity is evidence, not proof.** The disk signature and volume serial are written by the formatter, not by the vendor, so cloning a card with a disk tool makes a "same card" (a clone is the same data, so that is acceptable); a card re-partitioned with the same signature changes the partition fields and becomes `different_card`; a card whose signature cannot be read is never claimed to be the same card. The console code comes from device-unique key material: a card read with another console's keys is another console (or, with no keys, `unknown`), which is why the strong confirmation exists. A restore never trusts the record alone: the card writer's identity and old-bytes checks still run, the plan is made again at write time, and the old bytes of every changed place are saved first.
* **What the owner asked and was not done on purpose:** no partition is created, moved or resized (a separate job that can erase data: the refusal says so and points to Hekate); no automatic full backup is taken before a restore or an update (31 GB per copy; the notice asks, the owner decides; the record's `reason` already has `before firmware update` and `before restore`, so a screen can pass it later); an old undo file is not deleted.
* **Disk:** the 15 GiB reserve exists because the laptop has about 50 GB free and an image is about 29 GiB: a backup that would fill the disk is the one failure that harms the computer. The reserve is checked before the copy, not during it.

### 38.3 Not proven, and decisions
* **Proven on SWITCHTEST (2026-12-02, the card only read):** a real backup of its 29.2 GiB emuMMC (copy 1269 s, read-back 504 s, about 24 MB/s over the card reader), a second full read (`emummc-backup-verify`, `match`), and a full compare of the card with the image (934 s: `nothing_to_do`, guard `match`). The disk signature, volume serial (`8A7B-667C`, equal to what `lsblk` shows) and console code were read from the real card with no helper (the card reader is readable by the user). The screen has been run only against the mock engine (1280 px light and dark, `scratch/ui-review/backups/`).
* **Not proven:** a restore from a record-bearing backup that writes the card, a file-based card backed up for real, the Windows and macOS identity reads (the first sectors through the platform reader), and the Backups screen on the real engine.
* **Decision:** should the reserve be 15 GB decimal (as said) or 15 GiB (as built, 16.1 GB, stricter)?
* **Decision:** a backup can be made of the main card (it is only read); the screen offers it. Keep, or hide it while testing?
* **Decision:** offer an automatic backup first (a checkbox in the review of the firmware update), or keep the calm notice only?

## 39. The hand-made look pass, Firmware, and the copy diet (2026-12-02)

Owner review of the real card SWITCH2: "How can we make this look less AI made while still being very beautiful? The blues are a pretty common thing, so shift to a better colour palette. I'm fine with blue highlights." And "System software is a weird title; Firmware is better", plus "too much explanatory wording" (the Boot menu timing block, the Firmware page).

### 39.1 Decisions
1. **Name.** The screen and every sentence that named it say **Firmware**. Kept unchanged: command names, ids, JSON fields (`system_software` and the like), the Rust module names and the view's file name `SystemSoftwareView.tsx` (a rename would only churn imports). One intentional leftover: the text of an undo file's description ("system software 23.5.0 into the emuMMC of card:LABEL") is a stored format that `delta_purpose` parses, so the writers and the parser keep the old words; the Backups screen shows the new word from its own strings.
2. **Palette.** Warm stone and graphite neutrals, one blue, calm status colours (UX.md 8.2 has the hex values). The deliberate rule: blue only where it carries meaning (primary action, selected, link, focus, "update ready"). Light and dark are separate designs; every pair is proven by `contrast.test.ts`. Cards are told from the page by a hairline, not a shadow.
3. **Type.** System UI stack, no web font download (a bundled, licence-clean font was considered and left out: it would add weight for a small gain). Scale 26 / 20 / 17 / 16 / 15 / 13 px, weights 400 / 500 / 600, tabular digits everywhere.
4. **Patterns removed** (UX.md 8.13 lists them): icon tiles, monogram art, gradient washes, the loader aurora, shadows, boxed rows, pill marks, the pill stepper, a third radius size.
5. **Firmware page.** Headline, one status line, the button; three facts; one "What this does" fold. The long route and checks text moved into the fold; the page no longer repeats what the plan review says.
6. **Boot menu.** The timing block is one inline row of two small selects; the Before / Doing it / After track and the lead sentences are gone; the three ways to add are ruled rows.
7. **Copy.** Soft words removed ("gently", "a little while", "nice and tidy", "looks great"), repeated hints cut, no "Advanced" anywhere a person can read it (the clone refusal for the main card now says "a separate step").

### 39.2 Red team
- *A restrained look can hide state.* Status marks lost their fill, so the mark and the words carry the meaning (icon plus text, never colour alone); the contrast test covers the status colours on every surface.
- *Selects that act on change.* The two Boot menu selects open the plan at once; they show the saved value until a plan is applied, so a cancelled plan leaves the row telling the truth.
- *Rename risk.* A blind replace could break parsers and persisted formats; the one place that reads old text back (`delta_purpose`) was left alone, and the full CI run covers the help-text and policy tests.
- *Removed monograms.* A row with no picture is now a plain glyph, so two unnamed apps look alike; the name is always written beside the art.

### 39.3 Not proven
Nothing here touches a card. Looked at on screenshots from the mock preview in light and dark at 1280 and 390 px; not looked at in the native Tauri window, not with a screen reader, not at 200 percent text.

## 40. Owner review, step 7: instant boot-menu moves, Make room, Clone card, Settings, and the Storage panel (2026-12-02)

Owner review of the redesigned screens on the real card SWITCH2. Five asks, one engine addition.

### 40.1 What changed
1. **Boot menu.** The up and down arrows move the entry at once: the engine's usual plan, then its usual apply (saved copy of the old file, identity and old-bytes checks, undo file), with no review panel; one line under the summary says "Moved CFW - SysNAND up" with a quiet "Put it back" (the engine's undo). A move whose plan has a warning, a refusal or nothing to do still opens the review; Change, Add and Remove always review. The "Note shown above it:" label is gone (the note is shown as plain muted text).
2. **Make room.** One list of what can be removed: the big games not played lately and the empty folders, ticked in the same list. A fixed summary (a sticky rail on a wide window, a bar at the foot of a phone) holds the total and the one button, with the same parts whatever is ticked, so nothing jumps. A tidy of the folders and a removal of games are two reviewed plans, one after the other. A card whose games live in the console's own storage (`facts.games`) shows the space and the biggest games read only, with one plain line and no button.
3. **Clone card** is five steps: copy from, copy to, what to copy, review (before), result (after). The engine only plans a clone, so the result says that nothing was written; the main card is shown as never written to and the card being copied is never offered as the target.
4. **Settings** is a two-column layout (section list left, groups right) with every setting on one row with its control. Groups: Appearance, Cards and keys, Game names and pictures (the database's state and its two switches), Updates and downloads, Folders and storage, About.
5. **Storage** is the one new engine piece (`core/appstorage.rs`, tools `storage_status`, `storage_plan`, `storage_free`, `storage_settings`, docs/API_SURFACE.md). The app had no retention and grew the disk (the Backups lab alone wrote 31 GB of test image).

### 40.2 Decisions
* **Plan, then free.** `storage_free` plans again and needs the hash of the plan the person saw; a folder that changed in between is refused. No typing: the explicit confirm is the button that names the size.
* **Defaults.** Automatic run on; downloads older than 30 days; the newest 5 saved copies per card kept; the newest of every card is kept whatever the setting (the least is 1). The automatic run touches only downloads and staged plans nothing needs.
* **Backups are shown, never removed.** The 21.2.0 emuMMC image and the repository are listed with sizes and an Open folder. The app does not delete them, by any setting.
* **A move at once is not a new command.** The screen composes the existing `boot_menu_plan` and `boot_menu_apply`, so the CLI and MCP already have the same behaviour (plan, then apply with the hash).

### 40.3 Red team
* *Deleting something a pending operation needs.* Staged plans and undo files are matched against the saved plans, the run records and the finish journal before anything is listed for removal; anything unreadable is kept; anything changed in the last hour is kept.
* *Deleting outside the app's folders.* Only direct children of the item's own folder are ever candidates, a link or a folder holding a link is refused, and `apply` checks every path again.
* *A stale confirmation.* The hash covers every path, its size and its time, so a changed folder changes the hash.
* *Undo files per card.* A file whose card cannot be read from its header is kept; an image-file delta is its own group.
* *Quiet moves.* A move is reversible by the engine's undo and says so on screen; a plan with any warning goes to the review.

### 40.4 Not proven
The storage engine was proven with temporary folders only (Rust tests), not against the real caches. The screens were looked at in the mock preview (light and dark, 1280 and 390 px wide); not in the native window and not with a screen reader. The once-a-day run was not run for real.


## 41. Layout moves, the honest review, and EdiZon-SE (2026-12-03)

Owner report on the real 128 GB card SWITCH2 (read-only): "Make this card current" left five homebrew apps behind. Four (Checkpoint, Moonlight-Switch, switch_theme_injector, themezer-nx) were left out as `files_elsewhere`, one (EdiZon-SE) as `no_source`, and the review said "Nothing to change: everything checks out." above a ticked "What to include" list that held the same five apps, each with "Leave this one alone". The owner's wish: the tool must UPDATE them.

### 41.1 The cause
The card has the OLD flat layout (`switch/Checkpoint.nro`, `switch/Moonlight-Switch.nro`, `switch/themezer-nx.nro`, `switch/NXThemesInstaller.nro`); the newest packages keep each app in a folder of its own (`switch/Checkpoint/Checkpoint.nro`, `switch/Moonlight-Switch/Moonlight-Switch.nro`, `switch/ThemezerNX/themezer-nx.nro`, `switch/Switch_themes_Installer/NXThemesInstaller.nro`). None of a package's files was on the card (`overlap == 0`), so the plan refused rather than add a second copy. The refusal was right about the danger and wrong about the cure.

### 41.2 The move
When an installed app's package puts its files elsewhere, the plan offers a **move** instead of refusing, but only when the old file is provably the same app. All of these are required (`carecontent::plan_move`):
1. The file is the one the card scan found the app by (`installed.path`), an `.nro` or `.ovl` below `switch/`, outside the places a clean-up never removes from, and a plain file.
2. The package has exactly one program file of the same kind below `switch/` with the same file name, any case (`Checkpoint.nro` for `Checkpoint.nro`).
3. No other app's install record lists the file.
4. Identity, from the files themselves, never from a name alone: the install record names the file with the checksum the card has now (`proof: record`), or the name (NACP title) inside the old file equals the one inside the package's own program, and, when both say an author, the authors share a name (`proof: nacp`). Checkpoint's old file says "Checkpoint, by Bernardo Giordano, FlagBrew", the new one "Checkpoint, by FlagBrew": one app. The names inside a package's program files are read while the package is staged and remembered with its file list (`care-packages.json`, `identities`); an older remembered list is read again from the kept download.

If any of this cannot be shown, the old refusal stays (`files_elsewhere`, three parts: the newest version keeps its files somewhere else and the old file could not be proved to be the same app; nothing was changed and the copy still works; leave it or remove it by hand and install the newest version).

What a move does, and never does:
* The package's files are put at their new places like a fresh install (the card has none of them). The build lists the old program file as one `Remove` AFTER every `Put` of the app (the writer reads each put back by its hash first); the removal saves the old bytes like any other, and `care_undo` returns the old file byte for byte and removes the new ones.
* Only that one file is removed. Never a folder, a setting, a save, or any file the package does not replace: Checkpoint's saves, Moonlight's config and the themes live in their own folders and stay. A file with the same name that is not provably the app is never touched (test).
* The plan hash covers the move (the old file's checksum); the build refuses a card whose old file is no longer byte for byte what the plan saw (`card_changed`), before anything is written.
* The card's record lists the app at its new place and not the old file, so the app is detected at the new path and is current afterwards, with no stale "present" at the old one (test: the second plan says "files identical").
* Plan JSON: `moves: [{ item, name, from, to, folder, proof, why, text }]` on the plan and on the step, `sentence.moves`; the sentence reads "updates 5 things (4 moved into their own folders)"; the step reads "Moves to switch/Checkpoint/ and removes the old file switch/Checkpoint.nro" with the proof under "The N files that change". `text` is "Checkpoint 3.10.1 -> 5.3.0: moves to switch/Checkpoint/ and removes switch/Checkpoint.nro".
* Multi-file apps: the install record's files that the new version lacks are removed by the existing clean-up (record-proven, byte for byte); a move adds only the one detected program file. Old files the record does not name are never guessed at; they stay.

### 41.3 EdiZon-SE: a source, and a wrong "installed"
`EdiZon-SE` had no source in the reviewed starter list (`configs/sources.defaults.json`), so the plan said `no_source`. It is now a starter: `tomvita/EdiZon-SE` GitHub releases, asset `edizon.zip`, never `EdiZon_alt.zip` ("the check for dmnt title id removed ... you will know if you need this one") or the `*.recompiled*` zips. Checked online on 2026-12-03: the latest stable release is `3.8.37a` (2025-12-10), assets `edizon.zip` (10 880 820 bytes, GitHub's sha256 digest `6558c515...cbced`) and `EdiZon_alt.zip`; the release says it "has the recompiled 3.8.37 (recompilation required for Atmosphere 1.10.0+ compatibility)" and a newer bundled Breeze. The Homebrew App Store carries `Edizon` 3.8.37 (2023, a 5.4 MB MD5-proven zip with an older Breeze, the EdiZon NRO, `profile.zip` and sysmodule files) and, as every app both carry, the store is used first (`prefer`: the card's record origin, else where the newest version was read).

The investigation found a second fault. The card scan "found" EdiZon-SE installed at 3.4.0 at `switch/breeze/reeze/hbmenu.nro`, because the store lists that bundled file as the package's `binary`; the file's own name inside is `nx-hbmenu` by switchbrew (the Homebrew Menu, 3.4.0). The card has no `switch/edizon/EdiZon.nro` at all (only `switch/edizon/profile.zip` and the separate EdiZon overlay). With a source, the plan would have called the Homebrew Menu EdiZon 3.4.0, "proved" it older and replaced the owner's newer `Breeze.nro` with the store's older one. **Rule (`careapps::names_fit`):** a file the catalogue lists as an app's binary counts as that app only if its own name or its file name fits one of the app's names (or it has no readable name); a file that names itself as another program does not, whatever the catalogue says. A second wrong claim sat behind it: the separate EdiZon overlay `switch/.overlays/ovlEdiZon.ovl` (its name inside is `EdiZon`, version 1.0.10) matched the app by name, so the plan read EdiZon-SE as installed at 1.0.10 and would again have replaced Breeze. A name match now also needs the same kind of file as the catalogue's binary (an app is not an overlay). So EdiZon-SE now reads as "not on the card" (true), is offered as an install rather than an update, and the Homebrew Menu copy is just a file found by hand. Installing it later follows the normal fresh-install rules: a differing file such as the owner's Breeze is kept (not replaced) because nothing proves it older.

A starter added to the shipped list never reached an existing install, because a data folder's seeded `sources.defaults.json` wins over the compiled one. `core/userdata.rs` now recognises an untouched older copy by the canonical hash of its JSON (`SUPERSEDED_DEFAULTS`) and reads or replaces it with the new list; a copy the person changed in any way is never touched.

### 41.4 The honest review
* A thing that is behind but could not be planned is not a tick. `choices[]` gains `applicable` and `skipped` (the three-part note); the screen lists such a thing once, under "Not updated", with its three parts and (because it still counts as behind) the quiet "Leave this one alone". A thing the files prove current is no choice at all. The plain "Left out" list holds only the findings that are not already shown above.
* The headline agrees with the lists: with updates it says what they are (and how many move); with nothing to do and something skipped it says "Nothing to update. N things could not be updated; the reasons are below."; "Nothing to change: everything checks out." only when nothing was skipped. The engine's `sentence.text` follows the same rule.
* "Leave this one alone" (the card's record, with Undo) is unchanged.

### 41.5 Red team
* *Deleting the wrong file.* Two files can share a name (an unrelated tool called `Checkpoint.nro`); the name inside must match the package's program, an author must overlap, the record may not list the file for another app, and the build compares the file's checksum with the plan's. A same-named other program is left, and the plan says it could not prove it. An overlay and an app never match each other (the kind must be the same).
* *Data.* Nothing but one program file is removed; folders never; the old file is saved first and restored by Undo.
* *A package list from before this change.* It has no names inside program files, so a move cannot be proven from it; the plan reads the kept download again once, and refuses if it cannot.
* *The second plan.* The same app at its new place is "files identical" and plans nothing; a half-applied run is the usual unfinished run (journal, resume or roll back).
* *The detection fix* can turn an app that was shown as installed (through a catalogue binary whose own name is unrelated) into "not installed". That is the point, but it is a visible change; it only makes the engine claim less.

### 41.6 Not proven
Everything on a real card: the plan on SWITCH2 was only read (never built or applied); the move was proven on temporary cards with the real writer and undo in Rust tests, not on FAT hardware or the console. The layout of `edizon.zip` of release 3.8.37a was not downloaded or inspected (only its asset name, size and digest were read from GitHub's API), and whether the store's 3.8.37 or the GitHub 3.8.37a should be installed on an AMS 1.10+ card is the owner's call: the store is preferred today. No `lab-run` scenario was added: the fake world has one app in one layout.

## 42. The main card is no longer write-locked (2026-12-03)

**Decision (owner, 2026-12-03):** "the SWITCH SD needs to not be write protected". The testing lock of section 21 item 1 is lifted.

**What changed.** The one constant in `core/guard.rs` (`MAIN_CARD_WRITES_LOCKED_WHILE_TESTING`) is `false`. Every write path already asked that module, so the card labelled `SWITCH SD` is now planned, built, applied, finished, verified and undone like any other card: the same plan hash confirmation, identity check (label, size, model), old-bytes check, saved copies and undo file. Nothing else was relaxed.
* `care_cards` says `write_lock.main_card_write_allowed: true`; the main card is `writable` when it is a mounted Switch card; the card listing on every face (GUI, CLI `cards`, MCP `cards`) carries `app_may_write`, and the GUI follows it (an engine that does not say it is treated as locked).
* **Still refused on purpose:** the main card as the *destination of a clone* (a clone erases its destination, and this is the card people clone from; unchanged and no longer tied to the lock), and the lab tools (`lab-capture`, `lab-run`, the fixtures, `lab-fake-card`), which work on test cards only and refuse the main card's folders through `guard::refuse_folder_on_main_card_for_labs`, which does not follow the lock.
* The refusal wording in the engine stays for the locked state; the tests of every refusal run with the lock forced on (`guard::lock_on_for_test`), so the lock is still proven to work if it is ever put back.
* **Put it back:** set the constant to `true`; `the_testing_lock_is_lifted_and_putting_it_back_is_a_deliberate_edit` fails until that test is changed on purpose.

**What an agent does now.** Nothing writes `SWITCH SD` on its own: labs and tests stay on `SWITCHTEST`; the owner applies changes to `SWITCH SD` from the app. The "Save the update to a folder" interim of section 4.3 remains available but is no longer the main card's only route.

**Not verified.** No write has been made to `SWITCH SD`. The GUI preview's mock engine still shows a look-only main card as a scenario (the look-only screens exist for any card the app may not write).

## 43. Your own files: themes, scripts and boot pictures in a folder you keep (2026-12-03)

**Why.** The owner keeps a folder of personal extras (`build_portable/Custom_stuff`: 48 `.nxtheme` files, a boot logo and background, two TegraExplorer scripts and one app marker file) and copied them onto each card by hand after every update. The folder is now a planned, undoable step on every face (GUI tile on My SD, `games own-files-*`, MCP `own_files_*`, the same JSON), like every other change to a card.

**Design as built.** One engine (`core/ownfiles.rs`, behind `core::api` in `core/api/ownfiles.rs`).
* **What a file is comes from its content, never its name:** a theme is Yaz0 or SARC, a boot picture starts `BM`, an app has `NRO0` at offset 16, a TegraExplorer script is text starting `#REQUIRE` or `.te`. A file whose content disagrees with where its name would put it is left out, not guessed.
* **Where it goes:** `Themes/` is the card's `themes/` (FAT is case-insensitive, so the card's own spelling is reused), scripts go to `scripts/`, boot pictures to `bootloader/` and `bootloader/res/`, payloads to `bootloader/payloads/`, an app's own marker file next to the app. Everything else is left out in three parts (what happened, what is still safe, what to do): symlinks, the boot menu's own file (the Boot menu screen owns it), keys, and anything outside those places.
* **Safe by default:** only what is missing is put on the card. A file the card has with other bytes is shown as "differs" and kept; a tick ("Also replace the N files on the card that differ from mine") puts it too, and the old bytes are saved first. Nothing is ever deleted from the card.
* **Plan, apply, undo:** `own_files_plan` is read-only and returns a hash (`own-…`); `own_files_apply` plans again, refuses when the folder or the card is not as it was, copies each file from the folder, hashes it again (a file changed in the folder after the plan is refused), writes through the care writer (journal, identity and old-bytes checks, temporary name then rename, undo record), reads every file back and reports. `own_files_undo` (or the generic Undo of the care runs bar) puts the card back byte for byte. `own_files_undo` refuses a run that was not an own files change.
* **The other direction:** `own_files_save_plan` and `own_files_save` copy what is on the card (themes, scripts, boot pictures) into the folder and never replace a file already there; they never change the card. The folder is read-only to everything else, in particular to the engine's other steps.
* **The folder** is Settings' `custom_stuff_root` unless a request names another. A missing folder is a calm sentence ("There is no folder of your own files yet…"), not an error.
* **Main card:** written only by the owner's own action in the app, with the same plan, identity check, old-bytes check, saved copies and undo file as every card (section 42). Agents and tests use temporary folders and `card:SWITCHTEST`.

**Not built (on purpose).** No deletion from the card, no sync of removals, no scheduled sync, and no payload or app is started or run; an `.nro` is copied only as a file already in the folder.

## 44. Taking an app off a card (2026-12-21)

**Why.** The Homebrew screen needs bulk "Remove" for apps on a card. It is one more kind of step of the care plan (`care_plan` with `remove: [ids]`), so the safety is the existing one: plan (read-only), build, apply with saved copies, identity and old-bytes checks, an undo file, verify.

**What goes.** Only files PROVEN to be the app's, in this order of evidence: the card's install record (the checksum the card must still have), the Homebrew App Store's `manifest.install` for the app (and its own record folder under `switch/.get/packages/<name>/`, or the store would still list the app), byte for byte a file of one of the app's remembered packages, the app's own program file the scan found it by (`.nro`, `.ovl`, a boot payload `.bin`), a background module's own `exefs.nsp`, `flags/boot2.flag` and `toolbox.json` under `atmosphere/contents/<its own title id>/`, and the companion files the app is known to ship. A file another app that stays also claims (its record, its store list, its remembered packages) is shared and stays. An app with no provable file is refused (`remove_unprovable`: "I cannot tell which files belong to X, so nothing was removed."); nothing is guessed from a file name.

**What stays, and why.** Settings (`G` files of a manifest, configuration and data files, `config/<app>/`), saves and any folder of the app that still holds something, because they are the person's and a reinstall picks them up again; a file the person changed since the install (its bytes differ from the record or the package); every other app; Atmosphere, Hekate, the system software, Home Menu themes, boot-menu entries, games, the start-up files and console data (`remove_not_allowed`, with what to use instead). The step lists what stays in `kept` and says it in `note`. Empty folders are not removed (the writer has no folder step); they are harmless.

**What would stop working.** Removing the Overlay Loader (`nx_ovlloader`) or the overlay menu (`switch/.overlays/ovlmenu.ovl`: Tesla Menu or Ultrahand) while other overlays stay is not refused (the person may mean it) but is a `remove_breaks_dependants` warning in plain words and the step's `why`.

**Apply and verify.** The build turns each file into the same `Op::Remove` an update's stale old files use (the plan's checksum is checked again) and drops the app from `switch/switch-sd-mgr/installed.json`; the writer saves each file first and undo restores them byte for byte. Verify says `removed` or `still_there` per app and checks the kept settings are still there unchanged.

**Not verified.** Nothing here was compiled or run in this session (no Rust build on the laptop); the plan, build, apply and undo tests are in `core/carecurrent.rs` and `core/careremove.rs`. No removal was made on any real card; a lab on `SWITCHTEST` is open.

