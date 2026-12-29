//! Shared temp-dir fixture and CLI runner for integration tests.
#![allow(dead_code)]

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::Value;

pub const BIN: &str = env!("CARGO_BIN_EXE_obsidian-daily-qs");

static SEQ: AtomicU64 = AtomicU64::new(0);

/// A unique temp directory, removed on drop.
pub struct Dir(pub PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Dir {
    pub fn new() -> Self {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("obsidian-it-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    /// Vault whose daily notes live in `folder` as `YYYY-MM-DD.md`.
    pub fn vault(folder: &str) -> Self {
        let dir = Self::new();
        dir.write(
            ".obsidian/daily-notes.json",
            &format!(r#"{{"folder":"{folder}","format":"YYYY-MM-DD"}}"#),
        );
        dir
    }

    pub fn path(&self) -> &str {
        self.0.to_str().unwrap()
    }

    pub fn write(&self, rel: &str, body: &str) -> PathBuf {
        let path = self.0.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, body).unwrap();
        path
    }

    pub fn read(&self, rel: &str) -> String {
        fs::read_to_string(self.0.join(rel)).unwrap()
    }

    /// The backend with `--vault` pointing at this directory.
    pub fn cli(&self, args: &[&str]) -> Command {
        let mut cmd = cli(&["--vault", self.path()]);
        cmd.args(args);
        cmd
    }
}

/// The backend with no vault in the environment.
pub fn cli(args: &[&str]) -> Command {
    let mut cmd = Command::new(BIN);
    cmd.args(args).env_remove("OBSIDIAN_VAULT_ROOT");
    cmd
}

/// Run `cmd` to completion, optionally feeding `stdin`.
pub fn run(cmd: &mut Command, stdin: Option<&str>) -> Output {
    let mut child = cmd
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if let Some(payload) = stdin {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(payload.as_bytes())
            .unwrap();
    }
    child.wait_with_output().unwrap()
}

pub fn json(out: &Output) -> Value {
    serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|e| panic!("no JSON on stdout: {e} / {out:?}"))
}

/// Run and parse a command that must succeed.
pub fn ok(cmd: &mut Command, stdin: Option<&str>) -> Value {
    let out = run(cmd, stdin);
    assert!(out.status.success(), "{}", text(&out));
    json(&out)
}

pub fn text(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

pub fn repo_path(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(rel)
}
