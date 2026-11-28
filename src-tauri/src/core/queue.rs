// ./src-tauri/src/core/queue.rs
//! A persistent, resumable work queue for installing, updating and removing games.
//! Operational Notes: the queue is a JSON file (atomic writes, owner-only) of operations with a
//! per-item state a person can read ("waiting", "preparing", "ready to apply", "done", "needs
//! attention"). It never touches a card by itself: running it PREPARES each batch through the
//! plan / build pipeline (a delta file for a card, a direct write for an image file), then stops at
//! "ready to apply" unless the caller supplies the apply step (the API layer's guarded helper). Every
//! step is idempotent, so a crash, a cancel or a power cut resumes where it stopped:
//!   * building a batch never writes a card (it writes a delta file; SD content files are written
//!     with skip-if-identical, so a rerun reuses them),
//!   * a state is saved before and after every step, so the file always says what is certain,
//!   * a delta already applied to the card is noticed by its bytes (`delta_state`), not by trust.
//!
//! Ordering rules: per application, a base game is installed before its update before its extra
//! content, and extra content is removed before the update before the base. Batches of installs for
//! one card are built in ONE pass (so later titles see the earlier ones); a removal is its own batch
//! (each is planned against the card as it is after the previous one was applied).
use super::api::{ApiError, ApiResult, ErrorCode, Progress, TargetSpec};
use super::nand::Keys;
use super::nspfile;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};

pub const QUEUE_VERSION: u32 = 1;

// ---------------------------------------------------------------------------------------------
// Data model

/// What a queue entry does.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Operation {
    /// Add a game, update or extra content from a package file.
    Install {
        package: String,
        #[serde(default)]
        to_sd: bool,
        #[serde(default)]
        reinstall: bool,
        #[serde(default)]
        allow_downgrade: bool,
    },
    /// Remove a game, update or extra content from the card.
    Uninstall {
        title_id: String,
        #[serde(default = "yes")]
        keep_tickets: bool,
        #[serde(default = "yes")]
        cascade: bool,
        #[serde(default)]
        unverified_ok: bool,
    },
    /// Move a game between console storage and the memory card (`to` is `nand` or `sd`). Build and
    /// apply work like any other item; once the delta is on the card the old storage is tidied up
    /// (`move_finish`) before the item counts as done.
    Move { title_id: String, to: String },
}

fn yes() -> bool {
    true
}

/// A title inside a package, read from the package's own content meta (never from its file name).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PackageTitle {
    pub title_id: String,
    pub version: u32,
    /// 0x80 base game, 0x81 update, 0x82 extra content.
    pub meta_type: u8,
    pub application_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ItemState {
    /// Waiting its turn.
    Pending,
    /// A step is in progress (or was when the program stopped).
    Running {
        step: String,
    },
    /// Prepared: apply the delta to the card to finish.
    ReadyToApply {
        delta: String,
        delta_id: String,
    },
    /// A move or removal whose delta is on the card: only the card-side half (tidying up the old
    /// storage, deleting the removed game's files from the card) is left. It is retried on every run
    /// until it succeeds (the step can safely be repeated).
    Finishing {
        delta: String,
        delta_id: String,
    },
    Done,
    /// Needs attention: what happened in plain words, and the technical text for the log.
    Failed {
        message: String,
        details: String,
    },
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueueItem {
    pub id: u64,
    pub operation: Operation,
    pub target: TargetSpec,
    /// Titles inside an install package (empty when unknown or for removals).
    #[serde(default)]
    pub titles: Vec<PackageTitle>,
    pub state: ItemState,
    #[serde(default)]
    pub attempts: u32,
    #[serde(default)]
    pub note: Option<String>,
    pub added: u64,
    pub updated: u64,
}

impl QueueItem {
    /// A short name a person recognises: the package file name or the title id.
    pub fn label(&self) -> String {
        match &self.operation {
            Operation::Install { package, .. } => Path::new(package)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| package.clone()),
            Operation::Uninstall { title_id, .. } => format!("remove {title_id}"),
            Operation::Move { title_id, to } => format!("move {title_id} to {to}"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Queue {
    pub version: u32,
    pub next_id: u64,
    pub items: Vec<QueueItem>,
}

impl Default for Queue {
    fn default() -> Self {
        Self {
            version: QUEUE_VERSION,
            next_id: 1,
            items: Vec::new(),
        }
    }
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Default queue file: `$SWITCH_SD_MGR_QUEUE`, else `<home>/.switch-sd-mgr/queue.json`.
pub fn default_path() -> PathBuf {
    if let Some(path) = std::env::var_os("SWITCH_SD_MGR_QUEUE") {
        return PathBuf::from(path);
    }
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(|h| PathBuf::from(h).join(".switch-sd-mgr").join("queue.json"))
        .unwrap_or_else(|| PathBuf::from("queue.json"))
}

impl Queue {
    /// Loads the queue; a missing file is an empty queue. A file from a newer version is refused.
    pub fn load(path: &Path) -> ApiResult<Self> {
        match std::fs::read(path) {
            Ok(bytes) => {
                let queue: Queue = serde_json::from_slice(&bytes).map_err(|e| {
                    ApiError::new(
                        ErrorCode::InvalidArgument,
                        format!("the queue file {} is damaged: {e}", path.display()),
                    )
                    .hint(
                        "Move it aside to start a fresh queue; nothing on your card depends on it.",
                    )
                })?;
                if queue.version > QUEUE_VERSION {
                    return Err(ApiError::new(
                        ErrorCode::Unsupported,
                        "this queue was made by a newer version of the app",
                    ));
                }
                Ok(queue)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }

    /// Writes the queue atomically (a temporary file in the same folder, then a rename), owner-only.
    pub fn save(&self, path: &Path) -> ApiResult<()> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        let temp = path.with_extension("json.tmp");
        {
            let mut options = OpenOptions::new();
            options.write(true).create(true).truncate(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            let mut file = options.open(&temp)?;
            file.write_all(&serde_json::to_vec_pretty(self).map_err(|e| {
                ApiError::new(ErrorCode::Internal, format!("cannot write the queue: {e}"))
            })?)?;
            file.sync_all()?;
        }
        std::fs::rename(&temp, path)?;
        Ok(())
    }

    fn add(&mut self, operation: Operation, target: TargetSpec, titles: Vec<PackageTitle>) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let at = now();
        self.items.push(QueueItem {
            id,
            operation,
            target,
            titles,
            state: ItemState::Pending,
            attempts: 0,
            note: None,
            added: at,
            updated: at,
        });
        id
    }

    /// Adds an install of a package. The package's own content meta is read now (when keys are
    /// given) so ordering never depends on its file name.
    pub fn add_install(
        &mut self,
        package: &Path,
        target: TargetSpec,
        keys: Option<&Keys>,
        to_sd: bool,
        reinstall: bool,
        allow_downgrade: bool,
    ) -> ApiResult<u64> {
        if !package.is_file() {
            return Err(ApiError::new(
                ErrorCode::NotFound,
                format!("{} is not a file", package.display()),
            ));
        }
        let titles = match keys {
            Some(keys) => describe_package(package, keys)?,
            None => Vec::new(),
        };
        Ok(self.add(
            Operation::Install {
                package: package.display().to_string(),
                to_sd,
                reinstall,
                allow_downgrade,
            },
            target,
            titles,
        ))
    }

    pub fn add_uninstall(
        &mut self,
        title_id: &str,
        target: TargetSpec,
        keep_tickets: bool,
        cascade: bool,
        unverified_ok: bool,
    ) -> ApiResult<u64> {
        let id = super::api::parse_title_id(title_id)?;
        Ok(self.add(
            Operation::Uninstall {
                title_id: format!("{id:016x}"),
                keep_tickets,
                cascade,
                unverified_ok,
            },
            target,
            Vec::new(),
        ))
    }

    pub fn add_move(&mut self, title_id: &str, to: &str, target: TargetSpec) -> ApiResult<u64> {
        let id = super::api::parse_title_id(title_id)?;
        if !matches!(to, "nand" | "sd") {
            return Err(ApiError::invalid("move to `nand` or `sd`"));
        }
        Ok(self.add(
            Operation::Move {
                title_id: format!("{id:016x}"),
                to: to.to_string(),
            },
            target,
            Vec::new(),
        ))
    }

    /// Removes finished entries (or everything with `all`).
    pub fn clear(&mut self, all: bool) -> usize {
        let before = self.items.len();
        self.items
            .retain(|i| !all && !matches!(i.state, ItemState::Done | ItemState::Cancelled));
        before - self.items.len()
    }

    fn set_state(&mut self, ids: &[u64], state: ItemState) {
        let at = now();
        for item in self.items.iter_mut().filter(|i| ids.contains(&i.id)) {
            item.state = state.clone();
            item.updated = at;
        }
    }
}

/// Reads the titles of a package from its content meta.
pub fn describe_package(package: &Path, keys: &Keys) -> ApiResult<Vec<PackageTitle>> {
    let report = nspfile::inspect(package, Some(keys), false).map_err(|e| {
        ApiError::new(
            ErrorCode::InvalidArgument,
            format!("{} could not be read: {e}", package.display()),
        )
    })?;
    Ok(report
        .metas
        .iter()
        .map(|m| {
            let application = if m.meta_type == 0x80 {
                m.title_id.clone()
            } else {
                m.related_id.clone().unwrap_or_else(|| m.title_id.clone())
            };
            PackageTitle {
                title_id: m.title_id.clone(),
                version: m.version,
                meta_type: m.meta_type,
                application_id: application,
            }
        })
        .collect())
}

// ---------------------------------------------------------------------------------------------
// Ordering and batching

/// The card a queue entry works on, as one comparable key.
pub fn target_key(spec: &TargetSpec) -> String {
    format!(
        "{}|{}|{}",
        spec.image,
        spec.base_offset.map(|b| b.to_string()).unwrap_or_default(),
        spec.sd_root.clone().unwrap_or_default()
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchKind {
    Install {
        to_sd: bool,
        reinstall: bool,
        allow_downgrade: bool,
    },
    Uninstall,
    Move,
}

/// Items that can be prepared in one go.
#[derive(Debug, Clone)]
pub struct Batch {
    pub target: TargetSpec,
    pub kind: BatchKind,
    pub items: Vec<u64>,
}

fn id_value(id: &str) -> u64 {
    u64::from_str_radix(id, 16).unwrap_or(0)
}

/// Sort key of an install: application, then base (0) < update (1) < extra content (2), then version.
fn install_rank(item: &QueueItem) -> (u64, u8, u32) {
    let first = item.titles.iter().min_by_key(|t| match t.meta_type {
        0x80 => 0,
        0x81 => 1,
        _ => 2,
    });
    match first {
        Some(t) => (
            id_value(&t.application_id),
            match t.meta_type {
                0x80 => 0,
                0x81 => 1,
                _ => 2,
            },
            t.version,
        ),
        None => (u64::MAX, 0, 0),
    }
}

/// What the card says an installed title is: (application id, removal rank) where extra content
/// goes first, then the update, then the base.
pub type KindMap = BTreeMap<u64, (u64, u8)>;

/// Fallback when the card does not know the title: a base game's id ends in 000, an update's in
/// 800 and extra content has other bits set (this is the id layout Horizon uses, not a file name).
fn guess_kind(title: u64) -> (u64, u8) {
    match title & 0xfff {
        0x000 => (title, 2),
        0x800 => (title & !0xfff, 1),
        // Extra content: base id + 0x1000 + an index.
        _ => ((title & !0xfff).wrapping_sub(0x1000), 0),
    }
}

fn removal_rank(item: &QueueItem, kinds: &KindMap) -> (u64, u8) {
    let Operation::Uninstall { title_id, .. } = &item.operation else {
        return (u64::MAX, 0);
    };
    let id = id_value(title_id);
    kinds.get(&id).copied().unwrap_or_else(|| guess_kind(id))
}

/// Groups the pending items into batches in a safe order.
pub fn plan_batches(queue: &Queue, kinds: &BTreeMap<String, KindMap>) -> Vec<Batch> {
    let empty = KindMap::new();
    let mut batches: Vec<Batch> = Vec::new();
    // Work per target in the order targets first appear; keep each target's items in queue order.
    let mut order: Vec<String> = Vec::new();
    for item in &queue.items {
        let key = target_key(&item.target);
        if !order.contains(&key) {
            order.push(key);
        }
    }
    for key in order {
        let items: Vec<&QueueItem> = queue
            .items
            .iter()
            .filter(|i| target_key(&i.target) == key && i.state == ItemState::Pending)
            .collect();
        let kinds = kinds.get(&key).unwrap_or(&empty);
        let mut index = 0;
        while index < items.len() {
            let item = items[index];
            let mut run: Vec<&QueueItem> = vec![item];
            let same = |a: &Operation, b: &Operation| match (a, b) {
                (
                    Operation::Install {
                        to_sd: s1,
                        reinstall: r1,
                        allow_downgrade: d1,
                        ..
                    },
                    Operation::Install {
                        to_sd: s2,
                        reinstall: r2,
                        allow_downgrade: d2,
                        ..
                    },
                ) => s1 == s2 && r1 == r2 && d1 == d2,
                (Operation::Uninstall { .. }, Operation::Uninstall { .. }) => true,
                _ => false,
            };
            while index + run.len() < items.len()
                && same(&item.operation, &items[index + run.len()].operation)
            {
                run.push(items[index + run.len()]);
            }
            index += run.len();
            match &item.operation {
                Operation::Install {
                    to_sd,
                    reinstall,
                    allow_downgrade,
                    ..
                } => {
                    run.sort_by_key(|i| (install_rank(i), i.id));
                    batches.push(Batch {
                        target: item.target.clone(),
                        kind: BatchKind::Install {
                            to_sd: *to_sd,
                            reinstall: *reinstall,
                            allow_downgrade: *allow_downgrade,
                        },
                        items: run.iter().map(|i| i.id).collect(),
                    });
                }
                Operation::Uninstall { .. } => {
                    run.sort_by_key(|i| (removal_rank(i, kinds), i.id));
                    for i in run {
                        batches.push(Batch {
                            target: item.target.clone(),
                            kind: BatchKind::Uninstall,
                            items: vec![i.id],
                        });
                    }
                }
                Operation::Move { .. } => {
                    for i in run {
                        batches.push(Batch {
                            target: item.target.clone(),
                            kind: BatchKind::Move,
                            items: vec![i.id],
                        });
                    }
                }
            }
        }
    }
    batches
}

// ---------------------------------------------------------------------------------------------
// Execution

/// What a prepared batch produced.
#[derive(Debug, Clone)]
pub struct BatchBuilt {
    /// The delta to apply to the card; None when the change was written directly (an image file).
    pub delta: Option<PathBuf>,
    pub delta_id: Option<String>,
    pub summary: String,
}

/// A step failed: what to tell the person, and what to log.
#[derive(Debug, Clone)]
pub struct BatchError {
    pub message: String,
    pub details: String,
}

impl BatchError {
    pub fn new(message: impl Into<String>, details: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            details: details.into(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DeltaState {
    /// Not applied yet and still matches the card.
    Ready,
    /// The card already holds the delta's result.
    Applied,
    /// The card changed after the delta was made: it must be prepared again.
    Diverged,
}

/// The queue's view of the plan / build / apply pipeline (the API layer provides the real one).
pub trait Executor {
    /// The removal rank of each installed title of a card, for ordering removals.
    fn installed_kinds(&self, _target: &TargetSpec) -> KindMap {
        KindMap::new()
    }
    /// Prepares several installs in one pass.
    fn install_batch(
        &self,
        target: &TargetSpec,
        items: &[&QueueItem],
        progress: &dyn Progress,
    ) -> Result<BatchBuilt, BatchError>;
    /// Prepares the removal of one title.
    fn uninstall(
        &self,
        target: &TargetSpec,
        item: &QueueItem,
        progress: &dyn Progress,
    ) -> Result<BatchBuilt, BatchError>;
    /// Prepares the move of one game (copies its files, builds the delta for the console side).
    fn move_build(
        &self,
        _target: &TargetSpec,
        _item: &QueueItem,
        _progress: &dyn Progress,
    ) -> Result<BatchBuilt, BatchError> {
        Err(BatchError::new(
            "Moving a game is not available here.",
            "this executor has no move step",
        ))
    }
    /// The second half of a move or of a removal, after its delta is on the card: tidies up the old
    /// storage (a move) or deletes the removed game's files from the memory card (a removal). It must
    /// be safe to repeat, and for an item that has nothing to finish it simply succeeds.
    fn finish(
        &self,
        _target: &TargetSpec,
        _item: &QueueItem,
        _progress: &dyn Progress,
    ) -> Result<(), BatchError> {
        Ok(())
    }
    /// Read-only plan summary of a batch (dry run).
    fn dry_run(&self, target: &TargetSpec, items: &[&QueueItem]) -> Result<String, BatchError>;
    fn delta_state(&self, target: &TargetSpec, delta: &Path) -> Result<DeltaState, BatchError>;
    /// Applies a prepared delta to the card; None when this executor has no apply step.
    fn apply(
        &self,
        _target: &TargetSpec,
        _delta: &Path,
        _progress: &dyn Progress,
    ) -> Option<Result<(), BatchError>> {
        None
    }
}

#[derive(Debug, Clone, Default)]
pub struct RunOptions {
    /// Plan only: nothing is built, nothing is saved.
    pub dry_run: bool,
    /// Apply prepared deltas through the executor's apply step, when it has one.
    pub apply: bool,
    /// Test hook: stop dead (as a crash would) at the N-th checkpoint.
    pub fault_at: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ReadyDelta {
    pub item_ids: Vec<u64>,
    pub delta: String,
    pub delta_id: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct BatchReport {
    pub items: Vec<u64>,
    pub outcome: String,
    pub summary: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct RunReport {
    pub dry_run: bool,
    pub batches: Vec<BatchReport>,
    /// Prepared and waiting to be applied to a card.
    pub waiting_for_apply: Vec<ReadyDelta>,
    pub failed: Vec<u64>,
    pub cancelled: bool,
    /// Every item is done.
    pub finished: bool,
}

/// Holds the queue for one run: a lock file, so two runs never work on the same queue.
pub struct QueueLock {
    path: PathBuf,
}

impl QueueLock {
    pub fn acquire(queue_path: &Path) -> ApiResult<Self> {
        let path = queue_path.with_extension("lock");
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                let _ = writeln!(file, "pid {} at {}", std::process::id(), now());
                Ok(Self { path })
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                Err(
                    ApiError::new(ErrorCode::Busy, "the queue is already running").hint(format!(
                        "If no run is active (for example after a crash), delete {} and try again.",
                        path.display()
                    )),
                )
            }
            Err(e) => Err(e.into()),
        }
    }
}

impl Drop for QueueLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Counts checkpoints and injects a crash at the chosen one (tests).
struct Checkpoints {
    fault_at: Option<usize>,
    seen: usize,
}

impl Checkpoints {
    fn hit(&mut self, name: &str) -> ApiResult<()> {
        let index = self.seen;
        self.seen += 1;
        if self.fault_at == Some(index) {
            return Err(ApiError::new(
                ErrorCode::Internal,
                format!("injected crash at checkpoint {index} ({name})"),
            ));
        }
        Ok(())
    }
}

fn as_message(error: &BatchError) -> ItemState {
    ItemState::Failed {
        message: error.message.clone(),
        details: error.details.clone(),
    }
}

/// Runs the queue once. Safe to call again after any stop.
pub fn run(
    queue_path: &Path,
    executor: &dyn Executor,
    options: &RunOptions,
    progress: &dyn Progress,
) -> ApiResult<RunReport> {
    let _lock = QueueLock::acquire(queue_path)?;
    let mut queue = Queue::load(queue_path)?;
    let mut checkpoints = Checkpoints {
        fault_at: options.fault_at,
        seen: 0,
    };
    let mut report = RunReport {
        dry_run: options.dry_run,
        ..Default::default()
    };
    let dry = options.dry_run;

    // 1. A step that was running when the program stopped is simply tried again.
    let crashed: Vec<u64> = queue
        .items
        .iter()
        .filter(|i| matches!(i.state, ItemState::Running { .. }))
        .map(|i| i.id)
        .collect();
    if !crashed.is_empty() && !dry {
        for item in queue.items.iter_mut().filter(|i| crashed.contains(&i.id)) {
            item.attempts += 1;
        }
        queue.set_state(&crashed, ItemState::Pending);
        queue.save(queue_path)?;
        checkpoints.hit("reset_crashed")?;
    }

    // 1b. Moves whose delta is already on the card: only the old storage's tidy-up is left.
    let finishing: Vec<u64> = queue
        .items
        .iter()
        .filter(|i| matches!(i.state, ItemState::Finishing { .. }))
        .map(|i| i.id)
        .collect();
    if !dry {
        for id in &finishing {
            if progress.is_cancelled() {
                report.cancelled = true;
                break;
            }
            finish_move(
                &mut queue,
                queue_path,
                *id,
                executor,
                progress,
                &mut report,
                &mut checkpoints,
            )?;
        }
    }

    // 2. Deltas prepared earlier: finished if the card already holds them, applied if asked.
    let mut by_delta: BTreeMap<String, (TargetSpec, Vec<u64>, String)> = BTreeMap::new();
    for item in &queue.items {
        if let ItemState::ReadyToApply { delta, delta_id } = &item.state {
            by_delta
                .entry(delta.clone())
                .or_insert_with(|| (item.target.clone(), Vec::new(), delta_id.clone()))
                .1
                .push(item.id);
        }
    }
    let mut blocked: BTreeSet<String> = BTreeSet::new();
    for (delta, (target, ids, delta_id)) in by_delta {
        let path = PathBuf::from(&delta);
        let mut state = match executor.delta_state(&target, &path) {
            Ok(s) => s,
            Err(e) => {
                if !dry {
                    queue.set_state(&ids, as_message(&e));
                    queue.save(queue_path)?;
                }
                report.failed.extend(&ids);
                continue;
            }
        };
        if state == DeltaState::Ready && options.apply && !dry {
            checkpoints.hit("before_apply")?;
            match executor.apply(&target, &path, progress) {
                Some(Ok(())) => {
                    checkpoints.hit("applied")?;
                    state = executor
                        .delta_state(&target, &path)
                        .unwrap_or(DeltaState::Ready);
                }
                Some(Err(e)) => {
                    queue.set_state(&ids, as_message(&e));
                    queue.save(queue_path)?;
                    report.failed.extend(&ids);
                    continue;
                }
                None => {}
            }
        }
        match state {
            DeltaState::Applied => {
                if !dry {
                    conclude(
                        &mut queue,
                        queue_path,
                        &ids,
                        (&delta, &delta_id),
                        executor,
                        progress,
                        &mut report,
                        &mut checkpoints,
                    )?;
                }
            }
            DeltaState::Ready => {
                blocked.insert(target_key(&target));
                report.waiting_for_apply.push(ReadyDelta {
                    item_ids: ids,
                    delta,
                    delta_id,
                });
            }
            DeltaState::Diverged => {
                if !dry {
                    for item in queue.items.iter_mut().filter(|i| ids.contains(&i.id)) {
                        item.note = Some(
                            "The card changed after this was prepared, so it will be prepared again."
                                .into(),
                        );
                    }
                    queue.set_state(&ids, ItemState::Pending);
                    queue.save(queue_path)?;
                }
            }
        }
    }

    // A move that could not tidy up its old storage holds the card's later steps back.
    for item in queue
        .items
        .iter()
        .filter(|i| matches!(i.state, ItemState::Finishing { .. }))
    {
        blocked.insert(target_key(&item.target));
    }

    // 3. Prepare what is pending, target by target, in a safe order.
    let mut kinds: BTreeMap<String, KindMap> = BTreeMap::new();
    for item in &queue.items {
        let key = target_key(&item.target);
        if !kinds.contains_key(&key)
            && matches!(item.operation, Operation::Uninstall { .. })
            && item.state == ItemState::Pending
        {
            kinds.insert(key, executor.installed_kinds(&item.target));
        }
    }
    let batches = plan_batches(&queue, &kinds);
    let mut stopped: BTreeSet<String> = blocked.clone();
    for batch in batches {
        let key = target_key(&batch.target);
        if progress.is_cancelled() {
            report.cancelled = true;
            break;
        }
        let items: Vec<QueueItem> = queue
            .items
            .iter()
            .filter(|i| batch.items.contains(&i.id))
            .cloned()
            .collect();
        // Keep the batch's own order (the sort in plan_batches).
        let ordered: Vec<&QueueItem> = batch
            .items
            .iter()
            .filter_map(|id| items.iter().find(|i| i.id == *id))
            .collect();
        if stopped.contains(&key) {
            report.batches.push(BatchReport {
                items: batch.items.clone(),
                outcome: "waiting".into(),
                summary: "waiting for the earlier step to be applied or fixed".into(),
            });
            continue;
        }
        if dry {
            let outcome = executor.dry_run(&batch.target, &ordered);
            report.batches.push(match outcome {
                Ok(summary) => BatchReport {
                    items: batch.items.clone(),
                    outcome: "planned".into(),
                    summary,
                },
                Err(e) => BatchReport {
                    items: batch.items.clone(),
                    outcome: "problem".into(),
                    summary: e.message,
                },
            });
            continue;
        }
        queue.set_state(
            &batch.items,
            ItemState::Running {
                step: "preparing".into(),
            },
        );
        queue.save(queue_path)?;
        checkpoints.hit("running_saved")?;
        let built = match batch.kind {
            BatchKind::Install { .. } => executor.install_batch(&batch.target, &ordered, progress),
            BatchKind::Uninstall => executor.uninstall(&batch.target, ordered[0], progress),
            BatchKind::Move => executor.move_build(&batch.target, ordered[0], progress),
        };
        match built {
            Err(error) => {
                queue.set_state(&batch.items, as_message(&error));
                queue.save(queue_path)?;
                report.failed.extend(&batch.items);
                report.batches.push(BatchReport {
                    items: batch.items.clone(),
                    outcome: "failed".into(),
                    summary: error.message,
                });
                // Later steps for this card may depend on this one.
                stopped.insert(key);
            }
            Ok(built) => {
                checkpoints.hit("built")?;
                match (&built.delta, &built.delta_id) {
                    (Some(delta), id) => {
                        let delta_text = delta.display().to_string();
                        let delta_id = id.clone().unwrap_or_default();
                        queue.set_state(
                            &batch.items,
                            ItemState::ReadyToApply {
                                delta: delta_text.clone(),
                                delta_id: delta_id.clone(),
                            },
                        );
                        queue.save(queue_path)?;
                        checkpoints.hit("ready_saved")?;
                        let mut applied = false;
                        if options.apply {
                            checkpoints.hit("before_apply")?;
                            match executor.apply(&batch.target, delta, progress) {
                                Some(Ok(())) => {
                                    checkpoints.hit("applied")?;
                                    applied = matches!(
                                        executor.delta_state(&batch.target, delta),
                                        Ok(DeltaState::Applied)
                                    );
                                }
                                Some(Err(e)) => {
                                    queue.set_state(&batch.items, as_message(&e));
                                    queue.save(queue_path)?;
                                    report.failed.extend(&batch.items);
                                    stopped.insert(key.clone());
                                    continue;
                                }
                                None => {}
                            }
                        }
                        if applied {
                            let failed_before = report.failed.len();
                            conclude(
                                &mut queue,
                                queue_path,
                                &batch.items,
                                (&delta_text, &delta_id),
                                executor,
                                progress,
                                &mut report,
                                &mut checkpoints,
                            )?;
                            if report.failed.len() > failed_before {
                                report.batches.push(BatchReport {
                                    items: batch.items.clone(),
                                    outcome: "failed".into(),
                                    summary: queue
                                        .items
                                        .iter()
                                        .find(|i| batch.items.contains(&i.id))
                                        .and_then(|i| i.note.clone())
                                        .unwrap_or_default(),
                                });
                                stopped.insert(key);
                            } else {
                                report.batches.push(BatchReport {
                                    items: batch.items.clone(),
                                    outcome: "done".into(),
                                    summary: built.summary,
                                });
                            }
                        } else {
                            report.waiting_for_apply.push(ReadyDelta {
                                item_ids: batch.items.clone(),
                                delta: delta_text,
                                delta_id,
                            });
                            report.batches.push(BatchReport {
                                items: batch.items.clone(),
                                outcome: "ready_to_apply".into(),
                                summary: built.summary,
                            });
                            stopped.insert(key);
                        }
                    }
                    (None, _) => {
                        queue.set_state(&batch.items, ItemState::Done);
                        queue.save(queue_path)?;
                        checkpoints.hit("done_saved")?;
                        report.batches.push(BatchReport {
                            items: batch.items.clone(),
                            outcome: "done".into(),
                            summary: built.summary,
                        });
                    }
                }
            }
        }
    }
    report.finished = !queue.items.is_empty()
        && queue
            .items
            .iter()
            .all(|i| matches!(i.state, ItemState::Done | ItemState::Cancelled));
    Ok(report)
}

/// Items whose delta is on the card are finished: an install is done, a move or a removal first runs
/// its finish step (its state says so until that worked, so a rerun retries only that step).
#[allow(clippy::too_many_arguments)]
fn conclude(
    queue: &mut Queue,
    queue_path: &Path,
    ids: &[u64],
    delta: (&str, &str),
    executor: &dyn Executor,
    progress: &dyn Progress,
    report: &mut RunReport,
    checkpoints: &mut Checkpoints,
) -> ApiResult<()> {
    // A move and a removal have a card-side half that runs after the delta is on the card.
    let has_finish = |queue: &Queue, id: u64| {
        queue.items.iter().any(|i| {
            i.id == id
                && matches!(
                    i.operation,
                    Operation::Move { .. } | Operation::Uninstall { .. }
                )
        })
    };
    let (moves, others): (Vec<u64>, Vec<u64>) = ids.iter().partition(|id| has_finish(queue, **id));
    if !others.is_empty() {
        queue.set_state(&others, ItemState::Done);
        queue.save(queue_path)?;
        checkpoints.hit("done_saved")?;
    }
    if !moves.is_empty() {
        queue.set_state(
            &moves,
            ItemState::Finishing {
                delta: delta.0.to_string(),
                delta_id: delta.1.to_string(),
            },
        );
        queue.save(queue_path)?;
        checkpoints.hit("finishing_saved")?;
        for id in moves {
            finish_move(
                queue,
                queue_path,
                id,
                executor,
                progress,
                report,
                checkpoints,
            )?;
        }
    }
    Ok(())
}

/// Tidies up the old storage of one move whose delta is on the card.
fn finish_move(
    queue: &mut Queue,
    queue_path: &Path,
    id: u64,
    executor: &dyn Executor,
    progress: &dyn Progress,
    report: &mut RunReport,
    checkpoints: &mut Checkpoints,
) -> ApiResult<()> {
    let Some(item) = queue.items.iter().find(|i| i.id == id).cloned() else {
        return Ok(());
    };
    match executor.finish(&item.target, &item, progress) {
        Ok(()) => {
            checkpoints.hit("finished")?;
            if let Some(entry) = queue.items.iter_mut().find(|i| i.id == id) {
                entry.note = None;
            }
            queue.set_state(&[id], ItemState::Done);
            queue.save(queue_path)?;
            checkpoints.hit("done_saved")?;
        }
        Err(error) => {
            // The game is on the new storage; only the cleanup is open. The state stays "finishing" so
            // that the next run tries exactly this step again.
            if let Some(entry) = queue.items.iter_mut().find(|i| i.id == id) {
                entry.attempts += 1;
                entry.note = Some(error.message.clone());
            }
            queue.save(queue_path)?;
            report.failed.push(id);
        }
    }
    Ok(())
}

/// One line per entry for a person: waiting, preparing, ready to apply, done, needs attention.
pub fn describe_state(item: &QueueItem) -> String {
    match &item.state {
        ItemState::Pending => "waiting".into(),
        ItemState::Running { step } => format!("in progress ({step})"),
        ItemState::ReadyToApply { .. } => "ready to apply".into(),
        ItemState::Finishing { .. } => match &item.note {
            Some(note) => format!("needs attention: {note}"),
            None => "in progress (finishing up on the memory card)".into(),
        },
        ItemState::Done => "done".into(),
        ItemState::Failed { message, .. } => format!("needs attention: {message}"),
        ItemState::Cancelled => "cancelled".into(),
    }
}

// ---------------------------------------------------------------------------------------------
// The real executor: the API layer's plan, build and apply functions

pub use real::ApiExecutor;

mod real {
    use super::*;
    use crate::core::api::{self, BuildOutput, InstallOptions, MoveRunOptions, UninstallOptions};

    /// Forwards the queue's progress to the API layer.
    struct Forward<'a>(&'a dyn Progress);

    impl Progress for Forward<'_> {
        fn report(&self, event: &api::ProgressEvent) {
            self.0.report(event);
        }
        fn is_cancelled(&self) -> bool {
            self.0.is_cancelled()
        }
    }

    /// Runs the queue through `core::api` (plan, hash-confirmed build, delta verify, guarded apply).
    pub struct ApiExecutor {
        pub main_label: String,
    }

    impl Default for ApiExecutor {
        fn default() -> Self {
            Self {
                main_label: api::MAIN_CARD_LABEL.to_string(),
            }
        }
    }

    fn plain(error: ApiError, what: &str) -> BatchError {
        let message = match error.code {
            ErrorCode::Refused => format!(
                "{what} cannot be done: {}. Nothing on your card was changed.",
                error.message
            ),
            ErrorCode::Busy => {
                "Another job is running. Wait for it to finish and try again.".into()
            }
            ErrorCode::Cancelled => {
                "You stopped this before it finished. Nothing was changed.".into()
            }
            ErrorCode::HelperMissing => {
                "Writing to the card needs your permission and it was not given. Nothing on your card was changed. Set up the card helper once (the setup command is in the details), or accept the administrator prompt when it appears."
                    .into()
            }
            _ => format!("{what} did not work. Nothing on your card was changed."),
        };
        BatchError::new(
            message,
            format!(
                "{:?}: {}{}",
                error.code,
                error.message,
                error.hint.map(|h| format!(" ({h})")).unwrap_or_default()
            ),
        )
    }

    impl ApiExecutor {
        fn target(&self, spec: &TargetSpec) -> Result<api::Target, BatchError> {
            api::resolve_target(spec, &self.main_label).map_err(|e| plain(e, "Finding the card"))
        }

        fn install_args(items: &[&QueueItem]) -> (Vec<PathBuf>, InstallOptions) {
            let mut packages = Vec::new();
            let mut options = InstallOptions::default();
            for item in items {
                if let Operation::Install {
                    package,
                    to_sd,
                    reinstall,
                    allow_downgrade,
                } = &item.operation
                {
                    packages.push(PathBuf::from(package));
                    options.to_sd = *to_sd;
                    options.reinstall = *reinstall;
                    options.allow_downgrade = *allow_downgrade;
                }
            }
            (packages, options)
        }

        fn built(result: api::BuildResult, label: &str) -> BatchBuilt {
            BatchBuilt {
                delta_id: result.delta.as_ref().map(|d| d.delta_id.clone()),
                delta: result.delta.map(|d| PathBuf::from(d.path)),
                summary: label.to_string(),
            }
        }
    }

    impl Executor for ApiExecutor {
        fn installed_kinds(&self, spec: &TargetSpec) -> KindMap {
            let Ok(target) = self.target(spec) else {
                return KindMap::new();
            };
            let Ok(view) = api::installed_titles(&target, &api::NoProgress) else {
                return KindMap::new();
            };
            let mut kinds = KindMap::new();
            for app in &view.inventory.apps {
                let app_id = id_value(&app.application_id);
                for record in &app.records {
                    let rank = match record.kind {
                        "add-on" => 0,
                        "patch" => 1,
                        _ => 2,
                    };
                    kinds.insert(id_value(&record.title_id), (app_id, rank));
                }
            }
            kinds
        }

        fn install_batch(
            &self,
            spec: &TargetSpec,
            items: &[&QueueItem],
            progress: &dyn Progress,
        ) -> Result<BatchBuilt, BatchError> {
            let target = self.target(spec)?;
            let (packages, options) = Self::install_args(items);
            let progress = Forward(progress);
            let plan = api::install_plan(&target, &packages, &options, &progress)
                .map_err(|e| plain(e, "Adding these games"))?;
            if !plan.installable {
                let reasons: Vec<String> = plan
                    .packages
                    .iter()
                    .flat_map(|p| p.plan.refusals.iter().map(|r| r.message.clone()))
                    .collect();
                return Err(BatchError::new(
                    format!(
                        "These games cannot be added: {}. Nothing on your card was changed.",
                        reasons.join("; ")
                    ),
                    format!("{reasons:?}"),
                ));
            }
            let out = BuildOutput {
                delta_out: None,
                write_image_directly: !target.is_card,
                timestamp: None,
            };
            let result = api::install_build(
                &target,
                &packages,
                &options,
                &out,
                &plan.plan_hash,
                &progress,
            )
            .map_err(|e| plain(e, "Adding these games"))?;
            Ok(Self::built(
                result,
                &format!("{} package(s) prepared", packages.len()),
            ))
        }

        fn uninstall(
            &self,
            spec: &TargetSpec,
            item: &QueueItem,
            progress: &dyn Progress,
        ) -> Result<BatchBuilt, BatchError> {
            let Operation::Uninstall {
                title_id,
                keep_tickets,
                cascade,
                unverified_ok,
            } = &item.operation
            else {
                return Err(BatchError::new("This is not a removal.", "wrong operation"));
            };
            let target = self.target(spec)?;
            let options = UninstallOptions {
                keep_tickets: *keep_tickets,
                cascade: *cascade,
                unverified_ok: *unverified_ok,
                ..UninstallOptions::default()
            };
            let progress = Forward(progress);
            let plan = api::uninstall_plan(&target, title_id, &options, &progress)
                .map_err(|e| plain(e, "Removing this game"))?;
            let out = BuildOutput {
                delta_out: None,
                write_image_directly: !target.is_card,
                timestamp: None,
            };
            let result = api::uninstall_build(
                &target,
                title_id,
                &options,
                &out,
                &plan.plan_hash,
                &progress,
            )
            .map_err(|e| plain(e, "Removing this game"))?;
            Ok(Self::built(result, &format!("{title_id} removal prepared")))
        }

        fn move_build(
            &self,
            spec: &TargetSpec,
            item: &QueueItem,
            progress: &dyn Progress,
        ) -> Result<BatchBuilt, BatchError> {
            let Operation::Move { title_id, to } = &item.operation else {
                return Err(BatchError::new("This is not a move.", "wrong operation"));
            };
            let target = self.target(spec)?;
            let progress = Forward(progress);
            let plan = api::move_plan(&target, title_id, to, &progress)
                .map_err(|e| plain(e, "Moving this game"))?;
            let out = BuildOutput {
                delta_out: None,
                write_image_directly: !target.is_card,
                timestamp: None,
            };
            let result = api::move_build(
                &target,
                title_id,
                to,
                &MoveRunOptions::default(),
                &out,
                &plan.plan_hash,
                &progress,
            )
            .map_err(|e| plain(e, "Moving this game"))?;
            Ok(Self::built(
                result,
                &format!("{title_id} move to the {to} prepared"),
            ))
        }

        fn finish(
            &self,
            spec: &TargetSpec,
            item: &QueueItem,
            progress: &dyn Progress,
        ) -> Result<(), BatchError> {
            let target = self.target(spec)?;
            let progress = Forward(progress);
            let (done, result) = match &item.operation {
                Operation::Move { title_id, to } => (
                    "The game was moved, but cleaning up its old storage did not finish",
                    api::move_finish(
                        &target,
                        title_id,
                        to,
                        &MoveRunOptions::default(),
                        title_id,
                        &progress,
                    ),
                ),
                Operation::Uninstall { title_id, .. } => (
                    "The game was removed, but deleting its files from the memory card did not finish",
                    api::uninstall_finish(&target, title_id, title_id, &progress),
                ),
                Operation::Install { .. } => return Ok(()),
            };
            result.map(|_| ()).map_err(|e| {
                BatchError::new(
                    format!("{done}: {}. Run the queue again to retry.", e.message),
                    format!("{:?}: {}", e.code, e.message),
                )
            })
        }

        fn dry_run(&self, spec: &TargetSpec, items: &[&QueueItem]) -> Result<String, BatchError> {
            let target = self.target(spec)?;
            match &items[0].operation {
                Operation::Install { .. } => {
                    let (packages, options) = Self::install_args(items);
                    let plan = api::install_plan(&target, &packages, &options, &api::NoProgress)
                        .map_err(|e| plain(e, "Adding these games"))?;
                    if plan.installable {
                        Ok(format!(
                            "would add {} package(s), {} MiB to copy",
                            packages.len(),
                            plan.bytes_to_copy >> 20
                        ))
                    } else {
                        let reasons: Vec<String> = plan
                            .packages
                            .iter()
                            .flat_map(|p| p.plan.refusals.iter().map(|r| r.message.clone()))
                            .collect();
                        Err(BatchError::new(reasons.join("; "), "refused by the plan"))
                    }
                }
                Operation::Uninstall {
                    title_id,
                    keep_tickets,
                    cascade,
                    unverified_ok,
                } => {
                    let plan = api::uninstall_plan(
                        &target,
                        title_id,
                        &UninstallOptions {
                            keep_tickets: *keep_tickets,
                            cascade: *cascade,
                            unverified_ok: *unverified_ok,
                            ..UninstallOptions::default()
                        },
                        &api::NoProgress,
                    )
                    .map_err(|e| plain(e, "Removing this game"))?;
                    if plan.plan.executable() {
                        Ok(format!(
                            "would remove {} item(s) of {title_id}",
                            plan.plan.removes.len()
                        ))
                    } else {
                        Err(BatchError::new(
                            plan.plan
                                .refusals
                                .iter()
                                .map(|(_, m)| m.clone())
                                .collect::<Vec<_>>()
                                .join("; "),
                            "refused by the plan",
                        ))
                    }
                }
                Operation::Move { title_id, to } => {
                    let view = api::move_plan(&target, title_id, to, &api::NoProgress)
                        .map_err(|e| plain(e, "Moving this game"))?;
                    if view.plan.refusals.is_empty() {
                        Ok(format!(
                            "would move {title_id} to the {} ({} MiB to copy)",
                            view.plan.to,
                            view.plan.bytes_to_copy >> 20
                        ))
                    } else {
                        Err(BatchError::new(
                            view.plan
                                .refusals
                                .iter()
                                .map(|(_, m)| m.clone())
                                .collect::<Vec<_>>()
                                .join("; "),
                            "refused by the plan",
                        ))
                    }
                }
            }
        }

        fn delta_state(&self, spec: &TargetSpec, delta: &Path) -> Result<DeltaState, BatchError> {
            let view = api::delta_verify(delta, spec).map_err(|e| plain(e, "Checking the card"))?;
            Ok(if view.already_applied {
                DeltaState::Applied
            } else if view.ready_to_apply {
                DeltaState::Ready
            } else {
                DeltaState::Diverged
            })
        }

        fn apply(
            &self,
            _spec: &TargetSpec,
            delta: &Path,
            progress: &dyn Progress,
        ) -> Option<Result<(), BatchError>> {
            let id = match api::delta_id(delta) {
                Ok(id) => id,
                Err(e) => return Some(Err(plain(e, "Writing to the card"))),
            };
            let progress = Forward(progress);
            Some(
                api::apply_delta(delta, &id, None, &progress)
                    .map(|_| ())
                    .map_err(|e| plain(e, "Writing to the card")),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::api::NoProgress;
    use std::cell::RefCell;
    use std::rc::Rc;

    /// The card, as the fake executor sees it: which titles are installed and which deltas were
    /// applied. It lives outside the runner, like a real card does across crashes.
    #[derive(Default)]
    struct World {
        installed: BTreeSet<String>,
        /// delta name -> (titles it installs, titles it removes, applied)
        deltas: BTreeMap<String, (Vec<String>, Vec<String>, bool)>,
        /// The order in which titles were prepared (to check dependency order).
        prepared: Vec<String>,
        counter: usize,
        diverge_next: bool,
        /// How many times the old storage was tidied up, how many of those calls should fail, and
        /// which moves finished.
        finish_calls: usize,
        finish_failures: usize,
        finished: BTreeSet<String>,
    }

    struct Fake {
        world: Rc<RefCell<World>>,
        can_apply: bool,
    }

    fn title_of(item: &QueueItem) -> String {
        match &item.operation {
            Operation::Install { package, .. } => package.clone(),
            Operation::Uninstall { title_id, .. } => title_id.clone(),
            Operation::Move { title_id, .. } => title_id.clone(),
        }
    }

    impl Executor for Fake {
        fn installed_kinds(&self, _t: &TargetSpec) -> KindMap {
            // app 1: base 0x1000, update 0x1800, dlc 0x2001
            let mut k = KindMap::new();
            k.insert(0x1000, (0x1000, 2));
            k.insert(0x1800, (0x1000, 1));
            k.insert(0x2001, (0x1000, 0));
            k
        }
        fn install_batch(
            &self,
            _t: &TargetSpec,
            items: &[&QueueItem],
            _p: &dyn Progress,
        ) -> Result<BatchBuilt, BatchError> {
            let mut w = self.world.borrow_mut();
            let names: Vec<String> = items.iter().map(|i| title_of(i)).collect();
            // A fake dependency: an update or DLC needs its base installed or earlier in this batch.
            for (index, name) in names.iter().enumerate() {
                if name.starts_with("upd") || name.starts_with("dlc") {
                    let base = format!("base{}", &name[3..]);
                    if !w.installed.contains(&base) && !names[..index].contains(&base) {
                        return Err(BatchError::new("needs its base game first", "dependency"));
                    }
                }
            }
            w.prepared.extend(names.clone());
            w.counter += 1;
            let delta = format!("delta-{}", w.counter);
            w.deltas.insert(delta.clone(), (names, Vec::new(), false));
            Ok(BatchBuilt {
                delta: Some(PathBuf::from(&delta)),
                delta_id: Some(format!("id-{delta}")),
                summary: "prepared".into(),
            })
        }
        fn uninstall(
            &self,
            _t: &TargetSpec,
            item: &QueueItem,
            _p: &dyn Progress,
        ) -> Result<BatchBuilt, BatchError> {
            let mut w = self.world.borrow_mut();
            w.prepared.push(format!("remove {}", title_of(item)));
            w.counter += 1;
            let delta = format!("delta-{}", w.counter);
            w.deltas
                .insert(delta.clone(), (Vec::new(), vec![title_of(item)], false));
            Ok(BatchBuilt {
                delta: Some(PathBuf::from(&delta)),
                delta_id: Some(format!("id-{delta}")),
                summary: "prepared".into(),
            })
        }
        fn move_build(
            &self,
            _t: &TargetSpec,
            item: &QueueItem,
            _p: &dyn Progress,
        ) -> Result<BatchBuilt, BatchError> {
            let mut w = self.world.borrow_mut();
            w.prepared.push(format!("move {}", title_of(item)));
            w.counter += 1;
            let delta = format!("delta-{}", w.counter);
            w.deltas
                .insert(delta.clone(), (Vec::new(), Vec::new(), false));
            Ok(BatchBuilt {
                delta: Some(PathBuf::from(&delta)),
                delta_id: Some(format!("id-{delta}")),
                summary: "prepared".into(),
            })
        }
        fn finish(
            &self,
            _t: &TargetSpec,
            item: &QueueItem,
            _p: &dyn Progress,
        ) -> Result<(), BatchError> {
            let mut w = self.world.borrow_mut();
            w.finish_calls += 1;
            if w.finish_failures > 0 {
                w.finish_failures -= 1;
                return Err(BatchError::new("the tidy-up did not finish", "io"));
            }
            w.finished.insert(title_of(item));
            Ok(())
        }
        fn dry_run(&self, _t: &TargetSpec, items: &[&QueueItem]) -> Result<String, BatchError> {
            Ok(format!("would do {} item(s)", items.len()))
        }
        fn delta_state(&self, _t: &TargetSpec, delta: &Path) -> Result<DeltaState, BatchError> {
            let mut w = self.world.borrow_mut();
            if w.diverge_next {
                w.diverge_next = false;
                return Ok(DeltaState::Diverged);
            }
            let applied = w
                .deltas
                .get(&delta.display().to_string())
                .map(|d| d.2)
                .unwrap_or(false);
            Ok(if applied {
                DeltaState::Applied
            } else {
                DeltaState::Ready
            })
        }
        fn apply(
            &self,
            _t: &TargetSpec,
            delta: &Path,
            _p: &dyn Progress,
        ) -> Option<Result<(), BatchError>> {
            if !self.can_apply {
                return None;
            }
            let mut w = self.world.borrow_mut();
            let key = delta.display().to_string();
            let (adds, removes, _) = w.deltas.get(&key).cloned()?;
            // Applying is idempotent on the card: the same bytes land again.
            for a in adds {
                w.installed.insert(a);
            }
            for r in removes {
                w.installed.remove(&r);
            }
            if let Some(d) = w.deltas.get_mut(&key) {
                d.2 = true;
            }
            Some(Ok(()))
        }
    }

    fn temp_queue(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("switch-sd-mgr-queue-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("queue.json")
    }

    fn spec() -> TargetSpec {
        TargetSpec {
            image: "card:TEST".into(),
            ..Default::default()
        }
    }

    fn title(id: &str, version: u32, meta: u8, app: &str) -> Vec<PackageTitle> {
        vec![PackageTitle {
            title_id: id.into(),
            version,
            meta_type: meta,
            application_id: app.into(),
        }]
    }

    /// Adds fake installs in a scrambled order: a DLC, an update and a base of one application.
    fn scrambled(path: &Path) {
        let mut q = Queue::default();
        for (name, id, meta, version) in [
            ("dlc1", "1001", 0x82u8, 0u32),
            ("upd1", "1800", 0x81, 65536),
            ("base1", "1000", 0x80, 0),
        ] {
            q.add(
                Operation::Install {
                    package: name.into(),
                    to_sd: false,
                    reinstall: false,
                    allow_downgrade: false,
                },
                spec(),
                title(id, version, meta, "1000"),
            );
        }
        q.save(path).unwrap();
    }

    #[test]
    fn installs_are_ordered_base_then_update_then_extra_content_by_their_content_meta() {
        let path = temp_queue("order");
        scrambled(&path);
        let q = Queue::load(&path).unwrap();
        let batches = plan_batches(&q, &BTreeMap::new());
        assert_eq!(batches.len(), 1, "one pass for one card");
        let names: Vec<String> = batches[0]
            .items
            .iter()
            .map(|id| title_of(q.items.iter().find(|i| i.id == *id).unwrap()))
            .collect();
        assert_eq!(names, vec!["base1", "upd1", "dlc1"]);
    }

    #[test]
    fn removals_go_extra_content_then_update_then_base_each_on_its_own() {
        let path = temp_queue("removals");
        let mut q = Queue::default();
        for id in ["0000000000001000", "0000000000001800", "0000000000002001"] {
            q.add_uninstall(id, spec(), true, true, false).unwrap();
        }
        let mut kinds = BTreeMap::new();
        kinds.insert(
            target_key(&spec()),
            Fake {
                world: Rc::default(),
                can_apply: false,
            }
            .installed_kinds(&spec()),
        );
        let batches = plan_batches(&q, &kinds);
        let names: Vec<String> = batches
            .iter()
            .map(|b| {
                assert_eq!(b.items.len(), 1);
                title_of(q.items.iter().find(|i| i.id == b.items[0]).unwrap())
            })
            .collect();
        assert_eq!(
            names,
            vec!["0000000000002001", "0000000000001800", "0000000000001000"]
        );
        q.save(&path).unwrap();
    }

    #[test]
    fn the_queue_file_round_trips_atomically_and_is_owner_only() {
        let path = temp_queue("file");
        scrambled(&path);
        let q = Queue::load(&path).unwrap();
        assert_eq!(q.items.len(), 3);
        assert!(matches!(q.items[0].operation, Operation::Install { .. }));
        assert!(
            !path.with_extension("json.tmp").exists(),
            "no temp file is left"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        std::fs::write(&path, b"{not json").unwrap();
        assert!(
            Queue::load(&path).is_err(),
            "a damaged file is reported, not guessed at"
        );
        assert!(
            Queue::load(&path.with_file_name("missing.json"))
                .unwrap()
                .items
                .is_empty()
        );
    }

    #[test]
    fn a_dry_run_changes_nothing() {
        let path = temp_queue("dry");
        scrambled(&path);
        let before = std::fs::read(&path).unwrap();
        let world = Rc::new(RefCell::new(World::default()));
        let fake = Fake {
            world: world.clone(),
            can_apply: true,
        };
        let report = run(
            &path,
            &fake,
            &RunOptions {
                dry_run: true,
                ..Default::default()
            },
            &NoProgress,
        )
        .unwrap();
        assert!(report.dry_run);
        assert_eq!(report.batches[0].outcome, "planned");
        assert_eq!(
            std::fs::read(&path).unwrap(),
            before,
            "the queue file is untouched"
        );
        assert!(world.borrow().installed.is_empty() && world.borrow().deltas.is_empty());
    }

    #[test]
    fn without_an_apply_step_the_queue_stops_at_ready_to_apply_and_finishes_after_the_card_has_it()
    {
        let path = temp_queue("stop");
        scrambled(&path);
        let world = Rc::new(RefCell::new(World::default()));
        let fake = Fake {
            world: world.clone(),
            can_apply: false,
        };
        let report = run(&path, &fake, &RunOptions::default(), &NoProgress).unwrap();
        assert_eq!(report.waiting_for_apply.len(), 1);
        assert!(!report.finished);
        let q = Queue::load(&path).unwrap();
        assert!(
            q.items
                .iter()
                .all(|i| matches!(i.state, ItemState::ReadyToApply { .. }))
        );
        // The person applies the delta (outside the queue); the next run notices and finishes.
        {
            let mut w = world.borrow_mut();
            let delta = w.deltas.get_mut("delta-1").unwrap();
            delta.2 = true;
            let adds = delta.0.clone();
            w.installed.extend(adds);
        }
        let report = run(&path, &fake, &RunOptions::default(), &NoProgress).unwrap();
        assert!(report.finished, "{report:?}");
    }

    #[test]
    fn a_delta_the_card_has_moved_on_from_is_prepared_again() {
        let path = temp_queue("diverged");
        scrambled(&path);
        let world = Rc::new(RefCell::new(World::default()));
        let fake = Fake {
            world: world.clone(),
            can_apply: false,
        };
        run(&path, &fake, &RunOptions::default(), &NoProgress).unwrap();
        world.borrow_mut().diverge_next = true;
        let report = run(&path, &fake, &RunOptions::default(), &NoProgress).unwrap();
        assert_eq!(
            world.borrow().deltas.len(),
            2,
            "a second delta was prepared"
        );
        assert_eq!(report.waiting_for_apply.len(), 1);
        let q = Queue::load(&path).unwrap();
        assert!(
            q.items[0]
                .note
                .as_deref()
                .unwrap()
                .contains("prepared again")
        );
    }

    /// The final card state of an uninterrupted run, the reference every interrupted run must reach.
    fn reference() -> (BTreeSet<String>, Vec<String>) {
        let path = temp_queue("reference");
        scrambled(&path);
        let world = Rc::new(RefCell::new(World::default()));
        let fake = Fake {
            world: world.clone(),
            can_apply: true,
        };
        let report = run(
            &path,
            &fake,
            &RunOptions {
                apply: true,
                ..Default::default()
            },
            &NoProgress,
        )
        .unwrap();
        assert!(report.finished, "{report:?}");
        let w = world.borrow();
        (w.installed.clone(), w.prepared.clone())
    }

    #[test]
    fn a_crash_at_every_checkpoint_resumes_to_the_same_final_state() {
        let (expected, expected_order) = reference();
        assert_eq!(
            expected,
            BTreeSet::from(["base1", "dlc1", "upd1"].map(String::from))
        );
        let mut crashed_runs = 0;
        for fault in 0..30 {
            let path = temp_queue(&format!("crash{fault}"));
            scrambled(&path);
            let world = Rc::new(RefCell::new(World::default()));
            let fake = Fake {
                world: world.clone(),
                can_apply: true,
            };
            let first = run(
                &path,
                &fake,
                &RunOptions {
                    apply: true,
                    fault_at: Some(fault),
                    ..Default::default()
                },
                &NoProgress,
            );
            if first.is_err() {
                crashed_runs += 1;
                // The lock file of a crashed run is gone (the process would have released it).
                assert!(!path.with_extension("lock").exists());
            }
            // Resume without the fault, as many times as needed.
            let mut done = false;
            for _ in 0..5 {
                let report = run(
                    &path,
                    &fake,
                    &RunOptions {
                        apply: true,
                        ..Default::default()
                    },
                    &NoProgress,
                )
                .unwrap();
                if report.finished {
                    done = true;
                    break;
                }
            }
            assert!(done, "fault {fault} did not resume to completion");
            let w = world.borrow();
            assert_eq!(
                w.installed, expected,
                "fault {fault}: the card ended in a different state"
            );
            // Whatever was prepared (possibly twice after a crash), the dependency order held:
            // within every preparation of the three titles the base came first.
            for window in w.prepared.chunks(3) {
                if window.len() == 3 {
                    assert_eq!(window, expected_order.as_slice(), "fault {fault}");
                }
            }
            let q = Queue::load(&path).unwrap();
            assert!(
                q.items.iter().all(|i| i.state == ItemState::Done),
                "fault {fault}"
            );
        }
        assert!(
            crashed_runs >= 6,
            "the hook actually injected crashes ({crashed_runs})"
        );
    }

    #[test]
    fn a_failed_batch_is_reported_in_plain_words_and_later_steps_for_that_card_wait() {
        let path = temp_queue("failed");
        let mut q = Queue::default();
        // An update with no base anywhere: the fake refuses it.
        q.add(
            Operation::Install {
                package: "upd9".into(),
                to_sd: false,
                reinstall: false,
                allow_downgrade: false,
            },
            spec(),
            title("9800", 1, 0x81, "9000"),
        );
        q.add_uninstall("0000000000001000", spec(), true, true, false)
            .unwrap();
        q.save(&path).unwrap();
        let world = Rc::new(RefCell::new(World::default()));
        let fake = Fake {
            world,
            can_apply: true,
        };
        let report = run(
            &path,
            &fake,
            &RunOptions {
                apply: true,
                ..Default::default()
            },
            &NoProgress,
        )
        .unwrap();
        assert_eq!(report.failed.len(), 1);
        assert!(
            report.batches.iter().any(|b| b.outcome == "waiting"),
            "{report:?}"
        );
        let q = Queue::load(&path).unwrap();
        assert!(
            describe_state(&q.items[0]).starts_with("needs attention: needs its base game first")
        );
        assert_eq!(
            q.items[1].state,
            ItemState::Pending,
            "the removal did not run"
        );
    }

    fn one_move(path: &Path) {
        let mut q = Queue::default();
        q.add_move("0100000000001000", "sd", spec()).unwrap();
        assert!(q.add_move("0100000000001000", "tape", spec()).is_err());
        q.save(path).unwrap();
    }

    fn applying(world: &Rc<RefCell<World>>) -> Fake {
        Fake {
            world: world.clone(),
            can_apply: true,
        }
    }

    #[test]
    fn a_move_is_built_applied_and_tidied_up_before_it_counts_as_done() {
        // Without an apply step the queue stops at "ready to apply" and tidies nothing yet.
        let path = temp_queue("move-stop");
        one_move(&path);
        let world = Rc::new(RefCell::new(World::default()));
        let fake = Fake {
            world: world.clone(),
            can_apply: false,
        };
        let report = run(&path, &fake, &RunOptions::default(), &NoProgress).unwrap();
        assert_eq!(report.waiting_for_apply.len(), 1);
        assert_eq!(world.borrow().finish_calls, 0);
        // The person applies the delta; the next run notices it and tidies up the old storage.
        world.borrow_mut().deltas.get_mut("delta-1").unwrap().2 = true;
        let report = run(&path, &fake, &RunOptions::default(), &NoProgress).unwrap();
        assert!(report.finished, "{report:?}");
        assert_eq!(world.borrow().finish_calls, 1);
        // Everything in one run when the apply step is available.
        let path = temp_queue("move-all");
        one_move(&path);
        let world = Rc::new(RefCell::new(World::default()));
        let report = run(
            &path,
            &applying(&world),
            &RunOptions {
                apply: true,
                ..Default::default()
            },
            &NoProgress,
        )
        .unwrap();
        assert!(report.finished, "{report:?}");
        assert_eq!(report.batches[0].outcome, "done");
        assert_eq!(world.borrow().finished.len(), 1);
        // A dry run plans only: no build, no finish.
        let path = temp_queue("move-dry");
        one_move(&path);
        let world = Rc::new(RefCell::new(World::default()));
        let report = run(
            &path,
            &applying(&world),
            &RunOptions {
                dry_run: true,
                ..Default::default()
            },
            &NoProgress,
        )
        .unwrap();
        assert_eq!(report.batches[0].outcome, "planned");
        assert!(world.borrow().prepared.is_empty());
    }

    #[test]
    fn a_failed_tidy_up_is_retried_alone_and_holds_the_cards_later_steps_back() {
        let path = temp_queue("move-retry");
        let mut q = Queue::default();
        q.add_move("0100000000001000", "sd", spec()).unwrap();
        q.add_uninstall("0000000000009000", spec(), true, true, false)
            .unwrap();
        q.save(&path).unwrap();
        let world = Rc::new(RefCell::new(World::default()));
        world.borrow_mut().finish_failures = 1;
        let fake = applying(&world);
        let options = RunOptions {
            apply: true,
            ..Default::default()
        };
        let report = run(&path, &fake, &options, &NoProgress).unwrap();
        assert_eq!(report.failed.len(), 1);
        assert_eq!(report.batches[0].outcome, "failed");
        assert!(report.batches.iter().any(|b| b.outcome == "waiting"));
        let q = Queue::load(&path).unwrap();
        assert!(matches!(q.items[0].state, ItemState::Finishing { .. }));
        assert!(describe_state(&q.items[0]).starts_with("needs attention: the tidy-up"));
        assert_eq!(q.items[1].state, ItemState::Pending);
        assert_eq!(
            world.borrow().prepared,
            vec!["move 0100000000001000"],
            "the move was not built again"
        );
        // The next run retries only the tidy-up, then goes on with the rest.
        let report = run(&path, &fake, &options, &NoProgress).unwrap();
        assert!(report.finished, "{report:?}");
        // The failed try, the retry, and the removal's own finish step.
        assert_eq!(world.borrow().finish_calls, 3);
        assert_eq!(world.borrow().finished.len(), 2);
        assert_eq!(
            world.borrow().prepared,
            vec!["move 0100000000001000", "remove 0000000000009000"]
        );
    }

    #[test]
    fn a_crash_at_every_checkpoint_of_a_move_resumes_and_finishes_it_once_it_is_on_the_card() {
        let mut crashed_runs = 0;
        for fault in 0..20 {
            let path = temp_queue(&format!("move-crash{fault}"));
            one_move(&path);
            let world = Rc::new(RefCell::new(World::default()));
            let fake = applying(&world);
            let options = |fault_at| RunOptions {
                apply: true,
                fault_at,
                ..Default::default()
            };
            if run(&path, &fake, &options(Some(fault)), &NoProgress).is_err() {
                crashed_runs += 1;
            }
            let mut done = false;
            for _ in 0..5 {
                if run(&path, &fake, &options(None), &NoProgress)
                    .unwrap()
                    .finished
                {
                    done = true;
                    break;
                }
            }
            assert!(done, "fault {fault} did not resume to completion");
            let w = world.borrow();
            assert_eq!(w.finished.len(), 1, "fault {fault}");
            assert!(w.finish_calls >= 1, "fault {fault}");
            let q = Queue::load(&path).unwrap();
            assert_eq!(q.items[0].state, ItemState::Done, "fault {fault}");
        }
        assert!(
            crashed_runs >= 6,
            "the hook injected crashes ({crashed_runs})"
        );
    }

    #[test]
    fn two_runs_never_share_a_queue_and_clear_keeps_unfinished_work() {
        let path = temp_queue("lock");
        scrambled(&path);
        let held = QueueLock::acquire(&path).unwrap();
        let fake = Fake {
            world: Rc::default(),
            can_apply: true,
        };
        let error = run(&path, &fake, &RunOptions::default(), &NoProgress).unwrap_err();
        assert_eq!(error.code, ErrorCode::Busy);
        drop(held);
        let mut q = Queue::load(&path).unwrap();
        q.items[0].state = ItemState::Done;
        q.items[1].state = ItemState::ReadyToApply {
            delta: "d".into(),
            delta_id: "i".into(),
        };
        assert_eq!(q.clear(false), 1, "only the finished entry goes");
        assert_eq!(q.items.len(), 2);
        assert_eq!(q.clear(true), 2);
    }
}
