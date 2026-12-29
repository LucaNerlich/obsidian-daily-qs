//! Where the undo file is written is a privacy property: it holds the previous
//! contents of a note. These tests drive the real binary — the cache logic is
//! only reachable through it — with a controlled environment, so a regression
//! that writes into a shared or attacker-reachable location fails a test rather
//! than only a review.

mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use common::{Dir, cli, json, run};

/// Run `add` with only the given environment, from `dir` as the working
/// directory. `env_clear` removes HOME/XDG_CACHE_HOME entirely.
fn add_in(dir: &Path, set: &[(&str, &str)]) -> serde_json::Value {
    let vault = dir.join("vault");
    fs::create_dir_all(&vault).unwrap();
    let mut cmd = cli(&[
        "--vault",
        vault.to_str().unwrap(),
        "add",
        "--date",
        "2026-10-04",
        "--stdin",
    ]);
    cmd.current_dir(dir).env_clear().envs(set.iter().copied());
    json(&run(&mut cmd, Some(r#"{"text":"private todo"}"#)))
}

fn cache_file(home: &Path) -> PathBuf {
    home.join(".cache")
        .join("obsidian-daily-qs")
        .join("last-undo.json")
}

#[test]
fn no_home_writes_nothing_to_the_working_directory() {
    let dir = Dir::new();
    let snap = add_in(&dir.0, &[]);
    assert_eq!(snap["state"], "error");
    assert!(
        snap["error"]
            .as_str()
            .unwrap()
            .contains("HOME or XDG_CACHE_HOME"),
        "unexpected error: {}",
        snap["error"]
    );
    assert!(
        !dir.0.join("obsidian-daily-qs").exists(),
        "the undo file must never be written relative to the CWD"
    );
    assert!(!dir.0.join(".cache").exists());
}

#[test]
fn empty_xdg_cache_home_falls_back_to_home_instead_of_the_cwd() {
    let dir = Dir::new();
    let home = dir.0.join("home");
    fs::create_dir_all(&home).unwrap();
    let snap = add_in(
        &dir.0,
        &[("XDG_CACHE_HOME", ""), ("HOME", home.to_str().unwrap())],
    );
    assert_eq!(snap["state"], "ok", "{snap}");
    assert!(
        cache_file(&home).is_file(),
        "the undo file should have landed under $HOME/.cache"
    );
    assert!(
        !dir.0.join("obsidian-daily-qs").exists(),
        "an empty XDG_CACHE_HOME must not mean the CWD"
    );
}

#[test]
fn a_planted_symlink_is_not_written_through() {
    let dir = Dir::new();
    let home = dir.0.join("home");
    let cache = home.join(".cache").join("obsidian-daily-qs");
    fs::create_dir_all(&cache).unwrap();
    let victim = dir.write("victim.txt", "important\n");
    std::os::unix::fs::symlink(&victim, cache.join("last-undo.json")).unwrap();

    let snap = add_in(&dir.0, &[("HOME", home.to_str().unwrap())]);
    assert_eq!(snap["state"], "ok", "{snap}");

    assert_eq!(
        fs::read_to_string(&victim).unwrap(),
        "important\n",
        "the write followed a planted symlink out of the cache directory"
    );
    let meta = fs::symlink_metadata(cache.join("last-undo.json")).unwrap();
    assert!(
        meta.file_type().is_file(),
        "the slot should be a regular file after the write"
    );
}

#[test]
fn a_loose_cache_directory_is_tightened() {
    let dir = Dir::new();
    let home = dir.0.join("home");
    let cache = home.join(".cache").join("obsidian-daily-qs");
    fs::create_dir_all(&cache).unwrap();
    fs::set_permissions(&cache, fs::Permissions::from_mode(0o777)).unwrap();

    let snap = add_in(&dir.0, &[("HOME", home.to_str().unwrap())]);
    assert_eq!(snap["state"], "ok", "{snap}");

    let mode = fs::metadata(&cache).unwrap().permissions().mode() & 0o777;
    assert_eq!(
        mode, 0o700,
        "a pre-existing cache directory must be tightened, not trusted"
    );
    let file_mode = fs::metadata(cache_file(&home))
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(file_mode, 0o600);
}
