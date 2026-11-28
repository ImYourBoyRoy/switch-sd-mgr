// ./src-tauri/src/core/fwverdict.rs
//! The system software version type and the plain verdict about it for one card (design 4.2, 8.4 and 9.4 of docs/DESIGN_SD_CARE.md).
//! Operational Notes: a pure function over facts, with no network, no file and no version list of its own. The facts come
//! from the card (the version Atmosphere's `package3` says it supports, the installed system software when the
//! emuMMC could be read, the firmware folder), from the latest official version (the NinUpdates feed), from what the
//! latest Atmosphere and Hekate releases support (their own source and release notes) and from the firmware source's
//! catalogue. `supported_max` is the lower of what the latest Atmosphere and the latest Hekate support (what is safe once the
//! card's start-up files are current); `supported_now` is the lower of what the ones ON the card support. The verdict
//! never says "stay on" unless a newer official version exists and is not supported, and it never names a version
//! it was not given.
use serde::{Serialize, Serializer};
use std::fmt;

/// A system software (or Atmosphere, or Hekate) version: major, minor, micro.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Hos(pub u32, pub u32, pub u32);

impl Hos {
    /// Strictly `x.y.z` (a leading `v` is allowed); anything else is not a version.
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.trim().trim_start_matches(['v', 'V']).split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next()?.parse().ok()?;
        let micro = parts.next()?.parse().ok()?;
        if parts.next().is_some() {
            return None;
        }
        Some(Self(major, minor, micro))
    }
}

impl fmt::Display for Hos {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

impl Serialize for Hos {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

/// What the firmware source's catalogue offers for one version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogEntry {
    pub version: Hos,
    /// The host published a SHA-256 for the archive (a version without one is not "verified").
    pub has_digest: bool,
}

/// The firmware folder of the card, as far as it could be read without keys.
#[derive(Debug, Clone, Default)]
pub struct FolderFacts {
    pub present: bool,
    pub files: usize,
    /// The version read from the folder's own system update (needs the console keys), when it was read.
    pub version: Option<Hos>,
}

/// Everything the verdict is computed from. `None` means "could not be found out", never "zero".
#[derive(Debug, Clone, Default)]
pub struct VerdictInput {
    /// The system software of the card's emuMMC, when it could be read.
    pub installed: Option<Hos>,
    pub folder: FolderFacts,
    /// The newest official system software (NinUpdates).
    pub official_latest: Option<Hos>,
    /// Whether the card has Atmosphere, and the newest system software its `package3` says it supports.
    pub atmosphere_on_card: bool,
    pub atmosphere_card_supports: Option<Hos>,
    /// The newest system software the latest Atmosphere release supports.
    pub atmosphere_latest_supports: Option<Hos>,
    /// What the Hekate release matching the card's Hekate supports (None: unknown).
    pub hekate_card_supports: Option<Hos>,
    /// The newest system software the latest Hekate release supports.
    pub hekate_latest_supports: Option<Hos>,
    /// The firmware source's catalogue (None: not known, for example offline with nothing cached).
    pub catalog: Option<Vec<CatalogEntry>>,
}

/// Who limits the system software a card can use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Limit {
    Atmosphere,
    Hekate,
}

/// The plain verdict.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Verdict {
    /// `unknown_latest`, `unknown_support`, `up_to_date`, `update_ready`, `stay_on`, `ahead_of_support`, `no_installed_version`.
    pub code: &'static str,
    /// The sentence to show, in the engine's plain voice.
    pub message: String,
    /// The version to stay on (or use at most) when a newer official one is not supported yet.
    pub stay_on: Option<Hos>,
    /// The newest official system software.
    pub official_latest: Option<Hos>,
    /// The version the card has (the emuMMC's, else the firmware folder's).
    pub have: Option<Hos>,
    pub have_from: Option<&'static str>,
    /// min(official latest, what the latest Atmosphere and Hekate support): the most a current card can use.
    pub wanted: Option<Hos>,
    /// The lower of what the latest Atmosphere and the latest Hekate support.
    pub supported_max: Option<Hos>,
    /// The lower of what the Atmosphere and Hekate ON the card support (None when either is unknown).
    pub supported_now: Option<Hos>,
    /// Who holds `supported_max` below the official latest (None when nothing does).
    pub limited_by: Option<Limit>,
    /// The newest version the firmware source offers that is `<= wanted` and has a published digest.
    pub recommended: Option<Hos>,
    /// `recommended` is lower than `wanted`: the source is behind the official release.
    pub source_behind: bool,
    /// The card's Atmosphere (or Hekate) must be updated before this system software is used.
    pub start_up_update_first: bool,
    pub folder_missing: bool,
    /// Set when the version the card has is newer than what its own Atmosphere supports: CFW may not start.
    pub atmosphere_too_old_for_have: bool,
}

fn min_known(a: Option<Hos>, b: Option<Hos>) -> Option<Hos> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.min(y)),
        _ => None,
    }
}

/// Computes the verdict. See the module text for the rules.
pub fn verdict(input: &VerdictInput) -> Verdict {
    let (have, have_from) = match (input.installed, input.folder.version) {
        (Some(v), _) => (Some(v), Some("emummc")),
        (None, Some(v)) => (Some(v), Some("firmware_folder")),
        (None, None) => (None, None),
    };
    let supported_max = min_known(
        input.atmosphere_latest_supports,
        input.hekate_latest_supports,
    );
    let supported_now = min_known(input.atmosphere_card_supports, input.hekate_card_supports);
    let limited_by = match (
        input.atmosphere_latest_supports,
        input.hekate_latest_supports,
    ) {
        (Some(a), Some(h)) if h < a => Some(Limit::Hekate),
        (Some(_), Some(_)) => Some(Limit::Atmosphere),
        _ => None,
    };
    let folder_missing = !input.folder.present;
    let atmosphere_too_old_for_have = match (input.installed, input.atmosphere_card_supports) {
        (Some(installed), Some(supports)) if input.atmosphere_on_card => installed > supports,
        _ => false,
    };
    let base = Verdict {
        code: "unknown_latest",
        message: String::new(),
        stay_on: None,
        official_latest: input.official_latest,
        have,
        have_from,
        wanted: None,
        supported_max,
        supported_now,
        limited_by: None,
        recommended: None,
        source_behind: false,
        start_up_update_first: false,
        folder_missing,
        atmosphere_too_old_for_have,
    };
    let Some(official) = input.official_latest else {
        return Verdict {
            message: "The newest official system software is not known yet: it has not been checked online, or the check could not finish. What this card has is shown as it is.".to_string(),
            ..base
        };
    };
    let Some(supported) = supported_max else {
        return Verdict {
            code: "unknown_support",
            message: format!(
                "The newest official system software is {official}, but what the latest Atmosphere and Hekate support could not be read, so nothing is recommended yet."
            ),
            ..base
        };
    };
    let wanted = official.min(supported);
    let newer_not_supported = official > supported;
    let limit = newer_not_supported.then_some(limited_by).flatten();
    let recommended = input.catalog.as_ref().and_then(|catalog| {
        catalog
            .iter()
            .filter(|entry| entry.has_digest && entry.version <= wanted)
            .map(|entry| entry.version)
            .max()
    });
    let source_behind = input.catalog.is_some() && recommended.is_some_and(|r| r < wanted);
    let start_up_update_first = input.atmosphere_on_card
        && (input
            .atmosphere_card_supports
            .is_some_and(|supports| supports < wanted)
            || input.hekate_card_supports.is_some_and(|s| s < wanted));
    let who = match limit {
        Some(Limit::Hekate) => "Hekate",
        _ => "Atmosphere",
    };
    let stay_note = |stay: Hos| {
        format!(
            " A newer system software ({official}) is out, but {who} does not support it yet. Stay on {stay} for now."
        )
    };
    let finish = |code: &'static str, message: String, stay_on: Option<Hos>| Verdict {
        code,
        message,
        stay_on,
        wanted: Some(wanted),
        limited_by: limit,
        recommended,
        source_behind,
        start_up_update_first,
        ..base.clone()
    };
    match have {
        Some(have) if have > wanted => finish(
            "ahead_of_support",
            format!(
                "The system software on this card ({have}) is newer than the newest one Atmosphere and Hekate support ({wanted}). Do not start Atmosphere from this card until they support it; the console's own software is fine."
            ),
            Some(wanted),
        ),
        Some(have) if have == wanted => {
            let mut message = format!("System software {have} is up to date.");
            if newer_not_supported {
                message.push_str(&stay_note(have));
            }
            finish("up_to_date", message, newer_not_supported.then_some(have))
        }
        Some(have) => {
            let mut message = format!("Update ready: {have} to {wanted}.");
            if start_up_update_first {
                message.push_str(
                    " Update Atmosphere and Hekate first: the ones on this card do not support it yet.",
                );
            }
            if newer_not_supported {
                message.push_str(&stay_note(wanted));
            }
            if folder_missing {
                message.push_str(
                    " This card has no firmware folder yet, which Daybreak installs from.",
                );
            }
            finish(
                "update_ready",
                message,
                newer_not_supported.then_some(wanted),
            )
        }
        None => {
            let mut message = if newer_not_supported {
                format!("Use system software {wanted} at most.{}", stay_note(wanted))
            } else {
                format!("The newest system software Atmosphere and Hekate support is {wanted}.")
            };
            if folder_missing {
                message.push_str(
                    " This card has no firmware folder, which you only need to update the console's system software with Daybreak.",
                );
            }
            message.push_str(
                " The version the console runs is not visible from this card (it has no readable emuMMC here).",
            );
            finish(
                "no_installed_version",
                message,
                newer_not_supported.then_some(wanted),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(text: &str) -> Hos {
        Hos::parse(text).unwrap()
    }

    fn catalog(list: &[(&str, bool)]) -> Option<Vec<CatalogEntry>> {
        Some(
            list.iter()
                .map(|(version, has_digest)| CatalogEntry {
                    version: v(version),
                    has_digest: *has_digest,
                })
                .collect(),
        )
    }

    fn input() -> VerdictInput {
        VerdictInput {
            installed: Some(v("23.5.0")),
            folder: FolderFacts {
                present: true,
                files: 238,
                version: None,
            },
            official_latest: Some(v("23.5.0")),
            atmosphere_on_card: true,
            atmosphere_card_supports: Some(v("23.5.0")),
            atmosphere_latest_supports: Some(v("23.5.0")),
            hekate_card_supports: Some(v("23.5.0")),
            hekate_latest_supports: Some(v("23.5.0")),
            catalog: catalog(&[("23.5.0", true), ("23.0.1", true), ("22.5.0", true)]),
        }
    }

    #[test]
    fn versions_parse_strictly_and_order_numerically() {
        assert_eq!(Hos::parse("v23.5.0"), Some(Hos(23, 5, 0)));
        assert_eq!(Hos::parse(" 9.0.0 "), Some(Hos(9, 0, 0)));
        assert_eq!(Hos::parse("23.5"), None);
        assert_eq!(Hos::parse("23.5.0.1"), None);
        assert_eq!(Hos::parse("Switch 2 23.5.0"), None);
        assert!(v("9.0.0") < v("21.0.0"), "numeric, not text");
        assert_eq!(v("23.0.1").to_string(), "23.0.1");
        assert_eq!(serde_json::to_value(v("1.12.2")).unwrap(), "1.12.2");
    }

    #[test]
    fn an_up_to_date_card_says_so_and_nothing_else() {
        let verdict = verdict(&input());
        assert_eq!(verdict.code, "up_to_date");
        assert_eq!(verdict.stay_on, None);
        assert_eq!(verdict.recommended, Some(v("23.5.0")));
        assert!(!verdict.source_behind && !verdict.start_up_update_first);
        assert!(verdict.message.contains("23.5.0 is up to date"));
        assert!(!verdict.message.contains("Stay on"));
    }

    #[test]
    fn a_newer_official_version_that_is_not_supported_says_stay_on() {
        let mut i = input();
        i.official_latest = Some(v("24.0.0"));
        let verdict = verdict(&i);
        assert_eq!(verdict.code, "up_to_date");
        assert_eq!(verdict.stay_on, Some(v("23.5.0")));
        assert_eq!(verdict.limited_by, Some(Limit::Atmosphere));
        assert!(
            verdict.message.contains("A newer system software (24.0.0) is out, but Atmosphere does not support it yet. Stay on 23.5.0"),
            "{}",
            verdict.message
        );
        // Hekate is the one behind.
        i.hekate_latest_supports = Some(v("23.0.1"));
        let h = super::verdict(&i);
        assert_eq!(h.limited_by, Some(Limit::Hekate));
        assert_eq!(h.wanted, Some(v("23.0.1")));
        assert_eq!(h.code, "ahead_of_support");
    }

    #[test]
    fn update_ready_names_both_versions_and_whether_the_start_up_files_come_first() {
        let mut i = input();
        i.installed = Some(v("23.0.1"));
        i.atmosphere_card_supports = Some(v("23.0.1"));
        let verdict = verdict(&i);
        assert_eq!(verdict.code, "update_ready");
        assert!(
            verdict
                .message
                .starts_with("Update ready: 23.0.1 to 23.5.0.")
        );
        assert!(verdict.start_up_update_first);
        assert!(
            verdict
                .message
                .contains("Update Atmosphere and Hekate first")
        );
        // With current start-up files that sentence is not there.
        i.atmosphere_card_supports = Some(v("23.5.0"));
        let verdict = super::verdict(&i);
        assert!(!verdict.start_up_update_first);
        assert!(!verdict.message.contains("first"));
    }

    #[test]
    fn a_missing_firmware_folder_is_said_plainly_and_a_blind_card_has_no_installed_version() {
        let mut i = input();
        i.installed = None;
        i.folder = FolderFacts::default();
        let verdict = verdict(&i);
        assert_eq!(verdict.code, "no_installed_version");
        assert!(verdict.folder_missing);
        assert!(verdict.message.contains("no firmware folder"));
        assert!(verdict.message.contains("23.5.0"));
        // The folder's own version counts as what the card has.
        i.folder = FolderFacts {
            present: true,
            files: 3,
            version: Some(v("23.0.1")),
        };
        let verdict = super::verdict(&i);
        assert_eq!(verdict.code, "update_ready");
        assert_eq!(verdict.have_from, Some("firmware_folder"));
    }

    #[test]
    fn nothing_is_claimed_without_the_online_facts() {
        let mut i = input();
        i.official_latest = None;
        let verdict = verdict(&i);
        assert_eq!(verdict.code, "unknown_latest");
        assert_eq!(verdict.wanted, None);
        assert_eq!(verdict.recommended, None);
        assert_eq!(verdict.have, Some(v("23.5.0")));

        let mut i = input();
        i.atmosphere_latest_supports = None;
        let verdict = super::verdict(&i);
        assert_eq!(verdict.code, "unknown_support");
        assert_eq!(verdict.stay_on, None);
        assert!(verdict.message.contains("23.5.0"));
    }

    #[test]
    fn the_recommended_version_needs_a_published_digest_and_is_never_above_wanted() {
        let mut i = input();
        i.catalog = catalog(&[("23.5.0", false), ("23.0.1", true), ("24.0.0", true)]);
        let verdict = verdict(&i);
        assert_eq!(verdict.recommended, Some(v("23.0.1")));
        assert!(
            verdict.source_behind,
            "the source has no verified 23.5.0 yet"
        );
        // No catalogue known (offline, nothing cached): no recommendation, and "behind" is not claimed.
        i.catalog = None;
        let verdict = super::verdict(&i);
        assert_eq!(verdict.recommended, None);
        assert!(!verdict.source_behind);
    }

    #[test]
    fn a_card_whose_system_software_is_above_its_atmosphere_is_flagged() {
        let mut i = input();
        i.installed = Some(v("23.5.0"));
        i.atmosphere_card_supports = Some(v("23.0.1"));
        let verdict = verdict(&i);
        assert!(verdict.atmosphere_too_old_for_have);
        // No Atmosphere on the card: nothing to be too old.
        i.atmosphere_on_card = false;
        i.atmosphere_card_supports = None;
        assert!(!super::verdict(&i).atmosphere_too_old_for_have);
    }

    #[test]
    fn the_verdict_serialises_versions_as_text() {
        let json = serde_json::to_value(verdict(&input())).unwrap();
        assert_eq!(json["wanted"], "23.5.0");
        assert_eq!(json["code"], "up_to_date");
        assert!(json["stay_on"].is_null());
    }
}
