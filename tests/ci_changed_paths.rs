//! `scripts/ci-changed-paths.sh` decides which CI jobs run (`rust`) and
//! whether the committed bundle must be fresh (`bundle`). The fail-closed half
//! matters: whenever the diff base cannot be resolved the answer must be
//! `true` for both, because a silent `false` would skip the Rust tests or
//! disarm the bundle attestation.

mod common;

use std::process::Command;

use common::{Dir, repo_path};

fn git(dir: &Dir, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(&dir.0)
        .output()
        .expect("run git");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn commit(dir: &Dir, message: &str) -> String {
    git(dir, &["add", "-A"]);
    git(
        dir,
        &[
            "-c",
            "user.email=test@example.com",
            "-c",
            "user.name=test",
            "commit",
            "-q",
            "-m",
            message,
        ],
    );
    git(dir, &["rev-parse", "HEAD"])
}

/// A tiny repo: docs-only commit, then a Rust commit, then a bundle commit.
fn repo() -> (Dir, String, String, String) {
    let dir = Dir::new();
    git(&dir, &["init", "-q"]);

    dir.write("docs/NOTES.md", "notes\n");
    let docs = commit(&dir, "docs");

    dir.write("src/lib.rs", "pub fn f() {}\n");
    let rust = commit(&dir, "rust");

    dir.write("omarchy/bin/obsidian-daily-qs-x86_64", "elf\n");
    let bundle = commit(&dir, "bundle");

    (dir, docs, rust, bundle)
}

fn run(dir: &Dir, event: &str, pr_base: &str, push_before: &str, head: &str) -> (String, String) {
    let out = Command::new("bash")
        .arg(repo_path("scripts/ci-changed-paths.sh"))
        .args([event, pr_base, push_before, head])
        .current_dir(&dir.0)
        .output()
        .expect("run ci-changed-paths.sh");
    assert!(
        out.status.success(),
        "ci-changed-paths.sh failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let flag = |key: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix(key))
            .unwrap_or_else(|| panic!("missing {key} in output: {text}"))
            .to_string()
    };
    (flag("rust="), flag("bundle="))
}

#[test]
fn changed_paths_decide_rust_jobs_and_bundle_freshness() {
    let (dir, docs, rust, bundle) = repo();
    let zeros = "0000000000000000000000000000000000000000";
    let dead = "deadbeefdeadbeefdeadbeefdeadbeefdeadbeef";
    // (case, event, pr base, push before, head, rust, bundle)
    let cases = [
        (
            "rust change",
            "pull_request",
            &docs[..],
            "",
            &rust,
            "true",
            "false",
        ),
        // The bundle also matches the `rust` pattern: verify-bundle is not gated
        // on it, but the Rust jobs should run when only omarchy/bin/ changed too.
        (
            "bundle change",
            "pull_request",
            &rust,
            "",
            &bundle,
            "true",
            "true",
        ),
        ("push event", "push", "", &rust, &bundle, "true", "true"),
        (
            "docs only",
            "pull_request",
            &docs,
            "",
            &docs,
            "false",
            "false",
        ),
        (
            "unresolvable push base",
            "push",
            "",
            zeros,
            &bundle,
            "true",
            "true",
        ),
        (
            "unresolvable pr base",
            "pull_request",
            dead,
            "",
            &bundle,
            "true",
            "true",
        ),
        (
            "workflow_dispatch",
            "workflow_dispatch",
            "",
            "",
            &bundle,
            "true",
            "true",
        ),
    ];
    for (case, event, pr_base, before, head, want_rust, want_bundle) in cases {
        let (r, b) = run(&dir, event, pr_base, before, head);
        assert_eq!((r.as_str(), b.as_str()), (want_rust, want_bundle), "{case}");
    }
}
