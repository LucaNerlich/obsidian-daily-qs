mod common;

use common::{Dir, json, ok, run};
use serde_json::Value;

const DATE: &str = "2026-10-03";

fn toggle(line: &str) -> [&str; 6] {
    ["toggle", "--date", DATE, "--line", line, "--stdin"]
}

fn add(vault: &Dir, text: &str) -> (Value, String) {
    let added = ok(
        &mut vault.cli(&["add", "--date", DATE, "--stdin"]),
        Some(&format!(r#"{{"text":"{text}"}}"#)),
    );
    let line = added["todos"][0]["line"].as_u64().unwrap().to_string();
    (added, line)
}

fn raw(vault: &Dir, args: &[&str], payload: &str) -> Value {
    json(&run(&mut vault.cli(args), Some(payload)))
}

fn status(vault: &Dir) -> Value {
    ok(&mut vault.cli(&["status", "--date", DATE]), None)
}

#[test]
fn add_and_edit_read_sensitive_fields_from_stdin() {
    let vault = Dir::new();
    let secret = "private vault todo about salary";

    let (added, line) = add(&vault, secret);
    assert_eq!(added["state"], "ok");
    let todos = added["todos"].as_array().unwrap();
    assert_eq!(todos.len(), 1);
    assert_eq!(todos[0]["text"], secret);

    let renamed = "private vault todo about bonus";
    let edited = ok(
        &mut vault.cli(&["edit", "--date", DATE, "--line", &line, "--stdin"]),
        Some(&format!(
            r#"{{"text":"{renamed}","expectText":"{secret}"}}"#
        )),
    );
    assert_eq!(edited["state"], "ok");
    let todos = edited["todos"].as_array().unwrap();
    assert_eq!(todos[0]["text"], renamed);

    // argv-style --text remains for CLI convenience
    let snap = ok(
        &mut vault.cli(&["add", "--date", DATE, "--text", "from-argv"]),
        None,
    );
    assert_eq!(snap["state"], "ok");
    assert!(
        snap["todos"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["text"] == "from-argv")
    );
}

#[test]
fn unknown_stdin_key_is_rejected_and_changes_nothing() {
    let vault = Dir::new();
    let (_, line) = add(&vault, "keep me open");

    // `expect_text` is not a known field. Before `deny_unknown_fields` it was
    // dropped, which read as "no expectation given" and skipped the guard.
    let rejected = raw(&vault, &toggle(&line), r#"{"expect_text":"keep me open"}"#);
    assert_eq!(rejected["state"], "error");
    assert!(
        rejected["error"]
            .as_str()
            .unwrap()
            .contains("invalid stdin JSON"),
        "unexpected error: {}",
        rejected["error"]
    );

    // Nothing was toggled: the todo is still open.
    assert_eq!(status(&vault)["todos"][0]["checked"], false);

    // A non-object body must not decode positionally: serde_derive accepts an
    // array form for a struct, and `deny_unknown_fields` does not apply to it,
    // so an array would silently skip the guard.
    let rejected = raw(&vault, &toggle(&line), r#"["keep me open"]"#);
    assert_eq!(rejected["state"], "error", "{rejected}");

    // A payload that names the expectation `text` is ignored by the struct, so
    // it must be rejected rather than treated as "no expectation given".
    let rejected = raw(&vault, &toggle(&line), r#"{"text":"NOT the actual text"}"#);
    assert_eq!(rejected["state"], "error", "{rejected}");
    assert!(
        rejected["error"].as_str().unwrap().contains("expectText"),
        "unclear error: {}",
        rejected["error"]
    );

    assert_eq!(
        status(&vault)["todos"][0]["checked"],
        false,
        "a rejected payload must not have mutated the note"
    );
}

#[test]
fn malformed_stdin_does_not_echo_the_private_payload() {
    let vault = Dir::new();
    let secret = "private vault todo about salary";

    // A bare string is a type error; serde's own message would quote it.
    let snap = raw(&vault, &toggle("1"), &format!(r#""{secret}""#));
    assert_eq!(snap["state"], "error");
    let error = snap["error"].as_str().unwrap();
    assert!(
        !error.contains(secret),
        "the CLI echoed private stdin content into the error: {error}"
    );
}

#[test]
fn toggle_expect_text_via_stdin() {
    let vault = Dir::new();
    let secret = "expect-me-privately";
    let (_, line) = add(&vault, secret);

    let toggled = ok(
        &mut vault.cli(&toggle(&line)),
        Some(&format!(r#"{{"expectText":"{secret}"}}"#)),
    );
    assert_eq!(toggled["state"], "ok");
    assert_eq!(toggled["todos"][0]["checked"], true);
}
