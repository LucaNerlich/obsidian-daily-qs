//! The vault root (and archive pattern) can travel on stdin (#102).
//!
//! No `--vault` on argv and no `OBSIDIAN_VAULT_ROOT` in the environment: the
//! vault arrives only in the payload.

mod common;

use std::io::{BufRead, Write};
use std::process::{ExitStatus, Stdio};
use std::time::Duration;

use common::{Dir, cli, json, run, text};
use serde_json::Value;

/// Run the backend with no vault on argv and no vault in the environment: the
/// payload is the only source. Returns (status, parsed stdout, output).
fn run_with_payload(args: &[&str], payload: &str) -> (ExitStatus, Value, String) {
    let out = run(&mut cli(args), Some(payload));
    let snap = serde_json::from_slice(&out.stdout).unwrap_or(Value::Null);
    (out.status, snap, text(&out))
}

fn payload(vault: &Dir) -> String {
    format!(r#"{{"vault":{}}}"#, serde_json::json!(vault.0))
}

#[test]
fn status_resolves_the_vault_from_stdin() {
    let vault = Dir::vault("dailies");
    vault.write(
        "dailies/2026-10-15.md",
        "# 2026-10-15\n\n## Todos\n- [ ] ship it\n",
    );

    let payload = payload(&vault);
    let (status, snap, stderr) =
        run_with_payload(&["status", "--date", "2026-10-15", "--stdin"], &payload);

    assert!(status.success(), "stderr={stderr} stdout={snap}");
    assert_eq!(snap["state"], "ok");
    assert_eq!(snap["openCount"], 1);
    assert!(
        snap["path"]
            .as_str()
            .unwrap()
            .starts_with(vault.0.to_str().unwrap()),
        "resolved the wrong vault: {}",
        snap["path"]
    );
}

#[test]
fn week_resolves_the_vault_from_stdin() {
    let vault = Dir::vault("dailies");
    vault.write(
        "dailies/2026-10-15.md",
        "# 2026-10-15\n\n## Todos\n- [ ] ship it\n- [x] done\n",
    );

    let payload = payload(&vault);
    let (status, snap, stderr) =
        run_with_payload(&["week", "--date", "2026-10-15", "--stdin"], &payload);

    assert!(status.success(), "stderr={stderr}");
    assert_eq!(snap["state"], "ok");
    let thursday = snap["days"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["date"] == "2026-10-15")
        .expect("day in week");
    assert_eq!(thursday["openCount"], 1);
    assert_eq!(thursday["doneCount"], 1);
}

#[test]
fn the_archive_pattern_travels_on_stdin_too() {
    let vault = Dir::vault("dailies");
    vault.write(
        "dailies/_archive/2026/2026-10-15.md",
        "# 2026-10-15\n\n## Todos\n- [ ] archived but open\n",
    );

    // Without the pattern the live folder is all the backend knows about.
    let payload = payload(&vault);
    let (_, snap, _) = run_with_payload(&["status", "--date", "2026-10-15", "--stdin"], &payload);
    assert_eq!(snap["exists"], false, "primary note is missing");

    let payload = format!(
        r#"{{"vault":{},"archiveFolder":"dailies/_archive/YYYY"}}"#,
        serde_json::json!(vault.0)
    );
    let (status, snap, stderr) =
        run_with_payload(&["status", "--date", "2026-10-15", "--stdin"], &payload);
    assert!(status.success(), "stderr={stderr}");
    assert_eq!(
        snap["exists"], true,
        "archive folder from stdin was ignored"
    );
    assert_eq!(snap["openCount"], 1);
    assert!(snap["path"].as_str().unwrap().contains("_archive/2026"));
}

#[test]
fn a_mutation_takes_vault_and_text_from_one_payload() {
    let vault = Dir::vault("dailies");
    let payload = format!(
        r#"{{"vault":{},"text":"from the stdin channel"}}"#,
        serde_json::json!(vault.0)
    );

    let (status, snap, stderr) =
        run_with_payload(&["add", "--date", "2026-10-15", "--stdin"], &payload);
    assert!(status.success(), "stderr={stderr}");
    assert_eq!(snap["state"], "ok");
    assert_eq!(snap["openCount"], 1);

    let note = vault.read("dailies/2026-10-15.md");
    assert!(note.contains("from the stdin channel"), "note={note}");
}

#[test]
fn watch_streams_with_the_vault_on_stdin() {
    let vault = Dir::vault("dailies");
    // `watch` always reads today's note.
    let today = chrono::Local::now().date_naive();
    vault.write(
        &format!("dailies/{today}.md"),
        "# Today\n\n## Todos\n- [ ] watched\n",
    );

    let mut child = cli(&["watch", "--stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut stdin = child.stdin.take().expect("stdin");
        stdin.write_all(payload(&vault).as_bytes()).unwrap();
    } // dropped: the watch now sees EOF on stdin, like the widget's closed pipe

    // First snapshot must arrive without waiting for a poll tick; the timeout
    // keeps a hang from failing the suite only after the harness throws.
    let stdout = child.stdout.take().expect("stdout");
    let (tx, rx) = std::sync::mpsc::channel();
    let reader = std::thread::spawn(move || {
        let mut line = String::new();
        let _ = std::io::BufReader::new(stdout).read_line(&mut line);
        let _ = tx.send(line);
    });
    let first = rx
        .recv_timeout(Duration::from_secs(10))
        .expect("watch emitted nothing with the vault on stdin");
    let _ = child.kill();
    let _ = child.wait();
    reader.join().unwrap();

    let snap: serde_json::Value = serde_json::from_str(first.trim()).expect("snapshot json");
    assert_eq!(snap["state"], "ok");
    assert_eq!(snap["openCount"], 1);
    assert!(
        snap["path"]
            .as_str()
            .unwrap()
            .starts_with(vault.0.to_str().unwrap())
    );
}

#[test]
fn an_explicit_vault_argument_wins_over_the_payload() {
    let vault = Dir::vault("dailies");
    vault.write("dailies/2026-10-15.md", "# 2026-10-15\n");

    let out = run(
        &mut vault.cli(&["status", "--date", "2026-10-15", "--stdin"]),
        Some(r#"{"vault":"/definitely/not/a/vault"}"#),
    );
    let snap = json(&out);
    assert_eq!(snap["state"], "ok", "argv --vault must win: {snap}");
}

#[test]
fn a_field_the_command_does_not_take_is_rejected() {
    let vault = Dir::vault("dailies");
    let payload = format!(
        r#"{{"vault":{},"text":"not a status field"}}"#,
        serde_json::json!(vault.0)
    );

    let (status, snap, _) = run_with_payload(&["status", "--stdin"], &payload);
    assert!(!status.success(), "an ignored field must not succeed");
    assert_eq!(snap["state"], "error");
    let error = snap["error"].as_str().unwrap();
    assert!(error.contains("text"), "unclear error: {error}");
}

#[test]
fn an_unknown_key_is_still_rejected() {
    let vault = Dir::vault("dailies");
    // A typo ("vaults") must not silently fall back to env/primary resolution.
    let payload = format!(r#"{{"vaults":{}}}"#, serde_json::json!(vault.0));

    let (status, snap, _) =
        run_with_payload(&["status", "--date", "2026-10-15", "--stdin"], &payload);
    assert!(!status.success());
    assert_eq!(snap["state"], "error");
    assert!(
        snap["error"]
            .as_str()
            .unwrap()
            .contains("invalid stdin JSON"),
        "unknown key should be refused: {snap}"
    );
}

#[test]
fn a_missing_vault_in_the_payload_falls_back_to_a_clear_error() {
    // The widget sends no `vault` while the setup path is empty; the backend
    // must say so instead of reading some other vault.
    let (status, snap, _) = run_with_payload(&["status", "--stdin"], "{}");
    assert!(!status.success());
    assert_eq!(snap["state"], "error");
    assert_eq!(snap["errorCode"], "missing_vault");
}

#[test]
fn text_and_stdin_still_conflict() {
    let out = run(&mut cli(&["add", "--text", "x", "--stdin"]), None);
    assert!(!out.status.success(), "conflicting inputs must be refused");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("--stdin") || stderr.contains("cannot be used with"),
        "clap should explain the conflict: {stderr}"
    );
}
