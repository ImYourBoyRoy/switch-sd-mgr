# UX: how the app talks and behaves

> Kid friendly, mother approved. This document turns `docs/PRODUCT_DESIGN.md` section 2 into screens, flows
> and exact words. Strings live in `src/locales/en.json`; screens live in `src/views/games/`; reusable parts
> in `src/components/kit/`. If a screen needs a word that is not in the glossary below, add it there first.

## 1. Information architecture

```
Left navigation                              What the person wants
  My Games              (default)            "What is on my card?"
  Add games                                  "Put games on my card"
  Update my games                            "Make everything current"
  Make room                                  "I am running out of space"
  Card health                                "Is my card OK?"
  Backups and undo                           "Put it back" (installs, updates, tidy-ups)
  Waiting list                               "Run the jobs I lined up"
  System software       (existing Firmware)  "Update the console's system"
  Homebrew and tools    (collapsible group)  existing Dashboard, Updates, Sources, Config, Apps, App Store,
                                              SSH, Utilities, Settings, Logs: unchanged, still reachable
  Help
Top of every game screen: the card strip (which card am I looking at?)
```

- The card strip shows every connected card as one chip: role (Memory card, Test card, RCM loader), its name,
  free space, a health dot and, for cards we never change, a "Look only" tag. The main card is always look-only.
- Only one card is selected at a time; the choice is remembered. Screens reload when the card changes.
- Anything that would change a card is disabled, not hidden, on a look-only card, with a plain reason on hover.

## 2. Principles in practice

| Rule (design doc) | How a screen obeys it |
| --- | --- |
| Plain words | No ids, hex, file names or jargon on a main path. Technical text sits under **Details**. |
| One obvious next step | One `btn-primary` per screen section; destructive actions use `btn-danger` and are never the default focus. |
| Say before, show after | Every change shows a **PlanReview** (one sentence + what changes + the space check) and ends with an **UndoBar** (installs, updates, tidy-ups), **Move back** (moves) or, for a removal, the plain list of what was removed and where the copies are. |
| Safe by default | Dry run first, tickets/saves kept; removing is final, so it offers a copy first and a confirmation that names every game. |
| Errors that help | **ErrorPanel**: What happened / What is still safe / What to do (section 5). |
| Calm progress | **JobProgress**: a sentence, a real bar, "Please keep the card plugged in.", a **Stop** that says it is safe. |
| Accessible | Keyboard complete, ARIA roles, focus trap in dialogs, `prefers-reduced-motion`, text scales, never colour alone. |
| Never a password | The helper step is described as "Your computer will ask for permission once" and handled by the OS. |

## 3. Flows (the exact steps and words)

### 3.1 First run: connect your card
1. No card is connected: **"Welcome! Let's find your card."** Body: "Plug in the memory card you want to manage. We will
   only look until you ask for a change."
2. Three numbered steps: "Plug in your memory card." / "Pick it at the top." / "See your games and add new ones."
3. Reassurance: "Your main card is always protected. We never change it."
4. One primary button: **Look again**. When a card appears the screen becomes My Games by itself.

### 3.2 My Games
1. Header "My Games" - "Everything on this card, at a glance." Primary: **Add games** (disabled on a look-only card).
2. Search box ("Search your games"), sort ("Sort by: Name / Biggest first / Played recently"), view toggle (Pictures / List).
3. Filter chips with live counts: On the console, On the card, Has an update, Has extra content, Needs attention, Favourites.
   Chips with zero matches are hidden unless active.
4. A picture card shows artwork, name, size and version, where it lives and badges (Update ready, Extra content,
   Needs attention). A star toggles **favourite** (kept on this computer).
5. Opening a game shows the detail panel: artwork, maker, version, **What is on the card** (the game, update, extra
   packs with sizes) and **What would you like to do?**: Get the update, Move to the memory card / console storage,
   Remove extra content, Remove the update, Remove this game. Footer: "Moving keeps your saved progress." / "Nothing is
   deleted until you say so. Removing a game can't be undone, so we ask first and can save a copy."
   **Select games** (header) turns on checkboxes on every card or row, with **Select all**, a live count ("3 selected") and a danger
   **Remove** button: the bulk path (section 3.7).
6. Empty states: "No games here yet" (button Add games); "Nothing matches" (button Clear filters).

### 3.3 Add games (wizard)
Steps: **Where from -> Choose -> Check -> Add -> Done**.
1. *Where from*: "Where are your games?" - tick the places (folders or shared drives); each shows "412 game files" or
   "Can't reach this place right now"; the first is tagged "Checked first". Buttons: **Add a folder**, primary **Look for games**.
   While looking: "Looking for games..." with "You can keep using the app."
2. *Choose*: every found item has a state tag (New to this card / Update / Extra content / Already here / Can't be added)
   and a size. New items, updates and extra content are ticked for you. "Put new games on: The memory card / Console storage".
   Summary line "5 chosen, 9.1 GB". Primary **Next** (disabled until something is chosen **or while it does not fit**).
   **Space check, before anything is installed** (engine: `install_plan.space`, `deselect_to_fit`; `library_plan.space` and the per-action
   `no_space` verdict mark what cannot fit at all as "This does not fit on the card"): a bar for the chosen storage showing needed against
   free with the part that is over in red ("You need 4.2 GB more." and the legend Needed / Free / Over by, so colour is never the only signal),
   then "Deselect these games to fit: A, B" with one **Deselect these** button. It re-checks after every change of the choice. When the free space
   is unknown there is no bar and nothing is blocked.
3. *Check*: the PlanReview. Sentence: "This adds Treasure Tides and Pet Parade to your card and uses 3.5 GB. Nothing else changes."
   The same space check, and "After this, 37.7 GB will be free." Notes under "Good to know" (warnings) and "This can't be done yet" (refusals, which block the primary button).
   Primary **Add to my card**.
4. *Add*: JobProgress with "Please keep the card plugged in." and **Stop**. On failure the three-part error with **Try again**.
5. *Done*: "All done! 3 items added. Your card is safe and checked." An UndoBar "Changed your mind?" with **Undo**.
   Primary **See my games**; secondary **Add more**.

### 3.4 Update my games
1. Header "Update my games" - "Keep everything up to date." **Look again** re-checks.
2. If something is newer: "3 things are ready", then a PlanReview "This updates A and B and uses 1.2 GB more." Primary **Update everything**
   (disabled while it does not fit). The review carries the space check; **Deselect these** leaves the suggested updates out ("2 left out to make
   it fit", **Put them back**) and plans again.
3. Result: "All updated. Your card is safe and checked." plus Undo. If nothing: "Everything is up to date".
4. **How should updates work?** switches (remembered on this computer): "Also add missing extra content", "Ask me before anything
   bigger than 2 GB", "Check for updates automatically" with the note "We still show you what changed afterwards."

### 3.5 Make room
1. **Where your space goes**: a segmented bar (one colour per game, "Other things", "Free") with a legend; "Colours show each game's share of the card."
2. **Ideas to free up space**: plain sentences ("These big games have not been played in a while. Removing them frees 14.9 GB.") with the games
   listed and a **Remove** button each (opens the remove flow, section 3.7), and "There are leftovers nobody uses. Tidying them frees 900 MB." with **Tidy up**.
3. **Leftovers**: "Files nothing uses", "Empty folders", "Files stored twice", "Broken entries", each with a count.

### 3.6 Move a game
Detail panel -> **Move to the memory card** (or **Move to console storage**) -> PlanReview "This moves Game X. Your saved progress comes along."
(warning "We could not check the free space exactly." when applicable; "After this, X will be free" uses the card's real free space) and a
**Step by step** list: copy the files, one-time permission, tidy the old copy, check -> **Do it** -> progress (one sentence per step) ->
Done. A move has **no Undo**: the result says "Changed your mind? Move it back and it goes where it was." and offers **Move back**, which opens the
same review with the other storage (the same commands with the other `to`). If a move stops half way, running it again carries on.

### 3.7 Remove games (final: copy, confirmation, bulk)
Removing is final; there is no Undo for it. Protection is: an optional copy first, a confirmation that names every game, and bulk selection.
Entry points: the detail panel (**Remove this game**, **Remove the update**, **Remove extra content**), **Select games** then **Remove**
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

### 3.9 Backups and undo
The changes that can still be put back (an install, an update, a tidy-up), newest first ("what", "3 days ago", "4.5 GB changed") with **Put it back**.
A confirm dialog says "This undoes: ... Games added after it stay safe." Finished entries show "Already put back"; one the card has moved on from says so.
Empty: "Nothing to undo". A finished move or removal is not listed: the engine refuses its raw undo file. If such a file is applied anyway
the message says **"To go back, move the game back."** with a button **Open My Games**; for a removal: "That removal is final, so it can't be undone."

### 3.11 Waiting list
Jobs lined up from other tools (command line, assistant) with a plain state tag: Waiting, Working on it, Ready to write, **Almost done: finishing up
on the memory card** (a move or a removal whose console side is done; only the memory card's half is left), Done, Needs a look, Stopped. One primary button
("Do these now", "Try again" when something stopped) runs the whole list with the person's yes; running again continues where it stopped and
retries only the memory card's half of a finishing job. **Clear finished** removes done items. The engine's own words sit under Details.

### 3.10 One-time permission (helper)
Shown only when needed, inside the PlanReview: "Your computer will ask for permission once, to write to the card." If the platform cannot
write cards directly, the error panel (unsupported) offers to prepare the change and finish it on another computer.

## 4. Glossary of friendly terms (use these, not the technical ones)

| Say | Never on a main path | Tooltip (glossary key) |
| --- | --- | --- |
| memory card | microSD, SD, emuMMC | "the small card in your console where games are kept" |
| console storage | NAND, USER partition | "the space inside the console itself" |
| game | application, title, base | |
| update | patch | "a newer version of a game with fixes and new things" |
| extra content | DLC, add-on | "add-ons for a game such as new levels or outfits" |
| system software | firmware | "the console's own operating system" |
| undo / put it back | rollback, restore delta | "puts everything back exactly how it was before a change" |
| permission | sudo, root, helper | "a one-time yes from your computer to write to the card" |
| damaged | corrupt, truncated, bad hash | |
| tied to another console | personalized ticket | |

## 5. Error recovery: the three-part message

Every error is shown by `ErrorPanel` as **What happened** (one sentence a child can read), **What is still safe**, **What to do** (a button
when we can help). The raw error text appears only under **Technical details** and in the log. Kinds and their copy live under `error.<kind>.*`.

| # | Kind | What happened | What is still safe | What to do (button) |
| --- | --- | --- | --- | --- |
| 1 | card_removed | The card was unplugged. | Your games were not changed. | Plug the card back in, then try again. (Try again) |
| 2 | no_space | There is not enough room on the card. | Nothing was added and your games are untouched. | Make some room first. (**Make room**, Try again) |
| 3 | damaged | One of the files is damaged. | Nothing was changed on your card. | Choose a different copy of this game, or download it again. |
| 4 | needs_newer_system | This game needs newer system software. | It was added, but will not start yet. Everything else is fine. | Update the system software. (**Update system software**) |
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
| - | unknown | Something went wrong. | Your games were not changed. | Try again. If it keeps happening, open Details and share it. |

Plan refusals and warnings use the same voice (`plan.refusal.*`, `plan.warning.*`), for example "tied to another console, so it can't be added",
"the card already has a newer version", "needs newer system software before it will start".

## 6. Accessibility and localization rules

- Every interactive control is a native button/input/select with a visible label or an `aria-label`; no clickable `div`s (eslint `jsx-a11y` is release-blocking).
- Dialogs and drawers trap focus, close on Escape, restore focus to the opener; the destructive dialog focuses the safe button.
- Status that changes ("12 games", progress, toasts) is announced with `aria-live`; the progress bar exposes `aria-valuenow`.
- Colour is never the only signal: state tags, icons and text accompany every colour (health dot has a label, findings have icons).
- Target size at least 44 px for primary controls; contrast follows the existing tokens in both themes; focus ring is always visible.
- `prefers-reduced-motion` turns animations and transitions off (tokens set durations to 0).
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
| list games | `cmd_games_installed { target }`, `cmd_games_icon { path }` | names, publishers, sizes from `meta`; icons arrive as data URLs (cached, six at a time) |
| game detail | `cmd_games_title_detail { target, titleId }` | |
| library sources | `cmd_games_library_config` / `cmd_games_library_set_config { config }` | file counts and "can't reach" come from the last scan |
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
| card health / make room | `cmd_games_card_health { target }` | one cached report (30 s) serves both screens; the three sentences of a finding are shown as written |
| system software | `cmd_games_firmware_status`, `cmd_games_firmware_plan` | read-only; writing firmware to a card is not offered |
| permission status | `cmd_games_helper_status` | |
| stop | `cmd_games_cancel` | |

**Not provided by Rust:** play statistics other than the health space map, and adding jobs to the waiting list from this app (it is filled by other tools).

Progress event: `games://progress` with `{ operation, stage, message, done, total }`. Messages must be plain sentences, not log lines.
Errors: `{ code, message, hint }` with `code` in `invalid_argument, not_found, refused, busy, cancelled, io, unsupported, helper_missing,
confirmation_required, path_not_allowed, internal`; `mapRustError` turns them into the friendly kinds in section 5.
