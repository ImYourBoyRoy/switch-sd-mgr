# UX audit and premium roadmap

**Started:** 2026-11-29 · **Reviewed:** 2026-11-30
**Status:** Preliminary browser audit and first frontend design pass complete. Real-engine, real-card and full accessibility validation remain open.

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
| 3 | P1 | Advanced → System software offers a long version selector; many old entries carry the same `2021-07-02` date. | Firmware actions must be current, sourced and honest about compatibility. | Retire the static chooser and direct install path. Use the existing `care_status` / `firmware_latest` result for the current version, compatible maximum and source freshness. Show one verified recommendation; keep download/apply unavailable until the complete review and recovery path is supported. | S (1–2 days) |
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
- Viewed My SD, My Games, Game library, Add games, Update my games, Make room, Card health, Backups and undo, Clone, Waiting list, Advanced Dashboard / Updates / Apps / App Store / System software / Sources / Config / SSH / Utilities / Logs, Settings, Help and the loader gallery.
- Checked 375×812, 800×900, 1280×900 and 1920×1080; light and dark appearance; offline status; loading states; the first keyboard focus (skip link); and reduced-motion media emulation.
- The original audit was read-only. `?mock=1` uses a fixed `devTauriShim` for older screens and a separate mocked game API; it is not the Rust sample engine. I found no separate sample-engine runner in this checkout; browser mode uses mocks, while the real adapter requires Tauri. The mock's storage math is inconsistent, and it does not reliably inject real network failures. The setup modal is intentionally unavailable in this mode.
- The follow-up frontend pass was reviewed in the same browser. Not checked: native Tauri window, first-run setup, real artwork through Switch SD Manager, real SD scan, complete keyboard/screen-reader flow, measured contrast/target sizes, all error/empty states, or behavior on Windows/macOS. No application tests or builds were run.
- Rechecked the supplied network share on 2026-11-29: 530 package paths were enumerable (519 NSP, 9 XCI, 1 NSZ, 1 XCZ); this was a file listing, not a Switch SD Manager scan. The laptop’s `SWITCHTEST` card is mounted read/write and held open by Nautilus, and the laptop PeriWire daemon is not running. I left the mount alone; the card was not forwarded or read.
- PeriWire’s server binary and root systemd daemon now report **0.1.6** after a targeted restart through Remote_Build’s sudo helper. The service is active with zero attachments and sessions. To finish hardware validation, arrange a safe local PeriWire share for label `SWITCHTEST`, attach it read-only on the server, and keep `SWITCH SD` read-only.
