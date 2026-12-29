//! `verify-bundle` has a stale-tolerant and a strict mode (see AGENTS.md).
//!
//! These fixtures copy the real tree (scripts, src, the committed ELFs) and
//! only bend the fingerprint, so both modes are pinned end-to-end.

mod common;

use std::fs;
use std::path::Path;
use std::process::Command;

use common::{Dir, repo_path, text};

fn copy_recursive(from: &Path, to: &Path) {
    if from.is_dir() {
        fs::create_dir_all(to).unwrap();
        for entry in fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            copy_recursive(&entry.path(), &to.join(entry.file_name()));
        }
    } else {
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::copy(from, to).unwrap();
    }
}

/// A copy of the shipped tree with the bundle made stale: the fingerprint
/// covers every `src/*.rs` byte, so one appended comment is enough.
fn stale_fixture() -> Dir {
    let dir = Dir::new();
    for rel in [
        "omarchy",
        "scripts",
        "src",
        "Cargo.toml",
        "Cargo.lock",
        "rust-toolchain.toml",
        "manifest.json",
        ".github/workflows/ci.yml",
    ] {
        copy_recursive(&repo_path(rel), &dir.0.join(rel));
    }

    let lib = dir.0.join("src/lib.rs");
    let mut text = fs::read_to_string(&lib).unwrap();
    text.push_str("\n// fixture: makes the committed bundle stale\n");
    fs::write(&lib, text).unwrap();

    dir
}

struct Outcome {
    ok: bool,
    text: String,
}

fn run_verify(dir: &Dir, allow_stale: bool, skip_rebuild: bool) -> Outcome {
    let mut cmd = Command::new("bash");
    cmd.arg(dir.0.join("scripts/verify-bundle.sh"))
        .arg("x86_64-unknown-linux-musl")
        .current_dir(&dir.0);
    if allow_stale {
        cmd.env("VERIFY_BUNDLE_ALLOW_STALE", "1");
    }
    if skip_rebuild {
        cmd.env("VERIFY_BUNDLE_SKIP_REBUILD", "1");
    }
    let out = cmd.output().expect("run verify-bundle.sh");
    Outcome {
        ok: out.status.success(),
        text: text(&out),
    }
}

#[test]
fn a_stale_bundle_passes_in_stale_tolerant_mode() {
    let dir = stale_fixture();
    // Without VERIFY_BUNDLE_SKIP_REBUILD: staleness itself must skip the
    // rebuild, because a rebuild of the current source can only mismatch.
    let out = run_verify(&dir, true, false);
    assert!(out.ok, "stale-tolerant mode must pass: {}", out.text);
    assert!(
        out.text.contains("stale by design"),
        "the outcome must say why: {}",
        out.text
    );
    assert!(
        out.text.contains("rebuild skipped"),
        "the rebuild must be skipped: {}",
        out.text
    );
}

#[test]
fn the_inspect_only_ci_invocation_passes_and_reports_the_staleness() {
    let dir = stale_fixture();
    let out = run_verify(&dir, true, true);
    assert!(
        out.ok,
        "CI's stale-tolerant inspect must pass: {}",
        out.text
    );
    assert!(
        out.text.contains("stale by design"),
        "the outcome must say why: {}",
        out.text
    );
}

#[test]
fn strict_mode_still_refuses_a_stale_bundle() {
    let dir = stale_fixture();
    let out = run_verify(&dir, false, true);
    assert!(
        !out.ok,
        "strict mode must refuse a stale bundle: {}",
        out.text
    );
    assert!(
        out.text
            .contains("stale relative to the tracked Rust source"),
        "unclear reason: {}",
        out.text
    );
}
