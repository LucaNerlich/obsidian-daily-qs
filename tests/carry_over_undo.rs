//! Carry-over moves todos between two notes. Because the undo record is a
//! single slot, it has to name *both* notes: recording only the target let one
//! undo remove the carried copy while the source stayed emptied, so the todos
//! lived in neither note.

mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Output;

use common::{Dir, cli, json, run, text};

const YESTERDAY: &str = "# 2026-10-14\n\n- [ ] leftover from yesterday\n";

/// A vault inside its own temp dir, with a per-test undo file beside it.
struct Fixture {
    dir: Dir,
    vault: PathBuf,
    undo_file: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let dir = Dir::new();
        let vault = dir.0.join("vault");
        fs::create_dir_all(&vault).unwrap();
        let undo_file = dir.0.join("undo.json");
        Self {
            dir,
            vault,
            undo_file,
        }
    }

    fn run(&self, args: &[&str]) -> Output {
        let mut cmd = cli(&["--vault", self.vault.to_str().unwrap()]);
        cmd.args(args)
            .env("OBSIDIAN_DAILY_QS_UNDO_PATH", &self.undo_file);
        run(&mut cmd, None)
    }

    fn note(&self, rel: &str) -> String {
        self.dir.read(&format!("vault/{rel}"))
    }

    fn undo(&self) {
        let undone = self.run(&["undo"]);
        assert!(undone.status.success(), "undo failed: {}", text(&undone));
    }
}

/// A failed source removal leaves the vault half-moved: the target holds the
/// carried copies and the source still does too. The undo record written before
/// the removal must survive so one undo repairs it.
#[test]
fn a_failed_removal_keeps_the_undo_record_and_can_be_repaired() {
    let f = Fixture::new();
    f.dir.write(
        "vault/.obsidian/daily-notes.json",
        r#"{"folder":"Daily","format":"YYYY-MM-DD"}"#,
    );
    f.dir.write("vault/Daily/2026-10-15.md", "# 2026-10-15\n");

    // The source is an archived note, so it can sit in a directory that is not
    // writable while the target stays writable.
    f.dir.write("vault/_archive/2026-10-14.md", YESTERDAY);
    let archive = f.vault.join("_archive");

    fs::set_permissions(&archive, fs::Permissions::from_mode(0o555)).unwrap();
    let carried = f.run(&[
        "carry-over",
        "--date",
        "2026-10-15",
        "--archive-folder",
        "_archive",
    ]);
    let snap = json(&carried);
    assert_eq!(
        snap["state"], "error",
        "the removal should have failed: {snap}"
    );
    assert!(
        f.undo_file.is_file(),
        "the record must survive a failed removal, otherwise the half-move cannot be undone"
    );
    fs::set_permissions(&archive, fs::Permissions::from_mode(0o755)).unwrap();

    // The half-move is visible — the target has the copy — and one undo puts the
    // vault back to its pre-carry state.
    assert!(f.note("Daily/2026-10-15.md").contains("leftover"));
    f.undo();
    assert!(
        f.note("_archive/2026-10-14.md")
            .contains("leftover from yesterday"),
        "undo must leave the source note as it was"
    );
    assert!(
        !f.note("Daily/2026-10-15.md").contains("leftover"),
        "undo must remove the carried copy from the target"
    );
}

#[test]
fn carry_over_then_undo_restores_both_notes() {
    let f = Fixture::new();
    f.dir.write("vault/2026-10-14.md", YESTERDAY);
    f.dir.write("vault/2026-10-15.md", "# 2026-10-15\n");
    let has = |rel| f.note(rel).contains("leftover from yesterday");

    let carried = f.run(&["carry-over", "--date", "2026-10-15"]);
    assert!(
        carried.status.success(),
        "carry-over failed: {}",
        text(&carried)
    );
    let snap = json(&carried);
    assert_eq!(snap["state"], "ok");
    assert_eq!(snap["openCount"], 1, "the todo should have been carried");
    assert!(
        has("2026-10-15.md"),
        "carried todo missing from the target note"
    );
    assert!(
        !has("2026-10-14.md"),
        "carry-over must remove the todo from the source note"
    );

    // One undo restores both notes.
    f.undo();
    assert!(
        has("2026-10-14.md"),
        "undo must put the todo back in the source note"
    );
    assert!(
        !has("2026-10-15.md"),
        "undo must remove the carried copy from the target note"
    );
}
