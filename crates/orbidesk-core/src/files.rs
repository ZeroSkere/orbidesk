use std::fs::{self, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

use anyhow::{anyhow, bail, Context, Result};
use orbidesk_proto::FileEntry;
use uuid::Uuid;

/// Maximum allowed single-file transfer size (2 GiB).
pub const MAX_TRANSFER_FILE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// Standard chunk size for streaming file transfers (256 KiB).
pub const FILE_CHUNK_SIZE: usize = 256 * 1024;
/// Maximum number of entries returned for a single directory listing.
pub const MAX_DIR_ENTRIES: usize = 500;

/// Default sandboxed root directory exposed for remote file browsing (user home directory).
pub fn default_file_root() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("."))
}

/// Default local destination directory for incoming remote files (`~/Downloads/Orbidesk`).
pub fn downloads_dir() -> PathBuf {
    dirs::download_dir()
        .unwrap_or_else(default_file_root)
        .join("Orbidesk")
}

/// Validate and sanitize a single file name (no path separators, traversal, ADS, or control chars).
pub fn sanitize_file_name(name: &str) -> Result<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        bail!("invalid file name");
    }
    if trimmed.len() > 255 {
        bail!("file name exceeds 255 bytes");
    }
    if trimmed.contains('\0')
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains(':')
        || trimmed.chars().any(|c| c.is_control())
    {
        bail!("file name contains forbidden characters");
    }
    Ok(trimmed.to_string())
}

/// Strictly resolve a relative path inside `root`, blocking Path Traversal (`..`),
/// absolute/drive prefixes, null bytes, and symlink escapes outside `root`.
pub fn safe_resolve_path(root: &Path, rel_path: &str) -> Result<PathBuf> {
    if rel_path.contains('\0') {
        bail!("path contains null byte");
    }
    let normalized = rel_path.replace('\\', "/");
    if normalized.starts_with('/') {
        bail!("absolute paths are forbidden");
    }
    // Block Windows drive letters or alternate data streams (e.g. "C:/Windows", "file:ads").
    if normalized.contains(':') {
        bail!("drive prefixes and alternate data streams are forbidden");
    }

    let canon_root = fs::canonicalize(root).context("failed to canonicalize file root")?;
    let mut candidate = canon_root.clone();

    for comp in Path::new(&normalized).components() {
        match comp {
            Component::CurDir => {}
            Component::Normal(seg) => {
                if seg.is_empty() {
                    continue;
                }
                candidate.push(seg);
            }
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                bail!("path traversal or root escape attempt blocked");
            }
        }
    }

    let canon_target = fs::canonicalize(&candidate).context("target path does not exist")?;
    if !canon_target.starts_with(&canon_root) {
        bail!("symlink escape outside sandbox root blocked");
    }
    Ok(canon_target)
}

/// List a directory inside `root`, returning at most `MAX_DIR_ENTRIES` sorted directories-first.
pub fn list_directory(root: &Path, rel_path: &str) -> Result<Vec<FileEntry>> {
    let canon_root = fs::canonicalize(root).context("failed to canonicalize file root")?;
    let dir = safe_resolve_path(root, rel_path)?;
    if !dir.is_dir() {
        bail!("target path is not a directory");
    }

    let mut entries = Vec::new();
    for entry_res in fs::read_dir(&dir).context("failed to read directory")? {
        if entries.len() >= MAX_DIR_ENTRIES {
            break;
        }
        let Ok(entry) = entry_res else {
            continue;
        };
        let path = entry.path();
        // Skip symlinks that resolve outside the sandbox root or are broken.
        let Ok(canon_entry) = fs::canonicalize(&path) else {
            continue;
        };
        if !canon_entry.starts_with(&canon_root) {
            continue;
        }
        let Ok(meta) = fs::metadata(&canon_entry) else {
            continue;
        };
        let name = entry.file_name().to_string_lossy().to_string();
        let modified_ms = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        entries.push(FileEntry {
            name,
            is_dir: meta.is_dir(),
            size: if meta.is_dir() { 0 } else { meta.len() },
            modified_ms,
        });
    }

    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(entries)
}

/// Stream-hash a file on disk using BLAKE3, returning `(file_size, "blake3:<hex>")`.
pub fn blake3_file_hex(path: &Path) -> Result<(u64, String)> {
    let mut file = fs::File::open(path).context("failed to open file for hashing")?;
    let meta = file.metadata()?;
    if meta.len() > MAX_TRANSFER_FILE_BYTES {
        bail!("file exceeds maximum transfer size of 2 GiB");
    }
    let mut hasher = blake3::Hasher::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        total += n as u64;
    }
    Ok((total, format!("blake3:{}", hasher.finalize().to_hex())))
}

/// Compute `"blake3:<hex>"` for an in-memory buffer.
pub fn blake3_bytes_hex(bytes: &[u8]) -> String {
    format!("blake3:{}", blake3::hash(bytes).to_hex())
}

/// Read a single chunk from `path` at `offset`, returning `(bytes, eof)`.
pub fn read_file_chunk(path: &Path, offset: u64, max_len: usize) -> Result<(Vec<u8>, bool)> {
    let mut file = fs::File::open(path).context("failed to open file for reading")?;
    let total_size = file.metadata()?.len();
    if total_size > MAX_TRANSFER_FILE_BYTES {
        bail!("file exceeds maximum transfer size of 2 GiB");
    }
    if offset > total_size {
        bail!("resume offset exceeds file size");
    }
    file.seek(SeekFrom::Start(offset))?;
    let to_read = max_len.min((total_size - offset) as usize);
    let mut buf = vec![0u8; to_read];
    if to_read > 0 {
        file.read_exact(&mut buf)?;
    }
    let eof = offset + (to_read as u64) >= total_size;
    Ok((buf, eof))
}

/// Choose a non-colliding destination path inside `dest_dir` for `file_name`.
fn unique_destination_path(dest_dir: &Path, file_name: &str) -> PathBuf {
    let base = dest_dir.join(file_name);
    if !base.exists() {
        return base;
    }
    let stem = Path::new(file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(file_name);
    let ext = Path::new(file_name)
        .extension()
        .and_then(|s| s.to_str());
    for idx in 1..10_000u32 {
        let candidate_name = match ext {
            Some(e) => format!("{stem}-{idx}.{e}"),
            None => format!("{stem}-{idx}"),
        };
        let candidate = dest_dir.join(candidate_name);
        if !candidate.exists() {
            return candidate;
        }
    }
    dest_dir.join(format!("{}-{file_name}", Uuid::new_v4()))
}

/// Resumable, integrity-verified incoming file writer.
#[derive(Debug)]
pub struct IncomingTransfer {
    pub transfer_id: Uuid,
    pub file_name: String,
    pub total_size: u64,
    pub expected_hash: String,
    pub bytes_written: u64,
    pub part_path: PathBuf,
    pub dest_dir: PathBuf,
}

impl IncomingTransfer {
    pub fn open(
        dest_dir: &Path,
        transfer_id: Uuid,
        file_name: &str,
        total_size: u64,
        expected_hash: String,
    ) -> Result<Self> {
        if total_size > MAX_TRANSFER_FILE_BYTES {
            bail!("incoming file exceeds maximum transfer size of 2 GiB");
        }
        let clean_name = sanitize_file_name(file_name)?;
        fs::create_dir_all(dest_dir).context("failed to create downloads directory")?;
        let part_path = dest_dir.join(format!(".orbidesk-{transfer_id}.part"));
        let existing_len = fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0);
        if existing_len > total_size {
            let _ = fs::remove_file(&part_path);
        }
        let bytes_written = fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0);
        Ok(Self {
            transfer_id,
            file_name: clean_name,
            total_size,
            expected_hash,
            bytes_written,
            part_path,
            dest_dir: dest_dir.to_path_buf(),
        })
    }

    /// Write a chunk at `offset`. When `eof` is true, verifies size and BLAKE3 integrity,
    /// promotes the `.part` file into the destination directory, and returns the final path.
    pub fn write_chunk(
        &mut self,
        offset: u64,
        data: &[u8],
        eof: bool,
    ) -> Result<Option<PathBuf>> {
        if offset != self.bytes_written {
            bail!(
                "unexpected chunk offset {} (expected {})",
                offset,
                self.bytes_written
            );
        }
        let next_total = self
            .bytes_written
            .checked_add(data.len() as u64)
            .ok_or_else(|| anyhow!("file size overflow"))?;
        if next_total > self.total_size {
            bail!("incoming chunk exceeds declared total_size");
        }

        let mut file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(&self.part_path)
            .context("failed to open transfer .part file")?;
        file.seek(SeekFrom::Start(offset))?;
        file.write_all(data)?;
        file.flush()?;
        self.bytes_written = next_total;

        if !eof {
            return Ok(None);
        }

        if self.bytes_written != self.total_size {
            let _ = fs::remove_file(&self.part_path);
            bail!(
                "incomplete file at EOF: got {} of {} bytes",
                self.bytes_written,
                self.total_size
            );
        }

        if !self.expected_hash.is_empty() {
            let (_, actual_hash) = blake3_file_hex(&self.part_path)?;
            if actual_hash != self.expected_hash {
                let _ = fs::remove_file(&self.part_path);
                bail!(
                    "integrity check failed (expected {}, got {})",
                    self.expected_hash,
                    actual_hash
                );
            }
        }

        let final_path = unique_destination_path(&self.dest_dir, &self.file_name);
        fs::rename(&self.part_path, &final_path).context("failed to finalize transferred file")?;
        Ok(Some(final_path))
    }

    pub fn abort(&self) {
        let _ = fs::remove_file(&self.part_path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_sandbox() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("orbidesk-files-test-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn path_traversal_attacks_are_rejected() {
        let root = temp_sandbox();
        fs::create_dir_all(root.join("docs")).unwrap();
        fs::write(root.join("docs/hello.txt"), b"ok").unwrap();

        // Valid paths succeed
        assert!(safe_resolve_path(&root, "").is_ok());
        assert!(safe_resolve_path(&root, "docs").is_ok());
        assert!(safe_resolve_path(&root, "docs/hello.txt").is_ok());

        // Adversarial traversal & injection paths fail
        for bad in [
            "../../etc/passwd",
            "..\\Windows\\System32",
            "docs/../../etc/passwd",
            "/etc/shadow",
            "\\Windows\\win.ini",
            "C:\\Windows\\System32",
            "docs/hello.txt:stream",
            "docs/hello\0.txt",
        ] {
            assert!(
                safe_resolve_path(&root, bad).is_err(),
                "expected path traversal/injection to be rejected: {bad}"
            );
        }

        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn symlink_escape_is_rejected() {
        use std::os::unix::fs::symlink;

        let root = temp_sandbox();
        let outside = temp_sandbox();
        fs::write(outside.join("secret.txt"), b"top-secret").unwrap();
        symlink(&outside, root.join("escape_link")).unwrap();

        assert!(safe_resolve_path(&root, "escape_link").is_err());
        assert!(safe_resolve_path(&root, "escape_link/secret.txt").is_err());

        // Directory listing must also omit escaping symlinks
        let listed = list_directory(&root, "").unwrap();
        assert!(listed.iter().all(|e| e.name != "escape_link"));

        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&outside);
    }

    #[test]
    fn filename_sanitization_blocks_separators_and_ads() {
        assert_eq!(sanitize_file_name("report_2026.pdf").unwrap(), "report_2026.pdf");
        for bad in ["", ".", "..", "../evil.exe", "a/b.txt", "a\\b.txt", "x:ads", "a\0b", "bad\nname"] {
            assert!(sanitize_file_name(bad).is_err(), "expected rejection: {bad:?}");
        }
    }

    #[test]
    fn resumable_chunked_transfer_verifies_blake3_and_rejects_corruption() {
        let dest = temp_sandbox();
        let payload = b"Orbidesk E2EE resumable file transfer payload 0123456789".to_vec();
        let expected_hash = blake3_bytes_hex(&payload);
        let tid = Uuid::new_v4();

        // First half
        let mut t1 = IncomingTransfer::open(&dest, tid, "notes.txt", payload.len() as u64, expected_hash.clone()).unwrap();
        assert!(t1.write_chunk(0, &payload[..20], false).unwrap().is_none());
        assert_eq!(t1.bytes_written, 20);

        // Resume from offset 20 in a fresh IncomingTransfer instance
        let mut t2 = IncomingTransfer::open(&dest, tid, "notes.txt", payload.len() as u64, expected_hash).unwrap();
        assert_eq!(t2.bytes_written, 20);
        // Out-of-order offset must be rejected
        assert!(t2.write_chunk(0, &payload[..5], false).is_err());
        let final_path = t2.write_chunk(20, &payload[20..], true).unwrap().unwrap();
        assert_eq!(fs::read(&final_path).unwrap(), payload);

        // Corrupted hash must fail and clean up .part file
        let bad_tid = Uuid::new_v4();
        let mut bad = IncomingTransfer::open(
            &dest,
            bad_tid,
            "corrupt.bin",
            payload.len() as u64,
            "blake3:0000000000000000000000000000000000000000000000000000000000000000".into(),
        )
        .unwrap();
        assert!(bad.write_chunk(0, &payload, true).is_err());
        assert!(!bad.part_path.exists());

        let _ = fs::remove_dir_all(&dest);
    }
}
