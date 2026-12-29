//! Shared temp-vault fixture for unit tests.

use std::fs;
use std::ops::Deref;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use chrono::NaiveDate;

use crate::config::Vault;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// A unique temp directory used as a vault root and removed on drop.
pub struct TestVault(Vault);

impl Deref for TestVault {
    type Target = Vault;
    fn deref(&self) -> &Vault {
        &self.0
    }
}

impl Drop for TestVault {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0.root);
    }
}

impl TestVault {
    pub fn new() -> Self {
        let n = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("obsidian-daily-qs-test-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Self(Vault {
            root,
            archive: None,
        })
    }

    /// Vault whose daily notes live in `folder` as `YYYY-MM-DD.md`.
    pub fn daily(folder: &str) -> Self {
        let vault = Self::new();
        vault.settings(&format!(r#"{{"folder":"{folder}","format":"YYYY-MM-DD"}}"#));
        vault
    }

    pub fn with_archive(mut self, pattern: &str) -> Self {
        self.0.archive = Some(pattern.into());
        self
    }

    pub fn settings(&self, json: &str) {
        self.write(".obsidian/daily-notes.json", json);
    }

    pub fn write(&self, rel: &str, body: &str) -> PathBuf {
        let path = self.root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, body).unwrap();
        path
    }

    pub fn read(&self, rel: &str) -> String {
        fs::read_to_string(self.root.join(rel)).unwrap()
    }
}

pub fn day(d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 8, d).unwrap()
}
