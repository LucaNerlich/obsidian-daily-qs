//! Poll today's daily note and emit JSON snapshots when it changes.

use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use chrono::{Local, NaiveDate};

use crate::config::{Vault, VaultError};
use crate::status::Snapshot;
use crate::todos::read_snapshot_filtered;

const POLL: Duration = Duration::from_secs(1);

/// Stream snapshots: one immediately, then whenever path/mtime/content changes.
pub fn watch(cli_vault: Option<PathBuf>, cli_archive: Option<String>, heading: Option<String>) {
    let mut last_key: Option<String> = None;
    loop {
        let snap = current_snapshot(cli_vault.clone(), cli_archive.clone(), heading.as_deref());
        let key = snapshot_key(&snap);
        if last_key.as_ref() != Some(&key) {
            if !emit(&snap) {
                return;
            }
            last_key = Some(key);
        }
        thread::sleep(POLL);
    }
}

pub fn current_snapshot(
    cli_vault: Option<PathBuf>,
    cli_archive: Option<String>,
    heading: Option<&str>,
) -> Snapshot {
    snapshot_for(
        Vault::resolve(cli_vault, cli_archive),
        Ok(None),
        |vault, d| read_snapshot_filtered(vault, d, heading),
    )
}

/// Run `f` on a resolved vault for `date` (today when `None`), turning any
/// failure into an error snapshot. Vault errors win over date errors.
pub fn snapshot_for(
    vault: Result<Vault, VaultError>,
    date: Result<Option<NaiveDate>, String>,
    f: impl FnOnce(&Vault, NaiveDate) -> Result<Snapshot, VaultError>,
) -> Snapshot {
    match (vault, date) {
        (Err(err), _) => err.into(),
        (_, Err(err)) => Snapshot::error_with_code(err, "io"),
        (Ok(vault), Ok(date)) => f(&vault, date.unwrap_or_else(|| Local::now().date_naive()))
            .unwrap_or_else(Snapshot::from),
    }
}

fn snapshot_key(snap: &Snapshot) -> String {
    let body = serde_json::to_string(snap).unwrap_or_default();
    if let (Some(path), Some(true)) = (snap.path.as_ref(), snap.exists) {
        let mtime = fs::metadata(path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let len = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        format!("ok:{path}:{mtime}:{len}:{body}")
    } else {
        body
    }
}

fn emit(snap: &Snapshot) -> bool {
    let line = serde_json::to_string(snap).expect("snapshot serializes");
    let mut out = io::stdout().lock();
    let mut broken = writeln!(out, "{line}").is_err();
    broken |= out.flush().is_err();
    !broken
}

#[cfg(test)]
mod tests {
    use super::*;
    fn snap_with_carry(carry: usize) -> Snapshot {
        Snapshot {
            carry_over_count: Some(carry),
            ..Snapshot::ok(
                "2026-08-21".into(),
                "/nonexistent/vault/Daily/2026-08-21.md".into(),
                true,
                Vec::new(),
            )
        }
    }

    #[test]
    fn key_changes_when_only_carry_over_count_changes() {
        assert_ne!(
            snapshot_key(&snap_with_carry(0)),
            snapshot_key(&snap_with_carry(3))
        );
        assert_eq!(
            snapshot_key(&snap_with_carry(2)),
            snapshot_key(&snap_with_carry(2))
        );
    }
}
