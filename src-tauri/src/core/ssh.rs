// ./src-tauri/src/core/ssh.rs
//! SSH/SFTP transport used by controllers and update orchestration.
//! Inputs are verified hosts and approved roots; transfers and enrollment write files.
//! Run focused tests with `cargo test --lib core::ssh`. No shell/SCP commands are used.
//! Client checks cannot replace a server jail against malicious/concurrent remote changes.
use anyhow::{Context, Result, anyhow, bail};
use ssh2::{CheckResult, FileType, HostKeyType, KnownHostFileKind, Session, Sftp};
use std::io::{Read, Write};
use std::net::{Ipv6Addr, SocketAddr, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::utils;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const IO_TIMEOUT_MS: u32 = 30_000;
const TRANSFER_TIMEOUT: Duration = Duration::from_secs(15 * 60);
const MAX_TRANSFER_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const MAX_CONFIG_BYTES: u64 = 4 * 1024 * 1024;
const MAX_REMOTE_DEPTH: usize = 128;

pub struct SshManager {
    session: Session,
    remote_root: String,
    canonical_root: String,
}

impl SshManager {
    pub fn connect(
        host: &str,
        user: &str,
        password: Option<&str>,
        known_hosts_path: &Path,
        trust_new_host: bool,
        remote_root: &str,
        allow_unrestricted_remote_paths: bool,
    ) -> Result<Self> {
        let (host_name, port, _) = parse_host(host)?;
        let remote_root = validate_root(remote_root, allow_unrestricted_remote_paths)?;
        if user.trim().is_empty() || user.chars().any(char::is_control) {
            bail!("SSH user must be non-empty and free of control characters");
        }
        let tcp = connect_tcp(&host_name, port)?;
        let mut session = Session::new().context("Failed to create SSH session")?;
        session.set_timeout(IO_TIMEOUT_MS);
        session.set_tcp_stream(tcp);
        session.handshake().context("SSH handshake failed")?;
        let (key, kind) = session
            .host_key()
            .ok_or_else(|| anyhow!("SSH server did not provide a host key"))?;
        verify_host_key(
            &session,
            &host_name,
            port,
            key,
            kind,
            known_hosts_path,
            trust_new_host,
        )?;
        if let Some(password) = password {
            session
                .userauth_password(user, password)
                .context("SSH password authentication failed")?;
        } else {
            session
                .userauth_agent(user)
                .context("SSH agent authentication failed")?;
        }
        if !session.authenticated() {
            bail!("SSH authentication failed");
        }
        let sftp = session.sftp().context("Failed to open SFTP session")?;
        let canonical_root = sftp.real_path(&remote_root)?;
        validate_root(&canonical_root, allow_unrestricted_remote_paths)?;
        require_directory(sftp.kind(&canonical_root)?, &canonical_root)?;
        Ok(Self {
            session,
            remote_root,
            canonical_root,
        })
    }

    fn sftp(&self) -> Result<Sftp> {
        self.session.sftp().context("Failed to open SFTP session")
    }

    fn resolve(&self, fs: &impl RemoteFs, path: &str, mode: ResolveMode) -> Result<String> {
        resolve_remote(fs, &self.remote_root, &self.canonical_root, path, mode)
    }

    pub fn read_file(&self, path: &str) -> Result<String> {
        let sftp = self.sftp()?;
        let path = self.resolve(&sftp, path, ResolveMode::Existing)?;
        let mut file = sftp.open(&path).context("Failed to open remote config")?;
        let size = regular_file_size(&mut file)?;
        let mut bytes = Vec::new();
        copy_bounded(
            &mut file,
            &mut bytes,
            MAX_CONFIG_BYTES,
            size,
            Instant::now(),
            Duration::from_millis(u64::from(IO_TIMEOUT_MS)),
        )?;
        file.close().context("Failed to close remote config")?;
        String::from_utf8(bytes).context("Remote config is not UTF-8")
    }

    pub fn write_file(&self, path: &str, content: &str) -> Result<()> {
        if content.len() as u64 > MAX_CONFIG_BYTES {
            bail!("Remote config exceeds the 4 MiB limit");
        }
        self.write_bytes(path, content.as_bytes())
    }

    pub fn write_bytes(&self, path: &str, bytes: &[u8]) -> Result<()> {
        self.upload_reader(path, &mut std::io::Cursor::new(bytes), bytes.len() as u64)
    }

    fn upload_reader(&self, path: &str, reader: &mut impl Read, length: u64) -> Result<()> {
        if length > MAX_TRANSFER_BYTES {
            bail!("Remote file exceeds the 2 GiB transfer limit");
        }
        let sftp = self.sftp()?;
        let path = self.resolve(&sftp, path, ResolveMode::WriteFile)?;
        let mut file = sftp
            .create(Path::new(&path))
            .context("Failed to create remote file")?;
        copy_bounded(
            reader,
            &mut file,
            MAX_TRANSFER_BYTES,
            length,
            Instant::now(),
            TRANSFER_TIMEOUT,
        )?;
        // Explicit close propagates server acknowledgement failures, unlike Drop.
        file.close().context("Failed to close remote upload")
    }

    pub fn upload_file<P: AsRef<Path>>(&self, local_path: P, remote_path: &str) -> Result<()> {
        let local_path = local_path.as_ref();
        let metadata = std::fs::symlink_metadata(local_path)?;
        if !metadata.is_file() || metadata.file_type().is_symlink() {
            bail!("SSH uploads require a regular local file");
        }
        let mut file = std::fs::File::open(local_path)?;
        self.upload_reader(remote_path, &mut file, metadata.len())
    }

    pub fn upload_tree<P: AsRef<Path>>(
        &self,
        local_root: P,
        remote_root: &str,
    ) -> Result<Vec<String>> {
        let local_root = local_root.as_ref();
        let metadata = std::fs::symlink_metadata(local_root)?;
        if !metadata.is_dir() || metadata.file_type().is_symlink() {
            bail!("SSH upload root must be a regular directory");
        }
        let mut uploaded = Vec::new();
        for entry in walkdir::WalkDir::new(local_root).follow_links(false) {
            let entry = entry.context("Failed to enumerate SSH upload tree")?;
            if entry.file_type().is_symlink() {
                bail!("Symbolic links are not allowed in SSH upload trees");
            }
            if !entry.file_type().is_file() {
                continue;
            }
            let relative = entry.path().strip_prefix(local_root)?;
            let local_path = utils::safe_join(local_root, relative)?;
            let remote_path = join_remote_path(remote_root, relative)?;
            self.upload_file(&local_path, &remote_path)?;
            uploaded.push(remote_path);
        }
        Ok(uploaded)
    }

    pub fn list_dir(&self, path: &str) -> Result<Vec<RemoteDirEntry>> {
        let sftp = self.sftp()?;
        let logical = normalize_remote_path(path)?;
        let resolved = self.resolve(&sftp, path, ResolveMode::Existing)?;
        let mut result = Vec::new();
        for (entry, _) in sftp
            .readdir(&resolved)
            .context("Failed to read remote directory")?
        {
            let name = remote_entry_name(&resolved, &entry)?;
            let remote_path = join_remote_path(&logical, Path::new(name))?;
            let child = format!("{}/{name}", resolved.trim_end_matches('/'));
            if !matches!(
                sftp.kind(&child)?,
                Some(FileType::Directory | FileType::RegularFile)
            ) {
                continue;
            }
            let canonical = self.resolve(&sftp, &remote_path, ResolveMode::Existing)?;
            let stat = sftp.lstat(Path::new(&canonical))?;
            if !stat.is_dir() && !stat.is_file() {
                continue;
            }
            result.push(RemoteDirEntry {
                name: name.to_owned(),
                path: remote_path,
                is_dir: stat.is_dir(),
                size: stat.size.unwrap_or(0),
            });
        }
        result.sort_by(|a, b| {
            b.is_dir
                .cmp(&a.is_dir)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        Ok(result)
    }

    pub fn delete_item(&self, path: &str) -> Result<()> {
        let sftp = self.sftp()?;
        let resolved = self.resolve(&sftp, path, ResolveMode::Existing)?;
        reject_root_delete(&resolved, &self.canonical_root)?;
        self.delete_resolved(&sftp, &resolved, 0)
    }

    fn delete_resolved(&self, sftp: &Sftp, path: &str, depth: usize) -> Result<()> {
        if depth >= MAX_REMOTE_DEPTH {
            bail!("Remote delete exceeds depth limit");
        }
        let path = resolve_remote(
            sftp,
            &self.canonical_root,
            &self.canonical_root,
            path,
            ResolveMode::Existing,
        )?;
        if sftp.kind(&path)? == Some(FileType::Directory) {
            for (entry, _) in sftp.readdir(&path)? {
                let name = remote_entry_name(&path, &entry)?;
                let child = format!("{}/{name}", path.trim_end_matches('/'));
                self.delete_resolved(sftp, &child, depth + 1)?;
            }
            resolve_remote(
                sftp,
                &self.canonical_root,
                &self.canonical_root,
                &path,
                ResolveMode::Existing,
            )?;
            sftp.rmdir(Path::new(&path))
                .context("Failed to remove remote directory")?;
        } else {
            sftp.unlink(Path::new(&path))
                .context("Failed to delete remote file")?;
        }
        Ok(())
    }

    pub fn create_directory(&self, path: &str) -> Result<()> {
        let sftp = self.sftp()?;
        self.resolve(&sftp, path, ResolveMode::CreateDirectory)?;
        Ok(())
    }

    pub fn download_file(
        &self,
        remote_path: &str,
        local_path: &Path,
        approved_root: &Path,
    ) -> Result<()> {
        validate_download_target(approved_root, local_path)?;
        let sftp = self.sftp()?;
        let remote_path = self.resolve(&sftp, remote_path, ResolveMode::Existing)?;
        let mut file = sftp
            .open(&remote_path)
            .context("Failed to open remote download")?;
        let length = regular_file_size(&mut file)?;
        save_download(&mut file, length, approved_root, local_path)
    }
}

#[derive(serde::Serialize)]
pub struct RemoteDirEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
}

// A small seam for deterministic policy tests, not a replacement transport.
trait RemoteFs {
    fn kind(&self, path: &str) -> Result<Option<FileType>>;
    fn real_path(&self, path: &str) -> Result<String>;
    fn mkdir(&self, path: &str) -> Result<()>;
}

impl RemoteFs for Sftp {
    fn kind(&self, path: &str) -> Result<Option<FileType>> {
        match self.lstat(Path::new(path)) {
            Ok(stat) if stat.perm.is_some() => Ok(Some(stat.file_type())),
            Ok(_) => bail!("Remote server omitted file type for {path}"),
            Err(error) if error.code() == ssh2::ErrorCode::SFTP(2) => Ok(None),
            Err(error) => Err(error).with_context(|| format!("Cannot inspect remote path {path}")),
        }
    }
    fn real_path(&self, path: &str) -> Result<String> {
        let resolved = self
            .realpath(Path::new(path))
            .with_context(|| format!("Cannot resolve remote path {path}"))?;
        normalize_remote_path(
            resolved
                .to_str()
                .ok_or_else(|| anyhow!("Remote path is not UTF-8"))?,
        )
    }
    fn mkdir(&self, path: &str) -> Result<()> {
        self.mkdir(Path::new(path), 0o755)
            .with_context(|| format!("Cannot create remote directory {path}"))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ResolveMode {
    Existing,
    WriteFile,
    CreateDirectory,
}

fn require_directory(kind: Option<FileType>, path: &str) -> Result<()> {
    if kind != Some(FileType::Directory) {
        bail!("Remote path is not a regular directory: {path}");
    }
    Ok(())
}

fn resolve_remote(
    fs: &impl RemoteFs,
    root: &str,
    canonical_root: &str,
    path: &str,
    mode: ResolveMode,
) -> Result<String> {
    let path = normalize_remote_path(path)?;
    if !is_within_remote_root(&path, root) {
        bail!("Remote path is outside the configured remote root");
    }
    // Pin the initial realpath; reject later alias/root replacement.
    if fs.real_path(root)? != canonical_root || fs.real_path(canonical_root)? != canonical_root {
        bail!("Remote root changed since connection");
    }
    require_directory(fs.kind(canonical_root)?, canonical_root)?;
    let relative = path
        .strip_prefix(root)
        .unwrap_or_default()
        .trim_start_matches('/');
    let parts: Vec<_> = relative
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    if parts.len() > MAX_REMOTE_DEPTH {
        bail!("Remote path exceeds depth limit");
    }
    let mut current = canonical_root.to_owned();
    if parts.is_empty() && mode == ResolveMode::WriteFile {
        bail!("Cannot overwrite remote root");
    }
    for (index, part) in parts.iter().enumerate() {
        current = format!("{}/{part}", current.trim_end_matches('/'));
        let last = index + 1 == parts.len();
        let mut kind = fs.kind(&current)?;
        if kind.is_none() {
            if mode == ResolveMode::WriteFile && last {
                return Ok(current);
            }
            if mode == ResolveMode::Existing {
                bail!("Remote path does not exist: {current}");
            }
            fs.mkdir(&current)?;
            kind = fs.kind(&current)?;
        }
        match kind {
            Some(FileType::Directory) if !(last && mode == ResolveMode::WriteFile) => {}
            Some(FileType::RegularFile) if last && mode != ResolveMode::CreateDirectory => {}
            _ => bail!(
                "Remote links, special files, or invalid path types are not allowed: {current}"
            ),
        }
        let resolved = fs.real_path(&current)?;
        if !is_within_remote_root(&resolved, canonical_root) || resolved != current {
            bail!("Remote path resolves outside its checked location: {current}");
        }
    }
    Ok(current)
}

fn reject_root_delete(path: &str, root: &str) -> Result<()> {
    if path == root {
        bail!("Deleting the configured remote root is not allowed");
    }
    Ok(())
}

fn remote_entry_name<'a>(parent: &str, entry: &'a Path) -> Result<&'a str> {
    let raw = entry
        .to_str()
        .ok_or_else(|| anyhow!("Remote entry is not UTF-8"))?;
    let name = raw
        .strip_prefix(&format!("{}/", parent.trim_end_matches('/')))
        .ok_or_else(|| anyhow!("Server returned an entry outside the listed directory"))?;
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains(['/', '\\'])
        || name.chars().any(char::is_control)
    {
        bail!("Server returned an unsafe directory entry");
    }
    Ok(name)
}

fn normalize_remote_path(path: &str) -> Result<String> {
    // No trimming or backslash conversion: preserve POSIX filename meaning.
    if !path.starts_with('/') || path.contains('\\') || path.chars().any(char::is_control) {
        bail!("Remote paths must be absolute and free of backslashes/control characters");
    }
    let mut parts = Vec::new();
    for part in path.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            bail!("Remote path traversal is not allowed");
        }
        parts.push(part);
    }
    Ok(format!("/{}", parts.join("/")))
}

fn validate_root(root: &str, unrestricted: bool) -> Result<String> {
    let root = normalize_remote_path(root)?;
    if root == "/" && !unrestricted {
        bail!("Remote root '/' requires the advanced unrestricted-path option");
    }
    Ok(root)
}

fn join_remote_path(root: &str, relative: &Path) -> Result<String> {
    let root = normalize_remote_path(root)?;
    let mut parts = Vec::new();
    for part in relative.components() {
        let std::path::Component::Normal(part) = part else {
            bail!("SSH upload path must be relative without traversal");
        };
        let part = part
            .to_str()
            .ok_or_else(|| anyhow!("SSH upload path must be UTF-8"))?;
        if part.contains(['\\', ':']) {
            bail!("SSH upload path contains ambiguous separators");
        }
        parts.push(part);
    }
    normalize_remote_path(&format!(
        "{}/{}",
        root.trim_end_matches('/'),
        parts.join("/")
    ))
}

fn is_within_remote_root(path: &str, root: &str) -> bool {
    root == "/" || path == root || path.starts_with(&format!("{root}/"))
}

fn parse_host(raw: &str) -> Result<(String, u16, String)> {
    // Reject embedded newlines/tabs before trimming so only plain surrounding
    // spaces are forgiven; "host\n" is a malformed value, not a typo.
    if raw.chars().any(char::is_control) {
        bail!("SSH host must be a non-empty host[:port] value");
    }
    let raw = raw.trim();
    if raw.is_empty() || raw.chars().any(|c| c.is_whitespace() || c.is_control()) {
        bail!("SSH host must be a non-empty host[:port] value");
    }
    let (host, port) = if let Some(rest) = raw.strip_prefix('[') {
        let (host, suffix) = rest
            .split_once(']')
            .ok_or_else(|| anyhow!("Invalid bracketed SSH host"))?;
        host.parse::<Ipv6Addr>()
            .context("Bracketed SSH host must be an IPv6 address")?;
        let port = if suffix.is_empty() {
            22
        } else {
            parse_port(
                suffix
                    .strip_prefix(':')
                    .ok_or_else(|| anyhow!("Invalid bracketed SSH host suffix"))?,
            )?
        };
        (host, port)
    } else if raw.contains(['[', ']']) {
        bail!("Invalid SSH host brackets");
    } else if raw.matches(':').count() > 1 {
        raw.parse::<Ipv6Addr>().context("Invalid IPv6 SSH host")?;
        (raw, 22)
    } else if let Some((host, port)) = raw.split_once(':') {
        (host, parse_port(port)?)
    } else {
        (raw, 22)
    };
    if host.is_empty() {
        bail!("SSH host cannot be empty");
    }
    let ipv6 = host.parse::<Ipv6Addr>().ok();
    if ipv6.is_none() && !valid_dns_host(host) {
        bail!("Invalid SSH hostname");
    }
    let host = ipv6.map_or_else(
        || host.trim_end_matches('.').to_ascii_lowercase(),
        |ip| ip.to_string(),
    );
    let address = if ipv6.is_some() {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    Ok((host, port, address))
}

fn valid_dns_host(host: &str) -> bool {
    host.len() <= 253
        && host.trim_end_matches('.').split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
}

fn parse_port(raw: &str) -> Result<u16> {
    if raw.is_empty() || !raw.bytes().all(|c| c.is_ascii_digit()) {
        bail!("SSH port must be numeric");
    }
    let port = raw
        .parse::<u16>()
        .context("SSH port must be between 1 and 65535")?;
    if port == 0 {
        bail!("SSH port must be between 1 and 65535");
    }
    Ok(port)
}

fn remaining_timeout(start: Instant, limit: Duration) -> Result<Duration> {
    limit
        .checked_sub(start.elapsed())
        .filter(|left| !left.is_zero())
        .ok_or_else(|| anyhow!("SSH operation timed out"))
}

fn connect_tcp(host: &str, port: u16) -> Result<TcpStream> {
    let start = Instant::now();
    let host = host.to_owned();
    let (sender, receiver) = std::sync::mpsc::sync_channel(1);
    // OS DNS has no portable cancellation: bound the caller wait, while a timed-out
    // resolver thread exits when the OS resolver eventually returns.
    std::thread::Builder::new()
        .name("ssh-resolver".into())
        .spawn(move || {
            let result = (host.as_str(), port)
                .to_socket_addrs()
                .map(Iterator::collect::<Vec<SocketAddr>>);
            let _ = sender.send(result);
        })?;
    let addresses = receiver
        .recv_timeout(remaining_timeout(start, CONNECT_TIMEOUT)?)
        .context("SSH DNS lookup timed out or failed")??;
    let mut last_error = None;
    for address in addresses {
        match TcpStream::connect_timeout(&address, remaining_timeout(start, CONNECT_TIMEOUT)?) {
            Ok(tcp) => {
                let timeout = Some(Duration::from_millis(u64::from(IO_TIMEOUT_MS)));
                tcp.set_read_timeout(timeout)?;
                tcp.set_write_timeout(timeout)?;
                return Ok(tcp);
            }
            Err(error) => last_error = Some(error),
        }
    }
    bail!(
        "Failed to connect to SSH host: {}",
        last_error.map_or_else(|| "no resolved addresses".into(), |error| error.to_string())
    )
}

fn regular_file_size(file: &mut ssh2::File) -> Result<u64> {
    let stat = file.stat()?;
    if !stat.is_file() {
        bail!("Remote transfer requires a regular file");
    }
    stat.size
        .ok_or_else(|| anyhow!("Remote server omitted file size"))
}

fn copy_bounded(
    reader: &mut impl Read,
    writer: &mut impl Write,
    limit: u64,
    expected: u64,
    start: Instant,
    timeout: Duration,
) -> Result<u64> {
    if expected > limit {
        bail!("SSH transfer exceeds size limit");
    }
    let mut transferred = 0u64;
    let mut buffer = [0u8; 16_384];
    loop {
        remaining_timeout(start, timeout)?;
        let count = reader.read(&mut buffer)?;
        remaining_timeout(start, timeout)?;
        if count == 0 {
            break;
        }
        transferred = transferred
            .checked_add(count as u64)
            .ok_or_else(|| anyhow!("SSH transfer size overflow"))?;
        if transferred > limit || transferred > expected {
            bail!("SSH transfer exceeds declared size or limit");
        }
        writer.write_all(&buffer[..count])?;
    }
    if transferred != expected {
        bail!("SSH transfer was truncated");
    }
    Ok(transferred)
}

fn validate_download_target(root: &Path, destination: &Path) -> Result<PathBuf> {
    if !root.is_absolute() || !destination.is_absolute() {
        bail!("Local download root and path must be absolute");
    }
    let relative = destination
        .strip_prefix(root)
        .context("Local download is outside the approved root")?;
    let relative = utils::safe_relative_path(
        relative
            .to_str()
            .ok_or_else(|| anyhow!("Download filename is not UTF-8"))?,
    )?;
    let destination = utils::safe_join(root, &relative)?;
    match std::fs::symlink_metadata(&destination) {
        Ok(metadata) if !metadata.is_file() => {
            bail!("Local download destination must be a regular file")
        }
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error.into()),
        _ => {}
    }
    Ok(destination)
}

fn save_download(
    reader: &mut impl Read,
    length: u64,
    root: &Path,
    destination: &Path,
) -> Result<()> {
    if length > MAX_TRANSFER_BYTES {
        bail!("Remote file exceeds the 2 GiB transfer limit");
    }
    let resolved = validate_download_target(root, destination)?;
    let parent = resolved
        .parent()
        .ok_or_else(|| anyhow!("Download path has no parent"))?;
    std::fs::create_dir_all(parent)?;
    if validate_download_target(root, destination)? != resolved {
        bail!("Local download destination changed");
    }
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_nanos();
    let temporary = parent.join(format!(".ssh-download-{}-{nonce}.part", std::process::id()));
    // Open outside cleanup: never remove a pre-existing colliding file.
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)?;
    let result = (|| -> Result<()> {
        copy_bounded(
            reader,
            &mut file,
            MAX_TRANSFER_BYTES,
            length,
            Instant::now(),
            TRANSFER_TIMEOUT,
        )?;
        file.sync_all()?;
        if validate_download_target(root, destination)? != resolved {
            bail!("Local download destination changed");
        }
        Ok(())
    })();
    drop(file);
    let result = result.and_then(|()| utils::atomic_replace_file(&temporary, &resolved));
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

fn verify_host_key(
    session: &Session,
    host: &str,
    port: u16,
    key: &[u8],
    key_type: HostKeyType,
    known_hosts_path: &Path,
    trust_new_host: bool,
) -> Result<()> {
    let mut known_hosts = session
        .known_hosts()
        .context("Unable to initialize SSH known-hosts store")?;
    match std::fs::symlink_metadata(known_hosts_path) {
        Ok(metadata) => {
            if !metadata.is_file() || metadata.file_type().is_symlink() {
                bail!("SSH known-hosts store must be a regular file");
            }
            known_hosts
                .read_file(known_hosts_path, KnownHostFileKind::OpenSSH)
                .context("Unable to read SSH known-hosts file")?;
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error).context("Unable to inspect SSH known-hosts store"),
    }
    match known_hosts.check_port(host, port, key) {
        CheckResult::Match => Ok(()),
        CheckResult::Mismatch => bail!(
            "SSH host key mismatch for {host}:{port}; refusing possible man-in-the-middle attack"
        ),
        CheckResult::Failure => bail!("SSH known-hosts verification failed for {host}:{port}"),
        CheckResult::NotFound => {
            use sha2::{Digest, Sha256};
            if !trust_new_host {
                bail!(
                    "Unknown SSH host key for {host}:{port} (SHA256-hex:{}; verify before enabling Trust new host key)",
                    hex::encode(Sha256::digest(key))
                );
            }
            if key.is_empty() || matches!(key_type, HostKeyType::Unknown) {
                bail!("Cannot trust an empty or unsupported SSH host key");
            }
            let name = if port == 22 {
                host.to_owned()
            } else {
                format!("[{host}]:{port}")
            };
            known_hosts
                .add(&name, key, &name, key_type.into())
                .context("Unable to record SSH host key")?;
            if let Some(parent) = known_hosts_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut contents = String::new();
            for host in known_hosts.hosts()? {
                contents.push_str(&known_hosts.write_string(&host, KnownHostFileKind::OpenSSH)?);
            }
            utils::atomic_write(known_hosts_path, contents.as_bytes())
                .context("Unable to save SSH known-hosts file")
        }
    }
}

#[cfg(test)]
#[path = "ssh_tests.rs"]
mod tests;
