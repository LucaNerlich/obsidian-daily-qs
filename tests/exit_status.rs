//! One-shot commands must report failure through the process status, not only
//! in the JSON body. `cmd || fallback`, CI steps and shell wrappers otherwise
//! treat a failed mutation as success — but a reader that closes the pipe early
//! consumed what it asked for and must not be reported as a failure.

mod common;

use std::fs;
use std::io::Write;
use std::process::Stdio;

use common::{Dir, json, run};

#[test]
fn success_snapshot_exits_zero() {
    let dir = Dir::new();
    let out = run(&mut dir.cli(&["status"]), None);
    assert_eq!(json(&out)["state"], "ok");
    assert!(out.status.success(), "status={:?}", out.status);
}

#[test]
fn error_snapshot_exits_non_zero() {
    let dir = Dir::new();
    // A fresh vault has no undo record, so the command returns an error
    // snapshot. `OBSIDIAN_DAILY_QS_UNDO_PATH` is cleared so the developer's own
    // undo file is never read.
    let out = run(
        dir.cli(&["undo"]).env_remove("OBSIDIAN_DAILY_QS_UNDO_PATH"),
        None,
    );
    assert_eq!(json(&out)["state"], "error");
    assert!(
        !out.status.success(),
        "an error snapshot must not exit 0 (status={:?})",
        out.status
    );
}

#[test]
fn a_closed_stdout_reports_success_and_does_not_panic() {
    let dir = Dir::new();
    let mut child = dir
        .cli(&["add", "--date", "2026-10-04", "--stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // Close the read end before the child can write, then release it, so the
    // write deterministically fails with EPIPE rather than racing.
    let mut stdin = child.stdin.take().unwrap();
    drop(child.stdout.take());
    stdin.write_all(br#"{"text":"x"}"#).unwrap();
    drop(stdin);
    let out = child.wait_with_output().unwrap();

    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !stderr.contains("panicked"),
        "closed stdout must not panic: {stderr}"
    );
    assert!(
        out.status.success(),
        "a reader that closed early is not a failure: {:?}",
        out.status
    );
}

/// A write that genuinely fails to reach the caller must be reported. `/dev/full`
/// is Linux-only, and CI runs the tests on Linux.
#[cfg(target_os = "linux")]
#[test]
fn a_failed_write_exits_non_zero() {
    let dir = Dir::new();
    let sink = fs::File::create("/dev/full").unwrap();
    let status = dir
        .cli(&["status"])
        .stdout(sink)
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(
        !status.success(),
        "output that did not reach the caller must not exit 0"
    );
}
