# Public configuration inputs

These files are intentional source-controlled defaults, not credentials:

| File | Purpose |
| --- | --- |
| `config.json` | Relative workspace paths, network options and archive rules. |
| `sources.json` | Initial active catalog of public release repositories. |
| `sources.defaults.json` | Independent restore-default/starter catalog; update deliberately when curating defaults. |
| `switch_configs.json` | Editable Switch configuration schemas and defaults. |
| `hosts_config.json` | DNS/hosts templates; these are not a guarantee against bans. |
| `web_config.json` | Legacy UI defaults retained for compatibility. |

Packaging reads only this six-file allowlist. It creates an empty installation
manifest and empty `SD/`, `RCMLoader/`, and `Custom_stuff/` directories. It never
copies `build/`, user overrides, downloaded content, keys, caches or credentials.

The application can modify some active configs. Review diffs before committing:
do not put secrets, credential-bearing URLs, private sources or machine-specific
absolute paths into tracked defaults. Keep private usage in a separate workspace.
`sources.defaults.json` remains the curated restore catalog when active sources change.

Installation manifests, NRO caches and saved workspace/SSH settings remain ignored.
The referenced Atmosphere INI templates come from installed Atmosphere, not private
developer files. No console keys, firmware or third-party binaries are needed in Git.

Run `node scripts/public-configs.mjs` for offline input validation and
`node --test scripts/tests/*.test.mjs` for packaging regression tests. These check
common credential patterns and the packaging boundary, not every possible secret.

## Source entry fields worth knowing

- `asset_pattern`: ordered, case-insensitive globs that choose the main release asset when a
  release ships several. Hekate uses `hekate_ctcaer_*_nyx_*.zip` so the Nyx package (the
  `bootloader/` folder plus the payload) is installed instead of a loose `.bin`.
- `extra_assets`: additional release assets installed next to the main one. Atmosphere lists
  `fusee.bin`, which is only needed for the fusee boot path (the Hekate `pkg3=` path and
  RCM payload slot for Hekate do not use it). Delete the field to stop fetching it.
- `clean_paths`: files or folders the package owns. They are saved to `<id>.bak-<timestamp>`
  on the card and purged inside the install transaction before the new version lands. User
  data (`atmosphere/contents`, `config`, hosts, kips, patches, `automatic_backups`, `Nintendo`,
  `emuMMC`, `switch`) and whole top-level folders are refused.
- `title_ids`: the sysmodule title ids the package installs under `atmosphere/contents`, learned
  from the package itself (`plan` reports them). The contents audit uses them to name an owner.
- `payload_info`: mirrors a matching file to the RCM loader slot (`<folder>/payload.bin`).
- Preview any update without touching a card: `switch-sd-mgr plan <id...>` downloads archives
  to the temp folder only and lists what they contain.
