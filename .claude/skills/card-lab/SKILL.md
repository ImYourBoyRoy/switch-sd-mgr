---
name: card-lab
description: Run a hardware lab on the SWITCHTEST card for this project (install, uninstall, move, repair), safely and verifiably. Use when proving console behaviour or testing a write on a real card.
---

# Card lab (SWITCHTEST)

Use only the test card (label `SWITCHTEST`, 58 GB). The main card (`SWITCH SD`) is never touched. Address the card as
`card:SWITCHTEST` and the SD side as its mount point (usually `/run/media/<user>/SWITCHTEST`).

## Procedure

1. **Look first, read-only.** `cards`, then `installed-titles`, `card-health --sd <mount>` and `title-info`.
   Keys: `--keys keys/prod.keys` (git-ignored; never print or copy them elsewhere).
2. **Plan.** Run the operation without `--apply` (`install`, `uninstall-plan`, `move`, `move-repair`, or the API/MCP plan
   tools). Read the refusals and warnings. Pick a game that is not yet on the card for an install lab.
3. **Apply with a delta.** `--apply --yes --delta-out FILE` writes the memory-card side directly (SD files and SD content
   database) and builds the console-side change as a delta. Apply the delta with the passwordless helper:
   `sudo -n /usr/local/sbin/switch-sd-mgr-apply-delta SWITCHTEST FILE --yes`. It checks the old bytes and writes an undo file
   under `~/switch-sd-backups/deltas/`. Never type a password; if the helper is missing, ask the user to install it.
4. **Finish.** For an SD removal or move run the finish step (`uninstall_finish`, `move_finish`) after the delta; it is safe to
   run twice.
5. **Verify.** `card-health --verify-all` (slow in debug builds), `installed-titles`, `title-info`; compare with the plan.
6. **Hand over.** `sync`, unmount the card (`udisksctl unmount -b /dev/sdX1`) and, if the user needs to pull it,
   `udisksctl power-off -b /dev/sdX`. Tell the user exactly what to check on the console and wait for the result.
7. **Record.** What the lab proved goes into `docs/FORMATS.md` and `Todos.md`. Captures for analysis go in `scratch/`
   (git-ignored); delete large ones when done (the laptop disk is usually nearly full).

## Notes

- The one-shot MCP driver pattern (initialize, then `tools/call`) is handy for flows the CLI does not expose yet.
- To use the card from the build server, forward it with PeriWire (`periwire share <busid>` here, `periwire attach` there),
  mount it with `udisksctl`, and stream keys to a temporary owner-only file in the server's RAM disk for the run only.
- An interrupted move is detected by `card-health` ("A game move was left half done") and finished or reverted with
  `move-repair`.
