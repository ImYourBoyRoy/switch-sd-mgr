// ./src-tauri/src/core/cloneplan.rs
//! The read-only plan of "Clone to a new SD card" (docs/PRODUCT_DESIGN.md section 9.2): what is on the
//! source grouped in plain categories, what the person keeps, where it would go (three layouts) and
//! whether it fits.
//! Operational Notes: a pure function of a `SourceScan` (core::clonescan, the only part that reads a
//! card), a `Destination` (a card's identity, an image file's size or a plain number of bytes) and the
//! person's selection. Nothing is written anywhere. The result is one JSON document shared by the
//! command line (`clone-plan`, `games clone-plan`), the MCP tool `clone_plan` and the app's command
//! `cmd_games_clone_plan`; its `plan_hash` covers the source, the selection, the layout and the
//! destination and will be the `confirm` of the later build step. The three layouts:
//!   A. a partition-based emuMMC (a partition of type 0xE0, a copy of the source's emuMMC partition) and
//!      a FAT32 data partition for the files,
//!   B. a single FAT32 partition with a file-based emuMMC (`emuMMC/<name>/boot0`, `boot1`, `file_based`
//!      and `eMMC/00`, `01`, ... in parts below the FAT32 file limit, which Hekate boots),
//!   C. FAT32 files only, no emuMMC.
//!
//! Space model (all of it in plain bytes, none of it measured on a card): the data takes whole clusters
//! per file plus the clusters of the folders; the volume loses two FAT tables and a reserved area; the
//! first 16 MiB of the card hold the partition table and keep the partitions aligned; a reserve of a
//! few percent of the card is kept free (default 3, configurable). An emuMMC partition takes the size
//! of the source's (rounded up to 16 MiB). Files over 4 GB cannot exist on FAT32: a game content file
//! is split in chunks the way the console does, anything else is refused with the file's name.
use super::api::{ApiError, ApiResult, plan_hash};
use super::clonescan::{
    BOOT_PARTITION_BYTES, CLUSTER_SIZES, Cat, EmuKind, SdGame, SourceKind, SourceScan, Tally,
    normalize_rel,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub const DEFAULT_MARGIN_PERCENT: u64 = 3;
pub const DEFAULT_CLUSTER_KIB: u64 = 64;
/// The partition table and the alignment before the first partition.
const HEAD_BYTES: u64 = 16 << 20;
/// The emuMMC partition starts and ends on a multiple of this.
const PARTITION_ALIGN: u64 = 16 << 20;
/// The most an MBR disk can address (2^32 sectors of 512 bytes).
const MBR_LIMIT_BYTES: u64 = 2 << 40;
/// A FAT32 volume needs at least this many clusters.
const MIN_FAT32_CLUSTERS: u64 = 65_525;
/// The smallest FAT32 data partition a layout may leave.
const MIN_DATA_PARTITION: u64 = 64 << 20;
/// Parts of a file-based emuMMC: the largest multiple of 64 KiB below the FAT32 file limit. Taken from the
/// source's own parts when it is file-based (the exact size Hekate writes is still to be confirmed).
const NAND_PART_BYTES: u64 = 0xFFFF_0000;
/// A few small files a layout writes by itself: `emummc.ini` and the markers.
const EMU_SMALL_FILES: u64 = 4;
const LISTED_FOLDERS: usize = 30;
const LISTED_CHILDREN: usize = 6;
const LISTED_GAMES: usize = 500;
const MAX_SUGGESTIONS: usize = 12;

// ---------------------------------------------------------------------------------------------
// Layouts

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Layout {
    A,
    B,
    C,
}

impl Layout {
    pub const ALL: [Layout; 3] = [Layout::A, Layout::B, Layout::C];

    pub fn id(self) -> &'static str {
        match self {
            Layout::A => "A",
            Layout::B => "B",
            Layout::C => "C",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Layout::A => "partition",
            Layout::B => "file",
            Layout::C => "files-only",
        }
    }

    pub fn parse(text: &str) -> Option<Layout> {
        match text.trim().to_ascii_lowercase().as_str() {
            "a" | "partition" | "partition-based" => Some(Layout::A),
            "b" | "file" | "file-based" => Some(Layout::B),
            "c" | "files-only" | "files" | "files_only" => Some(Layout::C),
            _ => None,
        }
    }

    fn has_emummc(self) -> bool {
        self != Layout::C
    }

    fn label(self) -> &'static str {
        match self {
            Layout::A => {
                "A card like yours: a partition for the emuMMC and a FAT32 partition for your files"
            }
            Layout::B => "One FAT32 partition with the emuMMC stored as files",
            Layout::C => "Files only: FAT32 with no emuMMC",
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The person's request and the destination

#[derive(Debug, Clone)]
pub struct PlanRequest {
    /// The categories kept (ids, or comma-separated lists of them); `None` means the defaults.
    pub keep: Option<Vec<String>>,
    pub skip_games: Vec<String>,
    pub skip_folders: Vec<String>,
    pub layout: Option<Layout>,
    pub margin_percent: u64,
    pub cluster_kib: u64,
}

impl Default for PlanRequest {
    fn default() -> Self {
        Self {
            keep: None,
            skip_games: Vec::new(),
            skip_folders: Vec::new(),
            layout: None,
            margin_percent: DEFAULT_MARGIN_PERCENT,
            cluster_kib: DEFAULT_CLUSTER_KIB,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DestKind {
    None,
    Card,
    Size,
    Image,
}

impl DestKind {
    fn name(self) -> &'static str {
        match self {
            DestKind::None => "none",
            DestKind::Card => "card",
            DestKind::Size => "size",
            DestKind::Image => "image",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Destination {
    pub kind: DestKind,
    pub label: Option<String>,
    pub path: Option<String>,
    pub size_bytes: Option<u64>,
    pub model: Option<String>,
    /// `(label, file system, bytes)` of what the card holds now (it would be erased).
    pub partitions: Vec<(Option<String>, Option<String>, u64)>,
}

impl Destination {
    pub fn none() -> Self {
        Self {
            kind: DestKind::None,
            label: None,
            path: None,
            size_bytes: None,
            model: None,
            partitions: Vec::new(),
        }
    }

    pub fn size(bytes: u64) -> Self {
        Self {
            kind: DestKind::Size,
            size_bytes: Some(bytes),
            ..Self::none()
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Words

/// Decimal gigabytes, as the cards are sold.
pub fn human(bytes: u64) -> String {
    if bytes >= 1_000_000_000 {
        format!("{:.1} GB", bytes as f64 / 1e9)
    } else if bytes >= 1_000_000 {
        format!("{:.0} MB", bytes as f64 / 1e6)
    } else if bytes >= 1_000 {
        format!("{:.0} KB", bytes as f64 / 1e3)
    } else {
        format!("{bytes} bytes")
    }
}

fn label_of(cat: Cat) -> &'static str {
    match cat {
        Cat::Homebrew => "Homebrew and system files",
        Cat::Settings => "Settings and configs",
        Cat::Emummc => "The emuMMC",
        Cat::Games => "Games on the memory card",
        Cat::Saves => "Saves and backups",
        Cat::Captures => "Screenshots and videos",
        Cat::SysnandSd => "Files of the console's own storage",
        Cat::Other => "Everything else",
    }
}

fn explanation_of(cat: Cat) -> &'static str {
    match cat {
        Cat::Homebrew => {
            "Atmosphere, Hekate and the apps, overlays and background services that make the card start. The card does not start without them."
        }
        Cat::Settings => {
            "Your Atmosphere and Hekate settings, the settings of your apps and the hosts file."
        }
        Cat::Emummc => {
            "The Switch system your card runs, with the games installed on console storage and their saves. It is copied as a whole, so single games inside it cannot be left out."
        }
        Cat::Games => {
            "Games stored on the memory card instead of console storage. They only work with the emuMMC that knows about them."
        }
        Cat::Saves => {
            "Save backups kept by homebrew tools (JKSV, Checkpoint, EdiZon) and Hekate's backups of the console."
        }
        Cat::Captures => "Your screenshots and video clips from the Album.",
        Cat::SysnandSd => {
            "Games and saves in the Nintendo folder that belong to the console's own storage, not to the emuMMC. They only work with that console's original storage."
        }
        Cat::Other => {
            "Your own files and every folder this program does not recognise: ROMs, RetroArch, notes."
        }
    }
}

fn selectable(cat: Cat) -> bool {
    cat != Cat::Homebrew
}

fn requires_of(cat: Cat, scan: &SourceScan) -> Vec<Cat> {
    if cat == Cat::Games && scan.emummc.is_some() {
        vec![Cat::Emummc]
    } else {
        Vec::new()
    }
}

fn default_kept(cat: Cat, scan: &SourceScan) -> bool {
    match cat {
        Cat::Emummc => scan.emummc.is_some(),
        Cat::SysnandSd => false,
        _ => true,
    }
}

/// The layouts that can carry a category.
fn carried_by(cat: Cat, scan: &SourceScan) -> Vec<Layout> {
    match cat {
        Cat::Emummc => vec![Layout::A, Layout::B],
        // Game files on the card alone are only meaningful where the console's storage that knows about
        // them stays: with the emuMMC (A, B), or on a card that never had one (C).
        Cat::Games if scan.emummc.is_some() => vec![Layout::A, Layout::B],
        _ => Layout::ALL.to_vec(),
    }
}

// ---------------------------------------------------------------------------------------------
// The selection

/// The categories the person asked for.
fn parse_keep(keep: &[String]) -> ApiResult<(BTreeSet<Cat>, bool)> {
    let mut out = BTreeSet::new();
    let mut all = false;
    for item in keep.iter().flat_map(|k| k.split(',')) {
        let item = item.trim().to_ascii_lowercase();
        if item.is_empty() {
            continue;
        }
        if item == "all" {
            out.extend(Cat::ALL);
            all = true;
            continue;
        }
        match Cat::from_id(&item) {
            Some(cat) => {
                out.insert(cat);
            }
            None => {
                return Err(ApiError::invalid(format!(
                    "`{item}` is not a category: use {} (or all)",
                    Cat::ALL.map(Cat::id).join(", ")
                )));
            }
        }
    }
    Ok((out, all))
}

/// Normalises the folders to leave out and drops the ones inside another one.
pub fn prepare_skip_folders(list: &[String]) -> ApiResult<Vec<String>> {
    let mut paths: Vec<String> = Vec::new();
    for item in list.iter().flat_map(|s| s.split(',')) {
        if item.trim().is_empty() {
            continue;
        }
        paths.push(normalize_rel(item.trim()).map_err(ApiError::invalid)?);
    }
    paths.sort();
    paths.dedup();
    let all = paths.clone();
    paths.retain(|p| {
        !all.iter()
            .any(|other| other != p && p.starts_with(&format!("{other}/")))
    });
    Ok(paths)
}

fn parse_skip_games(list: &[String]) -> ApiResult<Vec<String>> {
    let mut out = Vec::new();
    for item in list.iter().flat_map(|s| s.split(',')) {
        let id = item.trim().trim_start_matches("0x").to_ascii_lowercase();
        if id.is_empty() {
            continue;
        }
        if id.len() != 16 || !id.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(ApiError::invalid(format!(
                "`{item}` is not a game id: it must be 16 hex digits"
            )));
        }
        out.push(id);
    }
    out.sort();
    out.dedup();
    Ok(out)
}

fn cluster_index(kib: u64) -> ApiResult<usize> {
    CLUSTER_SIZES
        .iter()
        .position(|c| *c == kib * 1024)
        .ok_or_else(|| ApiError::invalid("cluster_kib must be 4, 8, 16, 32 or 64"))
}

fn under(path_lower: &str, skip: &str) -> bool {
    path_lower == skip || path_lower.starts_with(&format!("{skip}/"))
}

// ---------------------------------------------------------------------------------------------
// One layout: what it carries and whether it fits

struct Ctx<'a> {
    scan: &'a SourceScan,
    keep: BTreeSet<Cat>,
    skip_paths: Vec<String>,
    skipped_games: Vec<&'a SdGame>,
    dest_size: Option<u64>,
    idx: usize,
    margin_percent: u64,
}

struct Candidate {
    kind: &'static str,
    id: String,
    label: String,
    frees: u64,
    cat: Cat,
    /// True for a whole category (its items are no longer separate candidates once it is chosen).
    whole: bool,
}

struct Calc {
    eff: BTreeSet<Cat>,
    selected: BTreeMap<Cat, Tally>,
    needed: u64,
    free: Option<u64>,
    fits: Option<bool>,
    reason: Option<String>,
    breakdown: Value,
    parts: Option<u64>,
    refused_files: Vec<(String, u64)>,
    emummc_unknown: bool,
    minimum_needed: u64,
    warnings: Vec<String>,
    candidates: Vec<Candidate>,
}

fn selected_tally(ctx: &Ctx, cat: Cat) -> Tally {
    let mut t = ctx.scan.cats.get(&cat).cloned().unwrap_or_default();
    if cat == Cat::Emummc {
        return t;
    }
    for path in &ctx.skip_paths {
        if let Some(w) = ctx.scan.watched.get(path).and_then(|m| m.get(&cat)) {
            t.sub(w);
        }
    }
    if cat == Cat::Games {
        for game in &ctx.skipped_games {
            t.sub(&game.physical);
        }
    }
    t
}

/// What the emuMMC takes on the new card in this layout: `(partition bytes, FAT bytes, NAND parts)`
/// or `None` when the size of the source's emuMMC is not known.
fn emummc_need(ctx: &Ctx, layout: Layout, idx: usize) -> Option<(u64, u64, Option<u64>)> {
    let emu = ctx.scan.emummc.as_ref()?;
    let cluster = CLUSTER_SIZES[idx];
    let small = EMU_SMALL_FILES * cluster;
    match layout {
        Layout::C => Some((0, 0, None)),
        Layout::A => {
            let raw = emu.raw_partition_bytes()?;
            let fat = match emu.kind {
                EmuKind::Partition => ctx.scan.cats.get(&Cat::Emummc).map_or(0, |t| t.alloc(idx)),
                _ => small,
            };
            Some((raw.div_ceil(PARTITION_ALIGN) * PARTITION_ALIGN, fat, None))
        }
        Layout::B => match emu.kind {
            EmuKind::File => {
                let all = ctx.scan.cats.get(&Cat::Emummc).map_or(0, |t| t.alloc(idx));
                Some((0, all, Some(emu.file_parts.len() as u64)))
            }
            _ => {
                let gpp = emu.gpp_bytes()?;
                let parts = gpp.div_ceil(NAND_PART_BYTES).max(1);
                let boot = 2 * (BOOT_PARTITION_BYTES.div_ceil(cluster) * cluster);
                let data = gpp.div_ceil(cluster) * cluster + parts * cluster;
                Some((0, data + boot + small, Some(parts)))
            }
        },
    }
}

fn is_skipped_path(ctx: &Ctx, path: &str) -> bool {
    let lower = path.to_lowercase();
    ctx.skip_paths.iter().any(|skip| under(&lower, skip))
}

fn calc_layout(ctx: &Ctx, layout: Layout) -> Calc {
    let scan = ctx.scan;
    let mut eff: BTreeSet<Cat> = ctx
        .keep
        .iter()
        .copied()
        .filter(|c| carried_by(*c, scan).contains(&layout))
        .collect();
    eff.insert(Cat::Homebrew);
    if layout.has_emummc() && scan.emummc.is_some() {
        eff.insert(Cat::Emummc);
    }
    // A category whose requirements are not carried here is left out of this layout.
    loop {
        let before = eff.len();
        let snapshot = eff.clone();
        eff.retain(|c| requires_of(*c, scan).iter().all(|r| snapshot.contains(r)));
        if eff.len() == before {
            break;
        }
    }
    if layout == Layout::C {
        eff.remove(&Cat::Emummc);
    }
    let mut selected = BTreeMap::new();
    for cat in &eff {
        if *cat != Cat::Emummc || layout == Layout::C {
            selected.insert(*cat, selected_tally(ctx, *cat));
        }
    }
    let mut warnings = Vec::new();
    // The effective cluster size and the data partition.
    let emu_known =
        layout == Layout::C || scan.emummc.is_none() || emummc_need(ctx, layout, ctx.idx).is_some();
    let (emu_partition, emu_fat, parts) = if layout == Layout::C || scan.emummc.is_none() {
        (0, 0, None)
    } else {
        emummc_need(ctx, layout, ctx.idx).unwrap_or((0, 0, None))
    };
    let usable = ctx.dest_size.map(|d| d.min(MBR_LIMIT_BYTES));
    if ctx.dest_size.is_some_and(|d| d > MBR_LIMIT_BYTES) {
        warnings.push(
            "A card larger than 2 TB is only used up to 2 TB (the limit of the partition table)."
                .to_string(),
        );
    }
    let data_partition = usable.map(|u| u.saturating_sub(HEAD_BYTES + emu_partition));
    let idx = match data_partition {
        Some(bytes) => (0..=ctx.idx)
            .rev()
            .find(|i| bytes / CLUSTER_SIZES[*i] >= MIN_FAT32_CLUSTERS)
            .unwrap_or(0),
        None => ctx.idx,
    };
    // Files in the layout.
    let mut needs: BTreeMap<Cat, u64> = BTreeMap::new();
    let mut data_bytes = 0u64;
    let mut slack = 0u64;
    let mut directories = 0u64;
    for (cat, tally) in &selected {
        let alloc = tally.alloc(idx);
        needs.insert(*cat, alloc);
        data_bytes += tally.bytes;
        slack += tally.alloc_files[idx].saturating_sub(tally.bytes);
        directories += tally.alloc_dirs[idx];
    }
    let emu_alloc_fat = if layout == Layout::C { 0 } else { emu_fat };
    if layout != Layout::C && scan.emummc.is_some() {
        needs.insert(Cat::Emummc, emu_alloc_fat + emu_partition);
    }
    let files_alloc: u64 = selected.values().map(|t| t.alloc(idx)).sum();
    let needed = files_alloc + emu_alloc_fat + emu_partition;
    // Files over the FAT32 limit.
    let mut refused_files = Vec::new();
    let mut split_files = 0;
    for file in &scan.oversize {
        if !eff.contains(&file.cat) || is_skipped_path(ctx, &file.path) {
            continue;
        }
        if file.cat == Cat::Games {
            let stem = file
                .path
                .rsplit('/')
                .next()
                .unwrap_or("")
                .to_lowercase()
                .trim_end_matches(".nca")
                .to_string();
            if ctx
                .skipped_games
                .iter()
                .any(|g| g.content_ids.contains(&stem))
            {
                continue;
            }
        }
        if file.splittable {
            split_files += 1;
        } else {
            refused_files.push((file.path.clone(), file.bytes));
        }
    }
    if split_files > 0 {
        warnings.push(format!(
            "{split_files} game file(s) over 4 GB are written in several parts, as the console itself stores them on a FAT32 card."
        ));
    }
    if scan.oversize_total as usize > scan.oversize.len() {
        warnings.push(format!(
            "{} more files over 4 GB were found than are listed; they are not checked against what you left out.",
            scan.oversize_total as usize - scan.oversize.len()
        ));
    }
    // The fixed costs and the verdict.
    let tables = data_partition.map(|d| 2 * 4 * (d / CLUSTER_SIZES[idx]) + (1 << 20));
    let margin = usable.map(|u| (u * ctx.margin_percent).div_ceil(100));
    let free = match (usable, tables, margin) {
        (Some(u), Some(t), Some(m)) => Some(u.saturating_sub(HEAD_BYTES + t + m)),
        _ => None,
    };
    // The least this layout can ever need: the required categories only.
    let minimum_needed =
        emu_alloc_fat + emu_partition + selected_tally(ctx, Cat::Homebrew).alloc(idx);
    let (fits, reason) = verdict(
        layout,
        needed,
        minimum_needed,
        free,
        usable,
        data_partition,
        emu_partition,
        emu_known,
    );
    let breakdown = json!({
        "data_bytes": data_bytes,
        "slack_bytes": slack,
        "directory_bytes": directories,
        "emummc_partition_bytes": emu_partition,
        "emummc_file_bytes": emu_alloc_fat,
        "filesystem_tables_bytes": tables,
        "partition_overhead_bytes": HEAD_BYTES,
        "reserved_margin_bytes": margin,
        "capacity_bytes": usable,
        "cluster_bytes": CLUSTER_SIZES[idx],
        "by_category": needs.iter().map(|(c, b)| (c.id().to_string(), json!(b))).collect::<serde_json::Map<_, _>>(),
    });
    let mut calc = Calc {
        eff,
        selected,
        needed,
        free,
        fits,
        reason,
        breakdown,
        parts,
        refused_files,
        emummc_unknown: !emu_known,
        minimum_needed,
        warnings,
        candidates: Vec::new(),
    };
    if fits == Some(false) {
        calc.candidates = candidates(ctx, &calc, idx);
    }
    calc
}

#[allow(clippy::too_many_arguments)]
fn verdict(
    layout: Layout,
    needed: u64,
    minimum_needed: u64,
    free: Option<u64>,
    usable: Option<u64>,
    data_partition: Option<u64>,
    emu_partition: u64,
    emu_known: bool,
) -> (Option<bool>, Option<String>) {
    if !emu_known {
        return (
            None,
            Some("The size of the emuMMC is not known from a folder. Give the card (card:LABEL) or its disk image to see whether it fits.".to_string()),
        );
    }
    let (Some(free), Some(usable), Some(data)) = (free, usable, data_partition) else {
        return (None, None);
    };
    if data / CLUSTER_SIZES[0] < MIN_FAT32_CLUSTERS || data < MIN_DATA_PARTITION {
        let reason = if layout == Layout::A {
            format!(
                "This card is too small for this layout: the emuMMC partition alone takes {} and the card holds {}, which leaves no room for the files.",
                human(emu_partition),
                human(usable)
            )
        } else {
            format!(
                "This card is too small: {} cannot hold a FAT32 volume with these files.",
                human(usable)
            )
        };
        return (Some(false), Some(reason));
    }
    if needed <= free {
        return (Some(true), None);
    }
    let over = needed - free;
    let mut reason = format!(
        "Too much space needed: the selection needs {} but the new card has room for {}, so it is over by {}.",
        human(needed),
        human(free),
        human(over)
    );
    if layout == Layout::A {
        reason.push_str(&format!(
            " The emuMMC partition alone takes {} of the card.",
            human(emu_partition)
        ));
    }
    if minimum_needed > free {
        reason.push_str(&format!(
            " Even with everything you may leave out removed this layout needs {}: use a bigger card{}.",
            human(minimum_needed),
            if layout == Layout::A {
                " or the files-only layout"
            } else {
                ""
            }
        ));
    } else {
        reason.push_str(" Leave something out or use a bigger card.");
    }
    (Some(false), Some(reason))
}

/// What the person could leave out so the selection fits, as candidates (the choice is `suggest`).
fn candidates(ctx: &Ctx, calc: &Calc, idx: usize) -> Vec<Candidate> {
    let scan = ctx.scan;
    let mut out = Vec::new();
    for cat in &calc.eff {
        if !selectable(*cat) || *cat == Cat::Emummc {
            continue;
        }
        let frees = calc.selected.get(cat).map_or(0, |t| t.alloc(idx));
        if frees > 0 {
            out.push(Candidate {
                kind: "category",
                id: cat.id().to_string(),
                label: label_of(*cat).to_string(),
                frees,
                cat: *cat,
                whole: true,
            });
        }
    }
    if calc.eff.contains(&Cat::Games) {
        for game in scan.insight.sd_games.iter().take(LISTED_GAMES) {
            if ctx
                .skipped_games
                .iter()
                .any(|g| g.application_id == game.application_id)
            {
                continue;
            }
            let frees = game.physical.alloc(idx);
            if frees > 0 {
                out.push(Candidate {
                    kind: "game",
                    id: game.application_id.clone(),
                    label: game
                        .name
                        .clone()
                        .unwrap_or_else(|| game.application_id.clone()),
                    frees,
                    cat: Cat::Games,
                    whole: false,
                });
            }
        }
    }
    for cat in [Cat::Other, Cat::Saves, Cat::Captures] {
        if !calc.eff.contains(&cat) {
            continue;
        }
        for (index, _) in root_frames(scan, cat).into_iter().take(5) {
            let frame = &scan.frames[index];
            if is_skipped_path(ctx, &frame.path) {
                continue;
            }
            let frees = frame.tally.alloc(idx);
            if frees > 0 {
                out.push(Candidate {
                    kind: "folder",
                    id: frame.path.clone(),
                    label: frame.path.clone(),
                    frees,
                    cat,
                    whole: false,
                });
            }
        }
    }
    out
}

/// The folders to drop, biggest first and just enough of them: the smallest single choice that covers
/// the excess, else the biggest and again for the rest.
fn suggest(calc: &Calc) -> Vec<Value> {
    let Some(free) = calc.free else {
        return Vec::new();
    };
    let mut remaining = calc.needed.saturating_sub(free);
    let mut pool: Vec<&Candidate> = calc.candidates.iter().collect();
    let mut out = Vec::new();
    while remaining > 0 && !pool.is_empty() && out.len() < MAX_SUGGESTIONS {
        let pick = pool
            .iter()
            .filter(|c| c.frees >= remaining)
            .min_by_key(|c| c.frees)
            .or_else(|| pool.iter().max_by_key(|c| c.frees))
            .copied();
        let Some(pick) = pick else { break };
        out.push(json!({
            "kind": pick.kind,
            "id": pick.id,
            "label": pick.label,
            "category": pick.cat.id(),
            "frees_bytes": pick.frees,
        }));
        remaining = remaining.saturating_sub(pick.frees);
        let (chosen_cat, chosen_whole, chosen_id) = (pick.cat, pick.whole, pick.id.clone());
        pool.retain(|c| {
            !(c.id == chosen_id && c.kind == pick.kind)
                && !(chosen_whole && c.cat == chosen_cat && !c.whole)
        });
    }
    out
}

// ---------------------------------------------------------------------------------------------
// The document

fn root_frames(scan: &SourceScan, cat: Cat) -> Vec<(usize, u64)> {
    let mut roots: Vec<(usize, u64)> = scan
        .frames
        .iter()
        .enumerate()
        .filter(|(_, f)| {
            f.cat == cat
                && !f.tally.is_empty()
                && f.parent.is_none_or(|p| scan.frames[p].cat != cat)
        })
        .map(|(i, f)| (i, f.tally.bytes))
        .collect();
    roots.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then(scan.frames[a.0].path.cmp(&scan.frames[b.0].path))
    });
    roots
}

fn folder_items(ctx: &Ctx, cat: Cat) -> (Vec<Value>, Value) {
    let scan = ctx.scan;
    let roots = root_frames(scan, cat);
    let total = roots.len();
    let rest: u64 = roots.iter().skip(LISTED_FOLDERS).map(|(_, b)| *b).sum();
    let mut items = Vec::new();
    for (index, _) in roots.iter().take(LISTED_FOLDERS) {
        let frame = &scan.frames[*index];
        let mut sorted: Vec<(usize, u64)> = scan
            .frames
            .iter()
            .enumerate()
            .filter(|(_, f)| f.parent == Some(*index) && f.cat == cat && !f.tally.is_empty())
            .map(|(i, f)| (i, f.tally.bytes))
            .collect();
        sorted.sort_by_key(|a| std::cmp::Reverse(a.1));
        items.push(json!({
            "id": format!("folder:{}", frame.path),
            "kind": "folder",
            "label": frame.path,
            "path": frame.path,
            "bytes": frame.tally.bytes,
            "count": frame.tally.files,
            "selectable": true,
            "skipped": is_skipped_path(ctx, &frame.path),
            "children": sorted.iter().take(LISTED_CHILDREN).map(|(i, b)| json!({
                "path": scan.frames[*i].path,
                "bytes": b,
                "count": scan.frames[*i].tally.files,
                "skipped": is_skipped_path(ctx, &scan.frames[*i].path),
            })).collect::<Vec<_>>(),
        }));
    }
    if let Some(loose) = scan.loose.get(&cat).filter(|t| t.files > 0) {
        items.push(json!({
            "id": format!("files:{}", cat.id()),
            "kind": "files",
            "label": "Loose files",
            "path": null,
            "bytes": loose.bytes,
            "count": loose.files,
            "selectable": false,
            "skipped": false,
            "children": [],
        }));
    }
    let more = json!({ "count": total.saturating_sub(LISTED_FOLDERS), "bytes": rest });
    (items, more)
}

fn category_json(ctx: &Ctx, cat: Cat, view: &Calc, view_layout: Option<Layout>) -> Value {
    let scan = ctx.scan;
    let tally = scan.cats.get(&cat).cloned().unwrap_or_default();
    let emu = scan.emummc.as_ref();
    let insight = &scan.insight;
    let mut bytes = tally.bytes;
    let mut count = Some(tally.files);
    let mut size_known = true;
    let (items, more, details): (Vec<Value>, Value, Value) = match cat {
        Cat::Emummc => {
            let mut items = Vec::new();
            let mut games_bytes = 0u64;
            if let Some(emu) = emu {
                match emu.raw_partition_bytes() {
                    Some(raw) if emu.kind == EmuKind::Partition => bytes = raw,
                    Some(_) => {}
                    None => size_known = false,
                }
                let mut games: Vec<_> = insight.console_games.iter().collect();
                games.sort_by_key(|a| std::cmp::Reverse(a.bytes));
                games_bytes = games.iter().map(|g| g.bytes).sum();
                for game in games.iter().take(LISTED_GAMES) {
                    items.push(json!({
                        "id": format!("emummc_game:{}", game.application_id),
                        "kind": "emummc_game",
                        "label": game.name.clone().unwrap_or_else(|| game.application_id.clone()),
                        "application_id": game.application_id,
                        "bytes": game.bytes,
                        "count": 1,
                        "selectable": false,
                        "skipped": false,
                        "details": { "has_update": game.has_update, "dlc_count": game.dlc_count },
                    }));
                }
                if insight.available {
                    count = Some(insight.console_games.len() as u64);
                } else {
                    count = None;
                }
            }
            let details = json!({
                "kind": emu.map(|e| e.kind.name()),
                "folder": emu.map(|e| e.folder.clone()),
                "enabled": emu.map(|e| e.enabled),
                "size_known": size_known,
                "raw_partition_bytes": emu.and_then(|e| e.raw_partition_bytes()),
                "gpp_bytes": emu.and_then(|e| e.gpp_bytes()),
                "nand_parts": emu.map(|e| e.file_parts.len()),
                "system_software": insight.firmware,
                "games_listed": insight.available,
                "games_on_console_storage": insight.available.then_some(insight.console_games.len()),
                "games_bytes": insight.available.then_some(games_bytes),
                "saves": insight.saves.map(|(n, b)| json!({
                    "files": n,
                    "bytes": b,
                    "per_game_decodable": false,
                    "note": "The save files are sized from the console's USER partition; which game each belongs to is not read yet.",
                })),
                "other_emummc_folders": emu.map(|e| e.other_folders.len()),
                "inseparable": "The games and saves live inside the emuMMC's own storage: they are copied with it and cannot be left out one by one.",
            });
            (items, json!({"count": 0, "bytes": 0}), details)
        }
        Cat::Games => {
            let mut items = Vec::new();
            let mut matched = 0u64;
            let (_, more_folders) = folder_items(ctx, cat);
            let mut games: Vec<&SdGame> = insight.sd_games.iter().collect();
            games.sort_by_key(|a| std::cmp::Reverse(a.physical.bytes));
            for game in games.iter().take(LISTED_GAMES) {
                matched += game.physical.bytes;
                items.push(json!({
                    "id": format!("game:{}", game.application_id),
                    "kind": "game",
                    "label": game.name.clone().unwrap_or_else(|| game.application_id.clone()),
                    "application_id": game.application_id,
                    "bytes": game.physical.bytes,
                    "count": game.files_found,
                    "selectable": true,
                    "skipped": ctx.skipped_games.iter().any(|g| g.application_id == game.application_id),
                    "details": { "has_update": game.has_update, "dlc_count": game.dlc_count, "listed_bytes": game.logical_bytes },
                }));
            }
            if insight.available {
                count = Some(insight.sd_games.len() as u64);
                let rest = tally.bytes.saturating_sub(matched);
                if rest > 0 {
                    items.push(json!({
                        "id": "files:games_other",
                        "kind": "files",
                        "label": "Other files in the Nintendo folder",
                        "path": null,
                        "bytes": rest,
                        "count": null,
                        "selectable": false,
                        "skipped": false,
                        "children": [],
                    }));
                }
            } else {
                let (folders, _) = folder_items(ctx, cat);
                items = folders;
            }
            let details = json!({
                "games_listed": insight.available,
                "folder": scan.games_folder,
                "content_files": scan.registered.len(),
                "note": if insight.available { Value::Null } else { json!("The games are not named without the console keys; the size is exact.") },
            });
            (items, more_folders, details)
        }
        Cat::Homebrew => {
            let (items, more) = folder_items(ctx, cat);
            let details = json!({
                "apps": scan.counters.apps,
                "overlays": scan.counters.overlays,
                "sysmodules": scan.counters.sysmodules,
                "game_mods": scan.counters.game_mods,
                "required_to_start": true,
            });
            (items, more, details)
        }
        _ => {
            let (items, more) = folder_items(ctx, cat);
            (items, more, json!({}))
        }
    };
    let selected_here = view.eff.contains(&cat);
    let selected_bytes = view.selected.get(&cat).map(|t| t.bytes).unwrap_or(
        if cat == Cat::Emummc && selected_here {
            bytes
        } else {
            0
        },
    );
    let requires: Vec<&str> = requires_of(cat, scan).into_iter().map(Cat::id).collect();
    let carried: Vec<&str> = carried_by(cat, scan).into_iter().map(Layout::id).collect();
    let unavailable = match view_layout {
        Some(layout) if !carried_by(cat, scan).contains(&layout) => Some(match cat {
            Cat::Emummc => "This layout has no emuMMC.".to_string(),
            _ => "Game files on the card alone are not offered without the emuMMC that knows about them.".to_string(),
        }),
        _ => None,
    };
    json!({
        "id": cat.id(),
        "label": label_of(cat),
        "explanation": explanation_of(cat),
        "bytes": bytes,
        "count": count,
        "files": tally.files,
        "allocated_bytes": tally.alloc(ctx.idx),
        "size_known": size_known,
        "present": !tally.is_empty() || (cat == Cat::Emummc && emu.is_some()),
        "selectable": selectable(cat),
        "selected_by_default": default_kept(cat, scan),
        "selected": selected_here,
        "selected_bytes": selected_bytes,
        "skipped_bytes": if selected_here { bytes.saturating_sub(selected_bytes) } else { 0 },
        "requires": requires,
        "carried_by": carried,
        "unavailable_reason": unavailable,
        "items": items,
        "more": more,
        "details": details,
    })
}

fn layout_json(ctx: &Ctx, layout: Layout, calc: &Calc, recommended: bool) -> Value {
    let scan = ctx.scan;
    let (available, unavailable_reason) = match layout {
        Layout::C => (true, None),
        _ if scan.emummc.is_none() => (false, Some("This card has no emuMMC to copy.".to_string())),
        _ => (true, None),
    };
    let carries: Vec<String> = calc
        .eff
        .iter()
        .map(|c| match c {
            Cat::Emummc => "The emuMMC: the system software, its games and saves".to_string(),
            other => label_of(*other).to_string(),
        })
        .collect();
    let mut does_not: Vec<String> =
        vec!["The console's own internal storage (it is never copied)".to_string()];
    for cat in Cat::ALL {
        if calc.eff.contains(&cat) {
            continue;
        }
        let has_data = scan.cats.get(&cat).is_some_and(|t| !t.is_empty())
            || (cat == Cat::Emummc && scan.emummc.is_some());
        if !has_data {
            continue;
        }
        let why = if !carried_by(cat, scan).contains(&layout) {
            "not part of this layout"
        } else if ctx.keep.contains(&cat) {
            "needs something that is left out"
        } else {
            "left out"
        };
        does_not.push(format!("{} ({why})", label_of(cat)));
    }
    for skip in &ctx.skip_paths {
        does_not.push(format!("The folder {skip} (left out)"));
    }
    if !ctx.skipped_games.is_empty() && calc.eff.contains(&Cat::Games) {
        does_not.push(format!(
            "{} game(s) on the memory card (left out)",
            ctx.skipped_games.len()
        ));
    }
    let summary = match layout {
        Layout::A => {
            "The same layout as a Hekate-made card: a FAT32 partition for your files and, after it, a partition of its own for the emuMMC. The emuMMC is copied byte for byte into a partition as large as yours. Needs a card at least as large as that partition plus your files."
        }
        Layout::B => {
            "One FAT32 partition for everything. The emuMMC is stored as files, the way Hekate's file-based emuMMC is: boot0, boot1 and the NAND in parts no larger than the 4 GB a FAT32 file may hold. It needs no special partition and survives being copied with ordinary tools, but it is slower than a partition and must not be moved or defragmented."
        }
        Layout::C => {
            "FAT32 only, no emuMMC: the files you keep (homebrew, settings, saves, your own files). Games' registration lives in the console's storage or in the emuMMC, so game files on this card alone will not show up on a different console or on a console whose storage was reset. This layout is for the card's files, not for moving games."
        }
    };
    let mut warnings = calc.warnings.clone();
    match layout {
        Layout::A => {
            if scan
                .emummc
                .as_ref()
                .is_some_and(|e| e.kind == EmuKind::File)
            {
                warnings.push("Your emuMMC is stored as files; this layout writes it as a partition of the same data.".to_string());
            }
        }
        Layout::B => {
            if scan
                .emummc
                .as_ref()
                .is_some_and(|e| e.kind == EmuKind::Partition)
            {
                warnings.push("Your emuMMC is a partition; this layout writes it as files (boot0, boot1 and NAND parts).".to_string());
            }
            if let Some(parts) = calc.parts {
                warnings.push(format!(
                    "The NAND is stored in {parts} part(s) no larger than 4 GB (the FAT32 file limit)."
                ));
            }
        }
        Layout::C => {
            if scan.emummc.is_some() {
                warnings.push("The emuMMC is not carried: entries in Hekate and Atmosphere that start it will not find it on this card.".to_string());
            }
            warnings.push("Game files do not show up without the storage that registered them: use this layout for files, not to move games.".to_string());
        }
    }
    if calc.eff.contains(&Cat::SysnandSd) {
        warnings.push("The files of the console's own storage only work with that console's original storage.".to_string());
    }
    if !ctx.skipped_games.is_empty() && calc.eff.contains(&Cat::Games) && layout.has_emummc() {
        warnings.push("Games left out are still registered inside the emuMMC; on the new card they would show in the home menu without their data until they are removed there.".to_string());
    }
    json!({
        "id": layout.id(),
        "name": layout.name(),
        "label": layout.label(),
        "plain_summary": summary,
        "available": available,
        "unavailable_reason": unavailable_reason,
        "recommended": recommended,
        "carries": carries,
        "does_not_carry": does_not,
        "fit": {
            "needed_bytes": calc.needed,
            "free_bytes": calc.free,
            "over_by_bytes": match (calc.fits, calc.free) { (Some(_), Some(free)) => Some(calc.needed.saturating_sub(free)), _ => None },
            "fits": calc.fits,
            "reason": calc.reason,
            "minimum_needed_bytes": calc.minimum_needed,
            "breakdown": calc.breakdown,
        },
        "warnings": warnings,
        "deselect_to_fit": suggest(calc),
    })
}

fn destination_json(dest: &Destination) -> Value {
    json!({
        "kind": dest.kind.name(),
        "label": dest.label,
        "path": dest.path,
        "model": dest.model,
        "size_bytes": dest.size_bytes,
        "is_main_card": false,
        "existing_partitions": dest.partitions.iter().map(|(label, fs, size)| json!({
            "label": label, "fstype": fs, "size_bytes": size,
        })).collect::<Vec<_>>(),
        "note": if dest.kind == DestKind::Card { Some("Everything on this card would be erased.") } else { None },
    })
}

fn source_json(scan: &SourceScan) -> Value {
    let used: u64 = Cat::ALL
        .iter()
        .filter(|c| **c != Cat::Emummc)
        .map(|c| scan.cats.get(c).map_or(0, |t| t.bytes))
        .sum();
    let emu = scan.emummc.as_ref();
    json!({
        "kind": scan.kind.name(),
        "label": scan.label,
        "path": scan.path,
        "model": scan.model,
        "size_bytes": scan.size_bytes,
        "is_main_card": scan.is_main_card,
        "has_emummc": emu.is_some(),
        "emummc": emu.map(|e| json!({
            "kind": e.kind.name(),
            "enabled": e.enabled,
            "folder": e.folder,
            "raw_partition_bytes": e.raw_partition_bytes(),
            "system_software": scan.insight.firmware,
        })),
        "used_bytes": used,
        "files": scan.files,
        "folders": scan.dirs,
        "unreadable_folders": scan.unreadable_dirs,
        "scan_ms": scan.elapsed_ms,
        "folders_truncated": scan.frames_truncated,
    })
}

/// Builds the plan. Read-only. Errors are for a request that cannot be understood (a bad category,
/// layout or game id); everything about the card and the selection is reported in the document.
pub fn build_plan(scan: &SourceScan, dest: &Destination, req: &PlanRequest) -> ApiResult<Value> {
    let idx = cluster_index(req.cluster_kib)?;
    if req.margin_percent > 50 {
        return Err(ApiError::invalid("margin_percent must be 0 to 50"));
    }
    let explicit_keep = req.keep.is_some();
    let (keep, keep_all): (BTreeSet<Cat>, bool) = match &req.keep {
        Some(list) => parse_keep(list)?,
        None => (
            Cat::ALL
                .into_iter()
                .filter(|c| default_kept(*c, scan))
                .collect(),
            false,
        ),
    };
    let skip_paths = prepare_skip_folders(&req.skip_folders)?;
    let skip_game_ids = parse_skip_games(&req.skip_games)?;
    let mut refusals: Vec<(String, String)> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    // Games to leave out: on the memory card, by title id.
    let mut skipped_games: Vec<&SdGame> = Vec::new();
    for id in &skip_game_ids {
        if let Some(game) = scan
            .insight
            .sd_games
            .iter()
            .find(|g| g.application_id.eq_ignore_ascii_case(id))
        {
            skipped_games.push(game);
        } else if scan
            .insight
            .console_games
            .iter()
            .any(|g| g.application_id.eq_ignore_ascii_case(id))
        {
            refusals.push((
                "item_not_selectable".into(),
                format!("The game {id} is installed in the emuMMC's own storage: it is copied with the emuMMC and cannot be left out on its own."),
            ));
        } else if !scan.insight.available {
            refusals.push((
                "keys_needed_for_games".into(),
                format!("Games are told apart with the console keys, which were not available, so {id} cannot be left out by id. Leave out the folder instead, or give the keys."),
            ));
        } else {
            refusals.push((
                "unknown_game".into(),
                format!("The game {id} is not stored on the memory card of this source."),
            ));
        }
    }
    for path in &skip_paths {
        let emu_bytes = scan
            .watched
            .get(path)
            .and_then(|m| m.get(&Cat::Emummc))
            .map_or(0, |t| t.bytes);
        let total: u64 = scan
            .watched
            .get(path)
            .map_or(0, |m| m.values().map(|t| t.bytes).sum());
        if emu_bytes > 0 {
            refusals.push((
                "item_not_selectable".into(),
                format!("The folder {path} is part of the emuMMC: leave the emuMMC out as a whole instead."),
            ));
        } else if total == 0 {
            warnings.push(format!(
                "The folder {path} was not found on the source: nothing is left out."
            ));
        }
    }
    let ctx = Ctx {
        scan,
        keep: keep.clone(),
        skip_paths: skip_paths.clone(),
        skipped_games,
        dest_size: dest.size_bytes,
        idx,
        margin_percent: req.margin_percent,
    };
    let recommended = match scan.emummc.as_ref().map(|e| e.kind) {
        Some(EmuKind::File) => Layout::B,
        Some(_) => Layout::A,
        None => Layout::C,
    };
    let calcs: BTreeMap<Layout, Calc> = Layout::ALL
        .into_iter()
        .map(|l| (l, calc_layout(&ctx, l)))
        .collect();
    let view_layout = req.layout.unwrap_or(recommended);
    let view = &calcs[&view_layout];
    // Refusals about the chosen layout.
    match req.layout {
        None => refusals.push((
            "no_layout".into(),
            "Choose how the new card is laid out: A (partition), B (file) or C (files only)."
                .into(),
        )),
        Some(layout) => {
            let calc = &calcs[&layout];
            if layout.has_emummc() && scan.emummc.is_none() {
                refusals.push((
                    "layout_unavailable".into(),
                    "This card has no emuMMC, so a layout with an emuMMC cannot be made from it."
                        .into(),
                ));
            }
            if explicit_keep {
                if layout.has_emummc() && scan.emummc.is_some() && !ctx.keep.contains(&Cat::Emummc)
                {
                    refusals.push((
                        "layout_needs_emummc".into(),
                        "This layout exists to carry the emuMMC: keep it, or choose the files-only layout.".into(),
                    ));
                }
                for cat in &ctx.keep {
                    // `all` means every category this layout can carry.
                    if keep_all && !carried_by(*cat, scan).contains(&layout) {
                        continue;
                    }
                    if !carried_by(*cat, scan).contains(&layout) && *cat != Cat::Homebrew {
                        refusals.push((
                            "layout_cannot_carry".into(),
                            match cat {
                                Cat::Emummc => "The files-only layout has no emuMMC: take the emuMMC out of the selection, or choose layout A or B.".to_string(),
                                _ => format!(
                                    "{} is not offered in the files-only layout: game files on the card alone do not show up without the emuMMC that registered them. Take them out of the selection, or choose layout A or B.",
                                    label_of(*cat)
                                ),
                            },
                        ));
                    } else if calc.eff.contains(cat) {
                        continue;
                    } else if !requires_of(*cat, scan).iter().all(|r| calc.eff.contains(r)) {
                        let needs: Vec<&str> =
                            requires_of(*cat, scan).into_iter().map(label_of).collect();
                        refusals.push((
                            "requires_missing".into(),
                            format!(
                                "{} needs {}: keep it too, or leave {} out.",
                                label_of(*cat),
                                needs.join(" and "),
                                label_of(*cat)
                            ),
                        ));
                    }
                }
            }
            if calc.emummc_unknown {
                refusals.push((
                    "emummc_size_unknown".into(),
                    "The size of the emuMMC is not known from a folder: give the card (card:LABEL) or its disk image.".into(),
                ));
            }
            for (path, bytes) in &calc.refused_files {
                refusals.push((
                    "file_too_big_for_fat32".into(),
                    format!(
                        "{path} is {} and FAT32 cannot hold a file over 4 GB. Leave its folder out, or split the file first.",
                        human(*bytes)
                    ),
                ));
            }
            if calc.fits == Some(false) {
                refusals.push((
                    "does_not_fit".into(),
                    calc.reason
                        .clone()
                        .unwrap_or_else(|| "It does not fit.".into()),
                ));
            }
        }
    }
    if dest.kind == DestKind::None {
        refusals.push((
            "no_destination".into(),
            "Choose where the clone should go: a card (to), a disk image, or a size in bytes (to_size).".into(),
        ));
    }
    let executable = req.layout.is_some()
        && dest.kind != DestKind::None
        && refusals.is_empty()
        && calcs[&req.layout.unwrap_or(recommended)].fits == Some(true);
    // The document.
    let categories: Vec<Value> = Cat::ALL
        .into_iter()
        .map(|c| category_json(&ctx, c, view, Some(view_layout)))
        .collect();
    let layouts: Vec<Value> = Layout::ALL
        .into_iter()
        .map(|l| layout_json(&ctx, l, &calcs[&l], l == recommended))
        .collect();
    let keep_ids: Vec<&str> = Cat::ALL
        .into_iter()
        .filter(|c| view.eff.contains(c))
        .map(Cat::id)
        .collect();
    let selection = json!({
        "layout": req.layout.map(Layout::id),
        "layout_name": req.layout.map(Layout::name),
        "viewed_layout": view_layout.id(),
        "keep": keep_ids,
        "keep_requested": explicit_keep.then(|| Cat::ALL.into_iter().filter(|c| keep.contains(c)).map(Cat::id).collect::<Vec<_>>()),
        "explicit_keep": explicit_keep,
        "skip_games": skip_game_ids,
        "skip_folders": skip_paths,
        "margin_percent": req.margin_percent,
        "cluster_kib": req.cluster_kib,
    });
    let hash_parts = vec![json!({
        "source": { "kind": scan.kind.name(), "label": scan.label, "path": scan.path },
        "contents": Cat::ALL.iter().map(|c| {
            let t = scan.cats.get(c).cloned().unwrap_or_default();
            json!([c.id(), t.bytes, t.files, t.dirs, t.alloc_files, t.alloc_dirs])
        }).collect::<Vec<_>>(),
        "emummc": scan.emummc.as_ref().map(|e| json!([e.kind.name(), e.raw_partition_bytes(), e.gpp_bytes(), e.file_parts])),
        "games": scan.insight.sd_games.iter().map(|g| json!([g.application_id, g.physical.bytes])).collect::<Vec<_>>(),
        "oversize": scan.oversize_total,
        "selection": {
            "layout": req.layout.map(Layout::id),
            "keep": keep.iter().map(|c| c.id()).collect::<Vec<_>>(),
            "explicit": explicit_keep,
            "skip_games": skip_game_ids,
            "skip_folders": skip_paths,
            "margin_percent": req.margin_percent,
            "cluster_kib": req.cluster_kib,
        },
        "destination": { "kind": dest.kind.name(), "label": dest.label, "path": dest.path, "size": dest.size_bytes },
    })];
    let hash = plan_hash("clone", scan.label.as_deref(), &hash_parts);
    let mut notes: Vec<String> = scan.notes.clone();
    notes.push("A clone works in the same console only: the games on the memory card and the emuMMC are tied to that console's own keys. The console's internal storage is never copied.".to_string());
    if scan.is_main_card {
        notes.push("The source is the main card: it is only read, never written.".to_string());
    }
    if scan.kind == SourceKind::Folder {
        notes.push(
            "A folder shows only the FAT32 side of a card; the emuMMC partition is not in it."
                .to_string(),
        );
    }
    Ok(json!({
        "version": 1,
        "source": source_json(scan),
        "destination": destination_json(dest),
        "layouts": layouts,
        "categories": categories,
        "selection": selection,
        "deselect_to_fit": suggest(view),
        "executable": executable,
        "refusals": refusals.iter().map(|(code, message)| json!({"code": code, "message": message})).collect::<Vec<_>>(),
        "warnings": warnings,
        "notes": notes,
        "plan_hash": hash,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::api::NoProgress;
    use crate::core::clonescan::fixtures::*;
    use crate::core::clonescan::{FAT32_MAX_FILE, ScanOptions, scan_source};
    use std::path::Path;

    const GB: u64 = 1_000_000_000;

    fn scan_of(root: &Path, watch: &[&str]) -> SourceScan {
        let options = ScanOptions {
            source: root.display().to_string(),
            main_label: "SWITCH SD".into(),
            keys: None,
            watch: watch.iter().map(|w| w.to_string()).collect(),
        };
        scan_source(&options, &NoProgress).unwrap()
    }

    /// A partition-based card with a 29 GiB emuMMC partition and a few big folders, so the numbers
    /// are those of a real card.
    fn big_card(name: &str) -> (std::path::PathBuf, SourceScan) {
        let root = temp(name);
        partition_card(&root);
        let mut scan = scan_of(&root, &["roms/gba", "emummc/raw1", "nothing/here"]);
        scan.emummc.as_mut().unwrap().partition_bytes = Some(31_276_851_200 + (24 << 20));
        scan.cats.get_mut(&Cat::Other).unwrap().add_file(30 * GB);
        scan.cats.get_mut(&Cat::Saves).unwrap().add_file(3 * GB);
        scan.cats.get_mut(&Cat::Captures).unwrap().add_file(2 * GB);
        (root, scan)
    }

    fn request(layout: &str) -> PlanRequest {
        PlanRequest {
            layout: Layout::parse(layout),
            ..PlanRequest::default()
        }
    }

    fn plan(scan: &SourceScan, dest: &Destination, req: &PlanRequest) -> Value {
        build_plan(scan, dest, req).unwrap()
    }

    fn layout<'a>(plan: &'a Value, id: &str) -> &'a Value {
        plan["layouts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|l| l["id"] == id)
            .unwrap()
    }

    fn category<'a>(plan: &'a Value, id: &str) -> &'a Value {
        plan["categories"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == id)
            .unwrap()
    }

    fn codes(plan: &Value) -> Vec<String> {
        plan["refusals"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["code"].as_str().unwrap().to_string())
            .collect()
    }

    #[test]
    fn the_document_has_the_shape_the_screen_needs() {
        let (root, scan) = big_card("shape");
        let p = plan(&scan, &Destination::size(128 * GB), &request("A"));
        for key in [
            "version",
            "source",
            "destination",
            "layouts",
            "categories",
            "selection",
            "deselect_to_fit",
            "executable",
            "refusals",
            "plan_hash",
        ] {
            assert!(p.get(key).is_some(), "{key} is missing");
        }
        let ids: Vec<&str> = p["categories"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["id"].as_str().unwrap())
            .collect();
        assert_eq!(
            ids,
            [
                "homebrew_system",
                "settings",
                "emummc",
                "games_on_card",
                "saves_backups",
                "captures",
                "sysnand_sd_content",
                "other"
            ]
        );
        for c in p["categories"].as_array().unwrap() {
            for key in [
                "id",
                "label",
                "explanation",
                "bytes",
                "count",
                "selectable",
                "selected_by_default",
                "requires",
                "items",
                "details",
            ] {
                assert!(c.get(key).is_some(), "{} lacks {key}", c["id"]);
            }
        }
        for l in p["layouts"].as_array().unwrap() {
            for key in [
                "id",
                "label",
                "plain_summary",
                "carries",
                "does_not_carry",
                "fit",
                "warnings",
            ] {
                assert!(l.get(key).is_some(), "layout {} lacks {key}", l["id"]);
            }
            for key in [
                "needed_bytes",
                "free_bytes",
                "over_by_bytes",
                "fits",
                "reason",
            ] {
                assert!(l["fit"].get(key).is_some(), "fit lacks {key}");
            }
        }
        assert_eq!(p["plan_hash"].as_str().unwrap().len(), 16);
        assert_eq!(p["source"]["kind"], "folder");
        assert_eq!(p["destination"]["kind"], "size");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_selection_that_fits_is_executable_and_one_that_does_not_says_by_how_much() {
        let (root, scan) = big_card("fit");
        // Data: homebrew etc. (small) + 30 GB other + 3 GB saves + 2 GB captures + the 29 GiB emuMMC.
        let big = plan(&scan, &Destination::size(128 * GB), &request("A"));
        assert_eq!(big["executable"], true, "{:#}", big["refusals"]);
        let fit = &layout(&big, "A")["fit"];
        assert_eq!(fit["fits"], true);
        assert_eq!(fit["over_by_bytes"], 0);
        assert!(fit["needed_bytes"].as_u64().unwrap() > 64 * GB);
        assert!(fit["reason"].is_null());
        // A 64 GB card: over by a few GB (the reserve included), with the plain signal.
        let small = plan(&scan, &Destination::size(64 * GB), &request("A"));
        assert_eq!(small["executable"], false);
        let fit = &layout(&small, "A")["fit"];
        assert_eq!(fit["fits"], false);
        let over = fit["over_by_bytes"].as_u64().unwrap();
        assert!(over > 0);
        assert_eq!(
            over,
            fit["needed_bytes"].as_u64().unwrap() - fit["free_bytes"].as_u64().unwrap()
        );
        let reason = fit["reason"].as_str().unwrap();
        assert!(reason.starts_with("Too much space needed"), "{reason}");
        assert!(reason.contains("over by"), "{reason}");
        assert!(codes(&small).contains(&"does_not_fit".to_string()));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn deselect_to_fit_names_what_to_drop_and_dropping_it_makes_the_plan_fit() {
        let (root, scan) = big_card("deselect");
        let dest = Destination::size(64 * GB);
        let p = plan(&scan, &dest, &request("A"));
        let suggestions = p["deselect_to_fit"].as_array().unwrap();
        assert!(!suggestions.is_empty());
        // The smallest single choice that covers the excess is the 30 GB of everything else.
        let over = layout(&p, "A")["fit"]["over_by_bytes"].as_u64().unwrap();
        let freed: u64 = suggestions
            .iter()
            .map(|s| s["frees_bytes"].as_u64().unwrap())
            .sum();
        assert!(freed >= over, "{freed} < {over}");
        // Follow it: keep everything except the suggested categories.
        let dropped: Vec<&str> = suggestions
            .iter()
            .filter(|s| s["kind"] == "category")
            .map(|s| s["id"].as_str().unwrap())
            .collect();
        let keep: Vec<String> = Cat::ALL
            .iter()
            .filter(|c| **c != Cat::SysnandSd && !dropped.contains(&c.id()))
            .map(|c| c.id().to_string())
            .collect();
        let mut req = request("A");
        req.keep = Some(keep);
        if dropped.len() == suggestions.len() {
            let again = plan(&scan, &dest, &req);
            assert_eq!(again["executable"], true, "{:#}", again["refusals"]);
        }
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_card_smaller_than_the_emummc_partition_is_impossible_for_layout_a_and_says_so() {
        let (root, scan) = big_card("tiny");
        let p = plan(&scan, &Destination::size(16 * GB), &request("A"));
        let reason = layout(&p, "A")["fit"]["reason"].as_str().unwrap();
        assert!(reason.contains("emuMMC partition"), "{reason}");
        assert_eq!(layout(&p, "A")["fit"]["fits"], false);
        // Files only is a different question: the files are 35 GB.
        let c = plan(&scan, &Destination::size(32 * GB), &request("C"));
        assert_eq!(layout(&c, "C")["fit"]["fits"], false);
        let c = plan(&scan, &Destination::size(64 * GB), &request("C"));
        assert_eq!(
            layout(&c, "C")["fit"]["fits"],
            true,
            "{:#}",
            layout(&c, "C")
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn layout_c_carries_no_emummc_and_says_why_game_files_alone_are_not_enough() {
        let (root, scan) = big_card("layoutc");
        let p = plan(&scan, &Destination::size(128 * GB), &request("C"));
        let c = layout(&p, "C");
        let summary = c["plain_summary"].as_str().unwrap();
        assert!(summary.contains("registration"), "{summary}");
        assert!(
            summary.contains("different console") || summary.contains("different"),
            "{summary}"
        );
        let carries = serde_json::to_string(&c["carries"]).unwrap();
        assert!(!carries.contains("emuMMC"), "{carries}");
        let does_not = serde_json::to_string(&c["does_not_carry"]).unwrap();
        assert!(does_not.contains("emuMMC"), "{does_not}");
        assert!(does_not.contains("Games on the memory card"), "{does_not}");
        // The defaults of C leave out what needs an emuMMC, so the plan is clean and executable.
        assert_eq!(p["executable"], true, "{:#}", p["refusals"]);
        assert_eq!(
            layout(&p, "C")["fit"]["breakdown"]["emummc_partition_bytes"],
            0
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn layout_b_stores_the_nand_in_parts_below_the_fat32_limit() {
        let (root, scan) = big_card("layoutb");
        let p = plan(&scan, &Destination::size(128 * GB), &request("B"));
        let b = layout(&p, "B");
        let warnings = serde_json::to_string(&b["warnings"]).unwrap();
        assert!(
            warnings.contains("part(s) no larger than 4 GB"),
            "{warnings}"
        );
        // 29 GiB of NAND is 8 parts of at most 4 GiB.
        assert!(
            warnings.contains("7 part") || warnings.contains("8 part"),
            "{warnings}"
        );
        assert_eq!(b["fit"]["breakdown"]["emummc_partition_bytes"], 0);
        let emu_files = b["fit"]["breakdown"]["emummc_file_bytes"].as_u64().unwrap();
        assert!(emu_files > 31 * GB, "{emu_files}");
        // A file-based source reports its own parts.
        let file_root = temp("layoutb-file");
        file_card(&file_root);
        let file_scan = scan_of(&file_root, &[]);
        let fp = plan(&file_scan, &Destination::size(128 * GB), &request("B"));
        let fw = serde_json::to_string(&layout(&fp, "B")["warnings"]).unwrap();
        assert!(fw.contains("2 part(s)"), "{fw}");
        assert_eq!(layout(&fp, "A")["recommended"], false);
        assert_eq!(layout(&fp, "B")["recommended"], true);
        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_dir_all(file_root);
    }

    #[test]
    fn requires_are_enforced_for_the_chosen_layout() {
        let (root, scan) = big_card("requires");
        // Games need the emuMMC: the category says so.
        let games = category(
            &plan(&scan, &Destination::none(), &PlanRequest::default()),
            "games_on_card",
        )
        .clone();
        assert_eq!(games["requires"], json!(["emummc"]));
        // Files only cannot carry games: asking for them is refused, in words.
        let mut req = request("C");
        req.keep = Some(vec!["homebrew_system,settings,games_on_card".into()]);
        let p = plan(&scan, &Destination::size(128 * GB), &req);
        assert_eq!(p["executable"], false);
        assert!(
            codes(&p).contains(&"layout_cannot_carry".to_string()),
            "{:?}",
            codes(&p)
        );
        // Layout A without the emuMMC in the selection is refused too.
        let mut req = request("A");
        req.keep = Some(vec!["settings".into(), "games_on_card".into()]);
        let p = plan(&scan, &Destination::size(128 * GB), &req);
        assert!(codes(&p).contains(&"layout_needs_emummc".to_string()));
        // A card without an emuMMC offers games with no requirement.
        let root2 = temp("requires-noemu");
        put(
            &root2,
            "Nintendo/Contents/registered/AAAAAAAA/0123456789abcdef0123456789abcdef.nca",
            100,
        );
        let scan2 = scan_of(&root2, &[]);
        let games = category(
            &plan(&scan2, &Destination::none(), &PlanRequest::default()),
            "games_on_card",
        )
        .clone();
        assert_eq!(games["requires"], json!([]));
        assert_eq!(games["carried_by"], json!(["A", "B", "C"]));
        let p = plan(&scan2, &Destination::size(GB), &request("A"));
        assert!(codes(&p).contains(&"layout_unavailable".to_string()));
        assert_eq!(layout(&p, "A")["available"], false);
        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_dir_all(root2);
    }

    #[test]
    fn files_over_4_gb_are_split_for_game_content_and_refused_for_anything_else() {
        let root = temp("oversize");
        partition_card(&root);
        put(&root, "roms/big/huge.iso", FAT32_MAX_FILE + 10);
        let scan = scan_of(&root, &["roms/big"]);
        let dest = Destination::size(256 * GB);
        let mut scan_nowatch = scan_of(&root, &[]);
        scan_nowatch.emummc.as_mut().unwrap().partition_bytes = Some(30 * GB);
        let p = plan(&scan_nowatch, &dest, &request("A"));
        assert!(
            codes(&p).contains(&"file_too_big_for_fat32".to_string()),
            "{:?}",
            codes(&p)
        );
        let message = p["refusals"][0]["message"].as_str().unwrap().to_string();
        assert!(
            message.contains("roms/big/huge.iso") && message.contains("4 GB"),
            "{message}"
        );
        // Leaving the folder out clears it.
        let mut scan_skip = scan;
        scan_skip.emummc.as_mut().unwrap().partition_bytes = Some(30 * GB);
        let mut req = request("A");
        req.skip_folders = vec!["ROMS/Big/".into()];
        let p = plan(&scan_skip, &dest, &req);
        assert!(
            !codes(&p).contains(&"file_too_big_for_fat32".to_string()),
            "{:?}",
            codes(&p)
        );
        // Dropping the whole category also clears it.
        let mut req = request("A");
        req.keep = Some(vec!["emummc,settings".into()]);
        let p = plan(&scan_nowatch, &dest, &req);
        assert!(!codes(&p).contains(&"file_too_big_for_fat32".to_string()));
        // A game content file over the limit is split instead.
        let mut with_nca = scan_of(&root, &[]);
        with_nca.emummc.as_mut().unwrap().partition_bytes = Some(30 * GB);
        with_nca.oversize.push(crate::core::clonescan::Oversize {
            path: "emuMMC/RAW1/Nintendo_abcd/Contents/registered/AAAAAAAA/aaaa.nca".into(),
            bytes: FAT32_MAX_FILE + 5,
            cat: Cat::Games,
            splittable: true,
        });
        let mut req = request("A");
        req.skip_folders = vec!["roms/big".into()];
        let p = plan(&with_nca, &dest, &req);
        assert!(!codes(&p).contains(&"file_too_big_for_fat32".to_string()));
        let warnings = serde_json::to_string(&layout(&p, "A")["warnings"]).unwrap();
        assert!(warnings.contains("several parts"), "{warnings}");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn skipping_folders_and_games_lowers_what_is_needed() {
        let (root, scan) = big_card("skips");
        let dest = Destination::size(256 * GB);
        let all = plan(&scan, &dest, &request("A"));
        let mut req = request("A");
        req.skip_folders = vec!["roms/gba".into()];
        let less = plan(&scan, &dest, &req);
        let needed = |p: &Value| layout(p, "A")["fit"]["needed_bytes"].as_u64().unwrap();
        assert!(
            needed(&less) + 8_000_000 <= needed(&all),
            "{} {}",
            needed(&less),
            needed(&all)
        );
        let other = category(&less, "other");
        assert_eq!(
            other["bytes"].as_u64().unwrap() - other["selected_bytes"].as_u64().unwrap(),
            8_000_000
        );
        // A folder that is not there is a warning, not an error; one inside the emuMMC is refused.
        let mut req = request("A");
        req.skip_folders = vec!["nothing/here".into(), "emuMMC/RAW1".into()];
        let p = plan(&scan, &dest, &req);
        assert!(
            serde_json::to_string(&p["warnings"])
                .unwrap()
                .contains("nothing/here")
        );
        assert!(codes(&p).contains(&"item_not_selectable".to_string()));
        // A game id that is not on the card (no keys in this test) says why.
        let mut req = request("A");
        req.skip_games = vec!["0100000000001000".into()];
        let p = plan(&scan, &dest, &req);
        assert!(codes(&p).contains(&"keys_needed_for_games".to_string()));
        let mut req = request("A");
        req.skip_games = vec!["nonsense".into()];
        assert!(build_plan(&scan, &dest, &req).is_err());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn skipping_a_listed_game_removes_its_files_and_warns_about_the_registration() {
        let (root, mut scan) = big_card("skipgame");
        // As if the keys had been available: one game on the card made of the first content file.
        let physical = scan.registered[GAME_A].clone();
        scan.insight.available = true;
        scan.insight.sd_games.push(SdGame {
            application_id: "0100aaaaaaaaa000".into(),
            name: Some("Game A".into()),
            logical_bytes: 130_000,
            content_ids: vec![GAME_A.to_string()],
            has_update: false,
            dlc_count: 0,
            physical,
            files_found: 2,
        });
        let dest = Destination::size(256 * GB);
        let mut req = request("A");
        req.skip_games = vec!["0100AAAAAAAAA000".into()];
        let p = plan(&scan, &dest, &req);
        let games = category(&p, "games_on_card");
        assert_eq!(games["count"], 1);
        assert_eq!(
            games["bytes"].as_u64().unwrap() - games["selected_bytes"].as_u64().unwrap(),
            130_000
        );
        let item = games["items"][0].clone();
        assert_eq!(item["label"], "Game A");
        assert_eq!(item["skipped"], true);
        assert!(
            serde_json::to_string(&layout(&p, "A")["warnings"])
                .unwrap()
                .contains("still registered")
        );
        // The emuMMC's own games cannot be left out one by one.
        scan.insight
            .console_games
            .push(crate::core::clonescan::ConsoleGame {
                application_id: "0100bbbbbbbbb000".into(),
                name: None,
                bytes: 1_000_000_000,
                has_update: false,
                dlc_count: 0,
            });
        let mut req = request("A");
        req.skip_games = vec!["0100bbbbbbbbb000".into()];
        let p = plan(&scan, &dest, &req);
        assert!(codes(&p).contains(&"item_not_selectable".to_string()));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_plan_hash_is_stable_and_follows_the_selection_the_layout_and_the_destination() {
        let (root, scan) = big_card("hash");
        let dest = Destination::size(128 * GB);
        let base = plan(&scan, &dest, &request("A"));
        let again = plan(&scan, &dest, &request("A"));
        assert_eq!(base["plan_hash"], again["plan_hash"]);
        let hash = |p: &Value| p["plan_hash"].as_str().unwrap().to_string();
        assert_ne!(hash(&base), hash(&plan(&scan, &dest, &request("B"))));
        assert_ne!(
            hash(&base),
            hash(&plan(&scan, &Destination::size(256 * GB), &request("A")))
        );
        let mut req = request("A");
        req.keep = Some(vec!["emummc,settings".into()]);
        assert_ne!(hash(&base), hash(&plan(&scan, &dest, &req)));
        let mut req = request("A");
        req.skip_folders = vec!["roms".into()];
        assert_ne!(hash(&base), hash(&plan(&scan, &dest, &req)));
        let mut req = request("A");
        req.margin_percent = 10;
        assert_ne!(hash(&base), hash(&plan(&scan, &dest, &req)));
        // The order and spelling of the same selection do not matter.
        let mut one = request("A");
        one.keep = Some(vec!["settings,emummc".into(), "homebrew_system".into()]);
        let mut two = request("a");
        two.keep = Some(vec![
            "Homebrew_System".into(),
            "EMUMMC".into(),
            "settings".into(),
        ]);
        assert_eq!(
            hash(&plan(&scan, &dest, &one)),
            hash(&plan(&scan, &dest, &two))
        );
        let mut one = request("A");
        one.skip_folders = vec!["roms/gba".into(), "RetroArch".into()];
        let mut two = request("A");
        two.skip_folders = vec!["retroarch/".into(), "ROMS\\GBA".into()];
        assert_eq!(
            hash(&plan(&scan, &dest, &one)),
            hash(&plan(&scan, &dest, &two))
        );
        // A different source gives a different hash.
        let (root2, mut changed) = big_card("hash-changed");
        changed.cats.get_mut(&Cat::Other).unwrap().add_file(1);
        assert_ne!(hash(&base), hash(&plan(&changed, &dest, &request("A"))));
        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_dir_all(root2);
    }

    #[test]
    fn with_no_destination_or_layout_the_clone_is_disabled_with_a_reason() {
        let (root, scan) = big_card("nodest");
        let p = plan(&scan, &Destination::none(), &PlanRequest::default());
        assert_eq!(p["executable"], false);
        let c = codes(&p);
        assert!(c.contains(&"no_layout".to_string()) && c.contains(&"no_destination".to_string()));
        assert!(layout(&p, "A")["fit"]["free_bytes"].is_null());
        assert!(layout(&p, "A")["fit"]["fits"].is_null());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn requests_that_make_no_sense_are_invalid_arguments() {
        let (root, scan) = big_card("invalid");
        let dest = Destination::size(GB);
        let mut req = request("A");
        req.keep = Some(vec!["games,nonsense".into()]);
        let e = build_plan(&scan, &dest, &req).unwrap_err();
        assert_eq!(e.code, crate::core::api::ErrorCode::InvalidArgument);
        assert!(e.message.contains("homebrew_system"));
        let mut req = request("A");
        req.cluster_kib = 3;
        assert!(build_plan(&scan, &dest, &req).is_err());
        let mut req = request("A");
        req.margin_percent = 90;
        assert!(build_plan(&scan, &dest, &req).is_err());
        assert_eq!(Layout::parse("Files-Only"), Some(Layout::C));
        assert_eq!(Layout::parse("partition"), Some(Layout::A));
        assert_eq!(Layout::parse("file"), Some(Layout::B));
        assert_eq!(Layout::parse("d"), None);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_folder_source_does_not_know_the_size_of_a_partition_based_emummc() {
        let root = temp("unknownsize");
        partition_card(&root);
        let scan = scan_of(&root, &[]);
        let p = plan(&scan, &Destination::size(128 * GB), &request("A"));
        assert!(codes(&p).contains(&"emummc_size_unknown".to_string()));
        assert!(layout(&p, "A")["fit"]["fits"].is_null());
        assert_eq!(category(&p, "emummc")["size_known"], false);
        // Layout C does not need it.
        let p = plan(&scan, &Destination::size(128 * GB), &request("C"));
        assert_eq!(p["executable"], true, "{:#}", p["refusals"]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_margin_and_the_cluster_size_change_the_numbers_as_documented() {
        let (root, scan) = big_card("margin");
        let dest = Destination::size(128 * GB);
        let free = |p: &Value| layout(p, "A")["fit"]["free_bytes"].as_u64().unwrap();
        let mut zero = request("A");
        zero.margin_percent = 0;
        let mut ten = request("A");
        ten.margin_percent = 10;
        let z = free(&plan(&scan, &dest, &zero));
        let t = free(&plan(&scan, &dest, &ten));
        assert_eq!(z - t, (128 * GB * 10).div_ceil(100));
        let mut small = request("A");
        small.cluster_kib = 4;
        let needed = |p: &Value| layout(p, "A")["fit"]["needed_bytes"].as_u64().unwrap();
        assert!(needed(&plan(&scan, &dest, &small)) < needed(&plan(&scan, &dest, &request("A"))));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn items_list_the_biggest_folders_and_the_categories_add_up() {
        let (root, scan) = big_card("items");
        let p = plan(&scan, &Destination::size(256 * GB), &request("A"));
        let other = category(&p, "other");
        assert_eq!(other["items"][0]["path"], "roms");
        assert_eq!(other["items"][0]["children"][0]["path"], "roms/gba");
        let saves = category(&p, "saves_backups");
        assert!(
            saves["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|i| i["path"] == "backup")
        );
        let homebrew = category(&p, "homebrew_system");
        assert_eq!(homebrew["selectable"], false);
        assert_eq!(homebrew["details"]["sysmodules"], 1);
        assert_eq!(
            category(&p, "sysnand_sd_content")["selected_by_default"],
            false
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn nothing_is_written_while_planning() {
        let (root, scan) = big_card("readonly");
        let listing = |root: &Path| -> Vec<String> {
            let mut out = Vec::new();
            let mut stack = vec![root.to_path_buf()];
            while let Some(dir) = stack.pop() {
                for e in std::fs::read_dir(dir).unwrap().flatten() {
                    let m = e.metadata().unwrap();
                    out.push(format!("{}:{}", e.path().display(), m.len()));
                    if m.is_dir() {
                        stack.push(e.path());
                    }
                }
            }
            out.sort();
            out
        };
        let before = listing(&root);
        let _ = plan(&scan, &Destination::size(64 * GB), &request("A"));
        let _ = scan_of(&root, &["roms"]);
        assert_eq!(before, listing(&root));
        let _ = std::fs::remove_dir_all(root);
    }

    /// Run by the owner against a real card, read only: `CLONE_SOURCE_LABEL=SWITCHTEST cargo test
    /// real_card_category_sizes -- --ignored --nocapture`. Prints the category sizes and the top folders
    /// (no file names below them).
    #[test]
    #[ignore = "reads a real card: set CLONE_SOURCE_LABEL (read only, nothing is written)"]
    fn real_card_category_sizes() {
        let label = std::env::var("CLONE_SOURCE_LABEL").expect("set CLONE_SOURCE_LABEL");
        let request = crate::core::api::ClonePlanRequest {
            source: format!("card:{label}"),
            to_size: Some(512 * GB),
            ..Default::default()
        };
        let plan = crate::core::api::clone_plan(&request, "SWITCH SD", &NoProgress).unwrap();
        println!("source: {}", plan["source"]);
        for c in plan["categories"].as_array().unwrap() {
            println!(
                "{:<20} {:>16} bytes  {:>9} files  selected_by_default={}",
                c["id"].as_str().unwrap(),
                c["bytes"],
                c["files"],
                c["selected_by_default"]
            );
            for item in c["items"].as_array().unwrap() {
                let path = item["path"].as_str().unwrap_or("");
                if item["kind"] == "folder" && !path.contains('/') {
                    println!("    folder {:<30} {:>16} bytes", path, item["bytes"]);
                }
            }
            if c["id"] == "emummc" {
                println!("    details: {}", c["details"]);
            }
        }
        for l in plan["layouts"].as_array().unwrap() {
            println!("layout {}: {}", l["id"], l["fit"]);
        }
    }
}
