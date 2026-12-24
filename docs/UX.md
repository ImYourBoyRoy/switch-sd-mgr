# UX: how the app talks and behaves

> Kid friendly, mother approved. This document turns `docs/PRODUCT_DESIGN.md` section 2 into screens, flows
> and exact words. Strings live in `src/locales/en.json`; screens live in `src/views/games/`; reusable parts
> in `src/components/kit/`. The current visual direction is in [`BRAND_GUIDE.md`](../BRAND_GUIDE.md), and evidence
> and limits are in [`UX_AUDIT.md`](UX_AUDIT.md). If a screen needs a word that is not in the glossary below, add it there first.

## 1. Information architecture

```
Sidebar (top to bottom)                      What the person wants
  Card selector (one compact dropdown)       "Which card am I looking at?"  (space left, health in words, Look only)
  My SD                 (default)            "Is my card up to date? Make it current." (docs/DESIGN_SD_CARE.md 24 and 25)
  Homebrew                                   "Keep my homebrew up to date." What is on the card by its own files, what has an update, what I can add, where updates come from, and bulk install, update, reinstall and remove through Select
  Boot menu                                  "How does my console start from this card?" The ways it can start in plain words (emuMMC, SysNAND, original firmware, programs), which one starts by itself; add, rename, reorder, remove, with the plan, apply and undo (docs/DESIGN_SD_CARE.md 32)
  Firmware                            "Keep the console's firmware current." Version on the card, newest allowed, one button, the proof, the undo and the steps to finish
  Games                  (count)               one workspace. A segmented control in the page bar switches the two views: On your card ("What games are on my card?"), In your folders ("What do my game folders hold?", reads, never writes).
                                              Two toolbar buttons in the same bar are the two tasks: Add games ("Put games on my card"), Update my games ("Make everything current"; the count is what the games plan found for the chosen card)
  Card care              (group)
    Make room                                 "I am running out of space"
    Card health                               "Is my card OK?"
    Backups                                   "Keep a copy of my emuMMC", "Put a copy back" and Saved copies
    Clone to a new SD (preview)               "Copy my card to a new one" (a preview: it plans and never writes)
  Waiting list         (only when jobs wait) "Run the jobs I lined up" (no screen adds jobs, so the entry is hidden while the list is empty)
  ---  (pinned to the bottom)
  Settings                                   appearance (light / dark / match my computer), the app's own updates, the names of extras, the data folder
  Help                                       what each page is for, short answers, and Activity (what the app did in this session)
```

**Current UI (2026-12-23):** Games is one entry: two views (a segmented control) and two tasks (toolbar buttons), all in the page bar (see "App frame (2026-12-23)"). The older paragraph that follows describes the direction before it was built. The owner wants one compact
Games workspace with **On your card** and **In your folders** views, grouping a title's base, update and extra content and showing
missing updates/DLC beside it. Keep one vertical scroll owner and avoid a long dashboard. The views are built; the grouping of a title's parts in one row is the existing drawer.
The owner also selected FTP as the Switch 1 remote direction; the SSH/SFTP screen was retired from the app and stays retired until that replacement is built. FTP guidance should fit in one short instruction, address and **Connect**.

- The card selector shows the chosen card's role and name, a thin space bar, "41.2 GB free of 62.5 GB", its health in words ("Healthy") and,
  for cards we never change, "Look only". A card the app may not write is look-only. Every connected card is one option in the dropdown.
- Only one card is selected at a time; the choice is remembered. Screens reload when the card changes.
- Anything that would change a card is disabled, not hidden, on a look-only card, with a plain reason (a screen with one change button keeps it disabled and says why once, in a banner; My SD's rows carry no change buttons at all, so nothing pretends to work).
- On a narrow window (800 px and below) the sidebar becomes a top bar with a **Menu** button; the card selector and the navigation open under it.

## 2. Principles in practice

| Rule (design doc) | How a screen obeys it |
| --- | --- |
| Plain words | No ids, hex, file names or jargon on a main path. Technical text sits under **Details**. |
| One obvious next step | One `btn-primary` per screen section; destructive actions use `btn-danger` and are never the default focus. |
| Say before, show after | Every change shows a **PlanReview** (one sentence + what changes + the space check) and ends with an **UndoBar** (installs, updates, tidy-ups), **Move back** (moves) or, for a removal, the plain list of what was removed and where the copies are. |
| Safe by default | Dry run first, tickets/saves kept; removing is final, so it offers a copy first and a confirmation that names every game. |
| Errors that help | **ErrorPanel**: What happened / What is still safe / What to do (section 5). |
| Calm progress | **JobProgress** (the job panel): a ring with the real percentage, the steps, "Keep the card plugged in.", a **Stop** that says it is safe. |
| Accessible | Keyboard complete, ARIA roles, focus trap in dialogs, `prefers-reduced-motion`, text scales, never colour alone. |
| Never a password | The helper step is described as "Your computer will ask for permission once" and handled by the OS. |

## 3. Flows (the exact steps and words)

### 3.1 First run: connect your card
1. No card is connected: **"Welcome! Let's find your card."** Body: "Plug in the memory card you want to manage. We will
   only look until you ask for a change."
2. Three numbered steps: "Plug in your memory card." / "Pick it at the top." / "See your games and add new ones."
3. Reassurance: "Every change is shown first, and you can undo it."
4. One primary button: **Look again**. When a card appears the screen becomes My Games by itself.

### 3.1a First-run setup (live)
One window, **"Let's set things up"**, that changes things as the person goes (docs/API_SURFACE.md, "First-run setup"). It is a checklist, not a sequence of screens:
four lines (card, keys, folders, sources), each with a check and one sentence on where it stands ("SWITCHTEST · 19.9 GB free of 31.2 GB", "Found on your card · 20 master keys found.",
"All ready", "49 sources"). A line that is done stays shut with **Change**; the first line that still needs the person opens by itself, the others offer **Set up**; **Hide** shuts one.
Nothing needs a second window to read a summary on. The header is the title, one calm sentence ("A minute or less. Nothing on your card is changed here."; "Everything is ready..." when
all four are checked) and a plain close mark. The footer has the quiet **Skip for now** (**Done** once a card is set) on the left and ONE filled button on the right that is always the
next thing: **Use SWITCHTEST** while a card is picked but not yet in use, **Pick a card** (off) when there are several and none is picked, then **Look at my card**.
Every choice is applied the moment it is made and said after ("Now using SWITCHTEST.").
1. **Your card** - Each plugged-in card is a radio row (label, "Main card" or "Test card: safe for changes", free space, "Has your keys", "In use" when it is). The card in use, or
   the only card, is already picked. A card plugged in while the line is open appears by itself. **Use a folder on this computer instead...** is the quiet alternative under the
   list; with no card at all it is the one button. The main card can be chosen like any card.
2. **Your keys** - what they unlock (names and pictures, checking, moving and removing games), and what was found as counts only: "We found your keys on your card. 20 master keys found.
   Ready for games. We read them right where they are. Nothing is copied." **Make a private keys folder** makes an empty owner-only folder. When none are found it says so, says to run
   Lockpick_RCM on the console (it saves prod.keys in the switch folder on the card) and offers **Check again**; keys are not needed to go on. No key is ever shown and no link is fetched.
3. **Your folders** - app, data, your own files and backups folders with a "Ready / Made when first used / Cannot be written" badge; **Choose...** on the two that can change.
4. **Your sources** - the same three choices as the "Choose how to begin" dialog: the starter sources (says how many before; "Added 48 sources." after), an imported file, an empty list.
   A failure appears right there in three parts, never only in the Logs screen.

### 3.1c Make this card current (My SD)

**The page.** My SD opens with the answer, then one status row per area. At the top: the card's name, kind (memory card, with its glossary tooltip) and space, the freshness line, **All cards**, and for a look-only card a **Look only** banner that says once why nothing here can change the card. Then the hero: one sentence ("3 updates are ready.", "The saved check found no updates.", "This card is empty.") and, when a card that may be changed is behind, the page's one filled button, **Make this card current**. The line under the sentence names only what is not obvious (the starter files being added, Home Menu themes switched off first); otherwise it says "You will see every change before anything is written." After an update the card's **Undo** is a full bar for the first hour; later it is one quiet line ("Last update 20 hours ago. You can still undo it. Undo") so an old update does not hold the top of the page. Under it a list of five rows, each with the area's name, a verdict with its mark at the same place on every row ("Update ready", "Up to date", "Needs a look", "Not on this card"), one plain line and the row's own buttons: **Start-up files** ("Atmosphere 1.12.1 to 1.12.2, Hekate 6.5.5"), **Firmware** (the sentence about who limits what and who updates it; **Look closer** when the console software was not read), **Apps** ("2 ready to update, 6 up to date, 4 recommended"), **Games** (the library line; **Compare with this card** and **See the games**) and **Card checks** ("2 things to look at" with the engine's own findings behind it, **Open card health**). Start-up files and Apps fold their rows behind a show/hide button (closed by default, so the page opens with the answer and not with a list of 15 apps); the rows, their **Update** and **Install** buttons, search and filter live inside. An empty card shows one folded, read-only **Starter set** row (what a starter card usually holds): nothing on this page can set up an empty card, so it offers no button for it, and **Look again** is its one primary. While the first look runs, five skeleton rows with the same grid hold the place. A card's second visit settles row by row; an area that was open stays open.

**Layout (2026-12-23): the whole answer in one window.** At 1280 by 800 the verdict panel, the tiles, **Your own files** and the **Card checks** strip are all visible with no scrolling (the content area scrolls only on a smaller window). The tiles are real tiles: a surface with an edge, a status mark (the icon in the colour of what it says and the status word) beside the name, one plain line and one outlined button; they have hover, pressed and keyboard-focus states, and the whole tile is one target that opens its page (the tile's name is the button that is stretched over it; the tile's own buttons stay their own targets). Three tiles to a row from 1152 px wide (Your own files take the two places left in the second row), two to a row below that, one on a phone. **Your own files** has no page to lead to, so it is not pressed as a whole. The freshness lines ("Checked online ...", "The card was read ...") are in the status bar; the Game names list is in Settings. The findings in the checks strip sit side by side.

The flow of every change from My SD: **Make this card current** (the page's one filled button when the card is behind), a row's **Update** or **Install**, and **Update all apps** inside the Apps row (and **Update the start-up files** inside that row when both are behind). It is for a card this app may change. On the main card (look only while the app is being tested) the banner says why once ("This is your main card. This app only looks at it for now and never changes it."), the hero keeps one disabled **Make this card current** that points at the banner, and the rows and areas have no **Update** or **Install** buttons at all (nothing here pretends to work). The firmware row has no button: it says who does that part ("Update it on the console, with Daybreak."). An empty card (nothing on it) has no change button: the page says it is empty and what to do first, and **Look again** is its one primary. The page has one filled button: the hero's **Make this card current** when a card that may be changed is behind, otherwise **Look again**.

1. **Say before** (the plan panel). Clicking asks the engine for the plan (the click is the person's say-so for the online lookup) and shows: one sentence ("This updates 3 things (39.4 MB)."), the Home Menu themes
   switched off first, named **in advance** ("It switches off 2 Home Menu themes first, because Atmosphere changes. They are kept on the card, not deleted."), the steps in the real order (themes, Atmosphere, Hekate,
   firmware as a line, apps) each with `from to`, where it comes from ("from github.com") and its size, the space check (the shared space bar; the room needed is a guess until the files are prepared and says so),
   what was left out and why (the engine's own three parts), the exact net files of each step (collapsed: "The 2 files that change", each "Adds" or "Replaces", with a note that the person's own settings are kept), a quiet line naming what is already current because its files are identical, "Your card has a different build of X ... so it is kept" for a program the card has in another build (nothing proves it older), a version that cannot be read as "version not readable, newest X", and when nothing would change "Nothing to change: everything checks out." with no confirm button (the page is read again), "Good to know" notes, "Games are not part of this", "Undo is available until the console uses the card", and **Details** (every file, its host, its proof).
   The primary button is the usual explicit confirmation and carries the action's words ("Make this card current", "Update sys-patch", "Update all apps"). **Go back** closes it; nothing was written.
2. **Working** (staged progress, the loader kit's stage scene): "Getting and checking your files" (downloads, proofs, unpack), "Saving your old files and updating the card", "Checking the card", with the engine's real counts.
   The panel cannot be closed by accident while files go onto the card. **Stop** is offered only while nothing is on the card yet, and says it is safe.
3. **Show after.** "Done. Your card was updated and checked." The list of what changed (`name`, the version now on the card, "now current"), how many files changed and were removed, that every file was compared with what the
   update wrote, the themes that are switched off and how to get them back, the **Undo** bar ("Your card was updated. Changed your mind?") and a **Done** button. The page behind is read again. There is **one Undo** at a time: the panel's while the result is open, the page's bar once it is closed. The result ends with the way to take the card out: "You can safely remove the card now. Eject it from your computer first, then put it in the console." (the eject itself is the computer's; the engine has no eject-by-label command yet). **All cards** is read again after every change, so a card that was just updated no longer shows its old versions; its button is **Use this card**. The panel's close button is not drawn while files go onto the card (nor Escape or a click on the background), and the panel says it is busy.
4. **Undo.** One click puts the card back exactly (every saved file, every added file removed, every theme switched on). It stays on the page (the bar at the top of My SD) until the console uses the card. If the card
   changed since, the undo refuses and names the files, in three parts.
5. **A change that was stopped** (a crash, a power cut) shows a warning bar on My SD: "An update of this card was stopped before it finished. Nothing is lost." with **Finish the update** (from its own saved plan) and
   **Put the card back**.
6. **Errors** use the engine's own three parts (what happened, what is still safe, what to do) when it gives them (a refusal, a card that changed, a full card, a handled error: "Your card was put back exactly as it was
   before this update began."), and the usual kind sentences otherwise. The main card's refusal has no Try again.

### 3.1d The checklist (choose what a change does; 2026-12-02)

Wherever a review lists independent things, the person can tick and untick them before anything is changed. One kit component, `kit/StepChecklist.tsx`, draws every such list; the screens decide what a tick means.

* **A real checkbox per row**, inside a label that is at least 44 px high (the whole line is the target), with the shared focus ring, a spoken name ("Include Atmosphere"; `pickLabel` per list) and one plain line under the name (the version change, why it is left out). Space or Enter toggles it. A row that cannot be ticked is *locked* (something else needs it) or *unavailable* (left alone); both are disabled, say why in words and never look broken.
* **Ticked by default** where the person asked for the whole change (Make this card current, a removal of games they selected). **Unticked by default where the change is final** (the ideas of Make room: nothing is ticked until the person ticks it).
* **Unticking plans again.** The plan is made again with the same read-only call as the first plan (`care_plan` with `items` set to the ticked ids; for games, the same removal plan for the remaining games), after a short pause so a run of ticks makes one plan. The sentence, the size, the space check, the steps, the confirm button's words ("Update 2 things") and the Undo promise all follow what is ticked. While the new plan is made, one fixed line says **Choosing...** (it never moves the rows), the old numbers dim, and the confirm button is off: only the plan that is on screen can be confirmed, and the hash that is sent is that plan's.
* **Nothing ticked** keeps the button where it is, disabled, with a plain sentence under it ("Nothing is ticked yet. Tick at least one thing to go on."); nothing to change in what is ticked says so too.
* **What follows what, never silently.** The Home Menu themes are not a choice of their own: a linked row (a chain mark, no box) says it follows Atmosphere ("Untick Atmosphere and they stay on"), and unticking Atmosphere removes the themes step and the plan says the themes stay on. On a card with an emuMMC, the start-up files that are too old to start the firmware go in first with it: their row stays ticked and locked ("Goes in first because the firmware needs it. Untick the firmware to choose this one yourself."). If the engine cannot make the combination safe (a needed start-up file is left alone, or cannot be fetched) it refuses with its three parts, shown above the button, and nothing can be confirmed.
* **Reading is never a click.** Anything that only reads the card starts by itself: after My SD's first look the card's firmware is read and the whole-card health check runs, one after the other, with no button (the firmware tile says "Reading the firmware from this card…", the Card checks strip says "Checking the whole card…" and then what it found; **Read it** and **Open card health** stay only as a retry and a way to the details; a check that fails is tried once and says so, never anything wrong; the strip speaks only for the whole-card check once it has an answer, lists its worst findings, and Card health lists the same ones (the engine puts the card's own checks, such as signature patches, in the health report), so the two never disagree; the sidebar's card line follows the result; the readings are read only, so they also run on the main card; the firmware, once read, can add itself to the count of updates in the hero), the Firmware page reads the card's firmware when it opens (the button stays only as a retry), and the Games tile on My SD compares the card with the library in the background once the library is known (**Try again** appears only if that read failed). On My SD the hero's **Update all** is the one filled button; the tiles' **Update**, **Read it** and **Put my files on the card** are quiet text actions. The finished panel is not closed by itself: it holds what was checked and what to do on the console, so **Done** stays a click.
* **Each fact once.** The review drawer says a thing in one place: the Home Menu themes appear as a linked row of the checklist (the amber note is only for a plan without a checklist, such as the firmware's), the order of the steps is folded, "Nothing changes until you press the button" is said once in the eyebrow, and the Homebrew hero names what is ready ("Atmosphere, sys-patch and Ultrahand.") instead of repeating the filter chips' counts. A row's second choice, **Leave this one alone**, is a small quiet line under its button, not a second button. The words follow the card's emuMMC ("files" or "partition").
* **Unticking is not leaving alone.** Unticking leaves a thing out of this update only; it comes back next time (the checklist says so). **Leave this one alone** is a button on the row: it is remembered in the card's own record (one small note, written through the journaled writer, with an Undo line in the review), the thing is not counted as behind on My SD and Homebrew (a "Left alone" pill replaces "Update ready"), and no plan includes it, until **Stop leaving it alone** (on the row, in the review and in Homebrew's "Left alone" section).
* **Homebrew, regrouped and choosable (2026-12-21).** The owner found the list "not sufficient": no bulk work, a vague "Worth a look" tab, no dates. Now: the chips are **All, Update ready, Installed, More to add, Other apps** and **Version unclear** (a chip only while something is in it; the screen falls back to All when the last one is fixed). One mapping (`groupOfState` in `careModel.ts`) feeds the chips and the sections, so a chip's number is the number of rows on screen: behind is Update ready (a thing the card's record leaves alone stays its own quiet group), current and **ahead** are Installed (an ahead row keeps one quiet note, "Newer than the lists I know.", and is never a problem or a section; My SD counts it as up to date too), boot payloads with no readable version stay in Installed, different / unreadable version / no newest known are Version unclear (one sentence says why and that reinstalling the newest version is a safe way to be sure), not on the card is More to add, apps added by hand are Other apps. Every row says its **online facts** in one quiet line (`releaseFacts.ts`): "Newest 1.0.6 · 26 Jan 2026 · GitHub" (or "Homebrew App Store") for an update, an unclear row (next to its Reinstall button) and an app that can be added, "Released 6 Nov 2024 · Homebrew App Store" for an app that is up to date, and a part that is not known is left out, never guessed (dates through Intl, never raw ISO text).
* **Select mode (Homebrew).** The toolbar has a **Select** toggle (`aria-pressed`). While on, every row that can be chosen has a big checkbox (`TickBox`, a 44 px native input, named "Select sys-patch"; Space toggles, shift-click or Shift+Space chooses a run in on-screen order), each list has a header box "Select all in this list" (all, half-ticked, none; it acts on exactly the rows shown), and a bar sticks to the foot with the count (an `aria-live` status), Select all, Clear and only the actions that apply, each with its count: **Update n** (behind), **Install n** (not on the card), **Reinstall n** (on the card, not behind, not newer than the lists, a newest version known), **Remove n** (on the card). The first of Update, Install, Reinstall is the one filled button (the hero's big button turns outlined meanwhile); Remove is outlined, first in the bar and away from it, never filled. Each action opens the plan first (say before) with all of its ids in one plan; Remove asks for a removal plan (`remove`), reviews "Remove X", the files taken off, "These stay: its settings and saves", the saved copy and Undo, confirms with a red button, and afterwards says what was taken off. Start-up files can only be chosen to update (never removed, never in a bulk Install), apps added by hand are never chosen (they are never changed), an app newer than the lists is never offered a reinstall. The choice survives Look again, drops ids no longer listed, is let go when a change finishes, and the bar says when chosen things are hidden by a filter. On a look-only card or while the card is read, the actions are `aria-disabled` and say why (`care-why`, or "Wait for the card to be read"). The rows share one grid (fixed columns for the version, the state and the action; one line per text with the full text in a title; the room for the box opens only in Select mode, eased in only where motion is allowed). Not checked with a screen reader or in the native window.
* **Where it is used:** the review of Make this card current, Update all apps and Update both (not a single row's own Update, which is one thing); the removal of several games (untick a game, the plan is made again for the rest); Make room's "games you have not played in a while" (tick the ones to remove, then the usual plan and the naming confirmation). Where it is not (and why) is listed in `Todos.md`.

### 3.2 My Games
1. Header "My Games" - "Everything on this card, at a glance." (with archived games: "12 on the card, 45 archived", never a total that mixes them in). Right side: **Select games** (secondary) and the one primary **Add games**
   (both disabled on a look-only card).
2. One quiet toolbar: search ("Search your games"), **Filter** (a menu of checkboxes with live counts: On the console, On the card, Has an
   update, Has extra content, Needs attention, Favourites; zero-count options are hidden unless on; the button shows how many are on and the
   menu has **Clear filters**), sort ("Sort by: Name / Biggest first / Played recently") and the **List / Pictures** toggle (remembered; the
   list is the default). Under it one caption line: "12 games" or "3 of 12 games" when filtered.
3. **List** (default): a column heading row, then one row per game: small icon, name with "maker, played 3 months ago" under it, version,
   where it lives (console / card, icon and words), size (right aligned, tabular digits) and status. Status is a small mark and words, at most
   two per row, most important first: Needs attention, Update ready, Extra content. A star toggles **favourite** (kept on this computer). The
   whole row opens the game. On a narrower list the version and then the place move into the name line; nothing is dropped.
4. **Pictures**: art first, the name under it (two lines at most), "4.52 GB, On the card" under that. At most two small marks sit on the art
   (the same three statuses; the line above the grid says what each symbol means). The star shows on hover and focus, and always once chosen.
   A game without a picture gets a generated tile: a colour chosen by its name and its first letter (owner direction 2026-12-20, section 8.5).
5. Opening a game shows the **Game details** panel (section 3.2a): artwork, maker, version, where it lives, the one primary **Get the update** when there is one,
   **Parts of this game** (the game, its update and every extra on its own row) and **What would you like to do?**: Move to the memory card / console storage,
   Remove the update, Remove this game (red); extras are removed from their own list. Footer: "Moving keeps your saved progress." / "Nothing is
   deleted until you say so. Removing a game can't be undone, so we ask first and can save a copy."
   **Select games** (header) turns on a checkbox on every row or picture and shows a bar with **Select all**, a live count ("3 selected"), a danger
   **Remove** and **Cancel**; the search and filters stay available: the bulk path (section 3.7).
6. Empty states: "No games here yet" (button Add games); "Nothing matches" (button Clear filters); when nothing is installed but the console remembers games, "No games are installed on this card" with the **Archived (N)** button.
7. **Archived games** (the console keeps the entry, the files are gone: the Home screen shows them greyed out with a download icon). They are not a problem, so they are not in the library list, not in "Needs attention" and not counted by Card health or the dashboard. One quiet button beside the filter, **Archived (N)** (collapsed by default), shows only them, with a calm "Archived" mark and the line "The console remembers these games, but their files are gone, so it shows 'download required'. They are not a problem. Your saved progress is kept."; **Back to my games** returns. A name the console cached is shown, else "Game 0100...A000" (never "Unnamed game"). The panel says the same and offers two actions: **Install again** (opens Add games) and **Remove the leftover entry** (red). In the archived list **Clean up archived games** removes every leftover entry in one reviewed step. The review says "This clears the console's leftover entry for 3 games. No game files are deleted." and "Nothing of your games is deleted. Saved progress and permission to play are kept.", has no "save a copy first" option (there is nothing to copy), and the confirmation ("Remove the leftover entries?", danger button, safe button focused) lists every game as "only the console's entry". Look-only cards list archived games but offer no action.
8. **Archived update or extra** (a game that runs, whose update the console only remembers: No Man's Sky on the test card). Not a problem and not counted anywhere as needing attention. The row shows a calm mark, "Update archived" (or "Extra archived"); the panel lists the part as "Update 77 (archived)" with "No files" and says "Update 77 is archived: its files are gone and the console would download it again. The game itself is fine." Two buttons: **Install the update again** (opens Add games; the update is planned as a normal add) and **Remove the leftover update entry** (the same reviewed flow in the leftover wording). Removing just that entry is not proven on a console for the memory card, so the review shows "Removing just this part has not been proven on a real console yet, so it is held back. Nothing was changed. Removing the whole game still works." and the button stays disabled. A game missing files is unchanged: it still shows "Needs attention".

### 3.2a Game details (the panel): the parts, and every extra on its own row
The old panel folded all extra content into one "Extra pack" line and offered one "Remove extra content" button, so with six extras you could not tell how many
there were or which. The panel now shows **Parts of this game**:
1. **The game** and **its update** (or "No update is installed."): the end of the title id (`…a000`, a button that copies the whole id), "Original release" or
   "Release 3", where it is (console storage or memory card), its size and a state badge: **Installed**, or **Archived: no files** (the console keeps the entry and the
   files are gone; the archived list, section 7f, keeps its Install again and Remove entry buttons for each game).
2. **Extras**, a heading with the count and the size of the extras that have files ("99 extras, 12.4 GB"; "6 extras, 3.1 GB") and, when some are archived, "95 installed, 4 archived".
   One row per extra: its number ("Extra 3"), its name when one is known (with a small hint where it came from: "from the online title list" or "from your library"),
   the end of its id (copyable), its release ("Release 1"), where it is, its size and its state. **An extra nobody can name shows "Extra 3 (…b003)"**: never "Extra pack",
   never "Unnamed". The card stores no names for extras (docs/FORMATS.md "Names of extras"); a one-line note says why when some are unnamed, and when the lookup is on but
   offline ("Names could not be looked up right now (no connection)").
3. From six extras up: **search** (name, number, any part of the id), a state filter (**All**, **Installed**, **Archived** with counts) and **Sort** (Number, Name, Size).
   The list is paged, 30 at a time, with "Show 30 more (69 left)", so 100+ extras stay fast.
4. On a card that can be changed: a checkbox on every row, **Select all N shown** (the filtered list), a live count, **Remove selected (N)** and **Remove all extras (N)**
   (the ones that have files; an archived leftover entry is removed with its own button). Nothing is removed here: it opens the Remove flow (3.7) with a plan that
   names every extra ("This removes 2 extras of Kart Kingdom Deluxe and frees 1.4 GB. The game itself stays."), the first 12 lines with "Show N more", and the usual
   confirmation. A removal whose steps no console lab has proven is shown as held back (the `unproven` refusal), exactly as before.
5. **Show every id** (a disclosure at the bottom) lists the full ids and versions for copying.
Where the names come from, in this order: the card's own Control content (a game's name, maker, version and picture), the Game names database (a panel in Settings: one public list, a copy is
kept on this computer and looked at once a day when the app starts unless the person turned that off, nothing about the card or the person is sent), then your library's file names (a package that holds exactly that one extra), then
the stand-in. The app reads the games again when the list brought names.

**Game names panel (Settings) and the icon area (2026-12-02; the panel moved from My SD to Settings on 2026-12-23 so that My SD fits one window).** The panel sits in the "Game names and pictures" group of Settings: the title "Game names", one pill (Ready / Not downloaded), the one sentence "A public list of game names and pictures. The app downloads it as one file and nothing about you or your card is sent.", one line ("29,774 games and extras. Got it Dec 1, 2026, checked yesterday." or "Not downloaded yet. It is one download of about 26 MB."), ONE button ("Get the list" / "Update the list", "Getting the list…" while it works; what happened is said next to it: downloaded, newer list, already the newest, could not reach it) and two switches: **Keep it up to date** (on) and **Also fetch pictures for games the card cannot show** (off, with the reason: fetching a picture tells the picture website which game you are looking at). Games shows the same state as one quiet line with an "Update" button. On a card whose games live in the console's own storage, the emuMMC's own games are listed under the card's in a section titled "In the emuMMC on this card" ("The console does not use these games unless it is started from the emuMMC entry..."), read only; the page then scrolls as a whole. A game's picture is its own (rows 4 rem tall with a 3 rem picture; the details panel has an 8 rem picture captioned "Picture from the card" or "Picture from the Game names list"); the monogram tile is only for a game with no picture from either source.

### 3.2b Game library (the games your folders hold)
Nav name **Game library**. It needs no card: the folders and the games in them belong to the computer. It never changes a card or a file.
1. Header "Game library" - "Your game files, one row for each game." (with games: "520 games in your folders"). Right side: **Choose games** (secondary; needs a card
   that can be changed) and the one primary **Look for games** ("Look again" once games are listed).
2. **Your game folders** are one compact strip (a chip per games folder with its game count or its state in words, and **Manage folders**): the list is the hero of the page and fills the height that is left, scrolling inside it. **Manage folders** opens the full rows (and the folders of other purposes, apart). With no folder at all the page holds one centred sentence and one button: "Where are your game files?" - "Tell us where your game files
   are. We only read them." - **Add a folder**. Otherwise one row per folder (the folder manager): its name, its path written out in full (a click copies it and says
   "Path copied."; the compact strip above keeps the path to a tooltip), what it holds from the saved index ("142 games,
   59 updates, 186 extras, 1 damaged · looked through 2 hours ago", right even before any scan in this session), what its files add up to and how much room is left on
   its drive ("412 GB of files · 38 GB free of 500 GB on its drive"), its state in words (Ready, No games found, Not looked through
   yet, Paused, Can't reach this right now, and **Changed since the last look** when files were added or taken away), then ONE visible next step that depends on that
   state - **See what is inside** (ready), **Look through this folder** (never looked through, or changed since), **Try again** (can't reach it), **Use it again** (paused),
   **Open folder** (empty, or a folder for another purpose) - and a menu with the rest: **See what is inside**, **Open folder**, **Look through this folder** (only that
   folder is read; the others keep what they have), **Rename** (only the name the app shows changes; the dialog says so), **Pause** / **Use it again**, **Remove from list** (a
   dialog says "Your files are not deleted."). All the buttons of a row are the same height. **Open folder** goes through the engine by the folder's label (never by a path
   the screen sends); when the drive is not connected it says so in three parts: "The folder X could not be opened." / "Nothing in it was changed." / "Check that the drive or
   network share is connected...". **Add a folder** has a "Used for" choice (Games, Firmware, Apps, Themes): one folder list serves every screen that needs a folder; folders
   for another purpose are listed apart and not searched for games.
   **The Contents window** (a large optional dialog from **See what is inside**; Escape or Close returns the focus to the button that opened it) lists what the last look
   through found in that one folder, from the saved index only: opening it scans nothing and reads no file. Header: the folder's name, its path, **Open folder** and **Look
   through this folder** (primary when the folder was never looked through or changed since). Then "Looked through 2 hours ago", the total ("212 files, 412 GB in total"),
   filter chips with counts (**Everything**, **Games**, **Updates**, **Extras**, **Not recognised**), a search (name, id or file) and a sort (Name, Size, Newest version). The
   list is grouped by game: a header with the game's name and id, then one row per part with its kind, the file's name and where it lives (or "Top of the folder"), the part's id,
   its version in the library's words, its size, whether it is damaged or compressed, and **Copy path**. Files the scan could not identify come last in a group of their own with a
   plain sentence each (damaged, needs your keys, not a game); the technical text is for a screen reader and never the visible line. The list is windowed (a folder of thousands
   draws a few dozen rows) and paged: 500 rows at a time with **Show the next 500**; the totals above always cover the whole folder. Honest states: never looked through ("This
   folder has not been looked through yet" with the next step), nothing found, can't reach it (the last list stays, with **Try again**), paused, changed since ("Look through the
   folder again to bring this list up to date"), nothing matches the search ("Show everything"). A line says that only game files are listed.
3. **Looking**: the library loader (loader kit, 8.8) with the real counts ("Looked at 140 of 530 files. Found 118 games, 12 updates and 40 extras."), a short name
   for what it is looking at ("Looking at Pokemon Quest", never a path) and a safe **Stop**. The list below FILLS while it runs (the saved index is flushed as the
   scan goes), and each folder's counts follow. A scan that was stopped keeps what it found and carries on later.
4. **The list**, one row per GAME, windowed (only what is on screen is drawn; 2,000 games stay inside a few dozen elements): cover, name with the maker under it,
   **Game version**, **Update**, **Extras** (have of known), **Size** and state tags (**Damaged**, **Game file missing**, **Missing update**, **Missing extra content**,
   **In several folders**, **On SWITCHTEST** / **Not on SWITCHTEST**, **Complete**); at most two tags. Group headers (a letter, a folder or a status) are real
   headings with a sticky bar naming the group in force. Toolbar, one sticky row: search (name, maker, id), **Show** (filters with live counts), folder, **Sort by** (Name,
   Newest first, Biggest first), **Group by** (No groups, Letter, Folder, Status; remembered); "12 of 520 games" appears only while filtered. The base is the game's own version label ("1.0.7") or **Base**; a game with no picture gets the generated tile (a colour from its name and its first letter). On a phone the versions move under the name and one tag is shown.
5. **The drawer** (click a row): the cover, maker, versions and size; **What your folders are missing** (an update or extras whose game is not there, an update the
   card has that the folders lack, extras only the card has); **On the card**; the **Parts of this game** (the game, its update, every extra on its own row with
   number, name or stand-in, copyable id, size and "Will be added" / "Already on the card" / "Only on the card"); **Where the files are** ("Found in folder Switch as
   Name.nsp", damaged files say so). **Add to card** opens the Add games step with this game chosen.
6. Names come from each game's own data (read once per package at a scan: "N games are still waiting for their name and picture. 'Look for games' reads them.").
   A game nothing can name shows "Game 0100...".

### 3.3 Add games (wizard)
Three steps the person can see: **Folders -> Games -> Review** (checking, adding and the finished screen all belong to Review: the bar never counts work the person
does not do). A step that is done is a button that goes back to it and says what was decided there ("3 folders", "5 games chosen"); while games are being added
nothing goes back. The folders are managed ON the first step, with the same rows as the Game library (3.2b), so nobody has to leave the flow to fix a folder.
1. *Folders*: "Where are your games?" and one sentence ("Add the folders your games are in, look through them, open them or pause them right here..."). One row
   per game folder: its name, its path (click to copy), what it holds or its state in words, the size and the free space of its drive, a quiet line when it sits
   inside another folder, then ONE next step per state (**Look through this folder** when never looked through, **See what is inside** when ready, **Try again**
   when it cannot be reached, **Use it again** when paused) and a menu with the rest (see inside, open the folder, look through only this one, rename, pause,
   remove from the list; the files are never deleted). **Add a folder** is on the step. The bar under the list has the one primary decided from the folders
   (**Choose games** when everything is looked through, **Look through it, then choose** when a folder never was, **Look for games** the first time) and one
   outlined choice on its left (**Look again** or **Choose from the ready folders**). While looking the same streaming loader as the library shows ("Found 118
   games, 12 updates and 40 extras.", Stop is safe). With no folders: a centred **Add a folder**. Opened from the library with games chosen ("Add to card"),
   the wizard starts at *Games* with those ticked.
2. *Games* (choose what to add): a per-GAME list from the engine (`library_list` with the card), the same rows as the Game library. One row per game: a cover (the
   package's own icon, a neutral tile when it has none), a clean name from the content meta and the maker, **Game version**, **Update** (what the library has,
   and under it what the card has: "On the card: Release 1" or "Not on the card"), **Extras** (have of known, and "2 to add"), **To add** (the size of what
   adding brings), and a state in plain words: **New to this card**, **Update ready**, **Extras to add**, or **Can't be added** with the reason ("Its files are
   damaged.", "The game itself is not in your folders."). A file name is never shown as a name (a game nothing can name shows "Game 0100...", built from its
   title id); files appear only in the detail as "Found in folder X as ...". The row's checkbox chooses the game with its sensible parts (what the card
   lacks or has older); **Choose parts** opens the game's parts (the game, its update, every extra on its own row with its number, name or stand-in and id)
   each with a tick, so the person can add only the update or only some extras. One toolbar row: search and compact filter chips with counts (Ready to add, New, Updates, Extras, Can't add, All); a slim line "508 of 520 games" with **Choose everything new** and **Clear choices**. Up to 30 ready games are ticked for the person when the step
   opens; with more, nothing is ticked on its own and a sentence says so. "Put new games on: The memory card / Console storage" (a game already on the card
   keeps the storage it lives on). The total sits in a bar pinned above Back and Next, always visible: "12 games, 38.2 GB; 20.1 GB free after" (or "...; 4.1 GB too big for the card") with the storage choice and the space bar. **Next** says in words why it is off ("Choose at least one game to go on.", "It does not fit on the card: leave something out.").
   **Space check, before anything is installed** (engine: `install_plan.space`, `deselect_to_fit`; `library_plan.space` and the per-action
   `no_space` verdict mark what cannot fit at all as "This does not fit on the card"): a bar for the chosen storage showing needed against
   free with the part that is over in red ("You need 4.2 GB more." and the legend Needed / Free / Over by, so colour is never the only signal),
   then "Deselect these games to fit: A, B" with one **Deselect these** button. It re-checks after every change of the choice. When the free space
   is unknown there is no bar and nothing is blocked.
3. *Review* (the last step; first *Check*): the PlanReview. Sentence: "This adds Treasure Tides and Pet Parade to your card and uses 3.5 GB. Nothing else changes."
   The same space check, and "After this, 37.7 GB will be free." Notes under "Good to know" (warnings) and "This can't be done yet" (refusals, which block the primary button).
   Primary **Add to my card**. The rows are one per GAME (its picture, its name, every part that comes with it and its size, the total on the right); a line under the sentence says where new games go; a warning that the game is missing is not shown when the same plan adds the game.
   Then *Adding* (still the Review step): JobProgress with "Please keep the card plugged in." and **Stop**. On failure the three-part error with **Try again**.
   Then *Done* (every step ticked): "All done! 3 items added. Your card is safe and checked." An UndoBar "Changed your mind?" with **Undo**.
   Primary **See my games**; secondary **Add more**.

### 3.4 Update my games
1. Header "Update my games" - "Keep everything up to date." **Look again** re-checks.
2. If something is newer: "3 things are ready", then a PlanReview "This updates A and B and uses 1.2 GB more." Primary **Update everything**
   (disabled while it does not fit). The review carries the space check; **Deselect these** leaves the suggested updates out ("2 left out to make
   it fit", **Put them back**) and plans again.
3. Result: "All updated. Your card is safe and checked." plus Undo. If nothing: "Everything is up to date".
4. **How should updates work?** switches (remembered on this computer): "Also add missing extra content", "Ask me before anything
   bigger than 2 GB". ("Check for updates automatically" is about the app itself, not the games: it lives in Settings, **Updates**, section 3.12.)

### 3.5 Make room
One screen, two columns on a wide window (one on a phone). On the left: **Where your space goes** (the segmented bar with its legend), then **What you can remove**, ONE list with a tick on each row: the big games not played in a while (name, "Not played in a while", size) and the **Empty folders** row (the engine's removable count, one short sentence when only some can be removed here). Under it, **Leftovers** the app does not remove (files nothing uses, files stored twice, broken entries) as a read-only ruled list. On the right (a sticky rail; at the foot of a phone, a bar): **Selected**, the total in place ("Frees 14.9 GB", "No space freed" for folders only), what it is made of ("3 games and 21 empty folders") and the one **Remove selected** button. The rail has the same parts at the same size whatever is ticked, so a tick never moves the button. Ticking games and folders together reviews the games first, then the folders' tidy plan; nothing is removed without a plan the person confirms.
A card whose games live in the console's own storage (`facts.games.can_change` false) shows the space map, one plain line ("The app shows their space but cannot remove them. Use Manage Software on the console.") and its biggest games read only: no ticks, no rail, no delete button.

### 3.6 Move a game
Detail panel -> **Move to the memory card** (or **Move to console storage**) -> PlanReview "This moves Game X. Your saved progress comes along."
(warning "We could not check the free space exactly." when applicable; "After this, X will be free" uses the card's real free space) and a
**Step by step** list: copy the files, one-time permission, tidy the old copy, check -> **Do it** -> progress (one sentence per step) ->
Done. A move has **no Undo**: the result says "Changed your mind? Move it back and it goes where it was." and offers **Move back**, which opens the
same review with the other storage (the same commands with the other `to`). If a move stops half way, running it again carries on.

### 3.7 Remove games (final: copy, confirmation, bulk)
Removing is final; there is no Undo for it. Protection is: an optional copy first, a confirmation that names every game, and bulk selection.
Entry points: the detail panel (**Remove this game**, **Remove the update**, and in the extras list **Remove selected** / **Remove all extras**), **Select games** then **Remove**
(many games), and Make room's **Remove**. One flow (`RemoveFlow`):
1. A **Keep a copy?** box with the checkbox **Save a copy of each game first (NSP)**. Ticked, it asks for a folder (**Choose a folder**) and the
   plan is made again with it; the folder gets its own space check (needed / free / over by) and the button stays disabled until a folder is chosen
   and the copies fit ("The folder needs 1.2 GB more room for the copies. Pick another folder."). The engine reads every copy back before it removes
   anything; if that fails nothing is removed ("We could not save a copy of the games first.").
2. PlanReview: "This removes Game X and frees 4.5 GB." (many games: "This removes 3 games and frees ..."), every game by name with its size, per-title
   refusals in plain words (not on the card, its files are not reachable, ...), and "Your saved progress stays safe. Removing can't be undone."
   The button is a danger button (**Remove...**), never primary.
3. The confirmation (alert dialog): **"You are about to delete Pokemon Quest, Stencil Art. Are you sure?"**, a list with each game's size and what
   it frees, and whether a copy is saved first or not ("No copy is saved. This can't be undone."). The confirm button **Delete** is a danger button;
   the safe button **Keep it** has the focus. No typing.
4. Progress (copying, one change for all games with one permission, finishing the memory card's part, check), then the result: "Removed A, B." and
   where the NSP copies are saved. No UndoBar.
Engine: `uninstall_bulk_plan` (one `plan_hash`, `export_first` / `export_dir`) -> `uninstall_bulk_build` (one delta for all) -> delta apply -> `uninstall_finish`
(once, only when something was on the memory card) -> read-back check. A game on the card keeps its files until the delta is applied; the finish step
then deletes them.

### 3.8 Card health
Header "Card health" - "Is my card healthy?" **Check again**. A summary ("Your card looks great" / "A few things to look at - Nothing is lost.
Safe fixes are one click away.") and a list of findings with an icon (never colour alone) and a **Fix it** button where a safe fix exists.
A finding without a fix explains the next step ("Removing the game and adding it again usually does it."). **Fix it** (and Make room's
**Tidy up** for folders) opens the usual review ("This tidies your card. Your games stay as they are."), runs the engine's safe clean-ups
(folder markers, empty folders) and ends with Undo. Nothing here is hidden or unsupported.

**Half-done move.** A game whose move was left half done is reported as a problem ("A game move was left half done"). The card cannot tell which way
the move was heading, so nothing is chosen for the person. The finding has a **Choose what to do** button (one per game, named, when there are
several) that opens the repair screen (`RepairFlow`, a side panel like every flow). The games are the engine's own list (`repairs[]` of the card health report), not parsed from words:
1. "{Game} is stored in two places because a move was stopped part way. We can't tell which way it was going, so you choose where it should end
   up. Your saved progress is not touched." Then **Where should it end up?** with two radio choices and nothing pre-selected. Each is named by
   where the game ends up and says what it does in the engine's own sentence (`summary`, shown as written; the app's sentence below is only the fallback). The engine's `evidence`
   sits under **What we found** and its `note` above the choices:
   - the console's records say "console storage": **Keep it on the console** ("{Game} stays on the console. The extra copy is removed, but only after
     the copy that stays has been checked.") or **Finish moving it to the memory card** ("The missing files are copied to the memory card and the move
     is finished. The old copy is removed, but only after the new one has been checked.");
   - the records say "memory card": **Keep it on the card** or **Finish moving it to the console** (same sentences).
   Footer bar: **Cancel** / the one primary **Continue** (disabled until a choice is made).
2. The usual review (PlanReview, "Step by step": copy, one-time permission, tidy, check), primary **Do it**, **Back** returns to the choice.
3. Progress (one sentence per step), then "{Game} is in one place again." and **Done**; the finding disappears when the card is checked again.
Engine: `cmd_games_move_repair_plan` (read-only; both choices, each with its own `plan_hash`) -> `cmd_games_move_repair_build` (confirm = that choice's
hash, `choice` = its name) -> `cmd_games_delta_apply` -> `cmd_games_move_finish` (with where the game ends up). The adapter and the screen are covered
by scripted-engine tests. Status: the engine's move repair was proven on a real console with a test card using the former `forward` / `back` words (see `docs/FORMATS.md`); this screen and the plain choice names have not been run on hardware yet.

### 3.9 Backups
One screen for keeping a copy of the emuMMC and putting one back (2026-12-02). Top: one sentence about THIS emuMMC ("Your emuMMC on SWITCHTEST has no backup yet", "Last backup: Dec 1, 2026, not checked yet", "..., verified") and the one primary button **Back up my emuMMC**. A card with no emuMMC gets a calm sentence and no button.
The repository: one row per backup, newest first: "Backup from Dec 1, 2026", where it came from ("From SWITCHTEST, console 7F3A-9C21-04D8-B3E6"), how the emuMMC is kept, the size, the firmware, and when it was read back; two pills (Verified / Not checked yet / Damaged / No record yet, and This emuMMC / Another card / Another console / Origin not known, or the layout: No emuMMC here / Different size / Different kind); **Verify** and **Restore…**, or **Add a record** for a backup that has none. Under the title: the folder and **Open folder**. Two folds say what a backup is and how it is kept safe. No text field asks for a path.
Making a backup: a side panel with "Before you confirm" (what is copied, where it goes, the free space and that the reserve stays free, how long it takes, what is written down, a note when there is no console code), a primary button that is disabled with a plain explanation when the computer lacks room, two stages (Copying, Checking) with Stop, and "Done. Your emuMMC is backed up and checked." The card is only read, and the panel says so.
Putting one back: the comparison is read-only (four stages, Stop until the writing starts); the review opens with a box that says who the backup came from. For this card and console it is quiet. For another card, another console or no record it says "Check who this backup came from", names both consoles and both cards in one sentence and says why, and the confirm dialog asks for the card's name and a tick ("I know this replaces the emuMMC on this card"). A card with no emuMMC to put it on, another size or another kind is refused in three parts (making a partition is a separate job that can erase data). The old bytes are saved first; the result says so and has one quiet button, **Put it back as it was**. The "Back up first" notice (no backup of this emuMMC yet, with a button here; or "Backed up on <date>") sits in the review of the firmware update and of a restore and never blocks.
**Saved copies** (the old undo list, reframed): "Before the update to your card's files, Dec 1", "Before adding Garden Friends", each with a quiet **Put it back** and the confirm "Games added after it stay safe". A finished move or removal has no saved copy to use: the message is still **"To go back, move the game back."** with **Open My Games**. No headline anywhere is about Undo.

### 3.9a Clone card (preview; 2026-12-02: five steps)
The sidebar entry says **Preview**: the engine only plans a clone and nothing here writes a card. A step indicator (Copy from, Copy to, What to copy, Review, Result) is always visible; each step has one primary button ("Next: copy to", "Next: what to copy", "Next: review", "Show the result") and Back; a quiet line at the foot says why the next step is closed. On a wide window a rail keeps the choices in sight (From, To and that it is erased, Copies, Set up, Space); on a phone it is one column.
1. **Copy from**: the cards as a ruled list with a radio each (the main card is allowed, "main card, only read"); one line says what the picked card holds ("25.2 GB used of 62.5 GB. It has no emuMMC.").
2. **Copy to**: "A plugged-in card" or "Just a size" (GB, with 64 to 1000 presets). Cards are a radio list that never includes the card being copied; the main card is shown as a disabled row, "never written to". Picking a card says plainly "Everything on NEWCARD (128 GB) will be erased." and the space bar (needed against what the new card has) appears under it.
3. **What to copy**: one ruled row per kind of content on the card with a tick, its size and one plain sentence (always copied, off on purpose, or locked with the reason), "What is inside" for the biggest folders and games, then **How the new card is set up** (the engine's three layouts, the suggested one already picked, with whether it fits), the space bar with the one-click "Leave out X to make it fit", the engine's refusals and notes. The next step stays closed until the plan can be carried out.
4. **Review** (before): what would be read, erased, copied and left out, the space, the check afterwards, and the plain notice that copying to a card is not in this version.
5. **Result** (after): "Preview: nothing was written", nothing was written to either card, how much would be copied, the plan number, "Back to review" and "Start again". Engine: `cmd_games_clone_plan`; errors are the usual three parts, the main card as a destination and the same card twice have their own sentences.

### 3.10 Waiting list
Shown in the sidebar only while jobs wait (with their count): the app has no screen that adds a job, so an empty list would be a dead end. Jobs lined up from other tools (command line, assistant) with a plain state tag: Waiting, Working on it, Ready to write, **Almost done: finishing up
on the memory card** (a move or a removal whose console side is done; only the memory card's half is left), Done, Needs a look, Stopped. One primary button
("Run these jobs", "Run these jobs again" when something stopped) runs the whole list with the person's yes; running again continues where it stopped and
retries only the memory card's half of a finishing job. **Clear finished** removes done items. The engine's own words sit under Details.

### 3.11 One-time permission (helper)
Shown only when needed, inside the PlanReview: "Your computer will ask for permission once, to write to the card." `cmd_games_helper_status` says how a write will be authorised: `method` (`passwordless_helper`, `os_prompt`, `helper_needs_reinstall` or `none`) and `ready` (no further setup is needed; false for a helper that needs a one-time refresh, which is refused as the `helper_outdated` error: the engine's error code is still `helper_missing`, and the screen shows the kind `helper_outdated` with its own words and the command from the hint). On Linux the one-time setup is a single command in a terminal (`setup_command`, shown under Details: `sudo switch-sd-mgr helper-install`); without it the operating system's own prompt appears for each write, which is also how Windows and macOS work. If the platform cannot
write cards at all, the error panel (unsupported) offers to prepare the change and finish it on another computer.

### 3.12 Settings
Two columns on a wide window: a list of sections on the left (plain links; the one in view marked) and the groups on the right; one column on a phone. Every setting is one row with its control on the same line (a switch, a select, a button); hints are one short line. Groups: **Appearance** (one segmented choice: Automatic, Light, Dark; kept on this computer, also saved with the workspace), **Cards and keys** (the key file in use and the console it belongs to; "Run setup again"), **Game names and pictures** (how the database stands, "Open My SD", and its two switches: keep the names database up to date, fetch pictures the card cannot show), **Updates and downloads**, **Folders and storage** (the data folder, then the Storage panel, section 3.13) and **About**. There is no Advanced section: the buttons that wiped the targets and reset the records, and the Boot Bin output, config backup and files-to-skip settings, went with the older tool screens.
**Updates** is about the app itself (engine: `docs/API_SURFACE.md`, "Updating the program"): "You have version 7.0.0."; **Check for updates** (the only thing that
looks: one request for the public release list, nothing downloaded); then "You are up to date." / "Version 7.1.0 is ready." with "What's new" (the release notes) and
the one primary **Install the update**, which sends the version the person was shown as the confirmation. The result is "Updated from 7.0.0 to 7.1.0. Restart the app
to use the new version." (`restart_required`), with "How to check it yourself" under Details (`verify_hint`); `updated: false` says "Nothing to update: you already have
the newest version." Where the app cannot replace itself (`install.kind` is `package`, `read_only` or `unsupported_platform`, or the release has no checksums) there is
no Install button: the engine's `reason` and `what_to_do` are shown in plain words in a note. Failures use three-part messages: offline ("We could not look for a new
version."), a checksum mismatch or a package-manager install ("We did not install the update."), a newer release appearing between check and install ("A newer version
came out while you were looking.").
The switch **Check for updates automatically** is the engine's one `update_check` setting (`cmd_get_ui_settings` / `cmd_set_ui_settings`, default on; it only controls the
single check a few seconds after start). **Game names** has no switch any more: the list of game names and pictures is a feature of its own (a panel in Settings, a one-line status in Games), so Settings holds that one panel: its state ("29,774 games and extras. Got it Dec 1, 2026, checked yesterday."), **Update the list**, and its two switches, with the same words as before. **Key file** shows where the app's key file came from and the console it belongs to ("From the app's keys folder (console B855-E5CA-D04A-26CD).", "It opens games made for firmware up to key generation 12."), never a key; with none it says so in three parts and points to Lockpick_RCM. The old browser-stored switch (`update.policy.auto`) is migrated into the update switch once and then forgotten. it is gone from the game Update
screen. When the start-up check finds a newer version (`app://update-available`) the only sign is a quiet "Update available" tag on **Settings** in the sidebar: no popup,
no interruption, never an install without a click. During an install the `app://update-progress` event drives the status line. The commands are `cmd_app_update_check` and
`cmd_app_update_apply { confirm }`; a build without them answers "This copy cannot check for updates." Support (the tip link) lives in **Help**, not in the sidebar.

### 3.13 Storage (Settings, Folders and storage; 2026-12-02)
"What the app keeps" with the total, then a ruled row for each thing: **Downloads**, **Prepared changes**, **Pictures and caches**, **Game names database**, **Undo files**, **Saved old files** and **Backups**: its name and one line, its size, an Open folder button and **Free up** (backups say "Never removed"; they are shown with their biggest files and nothing else). Free up asks the engine for a plan and opens the review under the row: "Removes 3 items and frees 330 MB.", for the saved copies a "Keep the newest [5]" select (changing it plans again) and "The newest copy of every card always stays.", a fold "What goes and what stays" with each file and why, and the button **Free 330 MB**; Cancel leaves everything. After it, "Freed 330 MB." A list that no longer matches the folder is refused in three parts and nothing is removed. Under the list: **Free old downloads automatically** (once a day, only downloads and unneeded prepared files; default on), **Keep downloads for** (30 days) and **Saved copies kept per card** (5). Engine: `storage_status`, `storage_plan`, `storage_free`, `storage_settings` (docs/API_SURFACE.md).

## 4. Glossary of friendly terms (use these, not the technical ones)

| Say | Never on a main path | Tooltip (glossary key) |
| --- | --- | --- |
| memory card | microSD, SD, emuMMC | "the small card in your console where games are kept" |
| console storage | NAND, USER partition | "the space inside the console itself" |
| game | application, title, base | |
| update | patch | "a newer version of a game with fixes and new things" |
| extra content | DLC, add-on | "add-ons for a game such as new levels or outfits" |
| firmware | firmware | "the console's own operating system" |
| undo / put it back | rollback, restore delta | "puts everything back exactly how it was before a change" |
| permission | sudo, root, helper | "a one-time yes from your computer to write to the card" |
| damaged | corrupt, truncated, bad hash | |
| tied to another console | personalized ticket | |
| Original release / Release 6 / Version 1.4.7 / Update 1.4.7 | Base, v393216, a bare number | One vocabulary for a version in every list and both drawers (`src/views/games/versionWords.ts`) |

## 5. Error recovery: the three-part message

Every error is shown by `ErrorPanel` as **What happened** (one sentence a child can read), **What is still safe**, **What to do** (a button
when we can help). The raw error text appears only under **Technical details** and in the log. Kinds and their copy live under `error.<kind>.*`.

| # | Kind | What happened | What is still safe | What to do (button) |
| --- | --- | --- | --- | --- |
| 1 | card_removed | The card was unplugged. | Your games were not changed. | Plug the card back in, then try again. (Try again) |
| 2 | no_space | There is not enough room on the card. | Nothing was added and your games are untouched. | Make some room first. (**Make room**, Try again) |
| 3 | damaged | One of the files is damaged. | Nothing was changed on your card. | Choose a different copy of this game, or download it again. |
| 4 | needs_newer_system | This game needs newer firmware. | It was added, but will not start yet. Everything else is fine. | Update the firmware. (**Update firmware**) |
| 5 | personal_ticket | This copy belongs to a different console. | Nothing was changed on your card. | Use a copy made for any console instead. |
| 6 | helper_missing | We need your permission to write to the card. | Nothing was changed yet. | Allow it once and we will carry on. (**Allow it**; the one-time setup command from the engine's hint is shown) |
| 7 | busy | Another job is already running. | Nothing was changed. | Wait for it to finish, then try again. |
| 8 | cancelled | You stopped the job. | Nothing is left half done. | Start again whenever you like. |
| 9 | protected | This card is protected. | We only looked at it. Nothing was changed. | Pick your test card to make changes. |
| 10 | unsupported | This can't be done on this computer yet. | Nothing was changed. | You can still prepare the change and finish it on another computer. |
| 11 | card_changed (`confirmation_required`, a stale `refused`) | The card changed since we looked at it. | Nothing was changed. | Look again and we will make a fresh plan. (Try again re-plans) |
| 12 | not_found | We could not find that. | Nothing was changed. | Look again. It may have been removed. |
| 13 | keys_missing | We need your console's key file to read these games. | Nothing was changed. | Put prod.keys in the keys folder; we find it ourselves. |
| 14 | refused | This change was not allowed. | Nothing was changed. | Open the technical details, or pick a different game or card. |
| 15 | io | We could not read or write the card. | Your games were not changed by this. | Check the card is plugged in firmly, then try again. |
| 16 | path_not_allowed | We are not allowed to use that folder. | Nothing was changed. | Pick a different folder. |
| 17 | invalid | That request did not look right. | Nothing was changed. | Try again; share the technical details if it keeps happening. |
| 18 | move_back | That change was finished by moving files on the card. | Nothing was changed. | To go back, move the game back. (**Open My Games**) |
| 19 | removal_final | That removal is final, so it can't be undone. | Nothing was changed. | Add the game again from your library or from the copy you saved. |
| 20 | export_failed | We could not save a copy of the games first. | Nothing was removed from the card. | Pick a folder with enough room, then try again. |
| 21 | update_offline (the app's own update, `io`) | We could not look for a new version. | Nothing was changed. The version you have still works. | Check your internet connection, then try again. |
| 22 | update_refused (`refused`: checksum mismatch, no checksums, package manager) | We did not install the update. | Nothing was changed. The version you have still works. | Try again later, or download the new version yourself; Details say why. |
| 23 | update_stale (`confirmation_required`) | A newer version came out while you were looking. | Nothing was changed. | Check again, then install the newest version. |
| 24 | update_failed (anything else) | We could not update the app. | Nothing was changed. The version you have still works. | Try again. If it keeps happening, open Details and share it. |
| - | unknown | Something went wrong. | Your games were not changed. | Try again. If it keeps happening, open Details and share it. |

Plan refusals and warnings use the same voice (`plan.refusal.*`, `plan.warning.*`), for example "tied to another console, so it can't be added",
"the card already has a newer version", "needs newer firmware before it will start".

## 6. Accessibility and localization rules

- Every interactive control is a native button/input/select with a visible label or an `aria-label`; no clickable `div`s (eslint `jsx-a11y` is release-blocking).
- Dialogs and drawers trap focus, close on Escape, restore focus to the opener; the destructive dialog focuses the safe button. Every dialog is one of three components (`ConfirmDialog`, `Drawer`, `Modal`), so the rules cannot drift; the older tool screens use `Modal`.
- Status that changes ("12 games", progress, toasts) is announced with `aria-live`; the progress bar exposes `aria-valuenow`.
- Colour is never the only signal: state tags, icons and text accompany every colour (health dot has a label, findings have icons).
- Target size at least 44 px (2.75 rem) for primary controls and footer bars, 40 px for the rest; sizes are in `rem`, so the text size setting scales them. Contrast: section 8.2. The focus ring is always visible (two rings, so it shows on every surface).
- `prefers-reduced-motion` turns animations and transitions off: none is written outside the no-preference query (the style check enforces it) and the tokens set durations to 0 as a safety net. Loading scenes then show a still picture with the same words and numbers (section 8.8).
- All user-facing text comes from `src/locales/<lang>.json` through `t()`; plurals use `_one` keys; no string concatenation of translated
  fragments (use placeholders). A test asserts every error kind has all three parts. New languages are added by adding a catalog; layout never assumes English length.
- Sizes use decimal units (GB), relative times are words ("3 days ago").

## 7. Engine contract (adapter over `src-tauri/src/commands/games.rs`)

The screens depend only on `src/api/gamesApi.ts`. The mock engine (`mockApi.ts`: browser development, tests) and the real adapter
(`realApi.ts`, with pure translators in `realMap.ts` and error mapping in `errors.ts`) implement the same interface. The real one is chosen
whenever the Tauri runtime exists; `?mock=1` forces the mock and `?mock=0` forces the real adapter (see `shouldUseMock`). The Rust layer is
granular (plan, build a delta, apply a delta, finish); the adapter composes those into the UI's **plan then run** model. Full command
reference: `docs/API_SURFACE.md`.

| UI call | Rust command(s) | Notes |
| --- | --- | --- |
| list cards | `cmd_games_cards` | polled every 5 s; id `card:LABEL`; `total_bytes` / `free_bytes` (null when unmounted: only the total is shown) feed the card list and "free after" |
| list games | `cmd_games_installed { target, onlineNames }`, `cmd_games_icon { path }` | names, publishers, sizes from `meta`; the parts of each game (every extra on its own row, with a number, a name when known and where it came from) from `parts`; icons arrive as data URLs (cached, six at a time) |
| names of extras | `cmd_games_title_names { request: { title_ids, refresh, force } }` | the optional online title list, only when the setting "Look up game and extra names online" is on; read in the background when My Games opens; offline the stand-ins stay |
| game detail | `cmd_games_title_detail { target, titleId }` | |
| library sources | `cmd_games_library_config` / `cmd_games_library_set_config { config }` | file counts and "can't reach" come from the last scan |
| folder manager | `cmd_games_library_folders`, `cmd_games_library_folder_contents { request }`, `cmd_games_library_folder_open { folder }`, `cmd_games_library_folder_rename { folder, newLabel }`, `cmd_games_library_scan { keys, request: { folder } }` | the row's facts, the Contents window (saved index only), open by label, rename in the app, look through one folder |
| look for games | `cmd_keys_status`, `cmd_games_library_scan { keys, request }`, `cmd_games_library_plan { target, request }` | keys are found automatically; missing keys say so before anything runs |
| plan add / update | `cmd_games_install_plan { target, packages, options:{to_sd} }` | updates are planned once per storage; `plan_hash` is the plan id; `space {nand, sd}`, `deselect_to_fit[]` and the selection-level `no_space` refusal drive the space check (also `checkSpace` while choosing) |
| plan remove | `cmd_games_uninstall_bulk_plan { target, items:[{title_id, cascade}], options:{keep_tickets, export_first, export_dir} }` | one plan, one `plan_hash`; `items[].game` names and sizes the confirmation; `export` is the folder check; top-level `refusals[]` are shown per title |
| plan move | `cmd_games_move_plan { target, titleId, to }` | four plain steps are shown in the review |
| run add | `cmd_games_install_build` (confirm = `plan_hash`), `cmd_games_delta_apply` (confirm = `delta_id`), `cmd_games_delta_verify` | the permission helper is checked first so nothing is built that cannot be applied; verify is the "checked afterwards" step |
| run remove | `cmd_games_uninstall_bulk_build` (confirm = `plan_hash`, ONE delta, NSP copies first when asked), `cmd_games_delta_apply`, `cmd_games_uninstall_finish` (confirm = a title id, once, when `sd_cleanup.pending`), `cmd_games_delta_verify` | no undo is kept; the delta's undo file is hidden |
| run move | `cmd_games_move_build`, `cmd_games_delta_apply`, `cmd_games_move_finish` (confirm = the id; `already_complete` is fine) | copy, one-time permission, tidy the old copy, check; **Move back** is the same with the other `to` |
| undo list | `cmd_games_undo_files`, `cmd_games_delta_verify` | only installs, updates and fixes (friendly names from this computer's journal); the undo files of finished moves and removals are hidden |
| undo | `cmd_games_undo { undoFile, confirm }` | the engine refuses a finished move's or removal's file (hint `move_plan`): shown as "To go back, move the game back" with a button to My Games |
| safe fixes | `cmd_games_fix_plan` -> `cmd_games_fix_build` (confirm = `plan_hash`) -> `cmd_games_delta_apply` | no finish step; undo is the plain undo file |
| waiting list | `cmd_queue_list`, `cmd_queue_run { apply: true, confirmed: true }`, `cmd_queue_clear` | `finishing` items (moves and removals) are shown as "finishing up on the memory card"; running again retries only that step |
| clone plan | `cmd_games_clone_plan { request }` (`source`, `to` or `to_size`, `layout`, `keep`, `skip_game`, `skip_folder`) | read-only; one question at a time (the engine reads the whole card for each), the answer is dropped when the choices have changed; `keep` is sent only after a tick was changed and never lists what the layout cannot carry; the Clone button follows `executable` |
| card health / make room | `cmd_games_card_health { target }` | one cached report (30 s) serves both screens; the three sentences of a finding are shown as written |
| firmware | `cmd_games_firmware_status`, `cmd_games_firmware_plan` | read-only; writing firmware to a card is not offered |
| plan move repair | `cmd_games_move_repair_plan { target, titleId }` | read-only; the two choices of a half-done move, each its own review (see 3.8) |
| run move repair | `cmd_games_move_repair_build { target, titleId, choice, options, output, confirm }`, `cmd_games_delta_apply`, `cmd_games_move_finish` (with where the game ends up) | same four steps as a move |
| the app's own update | `cmd_app_update_check()` -> `UpdateInfo`, `cmd_app_update_apply({ confirm: <latest> })` -> `UpdateResult`; events `app://update-available`, `app://update-progress` | Settings, Updates (3.12); `unavailable` when a build lacks the commands; `update_check` in the UI settings says whether to check at start |
| permission status | `cmd_games_helper_status` | |
| stop | `cmd_games_cancel` | |

**Not provided to the screens:** play statistics other than the health space map; adding jobs to the waiting list from this app (`cmd_queue_add_install`, `cmd_queue_add_uninstall` and `cmd_queue_add_move` exist but no screen calls them: the list is filled from the command line); a repair for a game whose move was left half done (the engine offers it, no screen calls it: see 3.8); writing firmware to a card. The single-title commands (`cmd_games_uninstall_plan` / `_build`, `cmd_games_export_nsp`, `cmd_games_package_inspect`, `cmd_games_sd_ls`, `cmd_games_delta_info`) are part of the API for agents and are not called by the screens (a single removal is a bulk removal of one).

Progress event: `games://progress` with `{ operation, stage, message, done, total }`. Messages must be plain sentences, not log lines.
Errors: `{ code, message, hint }` with `code` in `invalid_argument, not_found, refused, busy, cancelled, io, unsupported, helper_missing,
confirmation_required, path_not_allowed, internal`; `mapRustError` turns them into the friendly kinds in section 5.

## 7b. App frame (2026-12-23)

The owner asked for a program, not a website. Every screen used to be a centred, scrolling document with its own floating heading and button. The frame fixes the parts that are the same on every page and lets only the content scroll.

```
+---------+-----------------------------------------------------------+
| sidebar | PAGE BAR   title . one line about it   [views]  [actions] |
| (never  +-----------------------------------------------------------+
| scrolls)| content (the one thing that scrolls; left aligned)        |
|         |                                                           |
+---------+-----------------------------------------------------------+
| STATUS BAR  card . room . card read . online sources . activity . jobs |
+------------------------------------------------------------------------+
```

- **Page bar** (`src/components/shell/PageBar.tsx`, fixed above the content, 4 rem): the page's one h1, one line (cut with an ellipsis, never wrapped), what you switch between (Games: the segmented view switch) and the page's actions on the right. Every screen that used a heading and a floating button gets it through `ScreenHead`, `PageHeader` or `CareHeader`; they draw into the bar through a portal, so the bar never scrolls away and the main action is in the same place on every page. A screen inside a workspace that already has the bar (the Games views) keeps a section head with an h2. A screen drawn on its own (a test) draws the bar where it is written.
- **Buttons:** Look again (or Check again) is the page's action on the card screens. The one-filled-button rule still holds: it is filled when nothing else on the page is, outlined when the summary panel has the next step.
- **Games:** the two views are a segmented control (a real tab list: arrow keys, Home and End); Add games and Update my games are secondary buttons in the bar's action slot, pressed while their screen shows (pressing the pressed one goes back to the card's games). Update my games carries the count. The list fills the content area, so the list's own scrollbar is the only one.
- **Status bar** (`StatusBar.tsx`, fixed under the whole window, 2 rem, 13 px): the chosen card and its room ("SWITCHTEST 41.2 GB free of 62.5 GB", a lock for a look-only card), when the card was last read ("Card read 3 minutes ago"), whether the online sources were asked ("Online sources asked 3 minutes ago" or "Online sources not asked, saved answers from 3 minutes ago"), the loading strip of whatever is being read, and on the right what runs in the background ("2 jobs waiting", "Updating game names", else "Ready"). It is built only from what the app holds (the chosen card, the look the shared store keeps with its age, the waiting-list count, the names list's busy flag); it makes no engine call. The ages count up every 30 seconds. While a strip is shown the quieter facts step aside. The same two lines no longer appear on the pages (`CareFresh` draws nothing inside the frame).
- **No layout shift:** the loading strip (`LoadingStrip`: "Looking at SWITCHTEST", "Reading your games") is drawn in the status bar's activity area with its 2 px meter along the bar's top edge, so it appears and goes away without moving the page; the page bar's slot keeps its height while a screen loads. Outside the frame (the tests) the strip is one line above the rows as before.
- **Sizes:** the sidebar's whole list, Settings and Help included, fits a 760 px tall window without scrolling (rows are 2.25 rem). The content is left aligned and fills the width (no centred column); card screens grow to 64 rem. No page scrolls sideways: the content clips rather than scrolls at its minimum (the window's minimum is 1180 by 760).
- **Slots:** `ShellSlotsProvider` (App.tsx) gives the two elements to draw into; a screen never needs to know about them.

## 7c. Native behaviours (2026-12-23)

The app should behave like a program, not a page. These behaviours live in `src/components/native/` and `src/lib/native*.ts` and are switched on once by `NativeBehaviours` (mounted in App.tsx).

- **Context menus.** Right click, the menu key or Shift+F10 on a focused row opens a menu (`role="menu"`): arrows, Home, End, a letter jumps, Enter or Space runs, Esc closes and focus goes back to the row. It never leaves the window (it slides back or opens above the point). An item that cannot be used stays in the menu with its plain reason under it; a dangerous one (Remove) is marked and only opens the same review as the button. The menu is on game rows and cards (On your card, In your folders), Homebrew rows, library folder rows and the file rows of a folder's contents. Every action in a menu already existed: open details, update, install again, move, add to the card, open the folder, look through, rename, pause, copy name, copy path, leave alone, remove. The browser's own menu is cancelled everywhere except in text fields.
- **Choosing rows.** Click opens; Ctrl (Cmd on a Mac) click flips one row; Shift click adds the run from the last row touched; Ctrl+A chooses all; Space flips the focused row; Shift with an arrow extends; Esc clears. Arrows, Home, End and Page keys walk the rows (a list is one tab stop). Enter does the row's own next step; Delete starts the existing removal review for the chosen rows (it never removes by itself). The Select buttons stay. Nothing is chosen on a card the app may not change.
- **Drag and drop.** Dropping game files or a folder on the window shows a calm overlay "Drop games or a folder to add them"; the overlay never appears for anything the app cannot use. A drop opens a window that says what will be added (the dropped folder, or the folder a dropped game file is in; nothing is copied), then adds it to the folder list the same way "Add a folder" does and offers "Look for games". It is ignored while another window is open and does nothing in the browser preview.
- **Remembered state.** Games sort and filter, the Homebrew filter and the library grouping are remembered per kind (`ssm.ui.<name>.v1`; storage that is blocked just means nothing is kept). A remembered filter that matches nothing today is not applied. Each screen's scroll position comes back when you return to it on the same card. The window size is restored at start (never smaller than the least, never bigger than the screen).
- **Shortcuts** (also in the help window, `?`): F5 or Ctrl+R look again on the current screen (the same as its Look again button; the webview's own reload never runs); Enter open or do the next step; Space choose; Ctrl+A choose all; Delete remove (opens the review); Shift+F10 or the menu key open the menu; Ctrl click choose one; Shift click choose a run. A tooltip on the control that does it shows the key.

## 7d. Check my games (2026-12-23)

"Make sure the installed games are not bad." One read-only check of every game on the card: each file is read and compared with what it should be. It changes nothing, takes about a minute for 5 GB, and is never started by itself.

- **Where it is offered.** Games > On your card (a quiet "Check my games" in the panel header, where the duplicate "Add games" was; the right-click menu "Check this game"; the game window's "Check this game's files"), My SD (the Games tile), Card health (a button on the "Whether a game file is damaged" item under "Could not check") and the command palette ("Check my games", which goes to Games and opens the same window). Every place opens the one flow in `GamesCheck.tsx`.
- **The flow.** Before: what it does ("It only reads. Nothing on your card is changed."), how many games and GB, about how long, and "Start the check" (the one filled button) with "Not now". Running: the usual progress panel with the game being read, "N of M games checked", GB done, time left and Stop (stopping is safe; the window cannot be closed by accident while it runs). Result: a summary (all good, or "N games need a look. Your other games are fine."), the games that need a look first, the good games collapsed, a note that archived games were not checked, and "Check again" (quiet) with "Done" (filled).
- **A game that needs a look** shows its name and version, a pill (Damaged files, Missing files or Could not read) and the three parts: what happened, what is still safe, what to do. "Files that do not match" opens a short list of the files. "Add it again" and "Remove this game" only open the existing Add games review and the Remove flow; nothing changes until the owner says so there. When the app may not change the card's games (games it cannot reach), the buttons are replaced by a note that the card cannot be changed from here.
- **Stopped and errors.** A stopped check shows no partial result (the engine ends it as Cancelled), only "You stopped the check. Nothing on your card was changed." with "Check again". An engine error uses the usual three-part panel with "Try again" and "Done".
- **Remembered line.** After a check of the whole card the app keeps a short summary per card (`ssm.ui.gamesCheck.v1`, a few lines of text, no file names): "Games checked 3 hours ago: all good" or "...: 2 games had damaged or missing files". It appears under the Games summary, in the My SD Games tile and, when the last check was good, as "Your game files were checked" among the good findings in Card health. A card that was never checked shows nothing (no nagging); Card health lists it under "Could not check", never as a problem. A check of one game or a few games is not remembered.
- **Words.** Plain words only; the screens never say hash, NCA or SHA. Every string is `gcheck.*` in `src/locales/en.json`.
- **Preview.** `?mock=1&gamescheck=good` makes the mock check find nothing wrong (the default finds one damaged extra and one incomplete game); `&health=nothashed` lists the "Whether a game file is damaged" item in the mock Card health.

## 7e. Fixes for what Card health finds (2026-12-23)

A finding the app can fix by itself has one real button in its own card; a finding it cannot fix says what to do, as before. The engine decides (`fix_kind` on the finding); the screen never guesses from a finding's text.

- **Four fixes.** *Empty folders on the console storage* ("Remove 110 empty folders": the existing tidy flow), *Empty folders on the memory card* ("Remove 25 empty folders"), *Signature patches* ("Remove the old signature patches") and *Archived games* ("Review the 46 archived games": it opens the archived list on Games, section 7f, and removes nothing by itself). The label names what goes and how many; it is never "Fix it".
- **Weight and place.** Each is a secondary button inside the finding's card (the screen's one filled button rule holds: with fixes on offer the page has no filled button and Check again is quiet). There is no "fix everything" button: one thing at a time, each with its own review. Nothing is shown when the card may not be changed (a look-only card, or games the app cannot reach for the leftover entries), or when the finding has no fix.
- **Say before, show after.** The memory card's folders and the old patches open the care change flow (the one My SD and Homebrew use) with `tidy: ["empty_folders"]` or `["static_patches"]`: a read-only plan first ("This takes the old signature patches off the card.", the steps with the engine's names and counts, what stays, that everything is saved first and Undo puts it back), nothing is written until the confirm button (named for the fix) is pressed, then the result ("Done. Your card is tidier.", what was taken off, Undo). The old patches say what stays in plain words: "Your other patches, such as bluetooth_patches, stay." (names from the plan's own list of what stays; "Your other patches stay." when it lists none). The leftover entries open the existing removal review (a checklist of the games by name, "Only the console's leftover entry. No game files are left.", then the confirmation); before pressing the button the finding says: "The console will stop listing these games. To play one again, install it again. Your saved progress is kept." (the removal keeps tickets and saves, which the review repeats).
- **Refusals.** The engine's refusal (sys-patch is not installed so the static patches stay; the folders belong to a console-storage-only card) is the usual three-part panel inside the flow; nothing was written and the finding stays.
- **After a flow.** When a flow that changed the card ends (or its Undo), the health report and the sidebar's card line are read again, so a fixed finding goes away and an undone one returns.
- **The sentence about folders no fix covers.** The old "The other 25 are on the memory card and stay" is gone: every empty folder the engine can remove has its own button. When some are covered by no fix (`found - removable - removable_on_card`), one quiet sentence under the console's button says how many ("The clean-ups leave 12 other empty folders alone."); with none left, no sentence. Make room's Empty folders row says where the others are removed ("4 of the 6 can be removed here. 2 more are on the memory card: Card health removes those.") and never that they stay when Card health can remove them; an older engine that does not count the card's folders keeps the older sentence.
- **Files.** `FindingCard.tsx` (the card), `useHealthFixes.tsx` (what each button opens), `healthFixModel.ts` (the pure rules), `src/views/care/CareTidy.tsx` (the tidy words in the care flow), `src/api/mockHealthFixes.ts` (the mock engine: 2 folders on the memory card, `es_patches` and `nfim_ctest` to remove, `bluetooth_patches` kept, the archived games of the test card). Not proven against the real engine or a real card yet.

## 7f. Archived games, listed and brought back (2026-12-23)

The owner's request: the 46 "leftover entries" of Card health must not be purged blind. The person sees the games, clears them one by one, and can bring a game back from the game folders (the network share) with its update and add-ons.

- **A list, not a purge.** The Archived chip of "On your card" shows a list (rows, not the cover grid): art, the name (the console's cached name, else the short stand-in "Game 0100...A000"), what the console remembers in words ("The console remembers the game, an update (Release 3) and 3 add-ons."), where the entry lives (memory card or console storage) and what the game folders hold. The old "Clean up archived games" button is gone.
- **Library status per game, from one question.** One library list compared with the card and one folder read answer for every archived game (an archived game is not installed as far as the library is concerned, so the card comparison lists it with the parts "Add" would bring and their size). Never one call per game; the selection call runs only when an install starts. The words: "In your game folders: the game, its update and 3 add-ons (7.40 GB)" with "Found in NAS-Games."; "the game and 1 of 3 add-ons" (and "Not there: 2 add-ons."); "the game and an older update (Release 1)"; "Your game folders only have an update (Release 2), not the game itself"; "The game's file in your game folders is damaged, so it cannot be used"; "Not in your game folders" (with "could not be reached just now, so it may be there" only when a folder did not answer); "Your game folder 'X' cannot be reached right now"; "Your game folders have not been looked through yet" with "Look through my folders" (the existing look-through); "You have not chosen a game folder yet". If the list was cut short, a game not in it is "could not look", never "not in your folders". No count is claimed while the folders have not answered.
- **Two quiet actions per row.** "Install again" (open only when the folders hold the game and can be reached; the game, the newest update and every add-on) and "Remove entry" (danger tone, the existing removal review for that game). Both, and the checkboxes, are hidden on a look-only card or when the app cannot change the games. The screen keeps its one filled button rule.
- **Choose several.** Select all, "Install N again" (only the chosen games the folders hold; one sentence says how many stay as they are) and "Remove N entries" (the removal review lists every name).
- **Bulk install.** One flow: one review that lists every game with its parts and the total size, one apply with the usual progress, one check afterwards. The engine plans one storage at a time for games that are not on the card, so games whose entries live in different storages go in steps, the memory card first ("This takes 2 steps: the memory card first, then the console storage."); each step has its own review. Undo is offered after a step; going on to the next step ends the offer for the earlier one.
- **The panel of an archived game** has the same status line and the same two actions; "Install again" is always open there, so an unavailable game explains itself in the usual three parts.
- **Card health.** The finding's button is now "Review the 46 archived games" (secondary). It opens Games with the Archived list on, through a small request (`src/lib/gamesIntent.ts`), and removes nothing. The finding's technical details list the games by name (the short stand-in for an unnamed game, capped with "and N more"). The engine's text stays.
- **Not proven yet.** Only the mock engine ran; the real `libraryList` comparison for an archived game, the bulk install against a real card and the second step's behaviour are unverified. A future `application_ids` filter on the library list would shrink the one read (today it returns the whole library, up to 5000 rows).

## 8. Visual design system (the rules the CSS follows)

The app should look designed by a person for one job: looking after a game library. Calm, content first, closer to a good file manager or media
library than to a dashboard template. Everything below is enforced where it can be: `npm run styles:check` fails on a colour written anywhere but
`src/styles/tokens.css`, on a `var(--x)` that is not defined, and on a stylesheet over 500 lines.

### 8.1 What changed and why (the reviews that started this),The first version looked "AI built": nested rounded cards inside rounded cards, a navy gradient with a blue glow, glassy surfaces, big initials as art. The first,clean-up (2026-11) answered with a flat, text-only look: warm grey, one blue, hairlines, divider lists, no icons. The owner's next review (2026-12-01) called it,"terrible, not premium designed, dev built, 7/10": no identity, monotone, a text-only sidebar with a tiny bar for the card, long paragraphs at body size, plain divider rows with,small wrapping buttons, a dark palette that was the light one inverted, "Not read" with a stray "Look closer" that read like an error.,**Phase A of the premium pass** (tokens, shell, kit, My SD, Homebrew, Firmware) answers with: an indigo identity and two separately designed palettes; the card as an,object in the sidebar; an icon per destination; cards only where the content is a card (a thing to look after, an area of the card, a step); a real type scale; and one,button hierarchy. The rule of thumb stays: if removing a border, a fill or an icon loses no information, it was decoration, and it goes. **Phase B** (2026-12-01: Games, Card care, the plan, result and error dialogs, Settings, Help, first-run setup, the wizard rail, narrow rows) brings every other screen onto the same kit; section 8.10 says what was built and what is still weak.,
### 8.2 Tokens (`src/styles/tokens.css`)
- **Two designed palettes**, light and dark, each chosen on its own (not one inverted into the other). Identity (2026-12-02): **warm stone and graphite neutrals with one restrained blue**; the earlier indigo and slate-blue family was dropped as a common SaaS look.
  Light: warm paper page (`--bg` #f4f1ea), a slightly deeper sidebar (`--sidebar` #ebe7de), near-white cards (`--surface` #fdfcf9) told from the page by a hairline (`--border` #dcd7cb), no card shadow (`--shadow-card` is none), graphite ink (`--text` #201e1a, `--muted` #5a554b),
  one accent (`--accent` #1b5cab, hover #134a8e) with its soft fill (`--tint` #e1eaf6). Dark: warm graphite (`--bg` #171614, `--sidebar` #12110f, `--surface` #201f1c, `--raised` #2a2825); **elevation is lightness**; the accent is a light blue (`--accent` #8db6f2) with dark text on it (`--accent-on` #0b1d38).
  Blue is a highlight only: the primary button, the selected chip or row, links, the focus ring, an "update ready" mark. Status is calm and told apart by a mark and words as well as colour: good is a moss green (#2b6a3f / #7cc795), watch is an amber (#7c5000 / #e8b659), problem is a brick red (#ad2f26 / #f4968b), each with a tint and an "on" colour.
  Everything else is hairline `--border`, the edge of a control `--control-border`, quiet fill `--sunken`, `--art-bg`, skeleton and eight earthy series colours. The theme is always one of the two (`data-theme` on `<html>`), chosen by the person or by the operating system (`src/theme.ts`, applied before the first paint; "follow the system" is the default).
- **Contrast is a test, not a promise** (`src/styles/contrast.test.ts`, run by `npx vitest`): it parses `tokens.css` and fails for either palette when a text colour is under 4.5:1 on any surface
  it is used on (text, muted, accent, accent-hover, good, warn, danger and the three "on" colours), when a control edge, icon, focus ring or chart colour is under 3:1, or when a stylesheet sets a text
  colour on a background the matrix does not cover (or a text colour that is not a tested text token). Today (2026-12-02) the lowest text pair is 5.1:1 in light (accent on the art tile) and 5.2:1 in dark (muted on the tint); the muted ink was lifted on 2026-12-23 (light `#4f4b41`, dark `#bab4a8`) and is 6.9:1 or more on every light surface and 6.2:1 or more on every dark one; control edges are 3.3:1 or more in light and 4.1:1 or more in dark. There are no monogram colours any more.
- **Type scale** (system UI font, `rem` only; no web font is downloaded; one scale, in `tokens.css`; nothing is smaller than 13 px): caption 0.8125 (13 px: the status bar, counts, column labels), small 0.875 (14 px: secondary text you read, such as the line under the page title or a tile's detail), body 0.9375 (15 px), lead 1 (16 px: item names, the line under a panel title), section 1.0625 (17 px, 600), headline 1.25 (20 px, 600: the sentence in a panel, a big value),
  title 1.625 (26 px, 600, tracking -0.015em; a title that stands on its own, such as a dialog or the first-run screen; 24 px under 800 px wide). The page bar's title is the 20 px headline. Headings have tight leading (1.2 to 1.3); body 1.5. Weights 400 / 500 / 600 only: 600 for the title, headings, names and the primary button, 500 for labels, secondary buttons and status words, 400 for text; nothing is heavier than 600.
  The stack is `ui-sans-serif, system-ui, -apple-system, "Segoe UI Variable Text", "Segoe UI", "SF Pro Text", Roboto, "Noto Sans", ...`. Every number is tabular (`font-variant-numeric: tabular-nums` on the body), so sizes, versions and counts line up in a column.
- **Space scale** (4 px base): 4, 8, 12, 16, 24, 32, 48, 64 (`--space-1` to `--space-8`). Content padding 24 (`--content-pad`; 16 narrow); a section gap 16 to 24; a tile or card pads 16 to 24.
- **Shape:** two radii: 6 px (controls, rows, tags, chips) and 10 px (cards, panels, dialogs); `--radius-sm` and `--radius` are 6, `--radius-lg` and `--radius-xl` are 10. A pill shape is only for a toggle, a count and a dot. Shadows: only `--elev` for things that float (dialogs, menus, toasts, the Menu panel) and `--shadow-lift`; a card at rest has a hairline, never a shadow.
- **Size:** control height 2.5 rem (small 2, large 3), touch target 2.75 rem, item row 3.5 rem, icon 1.5 / 2 rem (the glyph alone), capacity ring 3.5 rem, sidebar 17 rem, page bar 4 rem (`--bar-h`), status bar 2 rem (`--status-h`), a My SD tile 8.5 rem (`--tile-h`), widest card screen 64 rem, reading width 46 rem.
- **Motion:** 120 to 200 ms, opacity and position only; all of it is zero when the person asks for reduced motion. Every `animation` and `transition` is written inside `@media (prefers-reduced-motion: no-preference)` and `npm run styles:check` fails otherwise. Loading has its own rules: section 8.8.

### 8.3 Component rules
- **Page:** the **page bar** (a fixed bar: the title at 20 px, one line about the card, the page's actions on the right; "App frame (2026-12-23)"), then a **summary panel** (8.9). The freshness lines live in the status bar. Filters are one search box and one row of chips. Sections are a heading with its count and the cards under it.
  hairline above; a card exists only where the content is a card (a picture tile, a dialog).
- **Buttons:** three levels and danger (`Button`, 8.9). Exactly one filled **primary** per screen section (the next step); on a card screen that is the panel's button, and **Look again** is the filled one only when the page has nothing else to press. **Secondary** is outlined; **quiet** has no edge at rest (an icon or a short word) but a visible fill when hovered, pressed or focused, and is never accent coloured or underlined, so it cannot be mistaken for a link (2026-12-23). Only a real hyperlink (an external web address) is underlined and blue. Danger is red and only for removing, never the default focus (the confirmation focuses "Keep it"). A button in a row or a tile is a small outlined secondary (a quiet button in a tile is drawn the same way). The page's main action sits in the page bar on every page, in the same place. A label is a short verb that never wraps ("Update", "Update all 3", "Read it"); the long sentence goes in the panel text. Heights are fixed (2, 2.5, 3 rem). Disabled buttons are grey with muted text and say why where it matters.
  the default focus (the confirmation focuses "Keep it"). A danger button is solid only in a footer bar or dialog where removing is the one thing the bar is for.
  A button in a row of results is secondary. Disabled buttons are grey with muted text and say why on hover where it matters.
- **Action bars and rows of controls (2026-12-20):** in a footer bar every button has one height (`--target-min`) and one padding; the quiet and secondary choices are **outlined** buttons grouped on the **left** (`bar-secondary`), the ONE filled primary is on the **right** (`bar-primary`); a text-only button (`btn-ghost`, `btn-quiet`) is for a tertiary link inside a sentence or a row, never a choice in a bar (the footer gives it an edge if one slips in). In a toolbar row the search box, the sort select, the List / Pictures toggle and the Select button all have `--control-h`, on one centre line. A list row that has a per-row action and a state keeps both in **one fixed right column**, so rows line up (Add games, Where from). Tests: `actionBars.test.tsx`, `styles.test.ts`.
- **Cards and lists (2026-12-02):** a thing you can look after (an app, Atmosphere, a start-up entry) is a **ruled item row** (a hairline above it, no box, no shadow, no tinted tile); an area of the card is a **stat tile** (a real tile since 2026-12-23: surface, edge, hover, pressed and focus states, the whole tile leads to its page); a step is a **step cell**. Only the summary panel, a dialog and a finding or plan card keep a box. Phase B: a game is a row inside one card (a long list is windowed, so the card is the scroller) or a picture card; a finding is a **finding card**; an undo entry is a **timeline entry**; a setting is a **row inside a settings card**. No card inside a card, except a picture card on the page and the rows of a list card.
- **Status:** a **status mark** (a small icon and two or three words in the status colour, no fill and no pill shape; never colour alone): "Up to date" (good), "Update ready" (accent: something to do, nothing wrong), "Check this one" (warn), "Needs you" (danger), grey for information ("Not on card", "Not read yet"). At most two marks per row or tile. A version change is plain text, "1.12.1 -> **1.12.2**".
- **Sidebar:** the brand, the **card tile** (the chosen card as an object: capacity ring around a memory card picture, its name as the picker, "41.2 GB free of 62.5 GB", a health chip, a "Look only" chip), then one row per destination with an icon (My SD, Homebrew, Firmware, Games; the Card care group: Make room, Card health, Backups and undo, Clone card with a "Preview" tag; the Waiting list while something waits), Settings and Help pinned to the bottom. The current page is a lifted row (the card colour with a hairline) with an accent icon and bold text (`aria-current="page"`). No label wraps. Under 800 px it is a top bar with a Menu button that opens the same list as a panel over the page.
  Settings and Help pinned to the bottom, the logo small.
- **Flows:** a stepper (numbered, the current step underlined), one column, a footer bar that stays at the bottom of the window or panel with Back on the left and the one
  primary on the right. The space bar, the plan review and the confirmations carry safety, so they stay and are styled quietly.
- **Confirm labels:** a button that confirms a change names the act and its object ("Move Castle Builders", "Update Magic Library", "Remove 2 games", "Remove 4 empty folders", "Run these jobs"). Never "Do it", "Fix it" or a bare "Delete"; "Try again" is for a retry only (`src/locales/copy.test.ts` and `PlanReview`'s required `confirmLabel` keep it so).
- **Drawers:** the close button, Escape and a click on the background are unavailable while a job is putting files onto a card (`Drawer locked`); nothing offers a way out that does not work.
- **Toasts:** they wait while the pointer is over them or focus is inside, last longer for longer text (never under 6 seconds), and an error stays until it is dismissed.
- **Windows High Contrast:** under `forced-colors: active` the focus ring is a real 2 px `Highlight` outline (box-shadows are dropped there), controls keep an edge and the current page is underlined (`base.css`).
- **Window title:** one product name ("Switch SD Manager") and `document.title` is "<Screen> - Switch SD Manager" (`src/utils/pageTitle.ts`). Sidebar section labels (Games, Card care) are plain text, not headings.
- **Feedback:** errors are a three-part block with a left rule (what happened, what is still safe, what to do), calm kinds (cancelled, busy, protected) in grey; the undo bar is a
  green left rule; toasts float bottom right and never hold the only copy of an important message.
- **Space map:** eight quiet series colours (`--series-1..8`), 2 px gaps between segments, the legend carries names and sizes; "other" is grey and free space is empty.
- **Art:** the game's own icon on a neutral tile; with no icon, a generated tile: the first letter on a gradient chosen by the name (a glyph for Atmosphere and Hekate); apps and boot entries the same (owner direction 2026-12-20, 8.5). The name is always written next to the art, so art is decorative to a screen reader.

### 8.4 Layout and long lists
- My Games fills the content area (the page itself does not scroll) and scrolls only its list; the page bar and toolbar stay put, so there is one scrollbar. The list and the grid are hand-windowed (only what is on screen is drawn: a test
  keeps 1500 games under 60 nodes); every height is measured in `rem` so the windowing still fits when the text is larger.
- List columns collapse by the list's own width (container query), not the window's: version moves into the name line first, then the place; nothing is dropped.
- Narrow windows (800 px and below): the sidebar becomes a top bar with a **Menu** button; wizard steps show the current step only; findings stack.
- Text scaled to 200% (the root font size) keeps every row and button readable: sizes are `rem`, the sidebar grows with the text.

### 8.5 What not to do
- No new colour, radius, shadow or duration outside `tokens.css`; no `style={{ ... }}` for decoration (layout helpers only).
- No card inside a card, no panel around a heading, no glow, gradient or frosted glass anywhere except the progress ring and the generated art tile below (the summary panel has none; the loader's aurora was removed), no tinted rounded tile behind an icon (the glyph stands alone, 16 to 24 px), and **Owner direction 2026-12-20 ("all graphics premium") overrides the old no-initials rule for art only**: a picture-less game, app or boot entry gets a generated tile (a gradient from one of the six coloured series tokens chosen by its name, and its first letter or a glyph; `kit/artTile.tsx`, `art.css`), never a flat placeholder, no pill-shaped status or version chips, no badge soup (a row shows its status mark and its version, nothing else), no stepper drawn as a pill track.
- An icon needs a job: a destination, a status, an area of the card. No decorative icons in running text, no `role="button"` on a `div`, no clickable `article`: native controls only.
- No second primary on a screen; no red button that is not about removing; no danger button as the default focus.
- No hard-coded user-facing text in a screen (every string is in `src/locales/en.json`); no layout that assumes English length.
- No change of behaviour for the sake of looks: plans, confirmations, the space check and the undo bar stay exactly where the contract puts them.

### 8.6 Quality pass: what was found and fixed
Checked on the screens in mock mode (`npm run dev`, `?mock=1`; the older tool screens get demo data from `src/api/devTauriShim.ts`) in light and dark, at 1280x800, 900x600 and 600 wide, with the root text size at 200%, and with the keyboard (tab order, focus ring, Escape, Enter). The reduced-motion rule (`tokens.css`) was reviewed in the code and not toggled in the preview; screen-reader output was checked through the accessibility tree and the tests (names, roles, live regions), not with a real screen reader.
- The six older tool dialogs and two confirmations in Apps were plain `div`s: no dialog role, no focus trap, no Escape, focus not returned. They now use `Modal`.
- Apps: each card was a `role="checkbox"` article containing a button (nested interactive, unusable with a screen reader); now a real checkbox with a name.
- Sources: a `label` wrapping a `role="button"` div and four buttons; delete and bulk delete acted at once with no question. Now a proper list row, a named checkbox,
  named icon buttons, and a confirmation that names what goes.
- Settings: "Reset manifest" acted at once; it now asks first and says what it does and does not touch.
- Hard-coded hex and `rgba()` colours in six tool screens (white text on a light theme, a black canvas, green and red status backgrounds) became tokens; inline radii of 12 to 28 px became 6.
- Several rows with a primary button each (Updates, App Store, utilities, Dashboard card selection) now have one primary per screen; the active card choice is `aria-pressed`.
- The list never fit at 900 px (a horizontal scrollbar hid the status column); columns now collapse by container width.
- A sticky footer bar stopped short of the window edge because the page padding was in the way; it now reaches the edge.
- Row and tile heights were fixed in px, so large text overlapped rows; they are `rem` now and the windowing reads the real root size.
- The "Skip to the main content" link came after the whole sidebar in the tab order; it is now the first stop.
- The theme was dark only and saved to the workspace; it now follows the computer unless the person chooses.
- A native `<select>` replaced the three big card chips; it is one tab stop with a label, and says "Look only" in words.

### 8.11 The Boot menu screen (2026-12-01; `src/views/boot`, `src/styles/boot-menu.css`)
Built on the phase A and B kit with nothing new in it: a `SummaryPanel` (the entry that starts by itself, or what needs a look; the one filled button only for a card with no entries or no Hekate, otherwise Look again is the filled one), `ItemRow`s for the entries (the card's own `bootloader/res` picture or a plain glyph tile, a kind status mark, "Starts by itself" or "Will not start", move up and move down as plain buttons so the keyboard reorders (a move is written at once, with one line "Moved CFW - SysNAND up" and a quiet "Put it back"; a plan with a warning still opens the review; a bin button on the row removes an ordinary entry the same way, with one line "Removed CFW - SysNAND from the menu" and the same "Put it back", while the entry that starts by itself, the original firmware and the last way to start still open the review first; 2026-12-03), Change), one compact timing row ("Starts by itself [entry] Waits [3 seconds]", two small selects, no prose; 2026-12-02), three ruled rows for "Add a way to start your console" (the original firmware shows its fuse warning and has no default checkbox; a way that cannot be added says why under it), and two `Fold`s (the Before, Doing it, After track was removed on 2026-12-02). A change opens one drawer: "Before you confirm" (the sentence, what will change, the menu afterwards, warnings and refusals in three parts, what stays exactly as it is, Undo), the work, "After: done and checked" with the Undo bar, or the three-part error; the confirm button names its act ("Add CFW - SysNAND 2", "Remove CFW - emuMMC", red). A card with no Hekate is an `EmptyState`-calm panel with a way to Homebrew, never an error. Checked in the browser preview (mock engine) in light and dark at 1280 and 375 px, screenshots in `scratch/ui-review/boot-menu/` (git-ignored); not checked with a screen reader.

### 8.11b Your own files (2026-12-03; `src/views/own`, `src/styles/own-files.css`)
One tile on My SD, after Games: one plain line from the engine (what is in your folder and how it sits on this card), one filled button ("Put my files on the card", or "See the files that differ" when nothing is missing) and one quiet button ("Keep my card's files in my folder"). The panel is the usual shape: "Before you confirm" with the folder by kind, a tick that appears only when some files differ, "Left out" in three parts, "Undo is available", then the work, "After: done and checked" with Undo, and the three-part error. A card the app may not change gets the line and the quiet button only. Strings are the `ownfiles.*` keys; there is no "Advanced".

### 8.12 Plug in and go: the combined update and "Put my emuMMC back" (2026-12-02; `src/views/care`, `src/views/backups`, `src/components/kit/StageStrip.tsx`)
Built on the phase A and B kit; one new kit piece. **`StageStrip`** is the shared progress for a change with long steps: the stages as a short list (the finished ones with a check, the current one marked, never going back), the sentence for the stage with the engine's own bytes or files beside it, one bar, a quiet clock ("3:12 so far."), "About N minutes left." only when the counts allow a guess (at least 3 percent and 20 seconds in; rounded up; "Less than a minute left." near the end), and ONE line about stopping: the secondary **Stop** button where the engine looks for a stop, otherwise a sentence that says the step cannot be stopped part-way and why it is safe ("This step only reads your card, so nothing is at risk..." / "Every changed area is saved first, so nothing is lost. Please keep the card plugged in."). The care change uses it for Downloading, Checking, Placing and, on the emuMMC route, **Updating the emuMMC**; the restore for Comparing, Preparing, Writing and Checking.

* **The combined review (My SD "Update all", Firmware)** is the existing plan dialog with one sentence for everything ("This updates 3 things and updates this card's emuMMC to firmware 23.5.0, offline (380 MB)."), the steps in the order they are applied with the emuMMC last, the order warning ("if it stops, the card still starts on the old firmware with the new start-up files") in the warnings block before the confirm, and ONE confirm. The result adds the firmware as its own row ("Written and read back"), and one Undo whose text says it covers both; after the dialog is closed the My SD bar names the firmware version it put in. A partly finished update shows the engine's three parts and the one primary button **Plan the firmware again** (never "Try again": the files are already on the card).
* **Put my emuMMC back** is now part of the one **Backups** screen (section 3.9; 2026-12-02): the comparison, the four-stage work, the card's name typed and "After: done and checked" are as described here, the guard and the extra tick are new, and the Undo bar became a quiet "Put it back as it was".
* **Calm states, no buttons that do nothing:** no backup (the sentence names the folder and says what to put there), none that fits this card, a card with no emuMMC, the look-only main card (the banner says why; the row buttons are disabled).
* **What is still weak:** the review for a combined update is long at 375 px (every step is a card); the stage list wraps to two rows in the side panel; the restore's three-step track repeats what the review says. The three-part error in a side panel used to lay out in three columns at a wide window (one word per line); it now stacks (`dialogs.css`). None of this was verified in the native window or with a screen reader.

### 8.13 The "hand-made" look pass (2026-12-02; owner review of the real card SWITCH2)
The owner said the app still looked AI made: too much indigo and blue, an icon tile on every row, monogram letters as art, cards inside cards with shadows, gradient washes, pills everywhere, soft wordy copy. The answer, in order of effect:
- **Palette and type:** section 8.2 (warm stone and graphite, one blue, calm status colours; a tighter 26 / 20 / 17 / 16 / 15 / 13 px scale with nothing heavier than 600; tabular numbers).
- **Patterns removed:** the tinted rounded icon tile (icons are bare glyphs now); monogram art; the summary panel's gradient wash and filled icon tile; the loader aurora; the onboarding gradient and filled icon block; card shadows; boxed item rows and stat tiles (now ruled lists); pill status marks and version chips; the pill stepper; the blue numbered circles in Clone (now outlined); the Boot menu's three "add" cards (now ruled rows); the Boot menu's Before / Doing it / After step track; radius sizes (two now).
- **Wording:** "System software" is now **Firmware** everywhere (nav, titles, copy, CLI and MCP help, docs; command names, ids and JSON fields such as `system_software` are unchanged). The persisted description of an emuMMC firmware change in an undo file still begins "system software" because `delta_purpose` reads it back; it is not shown as a screen name. The copy diet cut about 390 strings (soft words, repeated hints, long explanations).
- **Boot menu timing:** one compact row, "Starts by itself [entry v] Waits [3 seconds v]", no prose. A choice asks for the usual plan; nothing is written until it is confirmed.
- **Firmware page:** the headline, one short status line and the one button; three plain facts (On the card, Newest you can use, Newest released) under a hairline; one small "What this does" fold holds the explanation and the checks.
- **Not changed in that pass:** Settings, Boot menu move behaviour, Make room and Clone card layouts; the next review changed them (sections 3.5, 3.9a, 3.12, 3.13).
- **Checked:** the mock preview (`?mock=1&card=switch2`) in light and dark at 1280 and 390 px wide, by eye on screenshots; contrast by `contrast.test.ts`. Not checked in the native window or with a screen reader.

### 8.14 The keyboard layer and on-demand screens (2026-12-09; `src/components/palette`, `src/lib/shortcuts.ts`, `src/lib/commands.ts`, `src/views/lazyScreens.tsx`, `src/styles/palette.css`)
Adapted from NXVault's command palette and loading work, rebuilt on this app's own kit, strings and tokens (nothing copied that is not general-purpose; no library or card-write behaviour).

- **The command palette** (Ctrl, or Command on a Mac, + K, also from a text field): one box, "Type where you want to go". Typing a few letters finds a screen (also by what it does: "hekate" finds Boot menu, "space" finds Make room), a card to show ("Show SWITCHTEST", only when there is more than one), the colours, or the shortcuts. Arrow keys move, Enter goes, Esc closes and gives focus back; after a screen is chosen, focus is at the top of the new screen. With an empty box the last few choices come first.
- **It only moves around.** The foot of the palette says "This only moves around. It never changes a card." Every command opens a screen, chooses which card the screens show, picks the colours or opens help; none reads a card's files, writes anything or starts a job (a test keeps the list that way). Anything that changes a card still goes through its own screen, plan and review.
- **Shortcuts** (one registry, `src/lib/shortcuts.ts`; the handler, the "?" window and the palette hints are generated from it): `?` the list, `/` the search box of this screen, `g` then a letter for every screen (My SD m, Homebrew h, Boot menu b, Firmware f, Games g, Make room r, Card health c, Backups k, Clone card l, Waiting list q, Settings s, Help ?). A small hint lists what can follow while `g` waits. Single keys wait while a person types in a field or any window (a drawer, a question, setup) is open; only the palette key works from a field, and never over a question.
- **On-demand screens.** My SD loads with the app; every other screen is its own file, fetched when first opened and warmed one at a time while the app is idle after start (skipped in tests). A placeholder shows only after 140 ms, so a screen that was already fetched never flashes one. The one file of 978 kB became several: the screens (above), the mock engine (141 kB; `main.tsx` loads it only for the browser preview and `?mock=1`, so an installed app never carries it) and third-party code in its own `vendor` file (React, icons, the Tauri bridge; it changes rarely, so it is cached apart). The largest file is now 245 kB and the build prints no size warning (nothing was silenced; `chunkSizeWarningLimit` is untouched).
- **Not taken from NXVault, on purpose:** its navy and teal palette (this app has its own Brand Guide and tokens), its boot splash and skeleton motion (this app already has the loader system, section 8.8), and every library, rename and cleanup feature (library tools stay in NXVault; `docs/DESIGN_SD_CARE.md` section 27, decision 6).

### 8.15 The all-screens review (2026-12-10; Make room, loaders, small buttons)

Every screen was looked at in the browser preview at the app's smallest window (1180 x 760) and swept for accessibility with a script (controls without a name, inputs without a label, duplicate ids, heading-level jumps, positive tab stops, click targets under 24 px). Findings and fixes:

- **Make room, Leftovers** listed facts ("Files nothing uses, 900 MB") with no next step. It now says in one line that nothing is removed from this screen and that Card health shows each one and fixes the safe ones, with one button, "Look in Card health", that only moves there (`openHealth`, the same pattern as `openHealth` on My SD). The app still removes nothing from Make room that it did not before.
- **Heading order**: the loading strip and the loading panel (`LoadingStrip`, `LiveLoader`) were an `h3` straight under the page's `h1`; they are `h2` now, with the same look (explicit line height and letter spacing in `loader-strip.css`, `loader.css`).
- **Click targets**: the small "Leave this one alone" line under a row's button was 22 px tall; it is at least 24 px now (`item-rows.css`). The 20 px checkboxes and radios sit inside whole-row labels, so the click target is the row.
- **Clean**: no unnamed buttons or links, no unlabelled inputs, no duplicate ids, exactly one `h1`, no positive tab stops, one `main` landmark, on all twelve screens (My SD, Homebrew, Boot menu, Firmware, Games, Make room, Card health, Backups, Clone card, Waiting list, Settings, Help).
- Not covered: a screen-reader listening pass and the native window (`Todos.md`).

### 8.16 Set up an empty card (2026-12-10; `MySdView`, `useCareScreen` `canSetUp`, `mockCareChange`)

Wireframe C of `docs/DESIGN_SD_CARE.md` is built. An empty card (kind `blank`, writable, never the main card) shows the hero "This card is empty." with the sentence of what setting it up does ("This will add Atmosphere, Hekate and the starter apps. It does not make an emuMMC (that is done on the console) and it does not format the card. You see the exact list first and can untick anything." No count here on purpose: the plan can leave an app out, and the review, not this sentence, gives the number) and ONE filled button, **Set up this card**; Look again steps back to a plain button (one filled button per screen, `primaries.test.tsx`). The button opens the same flow as Make this card current: plan (read-only), a review with a checklist where every row is an install and any can be unticked, one confirm, the staged work, the result with Undo; after the work the card is read again and is a Switch card. The read-only "Starter set" fold stays under the hero as the quiet list of what a starter card holds. On an empty card that may not be written (the main card), no button is offered and the older sentence ("Nothing to update yet...") stays. Not covered: the native window and a real blank card.

### 8.10 Phase B: what was built (2026-12-01)
- **Art with no picture** (`art.css`; superseded 2026-12-02, and again 2026-12-20 by the generated tile of `artTile.tsx`): a neutral tile with one glyph (a gamepad for a game, a package for an app, a power mark for a boot entry). The initials-and-six-colours monogram (`kit/monogram.ts`, `--mono-N` tokens) was removed. A real icon always wins.
- **Games:** a compact `SummaryPanel` (how many games on this card, size used, how many have an update or need a look, how many are archived; the primary is "Update N games" when something is behind, else "Add games"), search, sort, list or pictures, "Select games", and one row of `FilterChips` with counts (Update ready, Needs attention, Extra content, On the console, On the card, Favourites, Archived). The list is one card with sticky column labels; each game has a status pill (one in a picture card) and "Update" as its one action; a picture is a card with the art, the name, size and place, and a pill. Game library (In your folders): number cards (games found, not on the card, updates for the card; the last two are buttons that filter), the folder strip, chips instead of a filter menu, and one calm tag per row (never "Has everything" next to "Not on your card"). `Badge` is now the status pill everywhere (Queue, Health, Clone, Folders, Add games).
- **Card care:** Make room (summary of what can be freed with the one tidy button, three stat tiles, the space map, ideas as rows with their own Remove, leftovers), Card health (summary, three numbers, a finding is a card with a severity pill and the engine's three parts side by side, checks that passed in one calm list; Check again is outlined when a fix exists), Backups and undo (a timeline per card: a dot, what was done, when, a status pill and "Put it back" on each entry), Clone (a rail Source, Destination, Contents, Layout over the numbered sections, the one filled button last), Waiting list (rows with a state pill).
- **Dialogs:** the plan opens with "Before you confirm" and "Nothing changes until you press the button below", the items as cards, "what stays safe" as a green panel, and a confirm button that names the act and the count ("Update 3 things", "Add 2 things", "Apply 4 changes", `confirmWords` in `CareReview`). The result opens with "After: done and checked", one status pill per step, and an undo card ("You can undo this", Undo). An error is `ErrorParts`: a title ("That did not work", or "Nothing was changed" for a stop, busy or protected), then what happened, what is still safe and what to do, each with its own mark, side by side on a wide page.
- **Settings and Help:** grouped cards with an icon, a title and rows (name and hint left, control right). The theme is a picker of three live previews (System shows light and dark split diagonally; the previews are real palettes through `[data-theme-preview]` in `tokens.css`). Toggles are real checkboxes drawn as switches. Help has three answer cards, what each page is for, and Activity as a list with a pill per line and a chip per kind (with counts) to filter.
- **Rails and first run:** the wizard stepper, the setup steps and the clone rail are one design (a rounded track, numbered steps, the current one an accent pill, finished ones green). The setup modal's rows, found panels and badges follow the new shapes; the empty Games onboarding is one hero with three numbered steps.
- **Narrow rows (375 px):** the item row stacks (picture, whole name and sentence; version and status; the action under them) so the text is never cut to one line beside a button.
- **Look again:** unchanged rule, now also on Card health: it is outlined when the page has a filled button of its own, filled only when it is the one next step.

### 8.7 What remains
- **Current direction (2026-11-30):** My SD and the Games/Card care navigation groups exist. My Games and Game library are still separate destinations; the accepted next step is one compact Games workspace with **On your card** and **In your folders** views. See `BRAND_GUIDE.md` and `UX_AUDIT.md`.
- The older tool screens (Dashboard, Updates, Sources, Config, Apps, App Store, SSH, Utilities, Firmware, Logs) share the visual language but still carry hard-coded English text and
  some inline layout styles (`display:flex` and spacing, no colours); moving them to `t()` and to classes is the next clean-up.
- The first-run setup flow exists, but its steps were only checked in the unit tests and through the error state in the browser preview (the preview does not run the setup engine); the native Tauri first-run experience has not been audited. The UX audit also has not run the current GUI against the supplied real package share.
- Right-to-left layouts are not designed yet.
- The dark and light palettes were judged in the browser preview and by contrast numbers, not on every real display; check them on the console-side screens (gloss, low brightness).
- The picture grid has not been scrolled with a real 1000-game library on a slow machine; the windowing is unit tested and uses the same code as the list.

### 8.8a The long-job panel (2026-12-20; `JobPanel`, `jobModel.ts`, `ProgressRing.tsx`, `job-progress.css`)

Owner review: the install animation was a small grey orbit with "0 of 3" and no real progress. One panel now serves every long operation (`JobProgress` for the game flows, `StageStrip` for the care stages). It draws only what the engine sent, in three honest modes: **determinate** (real byte, file or item counts, or numbered steps plus the counts of the current one: the ring fills smoothly, never goes backwards, the percentage is in the centre in tabular digits), **stepped** (only the adapter's numbered steps: a segmented ring and "2 of 3 steps", no percentage) and **waiting** (nothing known: a turning arc and the time so far; never a made-up percentage). Speed and time left are computed from real samples as they arrive (15 s window, at least 1.5 s apart, three samples, 3 percent done) and shown only then. Steps of a known job are named up front (install 3, remove 4, move 4). A done screen opens with the check burst (`DoneBurst` beside its heading, `DoneMark` in a summary panel). The screen reader hears one polite line at 25, 50, 75 and 100 percent and at each new step. Motion is a gradient sweep, a soft glow and one settle, only for an alive panel inside the no-preference query; reduced motion gets the still ring with the same words and numbers; forced colours get system colours. The old stages stepper and orbit bar of the loader gallery are gone.

### 8.8 Loading and progress (the loading system)

> **Update (2026-11-28, owner feedback on the real app): loading accompanies the task.** Results arrive as they are known, and a picture is used only where it carries
> information. (1) **One calm strip.** A screen that reads for the selected card shows one slim `LoadingStrip` (`kit/LoadingStrip.tsx`) above rows shaped like the real ones: the stage in
> words ("Reading the console's list", "Reading names and icons", "Reading remembered names"), "n of m" when the engine knows them, the counts it has really found, a quiet "Still working..."
> after eight seconds, and a finished sentence ("Done: 6 games on the card.") that goes away after a moment. `LoadingPanel` is now this strip plus skeleton rows (no 420 px picture block pushing content down).
> (2) **No zeros, no empty tiles.** A counter or chip appears with its first real number; a scene that draws counts (card, library, updates) waits for the engine's first number and until
> then the same strip says what is happening in words (`LiveLoader` falls back to it). (3) **Staged results.** `installed_titles` (My Games) reports in real stages: `read` (the console's list:
> every installed game at once with where it is stored, so rows are drawn immediately with a stand-in name such as "Game 1000" and a neutral cover, never "Unnamed"), `metadata` (one event per game
> with its name, maker, version label and picture, with `done` and `total`: the row settles), `remembered` (only when archived games exist: the long read of the console's name cache, with its own words).
> Rows keep the console's order while they arrive (nothing jumps), cells not read yet show the real-row skeleton bars, a row that was shown never goes back to a placeholder, the engine's final list
> replaces the rows, and the header counts follow the engine's own counts. (4) **Scenes only where they carry information:** the card scene (unchanged, the reference), the library scan, a staged job.
> The library scan is now a **shelf** (each title found stands on it as a book, with its own cover when the engine sends one, a mark for an update or extra); the update check is **named package tiles**
> (each package says who it is and how it came out); every scene has calm, still endings: finished (a check and the result, a full green bar), went wrong (says nothing was changed) and stopped (says
> it is safe) - see the gallery's "How each one ends". The sections below describe the earlier scenes; where they disagree, this update wins.

**Rule:** a wait is never a grey block. It is a picture that reacts to what is really known, always with words and numbers beside it. One kit does it all (`src/components/kit`:
`LiveLoader`, `LoadingPanel`, `InlineLoader`, `SkeletonRows`, `JobProgress`; the state is `loaderModel.ts`; the pictures are `LoaderScenes.tsx`). Look at all of it, with made-up progress, in the
gallery: `npm run dev`, then `?mock=1&gallery=1` (a Reduced motion switch, known or unknown totals, light and dark).

**What feeds it.** A snapshot built from the engine's progress events (`JobProgress`): `done` and `total` make the meter and the scene determinate; without them the scene stays alive
and honest (a travelling bar, never a made-up percentage). Optional `found` (absolute counts by category) and `discovered` (the newest things found, each with a label and, for update
checks, a result) make the scene react. A read that has no callback of its own reports on the engine's progress channel (`subscribeProgress`); a stage written `topic:step` reaches only
the loader of that topic, a stage without a colon reaches every loader. The mock engine plays realistic scripts of these in the browser preview (`src/api/mockLoading.ts`).

| Where | Scene | What it shows |
| --- | --- | --- |
| Card health, Make room, plan reads, Clone plan, Setup | **Card** | A stylised SD card with 48 segments that fill with a colour per category as things are found (apps, games, saved progress, emuMMC, everything else), a beam scanning down it, a counter ("21 of 28" or "47 found" or "812 files read"), a legend with every count and the newest finds as chips |
| Game library and Add games (looking at folders), Add games rows | **Library** (shelf) | Books on a shelf that arrive and settle as titles are found (covers when sent), and three counters (games, updates, extra content); the engine now sends the real `found` counts and the games by name for the library scan, the card read of My Games and the update comparison |
| Update my games, the older Updates and Catalog source check | **Updates** | A grid of package tiles, each a quiet dot until its answer arrives, then a tick (up to date), an arrow (update available) or a dash (not installed); counts under it. With only a count from the engine, tiles say "Checked" and claim no outcome |
| Every long job: add, remove, move, repair, update, undo, queue, backup, restore, the firmware | **Job panel** (`JobPanel`, 8.8a) | A large ring with the percentage (or "2 of 3 steps", or the time so far) in its centre, the step name and one line more, the step list with a check for each finished step, the bytes, speed and time left when the engine sent them, "Keep the card plugged in" and an equal-sized Stop |
| Downloads, archive jobs, a single wait | **Job panel** | The same panel in its one-count or waiting mode |
| Buttons, panels, the app's update check, the older tool screens | **Inline ring** | A small ring and a few words; inside a button the words stay for screen readers |
| Before a list arrives (My Games, Add games, folders, plain lists) | **Skeleton rows** | Rows built from the real row's own classes and grid (the same columns, the same narrow-width rules), bars where the words will be, a soft sheen that runs down the rows as a wave; row heights never change, so nothing jumps |

**Words and numbers are the truth, the picture is a bonus.** Every loader has a title, a one-line message, a counter and a legend that say everything the picture shows. The picture is
`aria-hidden`. The meter is a `role="progressbar"` named by the title, with `aria-valuenow` and `aria-valuetext` ("75 percent done") when determinate and neither value when not. The loader
is a region with `aria-busy="true"`. A hidden polite live region (`role="status"`) says "message. 21 of 28, 75 percent done" and is **throttled**: it changes at most once every four seconds and
always ends on the newest text. Nothing traps focus; the Stop button is an ordinary button after the picture.

**Motion.** CSS and SVG only; no timers in the pictures. Only `transform` and `opacity` move (a test checks every loader keyframe). Every `animation` and `transition` sits inside
`@media (prefers-reduced-motion: no-preference)` and applies only when the loader says `data-motion="alive"`. With reduced motion (or the gallery's switch) the same scene is a still picture:
the card keeps its segments, tiles keep their marks, the meter keeps its fill (a striped bar when the total is unknown), and every word and number is unchanged. When the window is hidden,
`data-paused="true"` pauses the animations. Cost: the card has 48 segments, the library 18 tiles, the updates 24 tiles, however many titles are found (hundreds of games draw the same elements; the
real number is in the counter), and skeletons have a handful of rows.

**Colour.** Only tokens: the series colours for categories (apps orange, games blue, saved progress green, emuMMC purple, everything else grey), `--accent` for the beam, the meter and update tiles,
`--good` for up to date, and two skeleton tokens (`--skeleton`, `--skeleton-sheen`) in both themes. There is no aurora or glow behind a loader any more; the orbit's centre is a 16 percent `color-mix` of the accent. No emoji, and every word is in `en.json` (`loader.*`).

**Judgement calls.** A fixed card and tile count instead of one per item, so cost never grows; segments fill proportionally to the engine's own counts, and without counts they fill along a calm
curve that never reaches full by itself; a scene is shown for the first load of a screen (a reload after a change keeps the old content on screen and does not flash a loader).


### 8.9 The card-screen kit (phase A; `src/components/kit`, styles in `kit-panels.css`, `item-rows.css`, `sidebar.css`)
Phase B screens build from these; none of them reads or writes a card.
- **`Button`** (`variant` primary, secondary, quiet or danger; `size` sm, md or lg; `icon`; `busy`). Never write a raw `btn-*` class in a new screen.
- **`StatusPill`** (`tone` good, accent, warn, danger or neutral) and **`VersionChip`** (`from`, `to`: shown "1.12.1 -> 1.12.2", read as "1.12.1 to 1.12.2").
- **`SummaryPanel`** (`mood` behind, current, attention or neutral; `title`, text, `action`, `note`, `stale`): the sentence at the top of a screen, a mood-coloured glyph (no tile, no wash), the one primary button. "behind" is the accent (there is something to do, nothing is wrong), "current" is green, "attention" is amber, "danger" is red. `stale` (saved answers, no fresh check) makes the glyph grey. Pick the mood with `panelMood()`.
- **`StatTile`** (`icon`, `title`, `status`, `line`, `value`, `action`, `tone`): one area of the card; two columns on a wide screen, one on a narrow one; a quiet action is a link.
- **`ItemRow`** inside an `ItemList` (`columns` 1 or 2): art tile, name, one line, the change chip or the version, status pill, one action; the version and status move under the name when the row is narrow.
- **`StepTrack`** (`steps` with `state` current, next, done or unknown): boxes joined by arrows (a dashed box for "not known yet"); stacks with downward arrows on a narrow screen. `quiet` draws the same facts as plain columns under a hairline (the Firmware page).
- **`Fold`** (a title that stays the same open or closed) for a few plain lines such as "What happens"; **`FilterChips`** (a radio group with counts) for a list; **`CardTile`**, **`CapacityRing`**, **`CardArt`** for the card as an object.
- **Skeletons** (`SkeletonRows kind="areas"` and `"care"`) have the shape of the tile and the item row, so the real ones land where the bars were.
