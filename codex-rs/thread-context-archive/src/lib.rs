//! Local, immutable, thread-scoped storage for model-context archives.
//!
//! This store never changes the transcript. Each entry is installed atomically
//! before a caller is allowed to substitute a model-visible placeholder.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use uuid::Uuid;

const STORE_DIRECTORY: &str = "thread-context-archives";
const MAX_SUMMARY_BYTES: usize = 512;

/// The immutable provenance and content of one archived text span.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ArchiveRecord {
    pub handle: String,
    pub item_id: String,
    pub role: String,
    /// Original zero-based position when the archive was created.
    pub position: usize,
    pub content_index: usize,
    /// UTF-8 byte offsets within the original text content item.
    pub start_byte: usize,
    pub end_byte: usize,
    /// SHA-256 of the entire original text content item.
    pub source_sha256: String,
    /// SHA-256 of the archived text, checked when loading from disk.
    pub text_sha256: String,
    pub summary: String,
    pub text: String,
    /// Estimates, not provider-reported token counts.
    pub estimated_original_tokens: usize,
    pub estimated_placeholder_tokens: usize,
}

impl ArchiveRecord {
    pub fn saved_tokens(&self) -> usize {
        self.estimated_original_tokens
            .saturating_sub(self.estimated_placeholder_tokens)
    }

    pub fn saved_percent(&self) -> f64 {
        if self.estimated_original_tokens == 0 {
            return 0.0;
        }
        100.0 * self.saved_tokens() as f64 / self.estimated_original_tokens as f64
    }

    pub fn placeholder(&self) -> String {
        format!(
            "[Archived context: {}. Memory handle: {}. Use thread_memory with action read to retrieve the original text.]",
            self.summary, self.handle
        )
    }

    fn validate(&self) -> io::Result<()> {
        let valid = Uuid::parse_str(&self.handle).is_ok()
            && !self.item_id.is_empty()
            && matches!(self.role.as_str(), "user" | "assistant" | "tool")
            && self.start_byte < self.end_byte
            && self.end_byte.checked_sub(self.start_byte) == Some(self.text.len())
            && self.source_sha256.len() == 64
            && self
                .source_sha256
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit())
            && self.text_sha256 == text_sha256(&self.text)
            && !self.summary.trim().is_empty()
            && self
                .summary
                .chars()
                .all(|character| !character.is_control())
            && self.summary.len() <= MAX_SUMMARY_BYTES;
        if !valid {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid archive record",
            ));
        }
        Ok(())
    }
}

/// Return a stable digest for detecting changed or incorrectly matched content.
pub fn text_sha256(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    let mut result = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(result, "{byte:02x}");
    }
    result
}

/// Estimated savings from replacing archived spans in one source text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectionSavings {
    pub original_tokens: usize,
    pub placeholder_tokens: usize,
    pub spans: usize,
}

impl ProjectionSavings {
    pub fn saved_tokens(&self) -> usize {
        self.original_tokens.saturating_sub(self.placeholder_tokens)
    }
}

/// Project matching immutable records onto text without modifying the original.
/// Stale records are ignored; malformed or overlapping matching records fail closed.
pub fn project_text(
    source: &str,
    item_id: &str,
    role: &str,
    content_index: usize,
    records: &[ArchiveRecord],
) -> io::Result<(String, ProjectionSavings)> {
    let hash = text_sha256(source);
    let mut matching: Vec<_> = records
        .iter()
        .filter(|record| {
            record.item_id == item_id
                && record.role == role
                && record.content_index == content_index
                && record.source_sha256 == hash
        })
        .collect();
    matching.sort_by_key(|record| record.start_byte);
    let mut end = 0;
    let mut savings = ProjectionSavings::default();
    for record in &matching {
        record.validate()?;
        if record.start_byte < end
            || source.get(record.start_byte..record.end_byte) != Some(record.text.as_str())
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid or overlapping archive spans",
            ));
        }
        end = record.end_byte;
        savings.original_tokens = savings
            .original_tokens
            .saturating_add(record.estimated_original_tokens);
        savings.placeholder_tokens = savings
            .placeholder_tokens
            .saturating_add(record.estimated_placeholder_tokens);
        savings.spans = savings.spans.saturating_add(1);
    }
    let mut projected = source.to_string();
    for record in matching.into_iter().rev() {
        projected.replace_range(record.start_byte..record.end_byte, &record.placeholder());
    }
    Ok((projected, savings))
}

/// Return the only allowed archive directory for a thread identifier.
pub fn thread_directory(codex_home: &Path, thread_id: &str) -> io::Result<PathBuf> {
    let id = Uuid::parse_str(thread_id)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid thread id"))?;
    Ok(codex_home.join(STORE_DIRECTORY).join(id.to_string()))
}

/// A local archive store for exactly one thread.
#[derive(Clone, Debug)]
pub struct ArchiveStore {
    directory: PathBuf,
}

/// Copy only archive handles explicitly present in a fork snapshot.
/// A pre-existing destination is never modified. The source remains intact.
pub fn copy_selected(
    source: &ArchiveStore,
    destination: &ArchiveStore,
    handles: &[String],
) -> io::Result<usize> {
    if handles.is_empty() {
        return Ok(0);
    }
    match fs::symlink_metadata(&destination.directory) {
        Ok(_) => {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "fork archive destination already exists",
            ));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let records = handles
        .iter()
        .map(|handle| source.read(handle))
        .collect::<io::Result<Vec<_>>>()?;
    for record in &records {
        if let Err(error) = destination.insert(record) {
            if let Err(cleanup) = destination.delete() {
                return Err(io::Error::other(format!(
                    "fork copy failed: {error}; cleanup failed: {cleanup}"
                )));
            }
            return Err(error);
        }
    }
    Ok(records.len())
}

impl ArchiveStore {
    pub fn new(codex_home: &Path, thread_id: &str) -> io::Result<Self> {
        Ok(Self {
            directory: thread_directory(codex_home, thread_id)?,
        })
    }

    /// Persist an immutable entry, refusing to overwrite an existing handle.
    pub fn insert(&self, record: &ArchiveRecord) -> io::Result<()> {
        record.validate()?;
        let parent = self
            .directory
            .parent()
            .ok_or_else(|| io::Error::other("archive directory has no parent"))?;
        create_private_dir(parent)?;
        verify_private_dir(parent)?;
        create_private_dir(&self.directory)?;
        verify_private_dir(&self.directory)?;
        let bytes = serde_json::to_vec(record).map_err(io::Error::other)?;
        let destination = self.path_for_handle(&record.handle)?;
        let temporary = self.directory.join(format!(".{}.tmp", Uuid::new_v4()));
        let mut linked = false;
        let result: io::Result<()> = (|| {
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut file = options.open(&temporary)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            // Linking, unlike rename, cannot overwrite an existing handle.
            fs::hard_link(&temporary, &destination)?;
            linked = true;
            fs::remove_file(&temporary)?;
            #[cfg(unix)]
            std::fs::File::open(&self.directory)?.sync_all()?;
            Ok(())
        })();
        if let Err(error) = result {
            let _ = fs::remove_file(&temporary);
            if linked && let Err(cleanup) = fs::remove_file(&destination) {
                return Err(io::Error::other(format!(
                    "archive write failed: {error}; rollback failed: {cleanup}"
                )));
            }
            return Err(error);
        }
        Ok(())
    }

    /// Read one complete entry. Unknown or invalid handles return an error.
    pub fn read(&self, handle: &str) -> io::Result<ArchiveRecord> {
        self.verify_existing_dirs()?;
        let path = self.path_for_handle(handle)?;
        if !fs::symlink_metadata(&path)?.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "archive record is not a regular file",
            ));
        }
        let bytes = fs::read(path)?;
        let record: ArchiveRecord = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
        record.validate()?;
        if record.handle != handle {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "archive handle mismatch",
            ));
        }
        Ok(record)
    }

    /// List entries in their original conversation order, failing on corruption.
    pub fn list(&self) -> io::Result<Vec<ArchiveRecord>> {
        match self.verify_existing_dirs() {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        }
        let entries = match fs::read_dir(&self.directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let mut records = Vec::new();
        for entry in entries {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            let Some(handle) = name.strip_suffix(".json") else {
                continue;
            };
            records.push(self.read(handle)?);
        }
        records.sort_by(|a, b| {
            (a.position, a.content_index, a.start_byte, &a.handle).cmp(&(
                b.position,
                b.content_index,
                b.start_byte,
                &b.handle,
            ))
        });
        Ok(records)
    }

    /// Delete only verified archive records and our temporary files. Refuse to
    /// remove unexpected files or directories, and leave all entries untouched
    /// if validation fails. Missing stores are harmless.
    pub fn delete(&self) -> io::Result<()> {
        let Some(owned_paths) = self.deletion_paths()? else {
            return Ok(());
        };
        for path in owned_paths {
            fs::remove_file(path)?;
        }
        match fs::remove_dir(&self.directory) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }

    /// Validate cleanup before deleting the owning transcript, without removing files.
    pub fn validate_deletion(&self) -> io::Result<()> {
        self.deletion_paths().map(|_| ())
    }

    fn deletion_paths(&self) -> io::Result<Option<Vec<PathBuf>>> {
        match self.verify_existing_dirs() {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        }
        let entries = match fs::read_dir(&self.directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let mut owned_paths = Vec::new();
        for entry in entries {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "unexpected archive directory entry",
                ));
            };
            if !entry.file_type()?.is_file() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "unexpected archive directory entry",
                ));
            }
            if let Some(handle) = name.strip_suffix(".json") {
                self.read(handle)?;
            } else if let Some(handle) = name
                .strip_prefix(".")
                .and_then(|value| value.strip_suffix(".tmp"))
            {
                let id = Uuid::parse_str(handle).map_err(|_| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        "unexpected archive temporary file",
                    )
                })?;
                if id.to_string() != handle {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "noncanonical archive temporary file",
                    ));
                }
            } else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "unexpected archive directory entry",
                ));
            }
            owned_paths.push(entry.path());
        }
        Ok(Some(owned_paths))
    }

    /// Return the validated local record path for trusted client-side display.
    pub fn record_path(&self, handle: &str) -> io::Result<PathBuf> {
        self.path_for_handle(handle)
    }

    fn verify_existing_dirs(&self) -> io::Result<()> {
        let parent = self
            .directory
            .parent()
            .ok_or_else(|| io::Error::other("archive directory has no parent"))?;
        verify_private_dir(parent)?;
        verify_private_dir(&self.directory)
    }

    fn path_for_handle(&self, handle: &str) -> io::Result<PathBuf> {
        let id = Uuid::parse_str(handle)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid archive handle"))?;
        if id.to_string() != handle {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "noncanonical archive handle",
            ));
        }
        Ok(self.directory.join(format!("{handle}.json")))
    }
}

fn create_private_dir(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)?;
    Ok(())
}

fn verify_private_dir(path: &Path) -> io::Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.file_type().is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "archive directory is not a real directory",
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o077 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "archive directory is accessible to other users",
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
