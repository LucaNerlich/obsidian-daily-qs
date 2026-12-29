mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Stdio;
use std::time::{Duration, Instant};

use common::{Dir, cli, json};

#[test]
fn open_returns_while_desktop_handler_is_still_running() {
    let dir = Dir::new();
    fs::create_dir_all(dir.0.join("vault/.obsidian")).unwrap();
    // The fake handler also exits once a failed test has removed `$TEST_DIR`.
    let launcher = dir.write(
        "xdg-open",
        "#!/bin/sh\nprintf '%s' \"$1\" > \"$TEST_DIR/uri\"\nwhile [ ! -f \"$TEST_DIR/release\" ]; do [ -d \"$TEST_DIR\" ] || exit 0; /bin/sleep 0.05; done\n/usr/bin/touch \"$TEST_DIR/exited\"\n",
    );
    fs::set_permissions(&launcher, fs::Permissions::from_mode(0o755)).unwrap();

    let mut child = cli(&["--vault", dir.0.join("vault").to_str().unwrap()])
        .args(["open", "--date", "2026-09-21"])
        .env("PATH", &dir.0)
        .env("TEST_DIR", &dir.0)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if child.try_wait().unwrap().is_some() && dir.0.join("uri").exists() {
            break;
        }
        if Instant::now() >= deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("open waited for the desktop handler to exit");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{:?}", output);
    let snapshot = json(&output);
    assert_eq!(snapshot["state"], "ok");
    assert_eq!(snapshot["exists"], true);
    let launched = dir.read("uri");
    assert_eq!(launched, snapshot["obsidianUri"].as_str().unwrap());
    // The point of the vault-relative form: what reaches argv must not contain
    // the absolute path. Equality above would hold for either form, so assert
    // the property itself.
    assert!(
        launched.starts_with("obsidian://open?vault="),
        "expected the vault-relative form, got {launched}"
    );
    assert!(
        !launched.contains(dir.0.to_str().unwrap()),
        "the fixture's absolute path leaked into argv: {launched}"
    );
    assert!(!dir.0.join("exited").exists());

    fs::write(dir.0.join("release"), "").unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !dir.0.join("exited").exists() {
        assert!(Instant::now() < deadline, "fake handler did not exit");
        std::thread::sleep(Duration::from_millis(10));
    }
}
