//! The `verify-bundle` attestation gate must fail *closed*.
//!
//! `scripts/ci-needs-guard.sh` exit 0 means "the caller must abort": either the
//! job declares `needs:`, or the job could not be located in the file at all.

mod common;

use std::path::Path;
use std::process::Command;

use common::{Dir, repo_path, text};

/// Run the guard against a workflow file. Returns (must_fail, combined output).
fn run_guard(file: &Path) -> (bool, String) {
    let out = Command::new("bash")
        .arg(repo_path("scripts/ci-needs-guard.sh"))
        .arg(file)
        .output()
        .expect("run the guard");
    (out.status.success(), text(&out))
}

#[test]
fn guard_aborts_on_needs_or_an_unlocatable_job() {
    const NEEDS: &str = "must not use needs";
    // (case, workflow, must_fail, expected reason)
    let cases = [
        (
            "clean",
            "jobs:\n  verify-bundle:\n    runs-on: ubuntu-latest\n  linux:\n    needs: [changes]\n",
            false,
            "",
        ),
        (
            "needs on the job",
            "jobs:\n  verify-bundle:\n    needs: [linux]\n    runs-on: ubuntu-latest\n",
            true,
            NEEDS,
        ),
        (
            "needs on another job",
            "jobs:\n  linux:\n    needs: [changes]\n  verify-bundle:\n    runs-on: ubuntu-latest\n",
            false,
            "",
        ),
        // The whole point of the fail-closed rewrite: a rename or move must not
        // silently disarm the gate.
        (
            "renamed job",
            "jobs:\n  attest-bundle:\n    runs-on: ubuntu-latest\n",
            true,
            "not defined in",
        ),
        (
            "crlf",
            "jobs:\r\n  verify-bundle:\r\n    needs: [linux]\r\n    runs-on: ubuntu-latest\r\n",
            true,
            NEEDS,
        ),
        (
            "quoted job key",
            "jobs:\n  \"verify-bundle\":\n    needs: [linux]\n",
            true,
            NEEDS,
        ),
        (
            "commented job key",
            "jobs:\n  verify-bundle: # attestation\n    needs: [linux]\n",
            true,
            NEEDS,
        ),
    ];
    let dir = Dir::new();
    for (case, yaml, want_fail, reason) in cases {
        let (must_fail, text) = run_guard(&dir.write("ci.yml", yaml));
        assert_eq!(must_fail, want_fail, "{case}: {text}");
        assert!(text.contains(reason), "{case}: unclear reason: {text}");
    }
    let (must_fail, text) = run_guard(&dir.0.join("missing.yml"));
    assert!(must_fail, "a missing workflow must abort: {text}");
}

#[test]
fn the_real_workflow_is_clean() {
    let (must_fail, text) = run_guard(&repo_path(".github/workflows/ci.yml"));
    assert!(!must_fail, "the shipped ci.yml must pass the guard: {text}");
}
