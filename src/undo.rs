//! File-based single-slot undo for the last note mutation.

use std::fs;
use std::path::{Path, PathBuf};

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use crate::config::{Vault, VaultError};
use crate::vault_io::{path_inside_vault, write_atomic};

#[derive(Debug, Clone, Serialize, Deserialize)]
struct UndoRecord {
    vault: String,
    date: String,
    path: String,
    before: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct UndoFile {
    path: String,
    /// `None` means the file did not exist before the mutation, so undo
    /// deletes it again instead of restoring content.
    before: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct UndoRecordMulti {
    vault: String,
    date: String,
    files: Vec<UndoFile>,
}

fn undo_path() -> Result<PathBuf, VaultError> {
    if let Ok(override_path) = std::env::var("OBSIDIAN_DAILY_QS_UNDO_PATH") {
        let trimmed = override_path.trim();
        if !trimmed.is_empty() {
            return Ok(PathBuf::from(trimmed));
        }
    }
    Ok(
        cache_dir(std::env::var_os("XDG_CACHE_HOME"), std::env::var_os("HOME"))?
            .join("obsidian-daily-qs")
            .join("last-undo.json"),
    )
}

/// Pick the cache directory for the undo file.
///
/// Deliberately has **no** shared-directory fallback: the undo file holds the
/// previous contents of a note, so writing it into a world-writable location
/// (the old `/tmp` fallback) would expose vault text and let another local user
/// pre-plant a symlink for the write to follow. A missing HOME is an error, not
/// a reason to guess a location.
fn cache_dir(
    xdg_cache_home: Option<std::ffi::OsString>,
    home: Option<std::ffi::OsString>,
) -> Result<PathBuf, VaultError> {
    // A set-but-empty or relative value must not be used: `PathBuf::from("")`
    // would make the undo file relative to the process CWD, which can be a
    // shared directory — the exposure this module exists to avoid. The XDG
    // spec requires an absolute path for `XDG_CACHE_HOME`.
    let usable = |value: std::ffi::OsString| {
        let path = PathBuf::from(value);
        (!path.as_os_str().is_empty() && path.is_absolute()).then_some(path)
    };
    xdg_cache_home
        .and_then(usable)
        .or_else(|| home.and_then(usable).map(|h| h.join(".cache")))
        .ok_or_else(|| {
            VaultError::Io("cannot locate the undo cache: set HOME or XDG_CACHE_HOME".into())
        })
}

/// Create a directory tree owner-only (0700) on Unix. The undo file itself is
/// already created 0600; this keeps the directory that holds it private too.
fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    // `mode` applies only when the directory is created. A pre-existing cache
    // directory — from an older version, a root-run tool, or another local user
    // — keeps its loose mode otherwise, which would let someone replace the
    // undo file (the enabler for the symlink case in `write_undo_file`).
    // Tighten the leaf only, never recursively, so `~/.cache` itself is left
    // alone; a foreign-owned directory now fails with a clear `EPERM`.
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
}

/// Single-slot undo store backed by one JSON file.
///
/// The same interface serves the production cache file and an explicit test
/// file: path resolution plus the owner-only permission and symlink defenses
/// live inside this module, so callers never branch on the transport.
#[derive(Debug, Clone)]
pub struct UndoStore {
    /// `None` resolves the env override / XDG cache at use time, so read-only
    /// commands never require HOME and the error surfaces when a record is
    /// actually written or read.
    dest: Option<PathBuf>,
}

impl UndoStore {
    /// Production store: `OBSIDIAN_DAILY_QS_UNDO_PATH` override or XDG cache.
    pub fn from_env() -> Self {
        Self { dest: None }
    }

    /// Explicit-file store (tests, or callers needing an isolated slot).
    pub fn at(dest: &Path) -> Self {
        Self {
            dest: Some(dest.to_path_buf()),
        }
    }

    fn dest(&self) -> Result<PathBuf, VaultError> {
        match &self.dest {
            Some(path) => Ok(path.clone()),
            None => undo_path(),
        }
    }

    /// Prepare the directory for the resolved destination. The managed
    /// env/cache store hardens its directory to 0700; an explicit `at()` path
    /// may live in a caller-owned shared directory, so only the file itself is
    /// restricted (0600) and the parent is created if missing.
    fn prepare_parent(dest: &Path, managed: bool) -> Result<(), VaultError> {
        let Some(parent) = dest.parent() else {
            return Ok(());
        };
        if parent.as_os_str().is_empty() {
            return Ok(());
        }
        if managed {
            create_private_dir(parent).map_err(|e| {
                VaultError::Io(format!(
                    "failed to secure undo dir {}: {e}",
                    parent.display()
                ))
            })
        } else {
            fs::create_dir_all(parent).map_err(|e| {
                VaultError::Io(format!(
                    "failed to create undo dir {}: {e}",
                    parent.display()
                ))
            })
        }
    }

    pub fn record_before(
        &self,
        vault: &Vault,
        date: NaiveDate,
        path: &Path,
        before: &str,
    ) -> Result<(), VaultError> {
        self.record_before_multi(vault, date, &[(path, Some(before))])
    }

    /// Record the pre-mutation content of several notes (e.g. defer touches
    /// tomorrow and today) so a single `undo` restores all of them. A `None`
    /// `before` records that the file did not exist, so undo deletes it.
    pub fn record_before_multi(
        &self,
        vault: &Vault,
        date: NaiveDate,
        files: &[(&Path, Option<&str>)],
    ) -> Result<(), VaultError> {
        let managed = self.dest.is_none();
        let dest = self.dest()?;
        Self::prepare_parent(&dest, managed)?;
        let record = UndoRecordMulti {
            vault: vault.root().display().to_string(),
            date: date.format("%Y-%m-%d").to_string(),
            files: files
                .iter()
                .map(|(path, before)| UndoFile {
                    path: path.display().to_string(),
                    before: before.map(|s| s.to_string()),
                })
                .collect(),
        };
        let json = serde_json::to_string_pretty(&record)
            .map_err(|e| VaultError::Io(format!("failed to serialize undo: {e}")))?;
        write_undo_file(&dest, &json)
            .map_err(|e| VaultError::Io(format!("failed to write undo {}: {e}", dest.display())))?;

        // The undo file holds the previous note contents (the user's daily
        // todos). Restrict it to the owner so another local user cannot read it
        // through a world-traversable cache directory.
        if let Err(e) = restrict_undo_permissions(&dest) {
            let _ = fs::remove_file(&dest);
            return Err(VaultError::Io(format!(
                "failed to secure undo {}: {e}",
                dest.display()
            )));
        }
        Ok(())
    }

    /// Drop any pending undo record (used when a multi-note mutation fails
    /// after recording `before` states but rolls everything back).
    pub fn discard(&self) {
        if let Ok(dest) = self.dest() {
            let _ = fs::remove_file(dest);
        }
    }

    /// Restore every recorded file and remove the record; returns the date the
    /// undone mutation belonged to.
    pub fn undo(&self, vault: &Vault) -> Result<NaiveDate, VaultError> {
        let dest = self.dest()?;
        if !dest.exists() {
            return Err(VaultError::Io("nothing to undo".into()));
        }
        let raw = fs::read_to_string(&dest)
            .map_err(|e| VaultError::Io(format!("failed to read undo {}: {e}", dest.display())))?;
        // Current format covers multi-note mutations like defer; otherwise fall
        // back to the legacy single-file record.
        let record = match serde_json::from_str::<UndoRecordMulti>(&raw) {
            Ok(record) if !record.files.is_empty() => record,
            _ => {
                let legacy: UndoRecord = serde_json::from_str(&raw)
                    .map_err(|e| VaultError::Io(format!("failed to parse undo: {e}")))?;
                UndoRecordMulti {
                    vault: legacy.vault,
                    date: legacy.date,
                    files: vec![UndoFile {
                        path: legacy.path,
                        before: Some(legacy.before),
                    }],
                }
            }
        };
        if record.vault != vault.root().display().to_string() {
            return Err(VaultError::Io(
                "undo record is for a different vault; refusing to restore".into(),
            ));
        }
        let date = NaiveDate::parse_from_str(&record.date, "%Y-%m-%d")
            .map_err(|_| VaultError::Io(format!("invalid undo date {}", record.date)))?;
        for file in &record.files {
            let path = PathBuf::from(&file.path);
            match &file.before {
                Some(before) => write_atomic(vault.root(), &path, before)?,
                None => {
                    // File was created by the undone mutation; remove it again,
                    // but only when it is safely inside the vault.
                    if path.exists() && path_inside_vault(vault.root(), &path) {
                        let _ = fs::remove_file(&path);
                    }
                }
            }
        }
        let _ = fs::remove_file(&dest);
        Ok(date)
    }
}

/// Create the undo file owner-only (0600).
fn write_undo_file(dest: &Path, json: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;

    // Never write through a symlink: `remove_file` unlinks one rather than
    // following it, so a pre-planted `last-undo.json -> victim` is removed
    // instead of being written through (which `create(true).truncate(true)` did
    // here, and the follow-up chmod followed it too). The remaining
    // check-then-open window needs write access to this file's directory, which
    // `create_private_dir` keeps owner-only — that is why the two go together.
    //
    // Unlike `create_new`, `create(true).truncate(true)` tolerates replacement
    // races on the single shared slot (several mutations, or test threads, can
    // write it concurrently) instead of failing one of them.
    if let Ok(meta) = fs::symlink_metadata(dest)
        && meta.file_type().is_symlink()
    {
        fs::remove_file(dest)?;
    }
    fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(dest)
        .and_then(|mut f| f.write_all(json.as_bytes()))
}

/// Lock down the undo file's permissions to owner-only on Unix. `write_undo_file`
/// creates the file 0600, but an existing undo file from a previous version (or a
/// reused path) may be 0644 — `set_permissions` ensures the restriction regardless
/// of how the file was created.
fn restrict_undo_permissions(dest: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(dest, fs::Permissions::from_mode(0o600))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{TestVault, day};
    use std::os::unix::fs::PermissionsExt;

    const TODAY: &str = "Daily/2026-08-20.md";
    const TOMORROW: &str = "Daily/2026-08-21.md";

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn undo_cache_needs_home_or_xdg_cache_home() {
        // No shared-directory fallback: a missing HOME must be an error, not a
        // write into a world-writable location that holds note contents.
        let err = cache_dir(None, None).unwrap_err();
        assert!(err.to_string().contains("HOME or XDG_CACHE_HOME"));

        assert_eq!(
            cache_dir(Some(std::ffi::OsString::from("/xdg")), None).unwrap(),
            PathBuf::from("/xdg")
        );
        assert_eq!(
            cache_dir(None, Some(std::ffi::OsString::from("/home/u"))).unwrap(),
            PathBuf::from("/home/u/.cache")
        );
    }

    #[test]
    fn undo_cache_dir_is_owner_only() {
        let dir = TestVault::new();
        let nested = dir.root.join("a/b");
        create_private_dir(&nested).unwrap();
        assert_eq!(
            mode(&nested),
            0o700,
            "undo cache dir must not be readable by others"
        );
    }

    fn record_secret(vault: &TestVault, undo_file: &Path) {
        let note_path = vault.root.join("2026-08-20.md");
        UndoStore::at(undo_file)
            .record_before_multi(vault, day(20), &[(&note_path, Some("- [ ] secret\n"))])
            .unwrap();
    }

    #[test]
    fn undo_file_is_owner_only() {
        let vault = TestVault::new();
        let undo_file = vault.root.join("undo.json");
        record_secret(&vault, &undo_file);
        assert_eq!(mode(&undo_file), 0o600, "undo file should be owner-only");
    }

    #[test]
    fn explicit_store_leaves_parent_permissions_alone() {
        let vault = TestVault::new();
        fs::set_permissions(&vault.root, fs::Permissions::from_mode(0o755)).unwrap();
        let undo_file = vault.root.join("undo.json");
        record_secret(&vault, &undo_file);
        assert_eq!(mode(&vault.root), 0o755);
        assert_eq!(mode(&undo_file), 0o600);
    }

    #[test]
    fn restricts_existing_world_readable_undo_file() {
        let vault = TestVault::new();
        // Simulate a pre-existing undo file from a previous version that was
        // created world-readable (0644).
        let undo_file = vault.write("undo.json", "{}");
        fs::set_permissions(&undo_file, fs::Permissions::from_mode(0o644)).unwrap();
        record_secret(&vault, &undo_file);
        assert_eq!(
            mode(&undo_file),
            0o600,
            "pre-existing undo file should be restricted to 0600"
        );
    }

    fn defer_later(vault: &TestVault) -> PathBuf {
        let undo_file = vault.root.join("undo.json");
        crate::todos::defer_todo_with(
            vault,
            day(20),
            2,
            Some("later"),
            false,
            None,
            &UndoStore::at(&undo_file),
        )
        .unwrap();
        undo_file
    }

    #[test]
    fn defer_undo_restores_both_notes() {
        let vault = TestVault::daily("Daily");
        vault.write(TODAY, "- [ ] keep\n- [ ] later\n");
        vault.write(TOMORROW, "# 2026-08-21\n");

        let undo_file = defer_later(&vault);
        assert_eq!(vault.read(TODAY), "- [ ] keep\n");
        assert!(vault.read(TOMORROW).contains("- [ ] later"));

        UndoStore::at(&undo_file).undo(&vault).unwrap();
        assert_eq!(vault.read(TODAY), "- [ ] keep\n- [ ] later\n");
        assert_eq!(vault.read(TOMORROW), "# 2026-08-21\n");
    }

    #[test]
    fn defer_undo_deletes_created_tomorrow_note() {
        let vault = TestVault::daily("Daily");
        vault.write(TODAY, "- [ ] keep\n- [ ] later\n");
        let tomorrow = vault.root.join(TOMORROW);
        assert!(!tomorrow.exists());

        let undo_file = defer_later(&vault);
        assert!(tomorrow.exists());

        UndoStore::at(&undo_file).undo(&vault).unwrap();
        assert_eq!(vault.read(TODAY), "- [ ] keep\n- [ ] later\n");
        assert!(
            !tomorrow.exists(),
            "undo of a defer that created tomorrow's note should delete it again"
        );
    }

    #[test]
    fn undo_restores_legacy_single_file_record() {
        let vault = TestVault::new();
        let note = vault.write("2026-08-20.md", "- [ ] changed\n");
        let legacy = serde_json::json!({
            "vault": vault.root.display().to_string(),
            "date": "2026-08-20",
            "path": note.display().to_string(),
            "before": "- [ ] original\n",
        });
        let undo_file = vault.write("undo.json", &serde_json::to_string_pretty(&legacy).unwrap());
        UndoStore::at(&undo_file).undo(&vault).unwrap();
        assert_eq!(vault.read("2026-08-20.md"), "- [ ] original\n");
        assert!(!undo_file.exists());
    }
}
