//! Confined vault filesystem module: containment checks, directory creation,
//! and atomic owner-only note replacement.

use std::fs;
use std::path::{Path, PathBuf};

use crate::config::VaultError;

fn canonical_root(vault_root: &Path) -> Result<PathBuf, VaultError> {
    vault_root.canonicalize().map_err(|e| {
        VaultError::Io(format!(
            "failed to resolve vault root {}: {e}",
            vault_root.display()
        ))
    })
}

fn nearest_existing(path: &Path) -> Option<&Path> {
    path.ancestors().find(|a| a.exists())
}

/// Construction-time guard used by `config::Vault::note_path`.
pub(crate) fn ensure_under_root(root: &Path, path: &Path) -> Result<(), VaultError> {
    // Construction-time guard: paths are built from the vault root with `..`
    // rejected, so a component-wise prefix check must hold. For paths that
    // already exist this also resolves symlinks (including a symlinked root
    // or daily-notes folder) and verifies the real location, so reads cannot
    // be redirected outside the vault. Write paths re-verify the resolved
    // target at the filesystem operation in `write_atomic`, where it is
    // race-free.
    if !path.starts_with(root) {
        return Err(VaultError::Io(format!(
            "resolved path escapes vault root: {}",
            path.display()
        )));
    }
    if let (Ok(real), Ok(real_root)) = (path.canonicalize(), root.canonicalize())
        && !real.starts_with(&real_root)
    {
        return Err(VaultError::Io(format!(
            "resolved path escapes vault root: {} resolves to {}",
            path.display(),
            real.display()
        )));
    }
    Ok(())
}

/// Create `dir` and any missing parents after verifying its existing
/// ancestors stay inside the vault.
///
/// The nearest existing ancestor is canonicalized first, so a symlinked
/// daily-notes folder with a nested date format cannot cause directory
/// creation outside the vault: only plain, not-yet-existing directories are
/// created on top of the verified location.
pub(crate) fn create_dir_all_in_vault(vault_root: &Path, dir: &Path) -> Result<(), VaultError> {
    let root = canonical_root(vault_root)?;
    let anchor = nearest_existing(dir)
        .ok_or_else(|| VaultError::Io(format!("no existing parent of {}", dir.display())))?;
    let real_anchor = anchor
        .canonicalize()
        .map_err(|e| VaultError::Io(format!("failed to resolve {}: {e}", anchor.display())))?;
    if !real_anchor.starts_with(&root) {
        return Err(VaultError::Io(format!(
            "refusing to create directories outside the vault: {} resolves to {}",
            anchor.display(),
            real_anchor.display()
        )));
    }
    fs::create_dir_all(dir)
        .map_err(|e| VaultError::Io(format!("failed to create {}: {e}", dir.display())))
}

/// Resolve the note's real location and verify it stays inside the vault.
///
/// The parent directory is canonicalized so a symlinked daily-notes folder is
/// followed to its real location; anything outside the (canonicalized) vault
/// root is refused. An existing note may itself be a symlink — if its target
/// lies inside the vault it is written through, otherwise the write is
/// refused.
fn resolve_note_target(vault_root: &Path, path: &Path) -> Result<PathBuf, VaultError> {
    let root = canonical_root(vault_root)?;
    let parent = path
        .parent()
        .ok_or_else(|| VaultError::Io(format!("note path has no parent: {}", path.display())))?;
    let real_parent = parent
        .canonicalize()
        .map_err(|e| VaultError::Io(format!("failed to resolve {}: {e}", parent.display())))?;
    if !real_parent.starts_with(&root) {
        return Err(VaultError::Io(format!(
            "refusing to write outside the vault: {} resolves to {}",
            parent.display(),
            real_parent.display()
        )));
    }
    let name = path
        .file_name()
        .ok_or_else(|| VaultError::Io(format!("note path has no file name: {}", path.display())))?;
    let resolved = real_parent.join(name);
    // A missing note is created at the already-verified parent; a note that
    // resolves through symlinks must end up inside the vault.
    match fs::canonicalize(&resolved) {
        Ok(real) if real.starts_with(&root) => Ok(real),
        Ok(real) => Err(VaultError::Io(format!(
            "refusing to write outside the vault: {} resolves to {}",
            path.display(),
            real.display()
        ))),
        Err(_) => Ok(resolved),
    }
}

/// True when `path` (or its nearest existing ancestor) canonicalizes to a
/// location inside the canonicalized vault root. Used before deleting a file
/// that an undone mutation created, so a tampered undo record cannot cause a
/// delete outside the vault.
pub(crate) fn path_inside_vault(vault_root: &Path, path: &Path) -> bool {
    let Ok(root) = vault_root.canonicalize() else {
        return false;
    };
    // The file itself may be the path to delete; fall back to the nearest
    // existing ancestor for canonicalization.
    nearest_existing(path)
        .and_then(|a| a.canonicalize().ok())
        .is_some_and(|real| real.starts_with(&root))
}

/// Unpredictable sibling of `target`: same directory so the final rename
/// stays atomic, random suffix so a pre-created path cannot collide.
fn temp_path_for(target: &Path) -> PathBuf {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let mut name = target
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    name.push(format!(
        ".tmp-obsidian-daily-qs-{}-{nonce}",
        std::process::id()
    ));
    target.with_file_name(name)
}

/// Mode for the sibling temp file used by [`write_atomic`].
///
/// Must match an existing note (so a 0600 vault file is never briefly
/// recreated world-readable under umask 022) and default to owner-only for
/// new notes. Applied at `open` time — before any content is written.
pub(crate) fn atomic_temp_mode(target: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(target)
        .map(|m| m.permissions().mode() & 0o777)
        .unwrap_or(0o600)
}

pub(crate) fn write_atomic(
    vault_root: &Path,
    path: &Path,
    content: &str,
) -> Result<(), VaultError> {
    let target = resolve_note_target(vault_root, path)?;
    let tmp = temp_path_for(&target);
    let write_result = (|| {
        // `create_new` is O_CREAT|O_EXCL: it fails if anything — including a
        // symlink — already sits at the temp path, so a pre-created link
        // cannot redirect this write. The parent was canonicalized above, so
        // the temp file cannot escape through a symlinked directory either.
        //
        // On Unix, set the create mode before writing so vault content is
        // never briefly readable under a looser umask default (#7777).
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(atomic_temp_mode(&target))
            .open(&tmp)
            .map_err(|e| VaultError::Io(format!("failed to create {}: {e}", tmp.display())))?;
        file.write_all(content.as_bytes())
            .map_err(|e| VaultError::Io(format!("failed to write {}: {e}", tmp.display())))?;
        file.sync_all()
            .map_err(|e| VaultError::Io(format!("failed to sync {}: {e}", tmp.display())))?;
        Ok(())
    })();
    if let Err(err) = write_result {
        // Never leave an orphaned temp file behind in the vault.
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    // Re-apply the existing note's permissions after create (umask can clear
    // bits from OpenOptions::mode). New notes keep the owner-only create mode.
    if let Ok(meta) = fs::metadata(&target) {
        let _ = fs::set_permissions(&tmp, meta.permissions());
    }
    fs::rename(&tmp, &target).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        VaultError::Io(format!("failed to replace {}: {e}", target.display()))
    })?;
    Ok(())
}
