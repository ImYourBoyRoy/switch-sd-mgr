# UX audit and premium roadmap

## Current review — 2026-12-21

The product has moved substantially since the November audit. Games now has one
workspace, a card and folder view, contextual selection and update flows, and a
folder manager with a searchable contents window. My SD offers a reviewed setup
for an empty card. The keyboard palette, shared progress panels and on-demand
screens give the app a more consistent shape.

**Assessment:** the preview has a clear, restrained visual language and useful
workflows. The next gains are accuracy, shorter reviews and proof with real
data. The desktop experience is still unscored until it is checked in Tauri.

### What changed from the original findings

| Original finding | Current evidence and status |
| --- | --- |
| SSH offered as a Switch connection | The remote screen is gone from the current navigation and source views. The accepted FTP flow is still unimplemented. |
| Offline status looked current | The offline mock says “Can't check online. Showing what was found 3 hours ago.” Native failure behavior remains to be checked. |
| Static firmware selector | `SystemSoftwareView` now derives its action from care facts and the reviewed change flow. Real compatibility and console outcomes need separate evidence. |
| Product story and Help | The sidebar now names features directly and Help uses task cards. README still describes the Games merge as a future direction and should be synchronized. |
| Separate Games destinations | Implemented in `GamesWorkspace`: On your card, In your folders, Add games and Update my games. The folder list and game rows are searchable. |
| Ambiguous refresh labels | The card picker now says “Refresh the card list”. Some screens still use “Look again”; the surrounding text needs to explain what is refreshed. |
| Narrow layouts | At 375 px the menu and tabs adapt and the document width matched the viewport. Expanded folder management and multi-item reviews still consume substantial vertical space. |
| Inconsistent fixture totals | Still visible in the Games preview, with a source-level ambiguity in the summary. See the first current finding below. |
| Real library and artwork | Still open for the current GUI. The 520-game preview uses generated art. Prior scan counts do not establish current path coverage or real covers. |
| Create work in the waiting list | The list still runs or clears jobs created by the command line or an assistant. A GUI enqueue action remains open. |

### Current findings

P1 means a demonstrated break in the safety contract, P2 means a material trust or
workflow issue, and P3 means polish. No P1 was demonstrated in this pass.

| Priority | Evidence | Recommended change |
| --- | --- | --- |
| P2 | **Games totals have unclear scope.** The card preview showed “15 games on SWITCHTEST · 76.7 GB used” while the card tile showed 62.5 GB total. `MyGamesView` sums all non-archived games, including console storage, under a card-labelled heading. | Compute card and console totals from their parts and label each scope. Keep the fixture internally consistent. Check games split across both locations. |
| P2 | **Changed folders can be treated as ready in Add games.** `LibraryFolders` uses the engine's `changed` hint, while `addWhereModel` only treats `not_scanned` as needing a look. A changed folder can therefore lead to Choose games without a freshness warning. | Surface the changed hint in Add games and Update my games. Offer a scan as the primary action, with a clear option to use the saved index. The hint is approximate, so preserve manual refresh. |
| P2 | **The space check can lag selection.** In `AddGamesView`, a new selection leaves the previous `space` and `selection` values visible until the next asynchronous check finishes. Clearing the selection also does not advance `spaceRun`. | Mark the check pending immediately when selection or destination changes, invalidate older requests, and enable Next only for the matching result. The final engine plan still needs its own checks. This is a code finding, not a demonstrated write failure. |
| P2 | **Empty-card review is long.** The 1920 px mock review uses a narrow side panel with 15 selectable rows, repeated “Leave this one alone” controls and a 15-step disclosure. The action stays visible, but comparison is cumbersome. | Group startup files and optional apps, show a compact summary and make the difference between skipping this run and leaving a thing alone explicit. Keep individual files and sources expandable. |
| P2 | **The first-run wizard cannot be reviewed in the browser preview.** Clicking Run setup again in Settings did nothing. `App.tsx` gates the modal with `!shouldUseMock()` and `setupApi` calls Tauri. | Supply a preview setup controller and allow the modal in mock mode. Then review first-run, skip, retry and focus in the native window. |
| P2 | **Real-source and native proof remains open.** Generated covers and mock scans do not establish real artwork coverage, network enumeration, native dialogs or platform accessibility. | Run a read-only GUI scan against the owner's source, compare exact paths and errors to the baseline, record timing and cover provenance. Review native first-run, scaling and assistive technology. |
| P3 | **Mobile hierarchy needs a final pass.** At 375 px the four Games tabs occupy two rows, and expanded folder controls push the list below the first viewport. The palette search hint is clipped. | Keep the two collection views prominent, keep folder management collapsed by default and shorten the palette hint. Preserve keyboard access and a visible current tab. |
| P3 | **Names are used as identity in plan summaries.** `planGames` and `planHeadline` count distinct `gameName` values. Two different titles with the same display name can be counted as one. | Carry a stable game identifier through plan items and count by it. Keep names for display. |
| P3 | **Small copy defects remain.** The My SD mock says “1 file on the card differ”; the sentence is assembled in `mockOwn.ts`. | Use singular and plural forms and check the engine's equivalent text. Keep short language consistent across both paths. |

### Evidence and scope

The browser pass used the current working tree with Vite and `?mock=1` on port
1422. Screenshots show [Games on the card](ux-audit/2026-12-21/games-card-1280.png),
[folder view](ux-audit/2026-12-21/games-folders-1280.png),
[dark narrow layout](ux-audit/2026-12-21/games-folders-dark-375.png),
[update review](ux-audit/2026-12-21/update-games-dark-375.png),
[empty-card review](ux-audit/2026-12-21/empty-card-review-light-1920.png) and
[keyboard palette](ux-audit/2026-12-21/palette-dark-375.png).
The pass exercised folder scanning and contents, update navigation, the empty
card review, the palette and an offline state. At 375 px the document width was
375 px with reduced motion enabled. No browser errors appeared in the sampled
session. The setup button in the browser preview could not open the native flow.

This review used mock data and inspected source for the code findings. It did
not run the test suites, build Tauri, measure contrast or target sizes anew,
exercise a screen reader, scan the real share or write to a card. Windows and
macOS behavior and native first-run remain unverified. The working tree contains
uncommitted changes, so the screenshots describe this local state.

### Suggested order

1. Correct the Games totals and selection freshness, then add focused checks.
2. Use the changed-folder hint and make the setup review easier to scan.
3. Add a preview setup controller and run the native and real-source reviews.
4. Refine narrow layouts and copy. Evaluate GUI queue creation after the core
   flows are proven, and keep FTP as a separately scoped feature.

## Historical audits and implementation notes

The material below records earlier passes. Findings and proposed work may have
been superseded. Use the current review above for present status.

**Started:** 2026-11-29 · **Reviewed:** 2026-11-30
**Status:** Preliminary browser audit and first frontend design pass complete. Real-engine, real-card and full accessibility validation remain open.
**Part 2 (agent audit 2, 2026-11-30):** a second, deeper browser audit is appended below ("Part 2"). It keeps the ten findings above unchanged and continues the numbering at 11. It adds the screens x viewports x themes matrix, measured contrast and target sizes, the hard-coded-string inventory, a glossary, a simplification list, ranked missing features, per-screen notes, a phased backlog and quick wins. Nothing in the source tree was changed by it.

## Summary

The game-management screens already have a strong safety foundation: the update review says what changes and how much space it uses, card-health findings explain what happened / what remains safe / what to do, and the app exposes undo. The library also stays usable with 520 mock games.

The largest remaining gap is that the new game-first experience sits beside older CFW-management screens that still ask for an SSH password, offer direct overwrite controls, use older wording, and expose a large firmware-version list. The first frontend pass has corrected the stale offline verdict and grouped the everyday navigation; those changes still need native-window verification.

The current visual pass used the browser mock, not a Rust sample engine or the native Tauri app. Its values and game art are fixtures, so the observations below distinguish UI findings from fixture problems. No card was written. The existing main card (`SWITCH SD`) was mounted read-only; the test card (`SWITCHTEST`) was left unchanged.

## Top findings

Priority guide: **P1** can break the product safety/trust contract; **P2** materially adds confusion or blocks a useful workflow; **P3** is polish. Sizes are single-agent estimates, not commitments.

| # | Priority | Evidence | Contract at risk | Solution | Size |
| --- | --- | --- | --- | --- | --- |
| 1 | P1 | Advanced → SSH is an SSH/SFTP client, not a service supplied by Switch 1. Its copy says “Connect directly to the Switch,” asks for “SSH Password,” and offers remote overwrite. A read-only inventory found FTP servers and no SSH server in the standard homebrew folders. See [the current mock capture](ux-audit/remote-ssh-before-ftp.png) and [`RemoteView.tsx`](../src/views/RemoteView.tsx). | Name the protocol the Switch actually offers; make remote file changes understandable and deliberate. | **Owner-approved direction:** replace the Switch-facing SSH flow with one FTP connection. Keep setup to one brief instruction, an address and **Connect**; show one file browser with upload/download and compact transfer status. Keep credentials session-only. Remove remote install/config-edit claims; installs and updates stay on the local card engine. Explain unencrypted FTP in one sentence. Keep one maintained server as the default and others as compatibility cases. FTP is accepted by the owner and remains unimplemented. | L (4–7 days) |
| 2 | P1 | The baseline offline mock showed “Can’t check online right now. Showing what was found 3 hours ago” above the green “Your card is up to date.” See [the baseline capture](ux-audit/my-sd-offline-mock-1280.png). | A stale result must not look like a current check. | **Addressed in the first frontend pass:** `MySdView` now uses neutral saved-check wording when online sources were not checked this visit. Keep freshness visible and verify it in native Tauri with genuinely stale data. | Browser fix present; native verification open |
| 3 | P1 | Advanced → Firmware offers a long version selector; many old entries carry the same `2021-07-02` date. | Firmware actions must be current, sourced and honest about compatibility. | Retire the static chooser and direct install path. Use the existing `care_status` / `firmware_latest` result for the current version, compatible maximum and source freshness. Show one verified recommendation; keep download/apply unavailable until the complete review and recovery path is supported. | S (1–2 days) |
| 4 | P2 | The README presents a CFW workspace manager, while the new default screens present a game and SD-card manager. Help still teaches the older source / Boot Bin / install-all / SSH workflow and uses unexplained terms. See [`README.md`](../README.md), [`HelpView.tsx`](../src/views/HelpView.tsx), and [`PRODUCT_DESIGN.md`](PRODUCT_DESIGN.md). | One coherent product promise; plain language; localized user-facing strings. | Make the default story “manage games and care for a Switch memory card.” Rewrite Help around scanning, updating, making room and undo. Keep CFW setup tools under Advanced, and localize every visible string there before presenting those screens as finished. | M (2–3 days) |
| 5 | P2 | The first frontend pass groups destinations under Games and Card care, but “My Games” and “Game library” still open separate destinations whose difference is not obvious. Advanced still expands to the legacy tools. | One obvious next step; low decision burden. | **Owner-approved direction:** one compact Games workspace with clear **On your card** and **In your folders** views; group base/update/extra content and put missing-update/DLC actions beside the title. Preserve search, bulk actions and the one-click update plan. Do not turn the workspace into a long scrolling page. The merge is not implemented yet. | M (2–3 days) |
| 6 | P2 | The card selector and My SD header both expose a button named “Look again.” | Controls should say which result they refresh. | If one refreshes detected cards and the other rescans the selected card, label them “Refresh card list” and “Check this card.” If they do the same work, remove one. | XS (<1 hour) |
| 7 | P2 | At 375×812, the game-folder chips scroll horizontally while the game list has its own vertical scroll inside the page. The page and list can both scroll vertically. See [the mobile mock capture](ux-audit/game-library-mobile-mock-375.png). | Mobile navigation and keyboard scrolling should remain predictable. | Give the page one vertical scroll owner. Let folder chips wrap or show a clear horizontal-scroll affordance; keep only the game rows virtualized. Recheck 320, 375, 800, 801, 1280 and 1920 widths. | S (1–2 days) |
| 8 | P2 | In mock Make room, the chart shows 76.7 GB used on a 62.5 GB card while also showing 41.2 GB free. | Demo states must be internally consistent or they undermine trust and hide layout bugs. | Generate fixture values from one capacity model. Assert `used + free = capacity` and ensure all chart segments sum to used space. Add deterministic offline, empty, error and loading scenarios instead of relying on unrelated canned values. | S (1 day) |
| 9 | P2 | The UX browser pass did not use the real library. A prior CLI library scan measured 530 packages on a network share (64 s cold, 30 s warm), while a separate exact-path scan records 541 and says 11 were omitted by ordinary SMB enumeration. This pass did not verify those are the same path set or inspect real GUI covers. | The product must not silently miss packages or present unverified art as real. | Run the current GUI/library flow read-only against the supplied source. Compare its discovered paths to the exact 541-path baseline, report omissions/read errors and scan time, and verify Control-derived names, publishers, versions and covers. The parser accepts all four formats; this does not prove every GUI or real-card install path for each format. | M (2–3 days) |
| 10 | P2 | Waiting list displays, retries and clears jobs, but its documented sources are the CLI or assistant; the GUI has no “add this plan to the list” action. See [the waiting-list flow](UX.md#310-waiting-list). | A useful job center should let people create and resume work in the UI. | Add “Do now” and “Add to waiting list” to reviewed plans. Show target card, order, space and state; allow safe reordering/cancel before apply; notify on completion and explain any unfinished card-side step. | M (2–4 days) |

### Smaller implementation issue

Entering the current remote screen produces a React missing-`key` warning from `RemoteView`. It does not block the view; resolve it when the SSH flow is replaced or retired.

Advanced → Utilities calls its DNS/hosts check “Security Shield” and says it can “prevent telemetry ban risks.” That reads as a guarantee. Describe the exact checks and their limits unless prevention has been verified end to end.

## What is already working well

- **Update my games** has one clear “Update everything” action and a review that names the game, update version, size, free space after the change, and undo availability. Keep this capability; it is not a missing feature.
- **Card health** uses the required three parts: what happened, what is still safe, and what to do. “Nothing was changed” and “Your other games are fine” are helpful reassurance.
- **Clone** is explicit that it only looks and plans; the main card is read-only and is never offered as a destination.
- **Settings** has understandable light/dark/system choices, and the library uses virtualization for the 520-game fixture.
- At 800 px the sidebar becomes a menu; at 1920 px the content remains constrained rather than stretching across the whole window.
- The page starts with a working skip-to-main link. Browser emulation confirmed `prefers-reduced-motion: reduce`; the loader gallery provides still versions of each scene.

## Premium product shape

1. **A calm card home.** Show the selected card, its freshness (“checked just now” or “last checked …; offline”), health, used/free space and one next action. Never make cached data look newly checked.
2. **One game workspace.** Use real package artwork, Control-derived name/publisher/version and clear installed / available / update states. Keep search, filters, bulk selection and the existing one-click update plan. Use a neutral tile only when a package has no readable icon.
3. **One safe action model.** Local card writes get a plain plan, exact space check, explicit apply and verified result; keep undo visible. FTP transfers are separate, immediate file operations and do not inherit the card engine's undo. Show exact remote paths, require an explicit decision before overwrite or delete, and never call a transfer a game install.
4. **A real job center.** Let the person queue reviewed work from the GUI, see what is waiting, receive an opt-in completion notice and resume a half-finished operation with a safe explanation.
5. **Advanced means advanced.** Keep legacy CFW, firmware, source and config tools available to experienced owners, but isolate them from the first-run route. Hide or disable tools whose sources, authentication or write review do not meet the contract. Do not present SSH as a Switch 1 capability.
6. **Autonomy with a boundary.** Offer opt-in background checks and notifications first. A saved update policy may apply only categories the person explicitly approved, must refuse stale/offline decisions, and must leave a report and undo route. Never silently write because the app happens to be open.

Switch 1 homebrew on the inspected cards exposes FTP, not SSH. A Switch-facing remote workflow therefore needs an FTP client and separate security/write rules. FTP cannot replace SSH command execution: remote queue installation and config editing need to be removed or redesigned. FTP writes also bypass the local card engine's identity checks and undo journal, so keep managed game changes on the local-card path. FTP has no transport encryption; use it only on a trusted local network and do not store credentials.

### Premium content hierarchy

The owner wants the app unified with a more professionally designed, content-aware feel, using the current NXVault Library as a reference. Carry over the hierarchy, not just the visual theme: lead with a compact collection or card summary; show one important warning in context; put search, filters and sorting together; make each game the primary content block with real artwork, a clear state and the next useful action; expand Base, updates, extra content and physical-file details only when requested. The NXVault Library capture is a useful example: it keeps collection totals and the network-share warning above the list, then gives one selected game a cover, identity, record counts and collapsible package details.

Apply the same order throughout Switch SD Manager: **what this is → what needs attention → what I can do → details if I want them**. My SD should open with the selected card, last-check freshness, health/space summary and one primary action. Long IDs, paths, firmware inventories and rare controls belong behind progressive disclosure. Use a consistent type scale, spacing, surfaces and action hierarchy, with real cover art as the library’s visual anchor and a quiet fallback only when art is unavailable.

### First frontend integration

The owner authorized a first pass on 2026-11-29. My SD now leads the sidebar; everyday destinations are grouped under Games and Card care, with the waiting list and Advanced tools separated. The Game library now opens with collection totals, and its rows emphasize artwork, title, publisher, version summary, size and state. File-level parts remain in the game detail panel. My SD uses neutral saved-check wording and color when online version sources were not checked during this visit; a current verdict only gets the green treatment after a fresh online check.

I reviewed this pass in Vite mock mode on port 1422. The synthetic scan reached 520 games and 1,378 package files; the covers are mock art. This confirms the layout against a large fixture, not Switch SD Manager’s handling of the owner’s real share or card. The FTP inventory below is read-only filename, package-metadata and embedded-version-string evidence; no Switch connection, file transfer or card write was attempted. The remote screen redesign, firmware chooser, wording, and other backlog findings remain open.

## Real formats, artwork and NXVault reuse

The app is **not NSP-only**: the parser/library accepts NSP, XCI, NSZ and XCZ, and `docs/FORMATS.md` records a 530-package real-header survey. One repacked real NSP was installed as NSZ in a rehearsal image. A prior CLI scan was measured on 530 packages, but the browser audit did not run the current GUI against the supplied source or verify its real artwork; the exact-path 541 versus SMB 530 comparison also remains unresolved.

NXVault is a useful reference for the game-first library, artwork presentation, package-to-title grouping, search and review of duplicate candidates. Its 2026-11-29 memory records 55 base-game identities and 56 extracted covers from the same library. Reuse those patterns and, after checking file-level notices, general-purpose code that fits this Rust project. Keep its private database, settings, keys and user-specific state separate; do not turn those into Switch SD Manager dependencies.

The source share has a listing caveat: the browser audit's directory walk returned 530 packages, while the existing exact-path scan records 541, including 11 paths that SMB did not enumerate. The prior CLI scan's 530-package result is not evidence that all exact-path entries were considered. Compare against an exact-path baseline or a locally staged complete directory before calling coverage complete.

### FTP inventory (read-only, 2026-11-29)

Both `SWITCH SD` and `SWITCHTEST` contain four Atmosphère FTP sysmodule packages: `sys-ftpd`, `sys-ftpd-10k`, `sys-ftpd-freeze` and `sys-ftp-breeze`. The two cards also contain `ftpd-classic.nro`; the main card additionally has `ftpd.nro`. The installed `ftpd-classic.nro` identifies itself as v3.2.1 on both cards. The main card's other `ftpd.nro` has no version string identified in this pass. The cards were not booted or modified, so installed files do not prove which service is active.

These are not four interchangeable choices. Breeze documents `sys-ftp-breeze` as a special server with game-aware mounts, and documents `sys-ftpd-10k` as a buffer-size variant. The Breeze issue tracker contains reports of random Atmosphère crashes associated with `sys-ftpd-10k`; these are reports, not a confirmed diagnosis. The installed `sys-ftpd-freeze` purpose/version was not established. Keep the Breeze endpoint optional, do not recommend the 10k or undocumented freeze variants as defaults, and do not remove card files without a separate test-card plan. [Breeze sysmodule guide](https://github.com/tomvita/Breeze-Beta/blob/master/docs/sysmodules.md), [10k notes](https://github.com/tomvita/Breeze-Beta/wiki/Customisation), [10k issue report](https://github.com/tomvita/Breeze-Beta/issues/41).

The simplest standard candidate is mtheall's current `ftpd` v3.2.1 release, marked latest and rebuilt for Switch 21.0.0 on 2026-11-17. The installed classic build matches v3.2.1. The separate `sys-ftpd` project currently lists v1.0.5 and release notes for Atmosphère 1.8 / firmware 19.0.0, so I would not choose it over the newer standalone build for the default path. These upstream releases establish maintenance signals, not runtime compatibility on this owner's console. [ftpd releases](https://github.com/mtheall/ftpd/releases), [sys-ftpd releases](https://github.com/cathery/sys-ftpd/releases).

### Remote Switch UI flow (FTP-first)

Keep this under **Advanced → Remote Switch** until the everyday game and card-care flows need it. The disconnected page should lead with a short instruction, one address/port form and one **Connect** button; login fields stay optional and are not saved. Do not ask the person to choose among several FTP implementations or configure an arbitrary remote root.

After connection, replace the setup card with a compact connection status and a single remote file browser. Use a breadcrumb for location, a shared search/sort row, clear folder/file rows and selection actions for upload or download. Use native file pickers instead of a second local filesystem explorer. Keep active and completed transfers in a small tray with progress, cancel when safe, retry, and a clear result. Ask before overwrite or delete and name the exact file; do not make delete a primary action.

Use calm three-part failures: what failed, what was left unchanged, and the next step. Keep the unencrypted-connection note visible but secondary. At narrow widths, stack the connection summary above the file list; do not recreate the old split-pane explorer. Since FTP changes sit outside card undo history, say clearly that remote overwrite or delete happens immediately and cannot be undone by the app. The app may transfer files over FTP, but it must not label that as installing a game or changing the managed game inventory.

## Simplify, add and name consistently

**Simplify:** use one Games destination with installed games and game folders as clearly named views; replace the old multi-step CFW landing page with concise Advanced sections; move technical IDs and file paths behind Details; remove roadmap messages such as “coming next” from normal product screens.

**Add after the safety and corpus work:** GUI queue creation, completion notifications, opt-in game-update policies, and a shortcut list for non-destructive navigation. Drag-and-drop is lower priority: folder selection and the existing keyboard-accessible source reorder controls are more important.

### Additional gaps for the next review

- **First run is not audited yet.** The mock cannot open the setup modal. Walk from a fresh launch through card detection, choosing a game folder, the first scan and the first safe action; check that each step has one clear next action and explains where data stays.
- **Measure task paths.** Record the shortest steps for finding an installed game, adding a library game, updating everything, making room, and recovering from an unwanted or failed change. Note duplicate routes and dead ends, not just control counts.
- **Define the visual system before a broad refresh.** There is no project Brand Guide yet. Document semantic colors for both themes, type scale, spacing, surfaces, icon use, focus and motion. Reuse NXVault's compact summaries, cover-led game blocks and progressive detail; keep Switch SD Manager's own voice rather than copying decorative styling wholesale.
- **Unify operation history after the flows stabilize.** The Waiting list, active progress, Logs and Backups/undo each answer part of “what is happening to my card?” A recent-work view should show queued, running and finished work plus available undo or Move back; detailed diagnostics can stay in Advanced.

**Glossary proposal:**

| Prefer | Use in details only |
| --- | --- |
| memory card | SD card, target, volume |
| extra content | DLC, add-on, title ID |
| apps on your Switch | homebrew, NRO, sysmodule |
| checked / last checked | scan status, stale cache |
| make room | cleanup, orphan sweep |

Keep “game update” for an update to a game; reserve “app update” for updating Switch SD Manager itself.

## Prioritized backlog

Each phase is scoped for one agent. Keep phases sequential because the repository limits card work and remote builds; test-card actions remain by label.

| Phase | Work | Acceptance | Size |
| --- | --- | --- | --- |
| 0. Safety and trust | Replace the SSH screen with FTP; review overwrite/delete; verify corrected offline freshness; retire or repair the static firmware selector. | No SSH/password claims for Switch 1; FTP writes are clearly immediate; offline never claims a current check; firmware data has a verifiable source and compatibility state. | 1 agent, 3–5 days |
| 1. Product language and navigation | Reconcile README/Help with the game-first promise; merge installed games and game folders into one Games workspace; localize legacy strings. | A first-time owner can choose the right game/card action without reading CFW jargon. | 1 agent, 3–4 days |
| 2. Real catalog pass | Scan the supplied share and `SWITCHTEST` read-only; validate artwork and metadata for all four formats; record the SMB omissions and scan time. | A reproducible report gives found/reused/failed counts, title identity source, cover coverage and omitted paths without exposing keys. | 1 agent, 2–4 days |
| 3. Jobs and autonomous policy | Add GUI queue entry points and opt-in checks/notifications; preserve explicit apply boundaries. | A person can queue, review, resume, cancel before apply and undo supported changes; offline decisions are refused. | 1 agent, 3–5 days |
| 4. Responsive and accessibility pass | Resolve nested scroll, then measure contrast/targets, text scaling, focus, keyboard and reduced motion on all primary screens. | No clipped controls or competing scroll regions at 375 px; contrast and keyboard results are recorded for both themes. | 1 agent, 2–3 days |

### Quick wins (each under one hour)

- Verify the neutral offline My SD wording in native Tauri with a genuinely stale result.
- Give the card-list refresh and selected-card check distinct labels.
- Correct the Make room fixture so its totals reconcile.
- Fix the `RemoteView` missing-key React warning.
- Remove “coming next” from the ordinary app flow; keep roadmap notes in Help or release notes.

## Audit method and limits

- Opened the Vite app on **127.0.0.1:1422**, separate from the user’s app on port 1420. Used `?mock=1&care=current&online=offline` and the mock-only `?gallery=1` route.
- Viewed My SD, My Games, Game library, Add games, Update my games, Make room, Card health, Backups and undo, Clone, Waiting list, Advanced Dashboard / Updates / Apps / App Store / Firmware / Sources / Config / SSH / Utilities / Logs, Settings, Help and the loader gallery.
- Checked 375×812, 800×900, 1280×900 and 1920×1080; light and dark appearance; offline status; loading states; the first keyboard focus (skip link); and reduced-motion media emulation.
- The original audit was read-only. `?mock=1` uses a fixed `devTauriShim` for older screens and a separate mocked game API; it is not the Rust sample engine. I found no separate sample-engine runner in this checkout; browser mode uses mocks, while the real adapter requires Tauri. The mock's storage math is inconsistent, and it does not reliably inject real network failures. The setup modal is intentionally unavailable in this mode.
- The follow-up frontend pass was reviewed in the same browser. Not checked: native Tauri window, first-run setup, real artwork through Switch SD Manager, real SD scan, complete keyboard/screen-reader flow, measured contrast/target sizes, all error/empty states, or behavior on Windows/macOS. No application tests or builds were run.
- Rechecked the supplied network share on 2026-11-29: 530 package paths were enumerable (519 NSP, 9 XCI, 1 NSZ, 1 XCZ); this was a file listing, not a Switch SD Manager scan. The laptop’s `SWITCHTEST` card is mounted read/write and held open by Nautilus, and the laptop PeriWire daemon is not running. I left the mount alone; the card was not forwarded or read.
- PeriWire’s server binary and root systemd daemon now report **0.1.6** after a targeted restart through Remote_Build’s sudo helper. The service is active with zero attachments and sessions. To finish hardware validation, arrange a safe local PeriWire share for label `SWITCHTEST`, attach it read-only on the server, and keep `SWITCH SD` read-only.

---

# Part 2: deeper audit (agent audit 2, 2026-11-30)

Origin of every row below: **agent audit 2**. The ten findings above are untouched; the ids here continue from 11. Evidence is marked **observed** (seen or measured in the browser mock at `?mock=1`), **code** (read in `src/`, not seen running) or **docs** (stated in a design document). Nothing here was run in the native Tauri window, with a real engine or on a real card, so a mock-only observation can be a fixture problem; where that is likely it says so.

Severity follows the preliminary audit: **P1** can break the contract or trust, **P2** adds real confusion or blocks a workflow, **P3** is polish. Effort: XS under 1 hour, S up to 1 day, M 2 to 3 days, L 4 days or more, each for one agent.

## Part 2 summary: the ten things that matter most, in plain words

1. **A button that deletes Atmosphere and the boot menu hides in Settings.** "Wipe the targets" (Settings, Advanced) deletes `atmosphere/`, `bootloader/` and more through a plain English dialog full of paths, with no plan, no undo and no check that it is the card the person chose (finding 14).
2. **The app still has two ideas of "the card".** The selector in the sidebar chooses a card; Settings "Card folder", the Dashboard "Active SD / Boot Bin" and Utilities use a different, older folder (15). Numbers on the old screens disagree with My SD (16), and the "Update my games" badge in the sidebar is fed by that older data, not by games (13).
3. **The front page has two blue primary buttons** ("Look again" and "Make this card current"), and on a blank card the *primary* button is "Look again" while the real action ("Set up this card") is a dead button that says it is coming later (11, 12).
4. **Dead promises on everyday screens:** "coming in a later version" and "coming next" on My SD, a Clone button that can never be pressed, a Waiting list the app cannot add to, a "Set up this card" that does nothing (12, 32, 33).
5. **The first thing a real owner meets is the developer's vocabulary.** Cards are labelled "Test card", "Memory card" (the main card) and "Other drive"; first-run copy tells everyone to use "your test card for changes"; the main card, which is the owner's real card, is look-only. Fine while testing, a release blocker after (18).
6. **Card health contradicts itself.** The sidebar says "Healthy" beside a page that lists two problems; one finding is "One game is broken" without naming the game or offering a button; "Fix it" appears twice with no object (19, 20).
7. **The same job has a different button every time:** "Make this card current", "Update all", "Update everything", "Install updates", "Do it", "Fix it", "Tidy up", "Remove it", "Try again". Undo appears twice at once after a change. The drawer's close button is dead while a job runs (27 to 30).
8. **Roughly 365 pieces of visible English and 90 labels bypass `t()`, 256 inline styles, in 19 files**, all in the legacy screens (36, and the inventory below). The Glossary tooltip component `Term` exists and is used on no screen (35).
9. **Accessibility gaps the numbers do not show:** the focus ring is a box-shadow only, so it disappears in Windows High Contrast; there is no `forced-colors` rule, no `:active` state, no in-app text size, six SSH fields without labels, and headings out of order (39 to 42). Colour contrast itself is good: every text sample measured at 5.4:1 or better in both themes.
10. **A new defect in the Game library:** at scroll top the sticky group header is drawn a second time on top of the first row, hiding the first game's name (24). The wizard in Add games makes a person stop at "Where from" even when the folders are ready (23).

## Method and coverage

Server: `npx vite --port 1610 --strictPort` (earlier pass on 1600), `?mock=1`, plus `&care=current`, `&online=offline`, `&library=empty`, `&library=scanned` and `&gallery=1`. The built-in browser pane, one tab, one server, stopped by PID afterwards. Port 1420 was not used. Viewports were emulated at 1280x900, 1920x1080 and 375x812.

Three kinds of check were used: **V** = looked at and read (screenshot and page text), **A** = an automated sweep run in the page on the finished DOM (text contrast computed from the real computed colours and alpha-blended backgrounds against 4.5:1, or 3:1 for large text; controls without an accessible name; controls under 32 px, and under 40 px at 375; page-wide horizontal overflow; count of `btn-primary` per screen), **C** = code and CSS read only. The measured part of the first pass (rows 1 to 10) was not repeated.

| Screen | 1280 dark | 1280 light | 1920 | 375 | Notes |
| --- | --- | --- | --- | --- | --- |
| My SD (five states: behind, current, offline, empty card, main card look-only) | V + A | V + A | - | V + A | all five states seen; "current" and "offline" were seen before the first pass changed their wording |
| My Games (list, pictures, filter, archived, select mode, detail drawer, move review, remove review) | V + A | A | - | A | reading stage seen loading; drawer Esc and focus return verified |
| Game library (empty, scanning, scanned, drawer) | V + A | A | V | A | duplicate sticky header seen after the first pass |
| Add games (step 1, step 2, space check, empty library) | V | A | - | A | steps 3 to 5 (check, add, done) not walked |
| Update my games | V + A | A | - | A | applying not run |
| Make room | V + A | A | - | A | Remove and Tidy up reviews not opened |
| Card health | V + A | A | - | A | "Choose what to do" (repair) not opened |
| Backups and undo (empty) | V + A | A | - | A | a populated list was not seen |
| Clone to a new SD | V + A | A | - | A | plan only; no write exists |
| Waiting list | V + A | A | - | A | |
| Advanced: Dashboard, Updates, Apps, App Store, Firmware, Sources, Config, SSH, Utilities, Logs | V + A | A | - | A | dialogs behind these screens (source editor, config diff, utility panels) were not opened |
| Settings, Help | V + A | A (Settings only) | - | A | |
| Make this card current (review, working, result, undo, all cards) | V | - | - | - | the mock finished too fast to see the "working" state |
| Loader gallery | V | - | - | - | |
| First-run setup (`SetupModal`) | - | - | - | - | **not checked**: `App.tsx` only opens it when not in mock mode |
| Keyboard only | first Tab stops, focus ring, Esc and focus return on a drawer | | | | no full keyboard-only walk of every flow; trap and Esc read in `Dialogs.tsx` |
| Reduced motion | C only | | | | the browser tool here has no emulation switch; read in `tokens.css`, `motion.css` and the `styles:check` rule. The first pass says it emulated it; treat that as the stronger evidence |

**Could not be checked:** the native window (the real minimum size is 1180 x 760 in `tauri.conf.json`, see finding 7 correction), Windows and macOS rendering, High Contrast, a screen reader, a real engine or card, real artwork, first-run, the many-games timing on a slow machine, the card list's 5-second polling for flicker, any state that needs a real failure (card removed mid-job, helper missing, damaged package).

## Part 2 findings

| # | Screen | Pri | Category | Evidence | Contract risk | Recommendation | Effort |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 11 | My SD, every state | P2 | Hierarchy | Observed: two `btn-primary` on screen at once, "Look again" (header, always primary, `MySdView.tsx` `care-head-actions`) and "Make this card current" (hero). Same at 375. | "Exactly one filled primary per screen section" (UX.md 8.3). | Make "Look again" a secondary or ghost button whenever the hero has a primary. It is the primary only when nothing else is to do. | XS |
| 12 | My SD, empty card | P1 | Dead promise | Observed (NEWCARD): the header primary is "Look again"; "Set up this card" is `aria-disabled` with no tooltip and the reason ("coming in a later version") sits in a paragraph above it. The card then lists 16 single Install buttons (14 apps plus Atmosphere and Hekate) and no "install the starter set" action. | One obvious next step; nothing surprising. | Until blank-card setup is built (owner round 2, point 3) hide the button and the roadmap text; offer one "Install the starter set" that uses the Phase 3 install path already built. After it is built, make it the only primary. | S now, M for the setup |
| 13 | Sidebar badge | P2 | Wrong data | Code: `App.tsx` (about line 509) shows `stats.updateCount` on "Update my games". `stats` comes from `utils/updates.ts`, which counts homebrew from the workspace manifest, not game updates. The mock shows "1" on both "Update my games" and the legacy "Updates" because they share that value. My SD says "3 things behind" and has no badge. | The number must mean what the label says. | Feed the badge from the games plan count; give My SD a badge or dot for "things behind"; delete the manifest count with the legacy screens. | XS |
| 14 | Settings, Advanced | P1 | Destructive, no plan | Observed: red "Wipe the targets" and "Reset the records". Code: `useWorkspace.ts` `wipeTargets` asks through a native dialog written in English with raw paths (`sd:/atmosphere/`, `sd:/bootloader/`, `boot_bin:/...`, `hekate_ctcaer_*.bin`) and deletes them in the legacy `sd_root`, not the card chosen in the selector. The screen shows no plan, no card name and no undo. Todos.md records that the legacy entry points now ask the engine's main-card guard per entry point; whether this path is covered was not verified. | Say before, show after; safe by default; undo; plain words. | Remove both buttons with the legacy screens. Until then hide them behind Advanced > Maintenance, route Wipe through the care plan (named card, list of what goes, undo) or delete the feature. | XS to hide, M to rebuild |
| 15 | Settings, Dashboard, Utilities | P2 | Two models of "the card" | Observed: Settings "Card folder /media/demo/SWITCHTEST", "Boot Bin folder", Dashboard "Active SD / Active Boot Bin / Use as SD target", Utilities "Active SD Target", beside the sidebar selector. Known since `DESIGN_SD_CARE.md` 1.1; still true in the running app. | One idea of "the card". | Remove the legacy target concept with those screens; one selected card everywhere. | part of Phase C |
| 16 | Dashboard, Updates vs My SD | P2 | Contradiction | Observed (mock data, but from different sources): Dashboard/Updates show Atmosphere 1.9.1 to 1.9.2 and Hekate 6.3.0; My SD shows 1.12.1 to 1.12.2 and 6.5.5. Dashboard "Sources 4"; My SD "518 apps in the catalogue". Dashboard offers five install buttons (Check, Install all, Install updates, Apply post-install files, Run post-install actions). | Nothing surprising; one source of truth. | Retire Dashboard, Updates, Apps and App Store (My SD replaces all four); no merge work needed beyond rows already on My SD. | part of Phase C |
| 17 | Firmware (legacy) | P1 | Honesty | Observed: "Environment Safety Guard" prints "No verified Atmosphere minimum is published for this catalog entry; review the release notes" for both Atmosphere and Hekate; code: `minAtmosphere` and `minHekate` are never filled, so this verdict is constant. Extends finding 3. | An honest verdict. | Remove with finding 3; My SD's engine verdict replaces it. The "Daybreak" and "Firmware Downloader" wording goes too. | with 3 |
| 18 | Card selector, first-run, everywhere | P2 now, P1 at release | Vocabulary, release blocker | Observed: selector reads "Test card . SWITCHTEST" (truncated at the sidebar width) and "Memory card . SWITCH SD"; `card.role.*` = "Memory card" (main), "Test card", "Other drive". Code: first-run copy `setup.card.lead` says "We suggest your main card for looking and your test card for changes". The owner's real card is the look-only one. | Plain words; nothing surprising. | Name cards by what they are to the person ("Your card", the label, size) and drop role words; hide look-only wording once the owner lifts the guard (`DESIGN_SD_CARE.md` 21.1). Show the full label, let the selector grow or wrap. Rewrite the setup lead for one card. | M, with the guard change |
| 19 | Sidebar health vs Card health | P2 | Contradiction | Observed: sidebar "Healthy" beside a Card health page headed "A few things to look at" with two Problems; the "Good" item "Your files are all in the right places" sits above "One game is broken" (no game named, no button). Code: the adapter's `mapCard` defaults health to `unknown`, so the real sidebar may say "Not checked yet" instead; the mock says Healthy. | Errors that help; one truth. | One health source for sidebar, My SD and Card health. Sort findings by severity, collapse "Good" items to one line, name the game in every finding, give every Problem a button. Three-part text for a "Good" row is noise: one line is enough. | S |
| 20 | Card health, Make room | P3 | Duplicate path | Observed: two "Fix it" buttons with no object; the same leftovers appear as "Tidy up" on Make room and as findings on Card health. | One obvious next step. | Name the object ("Remove 4 empty folders"); one place offers the fix, the other links to it. | S |
| 21 | Make room | P2 | Missing action | Observed: the suggestions list offers only "Remove" for Cooking Carnival, Pixel Farm Days, Cafe Cuddles; no "Move to console storage" although moving frees the card without losing anything. The space bar has a large grey segment (appears to be everything else) not in the legend. | Safe by default: the gentler action should come first. | Offer "Move" before "Remove" on each suggestion; add "Everything else" to the legend. Verify the grey segment against the real engine. | S |
| 22 | Remove flow | P2 | Safety default | Observed: "Save a copy of each game first (NSP)" is unticked; the question comes before the sentence that says what will be removed; the part is named "Everything"; "NSP" on a main path. Code: `RemoveFlow.tsx` `exportFirst` starts false. Owner decision 2026-11-27 made the copy optional; this asks only whether the default should change. | Safe by default; plain words. | Default on once a copy folder is remembered (ask once); lead with "This removes X and frees Y"; say "a copy you can add back later" instead of NSP; name parts "The game, its update, 3 extras". | S |
| 23 | Add games | P2 | Complexity | Observed: step 1 "Where from" lists folders already ready and offers three footer buttons (Change folders, Choose games, Look again then choose); with no folders the wizard sends the person to another screen ("then come back"). Step 2 uses a filter chip row (Ready to add / New / Updates / Extras / Can't add / All), against UX.md 8.5. "Choose everything new" selected 508 games = 1.10 TB and printed a wall of "deselect these games" names; with the space panel only about 5 rows are visible at 1280x900. | One obvious next step; no wall of text. | Start at "Choose" when any folder is ready (step 1 only when none); embed "Add a folder" instead of leaving; replace chips with the existing Show menu; replace "Choose everything new" with "Choose what fits"; make the list the tallest thing on the page (fold the space bar into the footer). | M |
| 24 | Game library | P2 | Defect (new) | Observed after the first pass at 1280x900, scroll top 0: the in-list group header `lib-group` "A 15 games" and the sticky bar `lib-sticky-bar` "A 15 games" are both drawn, and the sticky bar covers the first row's name. The column header row (Game, Base version, Update, Extras, Size, State) is gone, so "Base" and "Complete" lose their header. Not seen at other widths: verify at 1920 and in the native window. | Hierarchy; no overlap. | Do not render the sticky bar until the first group header scrolls out; restore a header row or write the labels into each row. | S |
| 25 | Game library, My Games drawers | P2 | Wording | Observed: version shown as "Base", "Release 6", "Update 6" and "1.4.7" in one drawer; tag "Complete" has no object; tag "Not on SWITCHTEST" prints the card label in upper case; the part ids ("...0000", "...1000") are on the main path of both drawers (My Games has "Show every id", the library one does not). | Plain words; ids behind Details. | One version vocabulary ("version 1.4.7", "update 1.4.7"); "Has everything" or "Missing: update"; "Not on your card"; ids only under Details in both drawers. | S |
| 26 | Game library | P3 | Hierarchy | Observed (empty scan state): folder management (select "Used for: Games", "Add a folder", three folder rows, an "Other folders" block that lists "Firmware downloads") fills the top of the screen; two "Look for games" primaries (header and empty state). | One primary. | Collapse folders to the summary chips once one folder exists; drop the legacy "Other folders" block; one Look button. | S |
| 27 | My SD, Update my games, Dashboard | P2 | Duplicate paths, verbs | Observed: "Make this card current", "Update all", "Update everything", "Install updates", "Install all" and My SD's Games group "Compare with this card" all mean "make things current" at different scopes. "Update my games" repeats what My SD's Games group does. Code: the policy checkboxes ("Also add missing extra content", "Ask me before anything bigger than 2 GB") live in browser `localStorage` (`ssm.updatePolicy`), so the CLI and MCP do not see them. | One obvious next step; one engine, three faces. | One "Make everything current" review with scopes (start-up files, apps, firmware, games) as ticks in the review; keep "Update my games" as a view of the games scope only. Store the policy in the engine config. | M |
| 28 | Make-current result | P2 | Undo and result | Observed: after "Done", the drawer shows an Undo bar and the page behind it shows a second Undo bar, "Undo is available until the console uses the card" twice, and no next step ("Eject the card safely"). The review says "updates 3 things (39.4 MB)" but "Needed: 43.6 MB". | Show after; one way back. | Show one Undo (in the drawer; the page bar appears after the drawer closes); add "You can safely remove the card now" with the eject action; say why two sizes differ ("43.6 MB with the files saved first"). | S |
| 29 | Care drawer while working | P3 | Dead control | Code: `CareChange.tsx` passes a no-op `onClose` while working but `Drawer` still draws the X close button. Calm-progress copy says "keep the card plugged in", which is right, but the job blocks the whole app behind a modal. | Calm progress; no dead controls. | Hide the X while working; consider a docked progress strip so the person can keep browsing (the engine already holds one operation lock). | S |
| 30 | Drawers | P3 | Consistency | Observed: "Go back" on the move and remove reviews closes the whole drawer instead of returning to the game's detail; code: `Drawer` closes on a mouse press on the scrim even in review state (typed text and ticks are lost). | Nothing surprising. | Back returns to the detail; ignore scrim presses once a review has input. | S |
| 31 | Confirm labels | P2 | Pattern drift | Observed buttons that confirm a change: "Do it" (move), "Remove..." then "Remove it" (remove), "Make this card current", "Update everything", "Add", "Tidy up", "Fix it", "Try again" (waiting list, errors), "Choose what to do" (repair). | Every flow looks the same. | One rule: the confirm names the act and its object ("Move Castle Builders", "Remove 2 games", "Update 3 things"); "Try again" only for retries. Put the rule in `UX.md` 8.3 and test labels for a banned list ("Do it", "Fix it"). | S |
| 32 | Clone | P2 | Dead promise | Observed: nav item "Clone to a new SD"; the Clone button is permanently disabled ("It does not fit yet" or "plan only"); the default source is the main card `SWITCH SD` although SWITCHTEST is the selected card; "Hekate", "Atmosphere", "emuMMC (a partition)" in plain view. | A screen must be able to do its job; the selected card means the selected card. | Mark the entry "(preview)" or move it under Advanced until `clone_write` exists; default the source to the selected card. | XS |
| 33 | Waiting list | P2 | Dead end | `UX.md` 7 states no screen can add jobs. Observed: a list the app cannot fill; primary "Try again" means "run". Extends finding 10. | A job center people can use. | Until GUI entry points exist, show it only when it is non-empty (a badge on Activity); rename "Try again" to "Run these jobs". | XS |
| 34 | Backups and undo | P3 | Empty state | Observed: "Nothing to undo / Every change you make is saved here so you can put it back" and nothing else. Whether care changes (My SD) appear here was not verified. | Guidance. | Say which changes appear, link to My SD, show the retention rule. Verify that care runs are listed. | XS |
| 35 | Everywhere | P2 | Glossary unused | Code: `Term` (`kit/basics.tsx`) is the glossary tooltip and no screen uses it (seven `glossary.*` keys exist). UX.md 4 and the contract's rule 1 promise a tooltip for each term. | Plain words with one tooltip each. | Use `Term` for memory card, console storage, extra content, firmware, undo and permission at first use on each screen; add Atmosphere, Hekate, emuMMC, theme. | S |
| 36 | Legacy screens | P2 | i18n, style | Observed and counted: see "Hard-coded string inventory" (365 visible text runs, 90 labels, about 75 log and dialog strings, 256 inline `style={{}}`). Also tile grids (Utilities, App Store), a chip row (App Store), raw ids ("ID: atmosphere", "Order #10"), paths on the main path ("/switch/tinfoil/tinfoil.nro"), "Reinstall" on an up-to-date item, `confirm()` and `prompt()` (`RemoteView.tsx`). | Plain words; one component language. | Retire rather than translate: Dashboard, Updates, Apps, App Store, Firmware, SSH, Utilities (preflight and sysmodules move into My SD). Translate and restyle only what survives (Sources, Config, Logs). | L, mostly deletion |
| 37 | SSH | P1 | a11y, honesty | Extends finding 1. Observed: six inputs (address, user, password, mount root, remote path, editor) have only placeholders and no label association; "Save Overwrite" writes straight to the console file system; native `confirm()` and `prompt()` for delete and new folder. | Never a password; accessible names. | Covered by the FTP replacement; do not polish the current screen. | with 1 |
| 38 | Legacy errors | P2 | Three-part errors | Code: legacy hooks report failures through `addLog(\`...: ${error}\`)` (about 56 call sites in `useUpdates.ts`, `useSources.ts`, `useConfigs.ts`, `useSsh.ts`, `useWorkspace.ts`, `useUtilities.ts`), the raw error ends up in the Logs screen, which has no copy or save button. Not seen as a visible failure in the mock. | Errors in three parts; raw text under Details. | Route survivors through `ErrorPanel`; add "Copy details for support" to Logs and to every `ErrorPanel` Details block. | S |
| 39 | All screens | P2 | a11y, Windows | Code: `base.css` sets `:focus-visible { outline: none; box-shadow: var(--focus-ring) }` and no `forced-colors` rule exists anywhere, so in Windows High Contrast the focus ring and control borders can vanish. Zero `:active` rules in 7,413 lines of CSS. | Keyboard complete; Windows is first class. | Add `@media (forced-colors: active)` with a real `outline: 2px solid Highlight`; keep the ring for normal mode; add pressed states. | XS to S |
| 40 | Sidebar, My SD | P3 | a11y, headings | Observed: the new nav sections render `h2 "Games"` and `h2 "Card care"` before the page `h1` in DOM order; "Games" is an h2 in the nav and again an h2 and an h3 on My SD; My SD repeats "Apps" as h2 then h3 and "Games" as h2 then h3. | Screen-reader outline makes sense. | Use `p` or `div` with `aria-label` for nav section labels; one heading per section. | XS |
| 41 | Controls | P3 | a11y, targets | Measured: at desktop the only controls under 32 px are legacy checkboxes (Apps, Sources, 20x20, the label is on `aria-label` but the box is the target), clone radios (20x20 inside a larger label), and one 152x20 link ("Configure path in Settings"). At 375 with a 40 px threshold: Update, Install and Look closer buttons are 36 px high, List and Pictures toggles 38, favourite stars 32x32, all disclosure buttons ("Details", "Technical details", "What is inside", "Hide folder options", "All cards") 32 px. `UX.md` 6 promises 44 px for primary controls and 40 for the rest. | Large, touch-friendly targets. | Raise row buttons and toggles to `--target-min` (2.75 rem) or correct the doc to the 32 px reality (WCAG 2.2 AA asks 24 px, so this is a polish and doc-truth item). | S |
| 42 | App | P3 | a11y, text size | Code: `tauri.conf.json` has no `zoomHotkeysEnabled`, and Settings has no text-size control, although `UX.md` 6 and 8.4 rely on "the person's text size setting". Text only scales with operating-system scaling. | Text scales. | Add a Text size setting (root font size 100 / 115 / 130 %) or enable webview zoom; test 200 %. | S |
| 43 | Look-only card | P2 | State styles | Observed: disabled is `opacity 0.6` only. On the main card eight buttons (Make this card current, 3 Update, 4 Install) look nearly live, the reason is only a tooltip plus a paragraph. Muted text at 60 percent is 2.73:1 light and 3.37:1 dark (disabled is exempt, but unreadable). | Disabled, not hidden, with a plain reason, without noise. | One banner "Your main card is look-only" at the top and fewer disabled buttons (show one disabled primary, drop the row buttons); stronger disabled style (no shadow, hatched or grey fill). | S |
| 44 | Branding | P3 | Consistency | Observed: browser/title `Switch SD Card Updater Next` (`index.html`), window title `Switch SD Manager` (`tauri.conf.json`), sidebar "Switch SD Manager", package `switch-sd-mgr`; the document title never changes per screen. | One name. | One product name in all four; set `document.title` to "My Games - Switch SD Manager". | XS |
| 45 | Toasts | P3 | a11y, timing | Code: `Feedback.tsx` dismisses every toast after 6 s, with no pause on hover or focus, whatever its length. | Calm; never the only copy. | Pause on hover/focus, scale time with length, keep errors until dismissed. | XS |
| 46 | My SD | P2 | Hierarchy, density | Observed: the two things most people ask ("are my games OK, is the card healthy") are the last two blocks, below a 15-row Apps list that grows with the 518-app catalogue; "Games" and "Card checks" are one-line afterthoughts. Roadmap lines: "Browse more apps ... coming next", "Setting up an empty card is coming in a later version". | What needs attention first. | Open with one status row per area (Start-up files, Firmware, Apps, Games, Card checks), each with a verdict and a jump; fold Apps behind its row; remove roadmap lines. | M |
| 47 | First-run setup | P2 | Complexity (docs and code) | Code: `SetupModal` has five steps (card, keys, folders, sources, ready) and three of them ask for decisions with sensible defaults; copy names "Lockpick_RCM", "prod.keys", "Data folder", "Your own files folder". Not seen running. | One obvious next step; nothing to decide that the app can decide. | Two screens at most: card, keys (with the plain how-to). Folders and sources get defaults and live under Settings. Make the modal visible in mock mode so it can be tested (`App.tsx` hides it when mocked). | M |
| 48 | Library, status | P3 | Fixture | Observed in the mock: the toast says "Found 519 games" while the header says "520 games"; "Move to console storage" says "After this, 41.2 GB will be free" although it moves 3.69 GB off a card that already has 41.2 GB free. May be fixture values; check against the engine. Extends finding 8. | Consistency. | Fix the mock model, then assert in tests. | XS |
| 49 | My SD "All cards" | P2 | Staleness | Observed: after "Make this card current" the page says Atmosphere 1.12.2 while the "All cards" row for the same card still says "Atmosphere 1.12.1, Hekate 6.5.5". Possibly mock only. | Show after. | Reload the card list after a change; verify in the native app. | XS |
| 50 | Settings | P2 | Settings that should not exist | Observed and counted: Boot Bin output, File name pattern (`{folder}`, `{file_name}`), Card folder, Boot Bin folder, Data folder, Your own files folder, Files to skip, "Keep a backup of a settings file", Wipe, Reset; "blawar/titledb on GitHub" in the main text; a Save button on a page where other switches apply at once. | Nothing to decide that the app can decide. | Keep Appearance, Updates, Names lookup, Folders (backups, downloads only), Run setup again. Move the rest to Advanced or delete. Make every control either apply at once or all go through Save. | S |
| 51 | Help | P2 | Truth | Extends finding 4. Observed: Help teaches "Choose an SD target ... Boot Bin ... Install all ... SSH" and mentions none of My SD, Game library, Make this card current or Undo; the support block prints a personal payment handle. | Help tells the truth. | Rewrite around five tasks; keep a short support block with a link rather than a handle. | M |
| 52 | Loading, gallery | P3 | Complexity | Observed in `?gallery=1`: five scene families (card, shelf, update tiles, stages, orbit) with washes and glow, while `UX.md` 8.1 forbids gradients and glow; counters such as "8 of 32" carry no noun. Cheap, calm strips are what the main screens actually use. | Calm progress; one look. | Keep the strip and the stepper; retire two scenes (orbit, tiles) unless a real screen needs them; add the noun to every counter. | M |
| 53 | Offline, My SD | (resolved by the first pass) | Honesty | Observed before the pass: green "Your card is up to date" above "showing what was found 3 hours ago". The first pass changed the wording (`care.hero.current.saved`). Not re-checked in the native app. | | Verify with genuinely stale data. | - |

### Corrections and additions to the preliminary findings

- **Finding 7 (375 px).** The native window cannot be that narrow: `src-tauri/tauri.conf.json` sets `minWidth` 1180 and `minHeight` 760, and the `max-width: 800px` layout is unreachable there. The 375 px results are useful for text scaling and any future web build, not as native evidence. At 375 the legacy Sources screen has content 710 px wide in a 375 px column (hidden overflow); no other screen overflowed.
- **Finding 6 (two "Look again").** In code the sidebar one is an icon-only refresh button named "Look again" (`onboarding.refresh`) beside the card select; the My SD one is the labelled primary. Rename the icon button "Refresh the card list" and drop its text name. See finding 11 for the primary clash.
- **Finding 10 (Waiting list).** See 33.
- **Method note on reduced motion.** The first pass says emulation was confirmed. This pass could not emulate it and read the CSS only. `tokens.css` zeroes durations and `styles:check` enforces the rule; both agree.
- **Positive confirmations.** Windowing holds: with 520 library games the DOM held 333 nodes (16 rows) and about 47 MB of JS heap. The skip link is the first Tab stop, the card select second, the focus ring is clearly visible, Esc closes a drawer and focus returns to the row that opened it. My Games remembers List or Pictures. Content stays capped at 1248 px on 1920 wide.

## Measured accessibility results

### Contrast (WCAG 2.2 AA: 4.5:1 text, 3:1 large text and controls)

Computed from `src/styles/tokens.css` (script run in the scratchpad, ratios rounded):

| Pair | Light | Dark |
| --- | --- | --- |
| Text on page / surface / sunken / tint | 15.9 / 17.2 / 14.7 / 14.4 | 14.3 / 12.9 / 11.6 / 10.4 |
| Muted text on page / surface / sunken / tint | 6.8 / 7.3 / 6.3 / 6.1 | 7.0 / 6.3 / 5.7 / 5.1 |
| Accent text on page / surface / tint | 6.3 / 6.8 / 5.7 | 8.0 / 7.3 / 5.8 |
| Good, warn, danger text on page | 6.1 / 6.7 / 6.1 | 8.6 / 9.0 / 7.8 |
| Good, warn, danger on their tint | 5.6 / 6.3 / 5.4 | 6.6 / 6.8 / 6.4 |
| Text on filled accent, on filled danger | 6.8 / 6.5 | 7.7 / 7.5 |
| Control border vs page / surface / sunken / tint | 4.0 / 4.3 / 3.7 / 3.6 | 4.8 / 4.3 / 3.9 / 3.5 |
| Focus ring (accent) vs page | 6.3 | 8.0 |
| Chart series 1 to 8 vs page | 4.4 4.7 4.0 3.1 3.4 3.1 3.1 4.0 | 6.9 6.4 6.8 8.0 8.3 8.7 9.2 7.2 |
| Hairline `--border` vs page / surface (decoration) | 1.3 / 1.4 | 1.4 / 1.3 |
| Art tile placeholder vs page | 1.2 | 1.3 |
| Disabled (opacity 0.6): text on surface / muted on page | 4.5 / 2.7 | 5.6 / 3.4 |

Reading: every text pair passes AA with room. Weak spots are non-text: light series 4, 5, 6 and 7 are 3.1 to 3.4:1 against the page (they pass 3:1 by 0.1; the bars need the 2 px gaps and the legend, which they have); the placeholder art tile has almost no edge (1.2:1) so a game without a cover sits on the page without a border; rows are separated only by 1.3:1 hairlines, which is a design choice, not a failure, because nothing relies on them being found.

In the page, with real computed colours (alpha-blended backgrounds, opacity included): **no text under 4.5:1** on My SD in dark and light, on the nine game screens in light, on the legacy screens Dashboard to Settings in light, on the new Game library in both themes at 1280x900, and on all 22 screens at 375 in dark. The lowest value seen on My SD is 5.5:1 (the monogram letters) and 5.7 (count badge). Not measured: Help in light, the loader gallery, any dialog other than the make-current drawer (visually only), dark theme at 1280 on screens other than My SD and the library.

### Hit targets, names, structure

- Controls without a programmatic name: **none** on any new screen; six on SSH (placeholder only).
- One `h1` per screen everywhere; heading order problems in finding 40; landmarks present (`aside`, `nav` "Main menu", `main`, `header`).
- `aria-current="page"` on the current nav item; `aria-live` regions present on My SD and Game library; the toast region is polite.
- Targets: see finding 41.
- Focus: visible ring on every control tried; skip link first; trap, Esc and return to opener verified on the game drawer; Esc closes the Filter menu (code).
- Not verified: screen-reader output (the tree and tests only), focus order inside every dialog, Windows High Contrast (finding 39).

## Hard-coded string inventory (i18n leaks)

`src/locales/en.json` holds 1,536 keys; `care` (237), `library` (158), `clone` (100), `error` (99), `loader` (94), `setup` (83), `games` (75), `add` (75) and `settings` (70) are the big groups. The new screens go through `t()`; the leaks are all in the legacy screens and shared legacy modals. Counted with a TypeScript AST walk over every `.tsx` outside tests: JSX text that contains letters, string attributes `title`, `aria-label`, `placeholder`, `alt`, `label`, `description`, and first-argument literals of `addLog`, `confirm`, `prompt`, `alert`.

| File | Visible text runs | Labelled attributes | Log or dialog strings |
| --- | --- | --- | --- |
| `src/views/utilities/UtilitiesPanel.tsx` (946 lines, 100 inline styles) | 133 | 2 | 0 |
| `src/views/DashboardView.tsx` | 48 | 23 | 0 |
| `src/views/RemoteView.tsx` | 30 | 16 | 4 (`confirm`, `prompt`) |
| `src/views/FirmwareView.tsx` | 27 | 2 | 0 |
| `src/views/ConfigView.tsx` | 23 | 6 | 0 |
| `src/views/HelpView.tsx` | 26 | 1 | 0 |
| `src/views/AppsView.tsx` | 19 | 7 | 0 |
| `src/components/SourceEditorModal.tsx` | 15 | 10 | 0 |
| `src/views/UpdatesView.tsx` | 12 | 7 | 0 |
| `src/views/SourcesView.tsx` | 8 | 6 | 0 |
| `src/views/CatalogView.tsx` | 7 | 5 | 0 |
| `src/views/LogsView.tsx` | 4 | 3 | 0 |
| `RawConfigDiffModal`, `RawSourcesModal`, `StructuredConfigPreviewModal` | 4 each | 0 | 0 |
| `src/App.tsx` | 0 | 0 | 13 (`addLog` template strings) |
| `src/views/SettingsView.tsx`, `UtilitiesView.tsx`, `UtilitiesDashboard.tsx` | 1 | 2 | 0 |
| **Total (19 files)** | **365** | **90** | **17** |

Not in that count, because they are `.ts`: about 56 more `addLog(...)` and `notify(...)` call sites in `hooks/useUpdates.ts` (26), `useSources.ts` (11), `useConfigs.ts` (9), `useSsh.ts` (6), `useWorkspace.ts` (2), `useUiSettings.ts` (1), `views/utilities/useUtilities.ts` (1), and the long English confirmation text in `useWorkspace.ts` `wipeTargets` (native dialog). Strings that only reach the Logs screen are low risk; the ones that reach a dialog or notification (`notify` in utilities, `wipeTargets`) are not.

**How to make this policy-testable.** Add a vitest `i18n-leaks.test.ts` that runs the same TypeScript AST walk and compares per-file counts with a committed allowlist (the table above). The test fails when a file's count goes up or a new file appears, and the list only shrinks. Ignore `*.test.tsx`, `LoaderGallery.tsx` (already on `t()`), and tag or symbol-only text. Retiring the legacy screens (Phase C) deletes about 90 percent of the list; what remains (Sources, Config, Logs and three modals) is about 65 runs.

Other mixed-in language: 256 `style={{...}}` props in `.tsx` (UtilitiesPanel 100, FirmwareView 54, ConfigView 27, CatalogView 20, DashboardView 14, UpdatesView 10), against the "no inline decoration" rule (UX.md 8.5). The CSS is tidy otherwise: font sizes use five tokens (caption is 87 of 115 uses, so the app is mostly 13 px text; consider 14 px for secondary text), radii use tokens, the only non-token shadows are `none`; z-index has eleven ad hoc values (1 to 2000) with no scale.

## Terminology and tone: counts and glossary proposal

Counted in `en.json` values (number of strings): card "the card" 80 vs "memory card" 18 vs bare "SD" 5 vs "SD target" 2; extras 57 vs "extra content" 13 (the legacy and drawer rows say "Extra pack" in places, the games list says "Extra content", the filter says "Has extra content", archived says "Extra archived"); "firmware" 28, "console software" 1, "firmware" 4 plus the legacy screen titles ("Firmware Downloader", "Download Firmware 23.5.0"); "Look again" 14, "Check again" 5, "Check for updates", "Scan", "Look for games", "Look closer"; "catalogue" 2 vs the legacy "App Store Catalog"; "console storage" 7 vs "On the console" 6; game vs "title" 9; roles "Memory card", "Test card", "Other drive".

| Say (one word everywhere) | Not | Reason and rule |
| --- | --- | --- |
| **memory card**, or "your card" in a sentence about the selected one | the card, SD, SD target, volume, drive, Test card | Name a card by its label and size; roles are internal. |
| **console storage**; badge "On the console" | NAND, system memory | One pair: "On the card" and "On the console". |
| **game**, **update**, **extra content** | title, base, patch, DLC, add-on, "Extra pack" | Drop "base" from visible text: "the game". |
| **firmware** | firmware, console software, Daybreak | The row on My SD says "Firmware". |
| **start-up files** (Atmosphere, Hekate named once) | CFW, payload, bootloader, "Boot Bin" | Show the names in parentheses only where the person needs to recognise them. |
| **apps** | homebrew, NRO, sysmodule, overlay, "background module" | Group heading "Apps"; kind words ("overlay", "background module") only as a small hint. |
| **Look again** (a read, nothing changes) | Check again, Scan, Refresh, Rescan | One label for every re-read of the same thing; the icon-only refresh is "Refresh the card list". |
| **Make current** (bring things up to date) | Update everything, Install all, Install updates | One verb family: "Update 3 things", "Make this card current". |
| **Remove** (final) / **Move** (reversible) / **Undo** | Delete, Uninstall, Wipe, Reset, Rollback | Remove is final and says so; Move says "you can move it back". |
| **catalogue** (British spelling already in `en.json`) | catalog, store | Pick one spelling for the whole app. |
| **Details** (the one disclosure label) | Technical details, What is inside, Show every id | One label, same place, in every drawer. |
| **Waiting list** or **Recent work** | Queue | Decide with the Activity merge (see Simplify). |

Tone: the new screens speak in short second-person sentences ("Nothing was changed."); the legacy screens speak in product copy ("Phased sequencing", "Premium Utilities", "Clean setup + maintenance", "Security Shield ... prevent telemetry ban risks"). The contract wants the first voice everywhere; an audit-wide rule for tests is "no sentence over 25 words on a main path, no Title Case buttons, no marketing adjectives".

## Per-screen notes (what was seen, beyond the findings)

- **My SD.** Strong core: one sentence says what would happen ("update 3 things, switch off 2 Home Menu themes first, because the firmware changes"), per-row state words, "Can't tell which is newer" instead of a guess, the make-current review is the best screen in the app (steps, sources, sizes, safe-first, themes in advance, Undo, check after). Weak: two primaries (11), order (46), dead promises (12), "Look closer" for firmware is an extra click for a read the app could do on attach, descriptions cut to one line with no way to read them ("Works with firmware ..."), "installed by this app" and "background module" on a row, host names (`switch.cdn.fortheusers.org`) in the review, "Show" as the button that selects a card in "All cards" (use "Use this card"). The empty card shows 16 single Installs; the main card shows eight greyed buttons.
- **My Games.** List and Pictures both good; archived games are handled calmly and the cleanup button is correctly danger-styled. Weak: the status column says "Update archived", "Extra archived" (jargon; say "Update no longer on the card"), "Needs attention" is not explained on the row, select mode offers only Remove (no bulk Move, Update, Export, Check), sort has three options (no "Smallest" or "Recently added"), the first load shows "Reading your games" strip plus "15 games" in three places (subtitle, strip, counter). The Pictures grid leaves a visible gap under each label (fixed row height).
- **Game library.** Good empty state ("Where are your game files?"), a calm scan with counts and Stop, a windowed list (333 nodes for 520 games). Weak: defect 24, wording 25, folder block weight 26, "Complete" and "Not on SWITCHTEST" stacking two tags per row doubles the row height, no "Add to card" on the row itself (only in the drawer and in Add games), no bulk "Add selected to card" from here (the flow lives in Add games step 2, which repeats the same list).
- **Add games.** Safe flow with a space check that names how far over; weak points in 23. "Put new games on: the memory card / console storage" is a decision the app can make (put them where they fit, say so, allow change).
- **Update my games.** Clear and honest ("This updates Magic Library and uses 371 MB more. Nothing else changes."); good Details disclosure. The two policy ticks are below the fold and are stored only in the web view (27). "Check automatically" is not shown (good).
- **Make room.** Calm, one primary ("Tidy up"), space map with names and sizes. Weak: 21; "Leftovers" section lists categories with counts but no list and no action; the legend colours repeat in the bar without patterns, so the bar relies on colour plus the legend text (acceptable here).
- **Card health.** Best text in the app (three parts). Weak: 19 and 20; every finding repeats three labelled blocks, so five findings read as 15 paragraphs; the "Good" finding deserves one line.
- **Backups and undo, Waiting list.** See 33 and 34. Waiting list "Almost done: finishing up on the memory card" is a good plain-language state; "Technical details" disclosure is right.
- **Clone.** The "this screen only looks and plans" banner is honest; the plan itself is clear (what to copy, how much, over by); see 32. Eight category tiles each with "What is inside" is dense; collapse to one list with checkboxes.
- **Dashboard (legacy).** Eight overlapping calls to action, "Reset manifest" on the front page of Advanced, no relation to the selected card (15, 16).
- **Updates (legacy).** "Batch install preview", "Phased sequencing", "Order #10", "Reinstall" on current items; replaced by My SD.
- **Apps (legacy).** Red "Uninstall" on every row, file paths in plain view, unlabelled 20 px checkboxes; replaced by My SD row actions.
- **App Store (legacy).** Tile grid with "ID: atmosphere", filter chips, "Sync Catalog", "Download & Install" and "Upgrade App": the three words differ from My SD's.
- **Firmware (legacy).** 17 and finding 3.
- **Sources (legacy).** "Raw JSON", "blacklist roles", "smart path", "#10"; delete without undo (a red "Delete" on each row; the confirmation exists per UX.md 8.6); content 710 px wide at 375.
- **Config (legacy).** Two cards, "Hekate settings hekate_ipl.ini" and "Exosphere settings exosphere.ini": raw file names on the main path.
- **SSH (legacy).** Finding 1 and 37.
- **Utilities (legacy).** Tile grid of eight unrelated tools, "Premium Utilities", "Logo Customizer", "Security Shield", "Emulation Doctor", 946 lines and 100 inline styles in one panel; preflight and sysmodules belong in My SD, the rest in Advanced > Tools or out.
- **Logs.** Terminal look is fine for Advanced; needs copy and save, a level filter, and a plain "nothing to report" state (it shows "1 line").
- **Settings.** 50.
- **Help.** 51; also no shortcut list (there are none), no glossary, no "what is new".
- **Loader gallery.** Good internal tool; see 52. It is the only place with a Reduced motion switch.
- **First-run.** Not seen (47).

## Cross-cutting issues

1. **Confirm pattern.** Three real patterns exist: a review drawer (move, remove, make current, update), a modal `ConfirmDialog` with a typed name (remove), and native `confirm()` and `prompt()` (legacy). Buttons differ (31). Recommendation: one `PlanReview` + one confirm label rule; delete the third pattern.
2. **Progress pattern.** Good: `JobProgress` with stages, real bar, "keep the card plugged in", Stop only while safe. Gaps: the job blocks the app behind a modal drawer (29); progress disappears when the drawer closes (no tray); the engine has one lock, so a docked tray is feasible.
3. **Undo pattern.** Update has an `UndoBar` on its page; make-current shows one in the drawer and one on the page at once (28); move says "move it back"; remove says final. `Backups and undo` is empty and its relation to My SD's undo is unclear. A single "Recent work" list that shows each change with its Undo or Move back button would make visibility consistent (Simplify).
4. **Loading pattern.** Strip, skeleton rows, scenes: good. Staged results never jump; the 5 s card polling and the "Look again" flows did not visibly flicker in the mock (not tested against a real card).
5. **Empty and error states.** Empty library and empty undo list exist; empty card is half built (12); the first-run and failure states could not be seen (no real failure in the mock, `online=offline` only).
6. **Persistence.** Remembered: theme, selected card, My Games view, library grouping, update policy, favourites, the undo journal's friendly names (all in web view `localStorage`). Risky: favourites, update policy and the journal are lost with the web view's data, and the CLI and MCP never see them; they belong in the engine's config.
7. **Layout.** One page width and one header pattern on the new screens; the legacy screens have no page-title pattern and nested boxes.
8. **Platform.** Nothing here was seen on Windows or macOS; focus and forced-colours behaviour is the first risk (39).

## Simplify: remove, merge, automate

**Remove** (after the My SD replacements, `DESIGN_SD_CARE.md` 16 and 27): Dashboard, Updates, Apps, App Store, Firmware (the row on My SD stays), SSH (the FTP page replaces it), the workspace target concept (Card folder, Boot Bin, Active SD), Wipe and Reset, the Order numbers, "Reinstall" on current items, `confirm()` and `prompt()`, the Waiting list entry until it can be filled, the Clone entry until it can write, the tip handle in Help, Premium Utilities tiles that duplicate My SD (Preflight, Sysmodules).

**Merge:**
- My Games + Game library into one **Games** workspace (owner-approved in finding 5); keep one drawer component for both.
- Card health + Make room into **Card care**, one report and one page with two sections (Space, Health); one place to remove leftovers.
- Backups and undo + Waiting list + Logs summary into **Recent work** (queued, running, finished, with Undo or Move back); Logs stays in Advanced as diagnostics.
- "Update my games", My SD Games group and the make-current review into one **Make everything current** with scopes as ticks.
- The two drawers (My Games detail, Library detail) and the three pickers (Add games step 2, Library list, Make room suggestions) onto one row and one state vocabulary.

**Automate (the app decides, the person can change it later):**
- Open the last used writable card on start; when exactly one writable card is attached, select it and say so.
- Look at a card when it is attached (a read) and again when the window regains focus after a long time, instead of "Look again" and "Look closer".
- Choose where new games go (card or console storage) from free space and say why.
- Skip Add games step 1 when folders are ready; remember the copy-before-remove folder; default the policy ticks.
- Folders and sources in first-run: defaults, never a question.
- Safe-eject reminder after any write; offer "Make current" when a known-behind card is attached.

## What is missing, ranked

Ranked by value to a first-time owner, then by cost.

1. **Install the starter set / blank-card setup** in one review (owner round 2, point 3). The engine already installs; the screen offers 16 single buttons.
2. **One "Make everything current"** for start-up files, apps, firmware and games, for one card and then for all writable cards.
3. **Recent work with visible undo** (a history that shows what changed on which card and when, with Undo or Move back per row).
4. **Safe-eject and card-attached awareness**: auto-open or toast when a known card is plugged in; "safe to remove" after a write; an opt-in desktop notification when a long job finishes.
5. **Drag and drop**: a folder onto the window adds a game folder; files onto Add games stage them.
6. **Keyboard shortcuts and quick search**: today only Esc and the skip link exist. Add `/` to focus search, `g` then a letter to go to a screen, and a command palette (Ctrl+K) that searches games, apps and actions.
7. **Bulk actions beyond Remove** in My Games and the library: Move selected, Update selected, Export selected, Check selected.
8. **Help in context**: the `Term` tooltips (35), a "What does this mean?" link in every plan review, a five-task Help page, a first-use tour on My SD that shows once.
9. **Diagnostics for support**: "Copy details" on every error and in Logs; an export of the last run's report (the update policy design already plans reports).
10. **Docked job tray** so a long job does not freeze navigation, with the Stop button and plain words.
11. **Offline mode as a state**, not a line of small text: a banner "Working offline, using information from 3 hours ago" and disabled online actions with reasons.
12. **A text size setting and a high-contrast pass** (39, 42).
13. **Update policy and schedule** with a report (the 9.1 design), after the above.
14. **Sort and filter memory per screen**, "recently added" and "smallest" sorts, saved filters.

## Prioritised backlog (phases for one agent each)

Order follows the owner's round 2 sequence (`DESIGN_SD_CARE.md` 27.7: UX audit, then a visual-consistency pass including removal of the legacy screens and SSH). Phases are sequential unless noted; none touches `src-tauri/` except where stated.

| Phase | Work | Findings | Acceptance | Effort |
| --- | --- | --- | --- | --- |
| A. Trust sweep (one day, can start now) | The quick wins below, plus hide Wipe and Reset, hide "Set up this card" and every "coming ..." line, the Clone and Waiting list entries marked or hidden, one Undo in the result, badge source fixed. | 11, 12, 13, 14, 28, 32, 33, 44, 45, 53 | No screen has two primaries; no dead button without a reason in the label; no roadmap copy on a main path; unit tests for each | S |
| B. My SD, the front page | Status row per area, Apps folded, one primary, empty-card starter set, look-only banner, result with eject, "All cards" reload, Term tooltips, Use this card. | 11, 12, 28, 35, 43, 46, 49 | A first-time person can state in one sentence what the page asks them to do; screenshot set in both themes | M |
| C. Retire the legacy screens (needs the owner's go) | Delete Dashboard, Updates, Apps, App Store, Firmware, SSH, Utilities (fold preflight and sysmodules), workspace target settings, Wipe, Reset; keep Sources, Config, Logs restyled and translated; remove `useUpdates`, `useSsh`, `utils/updates.ts` if unused. Add the FTP page as a separate phase. | 14, 15, 16, 17, 36, 37, 38, 50 | `i18n-leaks` allowlist at 65 runs or fewer; zero inline `style` in surviving screens; policy test still passes; `repo_policy` rows updated | L |
| D. Games workspace | One Games workspace (On your card / In your folders), one drawer, wizard starting at Choose, Choose what fits, chips replaced, bulk Move and Update, column header and sticky fix, wording of versions. | 5, 21, 22, 23, 24, 25, 26 | Defect 24 fixed and tested at 1280 and 1920; every row has one next action; one drawer component | M |
| E. Card care and Recent work | Card health + Make room merged, one health source, named findings, one confirm label rule, Recent work list with Undo and Move back, dock for running jobs. | 19, 20, 27, 29, 30, 31, 33, 34 | One place for each fix; every change appears in Recent work with its way back; label rule tested | M |
| F. Accessibility pass | Forced colours, `:active`, heading order, target sizes or doc correction, text size setting, toast timing, drawer `inert` behind, a vitest axe sweep per screen. | 39, 40, 41, 42, 45 | Sweep passes on every screen in both themes; High Contrast checked on Windows by the owner | M |
| G. Language pass | Rename to the glossary, `Term` everywhere, tone rules as tests, Help rewrite, Settings trimmed, first-run reduced to two screens and visible in mock mode. | 18, 35, 47, 50, 51 | `i18n-leaks` and a vocabulary test (banned words list) in CI | M |
| H. Premium features | Notifications (opt-in), drag and drop, shortcuts and Ctrl+K, offline banner, diagnostics copy, bulk actions. | missing list 4 to 11 | Each has a plain description in Help and a test | L, split across two agents |
| I. Native and real-data verification | Click through every screen in the Tauri window on Linux, then Windows and macOS: first-run, High Contrast, scaling, real artwork, 530-package share, a real failure of each kind. | all unverified rows | A short signed-off checklist in this file | M, needs the owner |

## Quick wins (each under one hour)

1. Make "Look again" in the My SD header secondary whenever the hero has a primary (11).
2. Hide the dead "Set up this card" button and the two "coming ..." lines (12, 46).
3. Feed the "Update my games" badge from the games plan (13).
4. Hide "Wipe the targets" and "Reset the records" behind a typed confirmation until Phase C (14).
5. Add `@media (forced-colors: active) { :focus-visible { outline: 2px solid Highlight } }` (39).
6. Use `p` with `aria-label` for the nav section labels instead of `h2` (40).
7. Set one product name and a per-screen `document.title` (44).
8. Pause toasts on hover and focus (45).
9. Show one Undo, not two, after a change (28).
10. Rename "Do it" to "Move [game]", "Fix it" to the object ("Remove 4 empty folders"), "Try again" on the Waiting list to "Run these jobs" (31, 33, 20).
11. Change "Show" in the All cards list to "Use this card".
12. Hide the drawer's close X while a job runs (29).
13. Default the Clone source to the selected card (32).
14. Wrap `Term` around "memory card", "extra content" and "firmware" on My SD (35).
15. Write the "Base / Release / Update" vocabulary into one helper used by both drawers (25).

## What this pass could not verify

Native window behaviour and sizing, Windows and macOS, High Contrast, any screen reader, first-run setup, real engine failures and the three-part errors they produce, real artwork and the 530-package share, a populated Backups list, the working state of make-current (the mock finishes too fast), steps 3 to 5 of Add games, the Remove and Tidy up reviews on Make room, keyboard-only use of every dialog, the card list polling for flicker, reduced motion emulation (read in code only), 1920x1080 for any screen except the library, and light theme for Help and the loader gallery.

---

# Implementation status (updated 2026-11-30, nothing committed yet: "fixed in working tree")

Each row says what is **done**, **partly** done or **open**, and where it is tested. Phase A is the trust sweep, Phase B is My SD. The audit's own text above is left as it was written; this section is the only place that records progress.

## Phase A: trust sweep and the 15 quick wins

| Finding | Status | What changed and where it is tested |
| --- | --- | --- |
| 6 (two "Look again") | done, fixed in working tree | The card list's icon button is "Refresh the card list" (`CardSwitcher.tsx`); My SD keeps "Look again". `App.test.tsx`. |
| 11 (two primaries on My SD) | done, fixed in working tree | The header "Look again" is secondary whenever the hero has a filled button; the Game library header Look button gives up its fill to the empty state's or the selection bar's. `primaries.test.tsx` sweeps every game screen and the My SD states. |
| 12 (empty card: dead "Set up this card", roadmap line) | partly, fixed in working tree | The dead button, "coming in a later version" and the "Install" buttons that could never work on an empty card are gone; the page says the card is empty and what to do first, and Look again is its one primary (`care.test.tsx`). **Open:** the "Install the starter set" action needs an engine change: `core::carecurrent::plan_for` and `WritableCard::open` refuse a `blank` card on purpose (`not_a_switch_card`). Blank-card setup is the owner's later phase, so it was not touched. |
| 13 (badge counts the wrong thing) | done, fixed in working tree | "Update my games" shows the number of updates the games plan found for the chosen card (`GamesContext.updateCounts`, reported by `UpdateGamesView`); the legacy "Updates" entry keeps its own app count until Phase C. The number appears once the plan has been read (the app never starts a heavy card read just for a badge). `App.test.tsx`. **Open:** a "things behind" mark on My SD (Phase B). |
| 14 (Wipe and Reset) | partly, fixed in working tree | Folded under Settings > Advanced > Maintenance; each needs a typed word ("wipe", "reset"); the Dashboard's Reset asks the same. `App.test.tsx`. **Open:** removal with the legacy screens (Phase C) and routing Wipe through a care plan. |
| 20 ("Fix it" without an object) | partly | The fix and tidy buttons say what they do ("Remove 4 empty folders", "Remove 3 unused files", "Tidy the card"; `actionLabels.ts`). The two places that offer the same fix remain two places (Phase E). |
| 25 (version words) | partly | One helper, `versionWords.ts`, feeds both drawers and the lists ("Original release", "Release 6", "Version 1.4.7", "Update 1.4.7"); the tags read "Has everything" and "Not on your card" (no upper-case card label). `versionWords.test.ts`. **Open:** ids behind Details in the Game library drawer (Phase D). |
| 28 (two Undo bars) | partly | One Undo at a time (the panel's while the result is open, then the page's bar). `careChange.test.tsx`. **Open:** "You can safely remove the card now" with an eject action (Phase B). |
| 29 (dead close button while working) | done, fixed in working tree | `Drawer locked`: no close button, Escape or background click while files go onto a card; used by make-current, move, update, remove and repair. `Toast.test.tsx`, `careChange.test.tsx`. **Open:** a docked progress strip (Phase E). |
| 31 (confirm labels) | done for every confirm button, fixed in working tree | `PlanReview.confirmLabel` is required; "Do it" is gone ("Move X", "Update X", "Tidy the card", the repair choice's own words, "Remove 2 games"); "Try again" is for retries only; the Waiting list says "Run these jobs". `copy.test.ts`, `flows.test.tsx`. |
| 32 (Clone) | done, fixed in working tree | Entry and title say "(preview)"; the source starts as the chosen card; the button says "Show what Clone would do"; "coming next" is gone. `cloneState.test.ts`, `CloneView.test.tsx`. |
| 33 (Waiting list) | done, fixed in working tree | Hidden while empty (a count badge when jobs wait); "Run these jobs". `App.test.tsx`. |
| 35 (Term unused) | partly | Terms on My SD: "Memory card", "Firmware", "extra content". The other screens are Phase G. `care.test.tsx`. |
| 39 (forced colours) | partly | `@media (forced-colors: active)` draws a 2 px `Highlight` outline, keeps control edges, underlines the current page. `styles.test.ts`. **Open:** pressed (`:active`) states; check in real Windows High Contrast (Phase F/I). |
| 40 (headings) | partly | Sidebar section labels are text, not `h2`. `App.test.tsx`. **Open:** repeated headings inside My SD (Phase B). |
| 44 (names) | done, fixed in working tree | `index.html` and the app use "Switch SD Manager"; `document.title` is "<Screen> - Switch SD Manager" (`pageTitle.ts`, `pageTitle.test.ts`). The Tauri window title was already right. |
| 45 (toasts) | done, fixed in working tree | They wait while hovered or focused, last longer for longer text, errors stay until dismissed. `Toast.test.tsx`. |
| 53 (offline wording) | unchanged | Resolved by the first pass; still to verify with genuinely stale data in the native window (Phase I). |
| Quick win: make-room fixture totals | open | Not part of the 15; not changed. |
| Quick win: `RemoteView` missing-key warning | open | The legacy SSH screen was left alone (Phase C removes it). |

## Phase B: My SD, the front page

| Finding | Status | What changed and where it is tested |
| --- | --- | --- |
| 11 (two primaries) | done, fixed in working tree | Whatever the card: the hero's button when a card that may be changed is behind, otherwise Look again. `primaries.test.tsx` (the four My SD states). |
| 12 (empty card) | partly, fixed in working tree | The empty-card state is one hero sentence, a folded read-only **Starter set** row and Look again as the one primary; no dead button, no "later version". **Open (engine):** an "Install the starter set" action: the engine refuses blank cards on purpose (see Phase A). `care.test.tsx`. |
| 28 (result) | done, fixed in working tree | One Undo (Phase A), the words for taking the card out ("You can safely remove the card now. Eject it from your computer first..."). **Open (engine):** an eject button needs an eject-by-label command; `cmd_eject_storage_target` is path-based and legacy. The page does not say why two sizes differ ("43.6 MB with the files saved first"); not changed. `careChange.test.tsx`. |
| 35 (Term) | partly | Memory card, Firmware and extra content on My SD (Phase A); the rest is Phase G. |
| 40 (headings) | done for My SD, fixed in working tree | One `h2` per area and for the banner and hero; the duplicated screen-reader-only `h3` titles are gone. |
| 43 (look-only styles) | done, fixed in working tree | One **Look only** banner; the hero keeps one disabled button that points at it; the rows and areas have no change buttons. `care.test.tsx`. **Open:** a stronger disabled style for the other screens that grey out buttons. |
| 3 and 17 (legacy Firmware screen, static chooser, constant verdict) | done, fixed in working tree (Phase 6) | `FirmwareView.tsx` is deleted with its navigation entry, `cmd_download_firmware`, `cmd_get_atmosphere_version`, `cmd_get_hekate_version` and the `firmware download` command (which wrote the workspace folder). The Firmware row of My SD offers one button, "Get firmware 23.5.0 ready on this card" (the engine's recommended version, nothing hard-coded), through the plan, the stage strip (Downloading, Checking, Placing) and the result with the Daybreak steps. `careFirmware.test.tsx`. **Not verified:** the native window, and the real download and card write (owner lab `care-firmware`). |
| 46 (hierarchy, density) | done, fixed in working tree | The page opens with the verdict and one status row per area (start-up files, firmware, apps, games, card checks), each with a verdict mark, a plain line and its own jump; start-up files and apps are folded; the roadmap lines are gone. `care.test.tsx`, `careModel` tests. |
| 49 (All cards stale) | done, fixed in working tree | The list is read again after every change (and the mock now reports the updated version). Its button reads **Use this card**. `careChange.test.tsx`. **Not verified:** the real engine's `care_cards` after a write. |

### What the owner can look at (mock, `?mock=1`)

Screens checked in the browser at 1280x900 (dark and light), 1920x1080 and 375x812: My SD behind, look-only main card, empty card, the result panel after "Make this card current", and the Phase A states (Waiting list entry, preview Clone, Settings > Maintenance). No horizontal overflow at 375; one filled button on every screen except the legacy ones that were left alone.


## Addendum (2026-12-01): firmware wording by route

The Firmware row names what will happen for the route the engine discovered, in plain words: "Update this card's emuMMC to 23.5.0, offline" for a card with an emuMMC (the card only has to go back in the console), "Get firmware 23.5.0 ready on this card" for a card without one (Daybreak finishes it). A firmware folder that holds files is refused until the person presses "Empty the firmware folder and get it ready"; the review then says every file is saved first and Undo restores it. Browser mock only; the native window has not been clicked through.

## Owner direction, 2026-12-01: no "Advanced", only features

The owner reviewed the running GUI on a second card (SWITCH2) and rated it about 7 out of 10. The central complaint: keeping the homebrew and the firmware on the card up to date are the main features, and they were hidden under "Advanced" next to old tool screens. **There is no "Advanced" in this product, only major features.** This replaces premium-shape item 5 above ("Advanced means advanced") and the Advanced shelf of `docs/DESIGN_SD_CARE.md` section 16.

Navigation (what the sidebar holds, in this order):

1. **My SD** is the home. One verdict for the selected card and the one-click "Make this card current": homebrew, firmware and game updates, one plan, one confirm.
2. **Homebrew** keeps the homebrew on the card up to date. It reads what is actually on the card (by content), never a manifest. It absorbs the old Dashboard, Updates, Apps, App Store, Sources and Config screens: what is installed, what has an update, add something, and where updates come from as a plain section of this screen.
3. **Firmware** keeps the firmware current: the emuMMC offline route, or the Daybreak `firmware/` folder route for a card with no emuMMC, chosen by discovery; current version, newest allowed, one button; the proof, the undo and the instructions to finish on the console.
4. **Games**: My Games and Game library become one workspace (on your card, in your folders), with Add games and Update my games as actions of it.
5. **Card care**: Make room, Card health, Backups and undo, Clone.
6. **Settings** and **Help** at the bottom. Logs become an "Activity" section of Help; the Utilities (Security Shield) screen is retired; SSH stays retired until the FTP "Switch remote" exists.

Also recorded from the same review: a card made for the test console has no Hekate boot entries for SysNAND or SysNAND CFW, so the owner cannot boot that side to update it. A **Boot menu** feature (plain-words entries for emuMMC CFW, SysNAND CFW and stock, written to `bootloader/hekate_ipl.ini` with the normal plan, apply, undo) belongs to Homebrew or My SD. A card that holds a file-based emuMMC (the owner's SWITCH2) must show its homebrew and its firmware like any other card; today it shows "The card was unplugged." (wrong message, wrong cause: file-based emuMMC is not supported yet).

**Addition, same day, owner:** two more features belong in the product, both plain SD files (no NAND access, no keys):

7. **Boot menu** (built 2026-12-01, `docs/DESIGN_SD_CARE.md` section 32; real-card lab on SWITCHTEST recorded in `Todos.md`): read and edit Hekate's boot entries (`bootloader/hekate_ipl.ini` and `bootloader/ini/`) in plain words (emuMMC CFW, SysNAND CFW, stock), preserving every key the tool does not own, with the normal plan, apply and undo. "Stock" carries the fuse warning (a stock boot of updated firmware can burn fuses; never offered as the default). Keys verified against Hekate's README: `pkg3`, `atmosphere=1`, `emummcforce=1`, `emummc_force_disable=1`, `stock=1`, `icon`, `logopath`, `id`.
8. **Look of the boot menu (theme)** (the NEXT feature, not built; `Theming_Engine_Todo.md`): Nyx background (1280x720), launch icons (192x192, with the `_hue`, `_nobox` suffix modes), boot splash (720x1280 stored rotated), and `nyx.ini` colours (`themebg`, `themecolor`, `entries5col`, `homescreen`). Our own encoder writes the BMPs (BI_RGB, 32-bit BGRA, 54-byte header, bottom-up, opaque alpha 255) and validates them more strictly than Nyx; people supply PNG, JPEG, WebP or SVG. A theme is a portable zip (manifest, sources, compiled BMPs) that merges only visual keys into the existing `hekate_ipl.ini`, never replacing it. Plan, preview, apply, undo like every card write. Upstream references: `nyx/README_RES.md`, `README_BOOTLOGO.md`, `nyx_gui/frontend/gui.c`, `gui_options.c`, `bootloader/main.c`. Verify each claim of the pasted spec against that source before building the encoder.

Where they live in the sidebar: one destination, **Boot menu** (entries, then Look), between Homebrew and Firmware.

### Status, 2026-12-01 (Phase 1 of the owner direction above: the front-end information architecture)

Done in the working tree (nothing committed); the native window and a real card have not been clicked through.

- **Sidebar:** My SD, Homebrew, Firmware, Games, Card care (Make room, Card health, Backups and undo, Clone to a new SD (preview)), Settings, Help. No "Advanced"; the Waiting list still appears only when something waits. `App.test.tsx` keeps the order and the absence of every retired entry.
- **Homebrew** (`src/views/homebrew`): the care engine's data by content (the same truth as My SD), sections for updates ready, worth a look, on your card, added by you and can be added, search and filter, one filled button, and "Where updates come from" as a plain read-only section. The old "Installed 0 of 48" count is gone with the manifest screens.
- **Firmware** (`src/views/system`): version on the card, newest allowed and who limits it, the route found from the card, one button, the proof, the undo and the steps to finish on the console; it goes through the care plan with `system_software` (emuMMC offline update, or the firmware folder for Daybreak).
- **Games** (`src/views/games/GamesWorkspace.tsx`): My Games, Game library, Add games and Update my games are tabs of one workspace under one heading; search, filters, bulk actions and the one-click update plan are the screens they always were. The updates badge sits on the Games entry and the tab.
- **Retired from the UI:** Dashboard, Updates, Apps, App Store, Sources, Config, Utilities (Security Shield), SSH/Remote, Logs (now Help > Activity), the Wipe and Reset buttons, and the Settings sections that only served them (Boot Bin output, config backups, the global blacklist and the card and Boot Bin folders).
- **Findings closed by this:** 14 (Wipe and Reset are gone, not folded), 15 to 17 and 36 to 38 (the legacy screens), 50 for the sidebar names; the keyed legacy strings are out of `en.json`.
- **Error for a card with no emuMMC partition** (finding on SWITCH2): its own kind, `no_emummc`, with three parts and no pointless "Try again"; My Games and Update my games show it. **Still open (engine):** listing the games of a file-based emuMMC needs an engine reader.
- **Still open:** restoring an emuMMC from a backup image in the GUI (`cmd_emummc_restore` has no mock or adapter yet), and every item under "What this pass could not verify" above. The Boot menu entry was built on 2026-12-01 (`docs/DESIGN_SD_CARE.md` section 32; items 7 and 8 above).

## Premium design pass, phase A (2026-12-01; front end only, working tree, not committed)

Owner review: "still terrible and not premium designed, feels dev built, the colours don't make sense for dark and light, features under developed for easy management; 7/10 at best." Phase A is the foundation and the three main screens; phase B (Games, Card care, Settings, Help, dialogs, first-run setup, loader) comes next and is listed at the end.

| Complaint | What changed | Where it is tested |
| --- | --- | --- |
| Flat monotone warm grey, one blue, no identity | An indigo identity; neutrals lean toward it; accent tint, tint border, mood washes; icons in coloured tiles | `contrast.test.ts` (tokens) |
| Dark palette was the light one inverted | Two palettes designed separately: light lifts cards with a shadow, dark lifts by surface lightness (`--sidebar` < `--bg` < `--surface` < `--raised`), a lighter periwinkle accent | `contrast.test.ts` ("separate designs", lift direction) |
| Contrast was checked once by a script | Every text, edge, icon and focus-ring pair is a vitest check for both themes, and every stylesheet rule that sets a text colour on a background must be inside the proven matrix | `contrast.test.ts` (13 tests) |
| Page title 24 px, weak hierarchy | Title 30 px, section 20, headline 24 (panel sentence, big value), tighter heading leading, caption 13 | tokens, `styles:check` |
| Sidebar all text, tiny storage bar, wrapped "Clone to a new SD (preview)" | An icon per destination, accent-tint pill for the current page, no wrapped label ("Clone card" + a "Preview" tag), a card tile (capacity ring, name as the picker, space in words, health chip), Settings and Help at the foot, a top bar with a Menu panel under 800 px | `App.test.tsx`, `flows.test.tsx` (card switcher), `pieces.test.tsx` |
| Hero was a white box with a left bar | `SummaryPanel` coloured by mood with an icon tile, one sentence, one short button | `pieces.test.tsx` |
| Divider rows, small wrapping buttons ("Update this card's emuMMC to 23.5.0, offline") | `ItemRow` cards with a change chip and a status pill; `Button` levels with fixed heights and no wrapping; the long sentence is panel text | `pieces.test.tsx`, `homebrew.test.tsx`, `system.test.tsx` |
| "On the card: Not read" with a stray "Look closer" | "This card's firmware has not been read yet", a grey "Not read yet" pill and one filled **Read it** (reading changes nothing); after it the page names the change and offers **Update** | `system.test.tsx`, `care.test.tsx`, `primaries.test.tsx` |
| My SD was a text-heavy divider list | The card at a glance: the panel, four tiles (Start-up files, Firmware, Homebrew, Games) with a pill, one line and one action each, a card checks strip; the long lists live on Homebrew | `care.test.tsx`, `careChange.test.tsx`, `careFirmware.test.tsx` |
| Homebrew | Item row cards in Ready to update, Worth a look, On your card, Added by you, You could add; search and filter chips with counts; "Update 3 things" as the one primary; a friendly all-current and nothing-here state; "Where updates come from" is a fold | `homebrew.test.tsx` |
| Firmware | A three-step track (On the card, Newest you can use, Newest released) and two short folds ("What happens", "Checked before and after") | `system.test.tsx` |

**Rules kept:** one filled primary per section (Look again is the filled one only when the page has nothing else to press), the main card is look only with one banner, plans say before and results show after, three-part errors unchanged, no "Advanced", every string in `en.json`. **Rules changed** (docs/UX.md 8.1 to 8.5, 8.9): icons on the sidebar, cards for things to look after, filter chips, one two-token gradient wash in the summary panel.

**Honest assessment of what is still weak:** the Games, Card health, Make room, Backups, Clone, Settings, Help screens, the plan and result dialogs, the first-run setup and the loading scenes wear the new colours on their old structure (a flat list, rows with hairlines, text-heavy blocks); they will look a generation behind the three redesigned screens until phase B. The card illustration is a simple microSD glyph. Real artwork for Atmosphere, Hekate and the firmware is a letter on a tile.

**Phase B must cover:** Games (the library list and the grid on item-row cards, the filter chips, update ready as a pill), Card care (Make room, Card health, Backups and undo, Clone) on summary panels, stat tiles and item rows; Settings and Help as grouped cards with plain headings; the plan review, the result and the confirmation dialogs (`dialogs.css`, `care-change.css`, `flows.css`, `PlanReview`) with the same mood colours and button hierarchy; the first-run setup (`SetupModal`) and the empty onboarding; the loader scenes in the new palette; `Wizard` steps; the 375 px layouts of all of these; and a check of every screen in both themes with the real Tauri window.


## Phase B: every other screen on the phase A kit (2026-12-01)

Owner brief: nothing may look a generation behind the three phase A screens. Screenshots: `scratch/ui-review/phase-b/` (git-ignored; `final/` has light and dark at 1280 and 375 px). What changed is in `docs/UX.md` section 8.10.

| Screen | Before | After | Still weak |
| --- | --- | --- | --- |
| Games, On your card | a header with two buttons, a Filter menu, hairline rows, a grey tile with a gamepad when there was no art, status as small text | summary panel, search, sort, view toggle, chips with counts, one list card with status pills and an Update button, picture cards, monogram tiles | at 1280x800 the panel, toolbar and chips leave room for about six rows; the list is windowed so the card scrolls inside |
| Games, In your folders | three number boxes, a Filter menu, two badges per row | number cards (two are filters), chips, one calm tag per row, the list as a card | the folder strip and its "Manage folders" still wrap on a mid-width window; the list is short at 800 px high |
| Games, Add / Update | flat lists | rail and plan cards from the shared pieces; Update has a result card, an undo card and a settings card | Add games is still the old list layout under the new rail |
| Make room, Card health, Backups and undo, Waiting list, Clone | text headings, divider lists, a coloured icon by inline style | summary panels, stat tiles, rows and cards, a timeline, a rail; no inline colours | the Backups timeline was only seen in tests (the mock has no entries); Clone's category tiles are the old tiles |
| Plan, result, error | one column of text with hairlines | before / after labels, card items, a green safe panel, specific confirm labels, a visible Undo card, a designed three-part error | the dialogs are still a 30 rem side panel |
| Settings, Help | sections with hairlines | grouped cards, theme picker with previews, switches, answer cards, a filterable Activity | the setup modal could not be run in the preview, so its steps are checked only by tests |
| Item rows at 375 px | name and sentence cut to one line beside the button | stacked, wrapping, the action under the text | |

The loader scenes were left as they were: the gallery (`?mock=1&gallery=1`) shows them already in the phase A palette. Not verified: the real Tauri window, hover and focus states on a touch device, a screen reader.

## Plug in and go (2026-12-02; front end against the mock engine, working tree, not committed)

Screens: My SD and Firmware with the combined update (review, work, result, a partly finished update, the missing key file), and the new **Put my emuMMC back** (list, comparison, review, typed confirmation, work, result, empty). Screenshots, light and dark at 1280 and 375, are in `scratch/ui-review/plug-and-go/` (git-ignored); the mock states are `?mock=1`, `&stops=system`, `&keys=missing`, `&backups=none|nofit`. The bar was `src/views/boot` and `src/views/care`.

| Finding | Where | Status |
| --- | --- | --- |
| The review listed the emuMMC step BEFORE the apps although it is applied after them | plan order | fixed in the engine and the mock: the emuMMC step is last |
| The three-part error in the side panel was three columns of one word per line at a wide window (the layout looked at the window, not the panel) | every error shown in a drawer, found on the partly finished update | fixed (`dialogs.css`): the three parts stack inside the side panel |
| The result row for the firmware was cut off with "..." | the result list | fixed: the lines of the result wrap |
| Three sentences in the stage strip said "keep the card plugged in" | the stage strip | fixed: one line, the others say what is different about the step |
| The restore's "Wrong size for this card" pill ran into the disabled button | a narrow row | fixed: the pill says "Wrong size" |
| A missing key file was only said at the bottom of the review | the review | fixed: one line under the sentence, the three parts below |
| The Firmware screen opens with "Read it" and one more click before Update on a card with an emuMMC | Firmware | **owner decision** (below); "Update all" on My SD does not need it |
| The 375 px review for a combined update is long (every step is a card) and the stage list wraps | review, work | open, not blocking |
| Not checked: the native window, hover and focus on a touch device, a screen reader, the contrast of the new danger button on the review in both themes (the pair is the one the kit already tests) | | open |

**Owner decision: should Firmware read the emuMMC's version by itself?** Reading is read-only and takes a few seconds over USB; it needs the key file. On a card with an emuMMC and a key file found, opening Firmware could read it at once (the same as pressing Read it). It is a one-line change in `useCare` and a trade between one click and a slower first look. Left as it was.
