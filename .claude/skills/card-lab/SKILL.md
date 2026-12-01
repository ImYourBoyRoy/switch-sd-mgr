---
name: card-lab
description: Run a hardware lab on the SWITCHTEST card for this project (install, uninstall, move, repair), safely and verifiably. Use when proving console behaviour or testing a write on a real card.
---

# Card lab (SWITCHTEST)

Use only the test card (label `SWITCHTEST`, 58 GB). The main card (`SWITCH SD`) is never touched. Address the card as
`card:SWITCHTEST` and the SD side as its mount point (usually `/run/media/<user>/SWITCHTEST`).

## Care labs (files only): one command each, no shell steps

A lab of "make this card current" is `lab-run`, not a recipe typed by hand (docs/TESTING.md has the whole guide):

1. Rehearse on a generated card first, anywhere, with no card and no network: `switch-sd-mgr lab-run all --dir /tmp/lab-cards --fake-sources`
   (or `make ci-labs`). Every scenario must PASS before a real card is touched.
2. Name the real test card by label and an app it does not have: `make lab-real LABEL=SWITCHTEST ITEM=<app id>` prints exactly what it will
   write. Read it, then run it again with `YES=1` (`SCENARIO=care-replace` runs one). It captures a file manifest (`lab-files-capture`),
   plans, builds, applies, verifies, compares the card with the plan's promise (`lab-files-diff`), undoes, and checks the card equals the
   baseline. Fixtures (an older build, a changed file) are `lab-fixture-older` and `lab-fixture-modified`; `lab-fixture-clean` puts back what a
   lab made. Never use `cp`, `dd`, `jq`, `find | sha256sum` or `rm` by hand.
3. The owner checks the console. Record what was proven in `docs/FORMATS.md` and `Todos.md`.

Console-side labs (install, uninstall, move, repair of games) use the procedure below.

## Procedure

1. **Look first, read-only.** `cards`, `helper-status`, then `installed-titles`, `card-health --sd <mount>` and `title-info`.
   Keys: `--keys keys/prod.keys` (git-ignored; never print or copy them elsewhere).
2. **Plan.** Run the operation without `--apply` (`install`, `uninstall-plan`, `move`, `move-repair`, or the API/MCP plan
   tools). Read the refusals and warnings. Pick a game that is not yet on the card for an install lab.
3. **Apply with a delta.** `--apply --yes --delta-out FILE` writes the memory-card side directly (SD files and SD content
   database) and builds the console-side change as a delta. Check it first, read-only:
   `delta-verify FILE --image card:SWITCHTEST`, then `delta-apply FILE --dry-run` (runs every gate, writes nothing). Apply it
   with `delta-apply FILE --yes` (or the app, the MCP `apply_delta` tool, `games delta-apply`, or `queue-run --apply --yes`:
   they all use the same Rust writer). It checks USB, label, never the main card, the old bytes of every range, writes an
   undo file under `~/switch-sd-backups/deltas/` first and reads everything back. Linux asks no password once the user ran
   the one-time `sudo switch-sd-mgr helper-install` (see `helper-status`); without it the operating system's own prompt
   appears. Never type a password and never run `sudo` yourself: if the helper is missing and no prompt can appear, ask the
   user to run the one command `helper-status` prints. Restore with `delta-undo <undo file> --card SWITCHTEST --yes`.
4. **Finish.** For an SD removal or move run the finish step (`uninstall_finish`, `move_finish`) after the delta; it is safe to
   run twice.
5. **Verify.** `card-health --verify-all` (slow in debug builds), `installed-titles`, `title-info`; compare with the plan.
6. **Hand over.** `sync`, unmount the card (`udisksctl unmount -b /dev/sdX1`) and, if the user needs to pull it,
   `udisksctl power-off -b /dev/sdX`. Tell the user exactly what to check on the console and wait for the result.
7. **Record.** What the lab proved goes into `docs/FORMATS.md` and `Todos.md`. Captures for analysis go in `scratch/`
   (git-ignored); delete large ones when done (the laptop disk is usually nearly full).

## Notes

- A one-shot MCP call is `switch-sd-mgr games <tool> ...` (the same JSON and checks as the MCP server; no driver script exists or is needed).
- Real-card labs run on the laptop that has the card. The build server runs only the generated-card scenarios (`make ci-labs`); it never gets a card or keys.
- An interrupted move is detected by `card-health` ("A game move was left half done") and finished or reverted with
  `move-repair`.
- A care lab (make a card current, files only) is `lab-run` (see the top of this file); its design is docs/DESIGN_SD_CARE.md section 25. Its writes go through the OS-mounted card folder (no helper, no sudo); it still never touches `SWITCH SD`.
