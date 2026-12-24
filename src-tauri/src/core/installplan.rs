// ./src-tauri/src/core/installplan.rs
//! Read-only install planning: what an offline install of a package into an emuMMC would write,
//! and which packages the installer must refuse.
//! Operational Notes: this decides, it never writes. The plan is built from a `PackageReport`
//! (core/nspfile.rs) and the `Inventory` of what the emuMMC already holds (core/titles.rs), so the
//! same rules apply to a dry run, to the real write path and to the app's preview. Refusals are
//! typed (`RefusalCode`) so tests, the CLI and the UI can rely on them; warnings never block.
//! Rules come from the survey of 530 real packages (docs/FORMATS.md) and from the install labs.
use super::nspfile::{ContentInfo, MetaInfo, PackageReport};
use super::titles::{Inventory, Record};
use serde::Serialize;
use std::collections::BTreeSet;

/// Where the content is written.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
pub enum Target {
    /// The emuMMC's own USER partition (storage id 4).
    NandUser,
    /// The SD card's Nintendo folder (storage id 5), encrypted with the SD seed.
    SdCard,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum RefusalCode {
    /// The package is truncated or its structure is damaged.
    DamagedPackage,
    /// A ticket is bound to a console (personalized) and cannot be installed offline.
    PersonalizedTicket,
    /// A ticket uses a signature or format the installer does not know.
    UnknownTicketFormat,
    /// NCA headers could not be decrypted: a key is missing.
    MissingKeys,
    /// The package lists content it does not contain (other than delta fragments).
    MissingContent,
    /// Encrypted content (title key crypto) without a ticket to unlock it.
    TicketlessEncrypted,
    /// NSZ/XCZ source, and compressed sources are not enabled.
    CompressedUnsupported,
    /// A system, boot image or delta title: not a game (use `firmware-install`).
    NotAGame,
    /// The same application is already installed (reinstall must be requested).
    AlreadyInstalled,
    /// The patch is not newer than the installed one (a downgrade must be requested).
    NotNewer,
    /// Not enough free space on the target.
    NoSpace,
    /// The ES ticket arrays have no free slot left.
    NoTicketSlot,
    /// The package holds no installable title.
    Empty,
    /// Every title in the selection is already on the card at this version, so there is nothing to write
    /// (the reason is spelled out in the message; a reinstall writes it again).
    NothingToInstall,
}

#[derive(Debug, Clone, Serialize)]
pub struct Refusal {
    pub code: RefusalCode,
    /// The title the refusal is about; None for the whole package.
    pub title_id: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// Not installed yet.
    Add,
    /// The same title and version is installed: content is rewritten (requires `reinstall`).
    Reinstall,
    /// A newer version of an installed patch or add-on replaces the old one.
    Upgrade,
    /// Everything this title needs is already installed.
    Skip,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlannedContent {
    pub content_id: String,
    pub size: u64,
    pub content_type: &'static str,
    /// Another installed title already registers this content: nothing is copied for it.
    pub already_registered: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlannedTitle {
    pub title_id: String,
    pub version: u32,
    pub kind: &'static str,
    pub action: Action,
    pub contents: Vec<PlannedContent>,
    /// Rights id of the ticket to install (None for ticketless titles).
    pub ticket_rights_id: Option<String>,
    /// Version the title replaces, when it is an upgrade or a reinstall.
    pub replaces_version: Option<u32>,
    /// The console lists this title (an archived game, update or extra: its entry and ticket are kept, its files are
    /// gone) and this install brings the files back into that entry. Then `action` is `add`.
    pub restores_archived: bool,
    /// Where the console keeps the entry of this title now (`console` or `card`), when it keeps one, archived or not.
    pub entry_storage: Option<&'static str>,
    /// What the write path will do, in order.
    pub steps: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct InstallPlan {
    pub titles: Vec<PlannedTitle>,
    pub refusals: Vec<Refusal>,
    pub warnings: Vec<String>,
    /// Bytes that would be copied (content not already registered).
    pub bytes_to_copy: u64,
    /// Bytes the install needs on the target: the content to copy (the memory card's planner adds the
    /// header every file there carries).
    pub needed_bytes: u64,
    /// Free bytes on the target, when known.
    pub free_bytes: Option<u64>,
    /// How far over the free space the install is: 0 when it fits or the free space is unknown.
    pub over_by_bytes: u64,
    pub tickets_to_add: usize,
}

/// Space on one storage: what is needed, what is free and how far over it is.
#[derive(Debug, Clone, serde::Serialize, PartialEq, Eq)]
pub struct StorageBudget {
    pub needed_bytes: u64,
    /// None when the free space could not be read.
    pub free_bytes: Option<u64>,
    /// 0 when it fits (or the free space is unknown).
    pub over_by_bytes: u64,
    /// False only when the free space is known and too small.
    pub fits: bool,
}

impl Default for StorageBudget {
    fn default() -> Self {
        Self::new(0, None)
    }
}

impl StorageBudget {
    pub fn new(needed_bytes: u64, free_bytes: Option<u64>) -> Self {
        let over_by_bytes = free_bytes.map_or(0, |free| needed_bytes.saturating_sub(free));
        Self {
            needed_bytes,
            free_bytes,
            over_by_bytes,
            fits: over_by_bytes == 0,
        }
    }
}

impl InstallPlan {
    /// True when nothing prevents the install.
    pub fn installable(&self) -> bool {
        self.refusals.is_empty() && self.titles.iter().any(|t| t.action != Action::Skip)
    }
}

/// What the plan is built against.
pub struct InstallContext<'a> {
    pub installed: &'a Inventory,
    pub target: Target,
    /// Firmware installed in the emuMMC, packed as Horizon does (`major<<26 | minor<<20 | micro<<16`).
    pub firmware: Option<u32>,
    /// Free bytes on the target, when known.
    pub free_bytes: Option<u64>,
    /// Unused ticket slots in ES (16000 minus the slots in use), when known.
    pub free_ticket_slots: Option<usize>,
    /// Allow installing the same title and version again.
    pub reinstall: bool,
    /// Allow installing a patch that is not newer than the installed one.
    pub allow_downgrade: bool,
    /// Whether NSZ/XCZ sources can be decompressed.
    pub compressed_supported: bool,
}

/// Packs a firmware version string such as "23.5.0" like Horizon's `required_system_version`.
pub fn pack_firmware(version: &str) -> Option<u32> {
    let mut parts = version.trim().split('.').map(|p| p.parse::<u32>().ok());
    let (major, minor, micro) = (parts.next()??, parts.next()??, parts.next()??);
    (major < 64 && minor < 64 && micro < 16)
        .then_some((major << 26) | (minor << 20) | (micro << 16))
}

/// The inverse of `pack_firmware`, for messages.
pub fn unpack_firmware(packed: u32) -> String {
    format!(
        "{}.{}.{}",
        packed >> 26,
        (packed >> 20) & 0x3f,
        (packed >> 16) & 0xf
    )
}

fn id_value(id: &str) -> u64 {
    u64::from_str_radix(id, 16).unwrap_or(0)
}

/// Builds the plan for one package.
pub fn plan(package: &PackageReport, ctx: &InstallContext) -> InstallPlan {
    let mut out = InstallPlan::default();
    let refuse = |out: &mut InstallPlan, code, title: Option<&str>, message: String| {
        out.refusals.push(Refusal {
            code,
            title_id: title.map(str::to_string),
            message,
        });
    };

    // Whole-package structure.
    if !package.problems.is_empty() {
        refuse(
            &mut out,
            RefusalCode::DamagedPackage,
            None,
            format!("the package is damaged: {}", package.problems.join("; ")),
        );
    }
    if package.compressed && !ctx.compressed_supported {
        refuse(
            &mut out,
            RefusalCode::CompressedUnsupported,
            None,
            "the package is compressed (NSZ/XCZ) and compressed sources are not enabled".into(),
        );
    }
    if package.nca_header_failures.unwrap_or(0) > 0 {
        refuse(
            &mut out,
            RefusalCode::MissingKeys,
            None,
            format!(
                "{} NCA header(s) could not be decrypted: prod.keys lacks a key this package needs",
                package.nca_header_failures.unwrap_or(0)
            ),
        );
    }
    for ticket in &package.tickets {
        if ticket.key_type != "common" {
            refuse(
                &mut out,
                if ticket.key_type == "personalized" {
                    RefusalCode::PersonalizedTicket
                } else {
                    RefusalCode::UnknownTicketFormat
                },
                None,
                format!(
                    "ticket {} is {}: only common-key tickets can be installed offline",
                    ticket.name, ticket.key_type
                ),
            );
        }
        if !matches!(ticket.signature_type_raw, 0x10000..=0x10005) {
            refuse(
                &mut out,
                RefusalCode::UnknownTicketFormat,
                None,
                format!(
                    "ticket {} has an unknown signature type {:#x}",
                    ticket.name, ticket.signature_type_raw
                ),
            );
        }
    }
    if package.title_key_ncas.unwrap_or(0) > 0 && package.tickets.is_empty() {
        refuse(
            &mut out,
            RefusalCode::TicketlessEncrypted,
            None,
            format!(
                "{} NCA(s) need a title key but the package has no ticket",
                package.title_key_ncas.unwrap_or(0)
            ),
        );
    }
    if package.metas.is_empty() {
        refuse(
            &mut out,
            RefusalCode::Empty,
            None,
            "the package contains no title".into(),
        );
    }

    // What the target storage already registers, to avoid copying shared content twice. Content kept on the
    // other storage does not count: a file there is not a file here.
    let other_storage = match ctx.target {
        Target::NandUser => "sd card",
        Target::SdCard => "built-in user",
    };
    let registered: BTreeSet<&str> = ctx
        .installed
        .apps
        .iter()
        .flat_map(|a| a.records.iter())
        .filter(|r| r.storage != other_storage)
        .flat_map(|r| r.contents.iter().map(|c| c.content_id.as_str()))
        .collect();
    let mut free_slots = ctx.free_ticket_slots;

    for meta in &package.metas {
        plan_title(package, meta, ctx, &registered, &mut free_slots, &mut out);
    }

    out.tickets_to_add = out
        .titles
        .iter()
        .filter(|t| t.action != Action::Skip && t.ticket_rights_id.is_some())
        .count();
    out.bytes_to_copy = out
        .titles
        .iter()
        .filter(|t| t.action != Action::Skip)
        .flat_map(|t| t.contents.iter())
        .filter(|c| !c.already_registered)
        .map(|c| c.size)
        .sum();
    out.needed_bytes = out.bytes_to_copy;
    out.free_bytes = ctx.free_bytes;
    match ctx.free_bytes {
        Some(free) if out.bytes_to_copy > free => {
            let needed = out.bytes_to_copy;
            let over = needed - free;
            out.over_by_bytes = over;
            refuse(
                &mut out,
                RefusalCode::NoSpace,
                None,
                format!("{needed} bytes are needed but only {free} are free (over by {over})"),
            );
        }
        None => out
            .warnings
            .push("free space on the target was not checked".into()),
        _ => {}
    }
    out
}

fn plan_title(
    package: &PackageReport,
    meta: &MetaInfo,
    ctx: &InstallContext,
    registered: &BTreeSet<&str>,
    free_slots: &mut Option<usize>,
    out: &mut InstallPlan,
) {
    let title = meta.title_id.as_str();
    let kind = match meta.meta_type {
        0x80 => "application",
        0x81 => "patch",
        0x82 => "add-on",
        _ => {
            out.refusals.push(Refusal {
                code: RefusalCode::NotAGame,
                title_id: Some(title.to_string()),
                message: format!(
                    "{} is a {} title, not a game: use firmware-install for system content",
                    title, meta.meta_type_name
                ),
            });
            return;
        }
    };
    // Delta fragments a patch lists but never ships are normal: the console's content database
    // (checked against real installs) registers only the meta NCA and the non-delta content.
    let is_delta = |c: &ContentInfo| c.content_type == "DeltaFragment";
    let missing: Vec<&ContentInfo> = meta
        .contents
        .iter()
        .filter(|c| !c.present && !is_delta(c))
        .collect();
    if !missing.is_empty() {
        out.refusals.push(Refusal {
            code: RefusalCode::MissingContent,
            title_id: Some(title.to_string()),
            message: format!(
                "{} lists {} content file(s) the package does not contain",
                title,
                missing.len()
            ),
        });
    }

    // Existing records of this title.
    let id = id_value(title);
    // An archived game, update or extra is not installed: the console keeps an entry but no files, so a
    // package of it is a fresh install (the writer reuses the entry and the ticket that are already there).
    let same_title = |r: &&Record| id_value(&r.title_id) == id;
    let existing = ctx
        .installed
        .apps
        .iter()
        .flat_map(|a| a.records.iter())
        .filter(|r| !r.is_hollow())
        .find(same_title);
    let hollow = ctx
        .installed
        .apps
        .iter()
        .flat_map(|a| a.records.iter())
        .filter(|r| r.is_hollow())
        .find(same_title);
    let restores_archived = existing.is_none() && hollow.is_some();
    // Where the console keeps this title's entry now: the entry itself says, archived or not.
    let entry_storage = existing.or(hollow).and_then(|r| match r.storage.as_str() {
        "built-in user" => Some("console"),
        "sd card" => Some("card"),
        _ => None,
    });
    let target_storage = match ctx.target {
        Target::NandUser => "console",
        Target::SdCard => "card",
    };
    // A record whose storage's content list could not be read says nothing about its files: "installed" here
    // is only what the console's records say, so say so instead of letting the skip look certain.
    if let Some(r) = existing
        && r.in_content_db.is_none()
    {
        out.warnings.push(format!(
            "{title} v{} is on the {} in the console's records, but that storage's content list could not be read, so its files were not checked",
            r.version,
            if entry_storage == Some("card") {
                "memory card"
            } else {
                "console storage"
            }
        ));
    }
    let base_id = match meta.meta_type {
        0x80 => id,
        _ => meta.related_id.as_deref().map(id_value).unwrap_or(0),
    };
    let base_installed = ctx.installed.apps.iter().any(|a| {
        a.records.iter().any(|r| {
            r.kind == "application" && !r.is_hollow() && (id_value(&r.title_id) == base_id)
        })
    });

    let (action, replaces) = match existing {
        None => (Action::Add, None),
        Some(r) if r.version == meta.version => {
            if ctx.reinstall {
                (Action::Reinstall, Some(r.version))
            } else if meta.meta_type == 0x81 || meta.meta_type == 0x82 {
                (Action::Skip, Some(r.version))
            } else {
                out.refusals.push(Refusal {
                    code: RefusalCode::AlreadyInstalled,
                    title_id: Some(title.to_string()),
                    message: format!("{title} v{} is already installed", r.version),
                });
                (Action::Skip, Some(r.version))
            }
        }
        Some(r) if r.version < meta.version => (Action::Upgrade, Some(r.version)),
        Some(r) => {
            if ctx.allow_downgrade {
                (Action::Upgrade, Some(r.version))
            } else {
                out.refusals.push(Refusal {
                    code: RefusalCode::NotNewer,
                    title_id: Some(title.to_string()),
                    message: format!(
                        "{title} v{} is older than the installed v{}",
                        meta.version, r.version
                    ),
                });
                (Action::Skip, Some(r.version))
            }
        }
    };

    if meta.meta_type != 0x80
        && !base_installed
        && !package
            .metas
            .iter()
            .any(|m| m.meta_type == 0x80 && id_value(&m.title_id) == base_id)
    {
        out.warnings.push(format!(
            "{title} ({kind}) is installed without its base game {base_id:016x}; it shows up only once the base is installed"
        ));
    }
    if let (Some(required), Some(have)) = (meta.required_system_version, ctx.firmware)
        && required > have
    {
        out.warnings.push(format!(
            "{title} needs firmware {} but the emuMMC has {}: it will not start until the firmware is updated",
            unpack_firmware(required),
            unpack_firmware(have)
        ));
    }

    let contents: Vec<PlannedContent> = meta
        .contents
        .iter()
        .filter(|c| !is_delta(c))
        .map(|c| PlannedContent {
            content_id: c.id.clone(),
            size: c.size,
            content_type: c.content_type,
            already_registered: registered.contains(c.id.as_str()),
        })
        .collect();
    let ticket = package
        .tickets
        .iter()
        .find(|t| t.rights_id.get(..16).is_some_and(|r| id_value(r) == id))
        .map(|t| t.rights_id.clone());
    // An archived title keeps its ticket on the console: installing it again writes over that slot.
    let ticket_slot_kept = hollow.is_some_and(|r| r.ticket.is_some());
    if action != Action::Skip && ticket.is_some() && !ticket_slot_kept {
        match free_slots {
            Some(0) => out.refusals.push(Refusal {
                code: RefusalCode::NoTicketSlot,
                title_id: Some(title.to_string()),
                message: "the ES ticket list is full".into(),
            }),
            Some(n) => *n -= 1,
            None => {}
        }
    }

    let storage = match ctx.target {
        Target::NandUser => "the USER partition",
        Target::SdCard => "the SD card (SD-seed encrypted)",
    };
    let mut steps = Vec::new();
    if action != Action::Skip {
        if restores_archived {
            steps.push(
                "bring the archived entry back: the console already lists it with its ticket, only the files are missing"
                    .into(),
            );
            if entry_storage.is_some_and(|s| s != target_storage) {
                steps.push(format!(
                    "the entry moves from the {} to the {}, where the files go",
                    if target_storage == "card" {
                        "console storage"
                    } else {
                        "memory card"
                    },
                    if target_storage == "card" {
                        "memory card"
                    } else {
                        "console storage"
                    }
                ));
            }
        }
        let new = contents.iter().filter(|c| !c.already_registered).count();
        steps.push(format!("copy {new} content file(s) to {storage}"));
        steps.push(match ctx.target {
            Target::NandUser => "write the content meta record to the content database".into(),
            Target::SdCard => {
                "write the content meta record to the SD card's content database".into()
            }
        });
        steps.push(match meta.meta_type {
            0x80 => "register the application in the ns records and index".into(),
            0x81 => {
                "set the update version in the ns record, version list and required versions".into()
            }
            _ => "append the add-on to the application's ns record".into(),
        });
        if ticket.is_some() {
            steps.push("append the ticket (and certificate) to ES".into());
        }
        if matches!(action, Action::Upgrade | Action::Reinstall) {
            steps.push("remove the replaced version's content that nothing else uses".into());
        }
    }
    out.titles.push(PlannedTitle {
        title_id: title.to_string(),
        version: meta.version,
        kind,
        action,
        contents,
        ticket_rights_id: ticket,
        replaces_version: replaces,
        restores_archived,
        entry_storage,
        steps,
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::nspfile::{ContentInfo, MetaInfo, PackageReport, TicketInfo};
    use crate::core::titles::{App, Record};

    fn content(id: &str, present: bool) -> ContentInfo {
        ContentInfo {
            id: id.into(),
            size: 1000,
            content_type: "Program",
            present,
        }
    }

    fn meta(title: &str, kind: u8, version: u32, related: Option<&str>, ids: &[&str]) -> MetaInfo {
        MetaInfo {
            meta_nca: format!("{title}.cnmt.nca"),
            title_id: title.into(),
            version,
            meta_type: kind,
            meta_type_name: crate::core::nspfile::meta_type_name(kind),
            attributes: 0,
            related_id: related.map(str::to_string),
            required_system_version: None,
            required_application_version: None,
            extended_header_len: 16,
            extended_data_size: None,
            delta_fragments_absent: 0,
            contents: ids.iter().map(|i| content(i, true)).collect(),
        }
    }

    fn ticket(title: &str, key_type: &str) -> TicketInfo {
        TicketInfo {
            name: format!("{title}.tik"),
            size_bytes: 704,
            signature_type: "rsa2048_sha256".into(),
            signature_type_raw: 0x10004,
            issuer: "Root-CA00000003-XS00000020".into(),
            key_type: key_type.into(),
            format_version: 2,
            license_type: 0,
            master_key_revision: 0,
            rights_id_generation: 4,
            properties: 0,
            ticket_id: "0".into(),
            device_id: "0".into(),
            rights_id: format!("{title}0000000000000004"),
            account_id: 0,
        }
    }

    fn package(metas: Vec<MetaInfo>, tickets: Vec<TicketInfo>) -> PackageReport {
        PackageReport {
            metas,
            tickets,
            ..PackageReport::default()
        }
    }

    fn empty_inventory() -> Inventory {
        Inventory::default()
    }

    fn ctx(inv: &Inventory) -> InstallContext<'_> {
        InstallContext {
            installed: inv,
            target: Target::NandUser,
            firmware: pack_firmware("23.5.0"),
            free_bytes: Some(1 << 40),
            free_ticket_slots: Some(100),
            reinstall: false,
            allow_downgrade: false,
            compressed_supported: false,
        }
    }

    fn installed(title: &str, kind: &'static str, version: u32, content: &str) -> Inventory {
        Inventory {
            apps: vec![App {
                application_id: "01005d100807a000".into(),
                registered_at: 0,
                listed_version: None,
                required_version: None,
                records: vec![Record {
                    title_id: title.into(),
                    version,
                    kind,
                    storage: "built-in user".into(),
                    in_content_db: Some(true),
                    contents: vec![crate::core::titles::ContentRef {
                        content_id: content.into(),
                        size: 1,
                        content_type: 1,
                    }],
                    ticket: None,
                }],
            }],
            ..Inventory::default()
        }
    }

    #[test]
    fn firmware_versions_pack_like_horizon() {
        assert_eq!(pack_firmware("23.5.0"), Some((23 << 26) | (5 << 20)));
        assert_eq!(unpack_firmware((23 << 26) | (5 << 20)), "23.5.0");
        assert_eq!(pack_firmware("garbage"), None);
        assert_eq!(pack_firmware("99.0.0"), None);
    }

    #[test]
    fn a_plain_application_with_a_common_ticket_is_installable() {
        let inv = empty_inventory();
        let p = package(
            vec![meta("01005d100807a000", 0x80, 0, None, &["aa", "bb"])],
            vec![ticket("01005d100807a000", "common")],
        );
        let plan = plan(&p, &ctx(&inv));
        assert!(plan.installable(), "{:?}", plan.refusals);
        assert_eq!(plan.titles[0].action, Action::Add);
        assert_eq!(plan.bytes_to_copy, 2000);
        assert_eq!(plan.tickets_to_add, 1);
        assert_eq!(
            plan.titles[0].ticket_rights_id.as_deref(),
            Some("01005d100807a0000000000000000004")
        );
    }

    #[test]
    fn personalized_tickets_and_unknown_formats_are_refused() {
        let inv = empty_inventory();
        let mut t = ticket("01005d100807a000", "personalized");
        let p = package(
            vec![meta("01005d100807a000", 0x80, 0, None, &["aa"])],
            vec![t.clone()],
        );
        let plan1 = plan(&p, &ctx(&inv));
        assert_eq!(plan1.refusals[0].code, RefusalCode::PersonalizedTicket);
        t.key_type = "common".into();
        t.signature_type_raw = 0x99;
        let p = package(
            vec![meta("01005d100807a000", 0x80, 0, None, &["aa"])],
            vec![t],
        );
        assert_eq!(
            plan(&p, &ctx(&inv)).refusals[0].code,
            RefusalCode::UnknownTicketFormat
        );
    }

    #[test]
    fn damaged_missing_ticketless_and_compressed_packages_are_refused() {
        let inv = empty_inventory();
        let mut p = package(
            vec![meta("01005d100807a000", 0x80, 0, None, &["aa"])],
            vec![],
        );
        p.problems
            .push("entry secure extends beyond the end of the file".into());
        p.compressed = true;
        p.nca_header_failures = Some(2);
        p.title_key_ncas = Some(1);
        p.metas[0].contents[0].present = false;
        let codes: Vec<RefusalCode> = plan(&p, &ctx(&inv))
            .refusals
            .iter()
            .map(|r| r.code)
            .collect();
        for expected in [
            RefusalCode::DamagedPackage,
            RefusalCode::CompressedUnsupported,
            RefusalCode::MissingKeys,
            RefusalCode::TicketlessEncrypted,
            RefusalCode::MissingContent,
        ] {
            assert!(
                codes.contains(&expected),
                "missing {expected:?} in {codes:?}"
            );
        }
        // Enabling compressed sources removes only that refusal.
        let mut c = ctx(&inv);
        c.compressed_supported = true;
        assert!(
            !plan(&p, &c)
                .refusals
                .iter()
                .any(|r| r.code == RefusalCode::CompressedUnsupported)
        );
    }

    #[test]
    fn system_titles_and_empty_packages_are_not_games() {
        let inv = empty_inventory();
        let p = package(
            vec![meta("0100000000000816", 0x03, 0, None, &["aa"])],
            vec![],
        );
        assert_eq!(plan(&p, &ctx(&inv)).refusals[0].code, RefusalCode::NotAGame);
        let p = package(vec![], vec![]);
        assert_eq!(plan(&p, &ctx(&inv)).refusals[0].code, RefusalCode::Empty);
    }

    #[test]
    fn installed_titles_are_skipped_upgraded_or_refused_by_version() {
        let inv = installed("01005d100807a800", "patch", 65536, "cc");
        // Same patch version: skipped quietly.
        let same = package(
            vec![meta(
                "01005d100807a800",
                0x81,
                65536,
                Some("01005d100807a000"),
                &["aa"],
            )],
            vec![],
        );
        let plan1 = plan(&same, &ctx(&inv));
        assert_eq!(plan1.titles[0].action, Action::Skip);
        assert!(plan1.refusals.is_empty());
        assert!(!plan1.installable());
        // Newer patch: an upgrade that replaces v65536.
        let newer = package(
            vec![meta(
                "01005d100807a800",
                0x81,
                131072,
                Some("01005d100807a000"),
                &["aa"],
            )],
            vec![],
        );
        let plan2 = plan(&newer, &ctx(&inv));
        assert_eq!(plan2.titles[0].action, Action::Upgrade);
        assert_eq!(plan2.titles[0].replaces_version, Some(65536));
        // Older patch: refused unless a downgrade is allowed.
        let older = package(
            vec![meta(
                "01005d100807a800",
                0x81,
                0,
                Some("01005d100807a000"),
                &["aa"],
            )],
            vec![],
        );
        assert_eq!(
            plan(&older, &ctx(&inv)).refusals[0].code,
            RefusalCode::NotNewer
        );
        let mut c = ctx(&inv);
        c.allow_downgrade = true;
        assert!(plan(&older, &c).refusals.is_empty());
        // The same application again is refused unless a reinstall is requested.
        let app = installed("01005d100807a000", "application", 0, "cc");
        let again = package(
            vec![meta("01005d100807a000", 0x80, 0, None, &["aa"])],
            vec![],
        );
        assert_eq!(
            plan(&again, &ctx(&app)).refusals[0].code,
            RefusalCode::AlreadyInstalled
        );
        let mut c = ctx(&app);
        c.reinstall = true;
        assert_eq!(plan(&again, &c).titles[0].action, Action::Reinstall);
    }

    #[test]
    fn an_archived_update_or_game_is_installed_again_as_a_fresh_add() {
        // The base is installed; the same update is only remembered (hollow): a package of it is an add.
        let mut inv = installed("01005d100807a000", "application", 0, "cc");
        inv.apps[0].records.push(Record {
            title_id: "01005d100807a800".into(),
            version: 65536,
            kind: "patch",
            storage: "sd card".into(),
            in_content_db: Some(false),
            contents: Vec::new(),
            ticket: None,
        });
        assert!(!inv.apps[0].is_archived());
        let same = package(
            vec![meta(
                "01005d100807a800",
                0x81,
                65536,
                Some("01005d100807a000"),
                &["aa"],
            )],
            vec![],
        );
        let plan1 = plan(&same, &ctx(&inv));
        assert_eq!(plan1.titles[0].action, Action::Add);
        assert!(
            plan1.refusals.is_empty() && plan1.warnings.is_empty(),
            "{:?}",
            plan1.warnings
        );
        // A fully archived game is installed again the same way.
        let mut gone = installed("01005d100807a000", "application", 0, "cc");
        gone.apps[0].records[0].contents.clear();
        gone.apps[0].records[0].in_content_db = Some(false);
        let again = package(
            vec![meta("01005d100807a000", 0x80, 0, None, &["aa"])],
            vec![],
        );
        assert_eq!(plan(&again, &ctx(&gone)).titles[0].action, Action::Add);
    }

    #[test]
    fn shared_content_is_not_copied_twice_and_space_and_slots_are_enforced() {
        let inv = installed("01005d100807a000", "application", 0, "aa");
        let p = package(
            vec![meta(
                "01005d100807b001",
                0x82,
                0,
                Some("01005d100807a000"),
                &["aa", "bb"],
            )],
            vec![ticket("01005d100807b001", "common")],
        );
        let plan1 = plan(&p, &ctx(&inv));
        assert_eq!(
            plan1.bytes_to_copy, 1000,
            "the shared content `aa` is already registered"
        );
        assert!(plan1.titles[0].contents[0].already_registered);
        let mut c = ctx(&inv);
        c.free_bytes = Some(10);
        assert_eq!(plan(&p, &c).refusals[0].code, RefusalCode::NoSpace);
        let mut c = ctx(&inv);
        c.free_ticket_slots = Some(0);
        assert_eq!(plan(&p, &c).refusals[0].code, RefusalCode::NoTicketSlot);
        // An unknown free-space figure is a warning, not a refusal.
        let mut c = ctx(&inv);
        c.free_bytes = None;
        let unknown = plan(&p, &c);
        assert!(unknown.refusals.is_empty());
        assert!(unknown.warnings.iter().any(|w| w.contains("free space")));
    }

    #[test]
    fn absent_delta_fragments_are_ignored_but_other_missing_content_is_refused() {
        let inv = empty_inventory();
        let mut m = meta(
            "01005d100807a800",
            0x81,
            65536,
            Some("01005d100807a000"),
            &["aa"],
        );
        m.contents.push(ContentInfo {
            id: "dd".into(),
            size: 5000,
            content_type: "DeltaFragment",
            present: false,
        });
        let p = package(vec![m.clone()], vec![]);
        let result = plan(&p, &ctx(&inv));
        assert!(result.refusals.is_empty(), "{:?}", result.refusals);
        assert_eq!(
            result.titles[0].contents.len(),
            1,
            "the fragment is not registered"
        );
        assert_eq!(result.bytes_to_copy, 1000);
        m.contents[0].present = false;
        let p = package(vec![m], vec![]);
        assert_eq!(
            plan(&p, &ctx(&inv)).refusals[0].code,
            RefusalCode::MissingContent
        );
    }

    #[test]
    fn firmware_and_base_game_gaps_are_warnings() {
        let inv = empty_inventory();
        let mut m = meta(
            "01005d100807a800",
            0x81,
            65536,
            Some("01005d100807a000"),
            &["aa"],
        );
        m.required_system_version = pack_firmware("99.0.0").or(Some(63 << 26));
        let p = package(vec![m], vec![]);
        let plan = plan(&p, &ctx(&inv));
        assert!(plan.refusals.is_empty());
        assert_eq!(plan.warnings.len(), 2);
        assert!(
            plan.warnings
                .iter()
                .any(|w| w.contains("without its base game"))
        );
        assert!(plan.warnings.iter().any(|w| w.contains("needs firmware")));
    }

    #[test]
    fn reinstalling_an_installed_update_or_extra_content_replaces_it_instead_of_skipping_it() {
        // An update installed earlier (for example by a homebrew installer whose database entry lacks
        // the extended data) can be repaired by installing the same version again.
        let inv = installed("01005d100807a800", "patch", 65536, "cc");
        let same = package(
            vec![meta(
                "01005d100807a800",
                0x81,
                65536,
                Some("01005d100807a000"),
                &["aa"],
            )],
            vec![],
        );
        assert_eq!(plan(&same, &ctx(&inv)).titles[0].action, Action::Skip);
        let mut c = ctx(&inv);
        c.reinstall = true;
        let repaired = plan(&same, &c);
        assert_eq!(repaired.titles[0].action, Action::Reinstall);
        assert_eq!(repaired.titles[0].replaces_version, Some(65536));
        assert!(repaired.installable(), "{:?}", repaired.refusals);
        let dlc_inv = installed("01005d100807b001", "add-on", 0, "dd");
        let dlc = package(
            vec![meta(
                "01005d100807b001",
                0x82,
                0,
                Some("01005d100807a000"),
                &["ee"],
            )],
            vec![],
        );
        let mut c = ctx(&dlc_inv);
        c.reinstall = true;
        assert_eq!(plan(&dlc, &c).titles[0].action, Action::Reinstall);
    }

    /// The inventory of the owner's card in miniature: the base game runs from the console storage, its
    /// update is only remembered (hollow) on the memory card, with the ticket kept.
    fn base_with_archived_update_on_the_card() -> Inventory {
        let mut inv = installed("01005d100807a000", "application", 0, "cc");
        inv.apps[0].records.push(Record {
            title_id: "01005d100807a800".into(),
            version: 65536,
            kind: "patch",
            storage: "sd card".into(),
            in_content_db: Some(false),
            contents: Vec::new(),
            ticket: Some(crate::core::titles::Ticket {
                slot: 9,
                rights_id: "01005d100807a800000000000000000e".into(),
                key_type: "common",
                master_key_revision: 14,
                issuer: "Root-CA00000003-XS00000020".into(),
                signature_type: 0x10004,
            }),
        });
        inv
    }

    fn the_update_package() -> PackageReport {
        package(
            vec![meta(
                "01005d100807a800",
                0x81,
                65536,
                Some("01005d100807a000"),
                &["aa", "bb"],
            )],
            vec![ticket("01005d100807a800", "common")],
        )
    }

    #[test]
    fn an_archived_update_is_planned_as_a_restore_on_either_storage_and_says_where_its_entry_is() {
        let inv = base_with_archived_update_on_the_card();
        let p = the_update_package();
        // Written to the memory card, where the console keeps the entry: nothing moves.
        let mut on_card = ctx(&inv);
        on_card.target = Target::SdCard;
        let plan1 = plan(&p, &on_card);
        let title = &plan1.titles[0];
        assert_eq!(title.action, Action::Add);
        assert!(title.restores_archived);
        assert_eq!(title.entry_storage, Some("card"));
        assert_eq!(title.replaces_version, None);
        assert!(plan1.installable(), "{:?}", plan1.refusals);
        assert_eq!(plan1.bytes_to_copy, 2000);
        assert!(title.steps[0].contains("archived entry"));
        assert!(!title.steps.iter().any(|s| s.contains("moves from")));
        // Written to the console storage: the entry follows the files, and the plan says so.
        let plan2 = plan(&p, &ctx(&inv));
        assert!(plan2.titles[0].restores_archived && plan2.installable());
        assert!(
            plan2.titles[0]
                .steps
                .iter()
                .any(|s| s.contains("moves from the memory card to the console storage")),
            "{:?}",
            plan2.titles[0].steps
        );
        // A title the console does not list is a plain add.
        let fresh = plan(
            &p,
            &ctx(&installed("01005d100807a000", "application", 0, "cc")),
        );
        assert!(!fresh.titles[0].restores_archived);
        assert_eq!(fresh.titles[0].entry_storage, None);
    }

    #[test]
    fn an_archived_title_keeps_its_ticket_slot_so_a_full_ticket_list_does_not_refuse_it() {
        let inv = base_with_archived_update_on_the_card();
        let p = the_update_package();
        let mut c = ctx(&inv);
        c.free_ticket_slots = Some(0);
        assert!(
            plan(&p, &c).installable(),
            "the ticket of the archived entry is written over its own slot"
        );
        // A title with no entry at all still needs a free slot.
        let fresh = installed("01005d100807a000", "application", 0, "cc");
        let mut c = ctx(&fresh);
        c.free_ticket_slots = Some(0);
        assert_eq!(plan(&p, &c).refusals[0].code, RefusalCode::NoTicketSlot);
    }

    #[test]
    fn content_kept_on_the_other_storage_is_not_counted_as_already_there() {
        // The same content id is registered by a title on the memory card; installing to the console storage
        // must copy it, installing to the memory card may reuse it.
        let mut inv = installed("01005d100807a000", "application", 0, "aa");
        inv.apps[0].records[0].storage = "sd card".into();
        let p = package(
            vec![meta(
                "01005d100807b001",
                0x82,
                0,
                Some("01005d100807a000"),
                &["aa", "bb"],
            )],
            vec![],
        );
        let nand = plan(&p, &ctx(&inv));
        assert_eq!(nand.bytes_to_copy, 2000);
        assert!(
            nand.titles[0]
                .contents
                .iter()
                .all(|c| !c.already_registered)
        );
        let mut sd = ctx(&inv);
        sd.target = Target::SdCard;
        let sd = plan(&p, &sd);
        assert_eq!(sd.bytes_to_copy, 1000);
        assert!(sd.titles[0].contents[0].already_registered);
    }

    #[test]
    fn a_record_whose_content_list_could_not_be_read_is_skipped_with_a_warning_not_in_silence() {
        let mut inv = installed("01005d100807a800", "patch", 65536, "cc");
        inv.apps[0].records[0].storage = "sd card".into();
        inv.apps[0].records[0].in_content_db = None;
        let p = the_update_package();
        let plan1 = plan(&p, &ctx(&inv));
        assert_eq!(plan1.titles[0].action, Action::Skip);
        assert!(!plan1.titles[0].restores_archived);
        assert!(
            plan1
                .warnings
                .iter()
                .any(|w| w.contains("could not be read")),
            "{:?}",
            plan1.warnings
        );
    }
}
