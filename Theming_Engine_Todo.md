# Theming engine: todo and research

**Status:** research only, nothing built. **Owner request, 2026-12-01.** The Hekate half (Boot menu and the look of the boot menu) is tracked in `docs/UX_AUDIT.md` (items 7 and 8) and `Todos.md`; this file is the rest of the theming picture: Horizon's own HOME Menu, lock screen and settings, the Atmosphere boot splash, the Homebrew Menu, public theme sources, and one place that makes them all match.

The text below came from a ChatGPT research answer that the owner pasted. **Treat every claim as unverified** until it is checked against the upstream source or a real console (the answer itself says it did not audit this app or test on hardware). Project rules that apply to everything here:

- **Rust only.** The upstream splash tool is Python (`insert_splash_screen.py`) and the theme tools are C#/JS; we reimplement the formats in Rust (or call a separately installed, separately licensed CLI as its own process, never shipped as our code). No Python anywhere in the project.
- **Licences.** SwitchThemeInjector is GPL-2.0, the Themezer editor is GPL-3.0. Read the formats and write our own code; do not copy source. Decide separate-process versus own implementation before touching either.
- **Plan, apply, undo like every card write.** Theme files go on the SD card (and nowhere in NAND), so the normal card writer, verify and undo apply. Nothing here may need the NAND or the keys except reading the original system resources.
- **Firmware compatibility first, visuals second.** A theme built for one firmware can crash `qlaunch` at start-up on another. The test card's emuMMC now runs 23.5.0; the answer below says the newest upstream installer it found lists support only up to 23.0 and 23.0.1 (Atmosphere 1.12.1 or newer). Check the current upstream before promising anything for 23.5.0.
- Every user-facing string through `t()`; three-part errors; one obvious next step.

## 1. What is being themed

Atmosphere does not draw the HOME Menu; Horizon's `qlaunch` applet does. Atmosphere's LayeredFS (`fs.mitm`) loads modified copies of the UI resources from the SD card instead of the originals, so a theme never modifies the NAND, which makes it reversible and much lower risk than editing firmware.

Layers, top to bottom: customised HOME Menu (qlaunch renders the substituted resources) <- SD card (custom layouts, textures, patched resources under `atmosphere/contents/`) <- Atmosphere filesystem interception <- original NCA/RomFS/SZS resources in NAND.

## 2. What can be customised

| Surface | What changes |
| --- | --- |
| HOME Menu | backgrounds, game tile placement and size, applet icons, navigation elements, colours, visibility |
| Lock screen | background, clock position, unlock controls, decoration, layout |
| All Software menu | grid, background, spacing, tile sizes |
| System settings | backgrounds, panel layouts, colours, supported components |
| User profiles / player selection | backgrounds, elements, layout |
| News, Album, eShop, Controller and other applet icons | yes, firmware dependent |
| Individual game cover art | separate tooling |
| UI animations | yes, advanced |
| System fonts | separate resource replacement |
| Atmosphere boot splash | separate mechanism (section 10) |
| Homebrew Menu | separate theme format (section 11) |
| Entire HOME Menu replacement | possible through uLaunch (section 12) |

Unlike Hekate (backgrounds and an accent hue), Horizon's interface is a structured layout system: components can be moved, resized, hidden and recoloured, not only re-skinned.

## 3. Resource formats and where they live

| Format | Purpose |
| --- | --- |
| NCA | Nintendo content archive |
| RomFS | read-only filesystem holding the system resources |
| SZS | usually a Yaz0-compressed SARC archive |
| SARC | Nintendo resource archive |
| BFLYT | UI layout definitions |
| BFLAN | UI animation definitions |
| BNTX | GPU texture container |
| BFTTF | Nintendo font resource |
| DDS | texture interchange |
| NXTHEME | portable custom theme package |
| JSON | differential layout patches |

| Screen | Resource archive |
| --- | --- |
| HOME Menu | `ResidentMenu.szs` |
| Lock screen | `Entrance.szs` |
| All Software | `Flaunch.szs` |
| Settings | `Set.szs` |
| News | `Notification.szs` |
| User page | `MyPage.szs` |
| Shared interface resources | `common.szs` |

Program ids: `0100000000001000` (qlaunch) and `0100000000001013` (user page applet). The mapping is documented in SwitchThemeInjector's `DefaultTemplates.json`; use the current patching engine's templates for firmware-specific detection instead of hard-coding these as universally sufficient.

Installed layout on a themed card:

```
SD:/
  atmosphere/contents/0100000000001000/romfs/lyt/{ResidentMenu,Entrance,Flaunch,Set,Notification}.szs
  atmosphere/contents/0100000000001013/romfs/lyt/MyPage.szs
  themes/systemData/           originals extracted for the installer
  themes/CustomTheme/{home,lock,settings}.nxtheme
  switch/NXThemesInstaller.nro
```

`themes/systemData/` holds the extracted originals; the modified files under `atmosphere/contents/` are what Atmosphere makes Horizon load.

## 4. The NXTHEME format

From NXThemesInstaller 3.0, `.nxtheme` files are ordinary ZIP archives (older ones used a custom Nintendo-style archive). Import both generations, export the modern one by default. A HOME Menu theme can hold `info.json`, `image.jpg`, `layout.json`, `common.json` and icon PNGs (`album`, `news`, `shop`, `controller`, `settings`, `power`, `nso`, `card`, `share`); not every asset is required, and a complete console theme is several NXTHEME files, one per screen.

| Asset | Size | Format |
| --- | --- | --- |
| HOME, lock screen and other backgrounds | 1280 x 720 | JPEG |
| Applet icons (album, news, eShop, controller, settings, power, Nintendo Switch Online, game card, share) | 64 x 56 | PNG |

Accept any input image and do the crop, resize, colour-space conversion (sRGB) and texture encoding ourselves; keep PNG alpha for icons. No 32-bit BMP is needed here (that is the Hekate half).

## 5. Custom layout designer (later)

The layout patch engine supports `Position` (X, Y, Z), `Rotation`, `Scale`, `Size`, `Visible`, `OriginX/OriginY`, `ParentOriginX/ParentOriginY`, selected material (colour) properties and selected animation patches; not every property of Nintendo's binary layout format is supported by the differential patcher. A drag-and-drop canvas ("Horizon Layout Studio": layers, snapping, alignment guides, resize, visibility toggles, undo/redo, presets, dark and light preview) is the impressive end goal. The hard part is not the canvas but representing Horizon's real pane hierarchy, inherited transforms, animations, touch regions and controller navigation accurately.

## 6. Public sources and APIs

| Source | Content |
| --- | --- |
| Themezer (themezer.net/switch) | themes, packs, layouts, boot splashes |
| ThemezerNX/API | published API implementation |
| ThemezerNX/Layouts | community layouts and options |
| ThemezerNX/Themezer-NX | reference client and downloader |
| Atmosphere-NX/Atmosphere-Splashes | community boot splash artwork |
| r/NXThemes | community themes and releases |

Make Themezer the first provider but keep a provider abstraction so the app does not depend on one site: search, get one theme's details, download one package, with implementations for Themezer, GitHub, a local folder and a custom repository. The answer verified the API repository and clients exist, **not** the current live endpoint schema or rate limits: read the newest client first (older GraphQL examples may be obsolete). Theme browser: search, sort, categories, previews, creator, compatibility warnings, download, favourites, install. Downloads are untrusted data: size limits, zip traversal and decompression-bomb protection, hash and the firmware compatibility verdict before anything is written.

## 7. Existing tools to learn from (read, do not copy)

| Project | Role |
| --- | --- |
| exelix11/SwitchThemeInjector | main patching engine (GPL-2.0) |
| NxThemeTool (in it) | cross-platform CLI |
| SwitchThemesCommon (in it) | shared format code |
| SwitchThemesNX (in it) | console-side installer |
| ThemeSysmodule (in it) | update detection, theme management |
| ThemezerNX/nxtheme-editor | modern Nuxt/TypeScript editor (GPL-3.0) |
| @themezernx/nxtheme-builder | JS theme packaging library |
| ThemezerNX/LayoutKit, themezernx.github.io/LayoutDocs | layout creation, Horizon UI layout documentation |
| FuryBaguette/SwitchLayoutEditor | binary resource and layout editing |
| exelix11/theme-patches | firmware-dependent HOME Menu patches |

The old Windows-only Switch Theme Injector is deprecated; target NxThemeTool and the current libraries.

## 8. Offline installation: this project's advantage

Most workflows make the user run NXThemesInstaller on the console. This app already reads NAND content, so it can do it from the computer:

1. Identify the target NAND (sysMMC or emuMMC).
2. Extract the original system resources (resolve the installed system titles, read the NCA and RomFS).
3. Resolve firmware compatibility (resource versions, required patches).
4. Compile the theme (layout and texture changes on copies).
5. Validate the generated resources (parse them, check references).
6. Deploy to the SD card: Atmosphere overrides, never the original NAND.
7. Back up and register the installation (hashes, ownership, recovery information).

Install methods: compile and deploy through the physical SD card (console need not run); through Hekate USB (Horizon need not run); or NXThemesInstaller remote install (console running). Installing from an existing `themes/systemData/` cache is possible when NAND extraction is not configured, provided the cached resources are verified to match the target firmware.

## 9. Firmware compatibility and recovery (do this before visual sophistication)

At the time of the research the newest NXThemesInstaller was 3.0.2, listing Horizon 23.0 and 23.0.1 with Atmosphere 1.12.1 or newer. Firmware updates can change layout identifiers, resource structures, animations and executable build ids, and a working theme can crash `qlaunch` at start-up. Required behaviour:

- Compatibility detection from the firmware, applet build ids and the hashes of the original resources; three verdicts: verified, unknown, incompatible.
- Automatic theme backup and removal before a firmware update, and recompilation from the original theme assets after it (the System software feature must call this).
- Conflict detection against existing HOME Menu modifications.
- Transactional install and restore; archive traversal and decompression-bomb protection.
- A one-click **Repair HOME Menu**.
- **sysMMC and emuMMC share the same `atmosphere/` folder on the card.** A theme built for one NAND's firmware is also loaded by the other NAND, which may run different firmware (the owner's test card does: older SysNAND, 23.5.0 emuMMC). NXThemesInstaller 3.0's optional sysmodule backs up and restores themes when switching; this app must not assume themes are isolated per emuMMC.

## 10. Atmosphere boot splash

Modern Atmosphere no longer loads an external `splash.bmp`: the splash is embedded in `atmosphere/package3`. The official `utilities/insert_splash_screen.py` does it (Python: reimplement in Rust, version-gated). Its parameters per the answer: input landscape 1280 x 720 (or portrait 720 x 1280), stored portrait, BGRA8888, framebuffer stride 768 pixels, splash binary `0x3C0000` bytes, expected `package3` size `0x800000` with magic `PK31`, splash at `0x400000` up to `0x7C0000` (exclusive). Keep an original `package3` backup and regenerate the splash whenever Atmosphere is updated (the Homebrew update must call this too). Verify these numbers against the current script before use.

## 11. Homebrew Menu theming

`/config/nx-hbmenu/themes/` holds `.cfg` configurations and `.romfs` theme packages (`theme.cfg`, `icon.jpg`, custom assets): backgrounds, colours, icons, positioning. Source: switchbrew/nx-hbmenu; spec on the Switchbrew wiki "Homebrew Menu". A separate theme format and compiler from NXTHEME.

## 12. Full HOME Menu replacement

uLaunch (Xortroll) re-implements the HOME Menu with its own themes. Support its format later as a separate backend, not as part of the NXTHEME engine.

## 13. One personalisation system ("Switch Personalisation Studio")

Do not build unrelated editors. One theme collection with pluggable compilers: Hekate (wallpaper, icons, colours), Atmosphere (boot splash), Horizon (HOME Menu and applet layouts, lock screen, settings), Homebrew Menu, game artwork, uLaunch. One wallpaper and one palette produce a coordinated look across all of them.

## Implementation order (from the research, to be re-ranked by the owner)

| Phase | Feature | Complexity |
| --- | --- | --- |
| 1 | Hekate theme editor (see `docs/UX_AUDIT.md` item 8) | low |
| 2 | Themezer browsing and downloads | low to moderate |
| 3 | NXTHEME import and export | low to moderate |
| 4 | Offline theme compilation and installation | moderate to high |
| 5 | Atmosphere splash customisation | low |
| 6 | Homebrew Menu themes | moderate |
| 7 | Unified theme packs | moderate |
| 8 | Visual Horizon layout editor | high |
| 9 | Advanced animations and uLaunch | high |

## Before building anything here

- [ ] Verify each format and number above against upstream source and the current Themezer client; write the verified facts into `docs/FORMATS.md`.
- [ ] Decide licence handling (own Rust implementation versus separate-process CLI).
- [ ] Prove the idea on the test card with one hand-installed theme on the 23.5.0 emuMMC (and see what the older SysNAND does with the same files) before designing the engine.
- [ ] Decide where the Theme studio sits in the sidebar (the Boot menu feature is the Hekate half).
