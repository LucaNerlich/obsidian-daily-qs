//! Mutate markdown checkbox todos in a daily note.

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use chrono::NaiveDate;

use crate::config::{DailyNotesConfig, Vault, VaultError};
use crate::note::{
    LineEdit, NoteDoc, NoteSession, carry_source, check_line, format_checkbox_lines,
    infer_todo_style, insert_todo_lines, join_body, line_set, open_todo_items, without_lines,
};
pub use crate::note::{parse_todos, read_snapshot, read_snapshot_filtered, week_summary_filtered};
use crate::open;
use crate::status::Snapshot;
use crate::undo::UndoStore;
use crate::vault_io::write_atomic;

/// Open the daily note in Obsidian via `xdg-open`.
pub fn open_in_obsidian(vault: &Vault, date: NaiveDate) -> Result<Snapshot, VaultError> {
    let snap = prepare_note_for_open(vault, date)?;
    let uri = snap
        .obsidian_uri
        .clone()
        .ok_or_else(|| VaultError::Io("missing obsidian URI".into()))?;
    open::launch(&uri)?;
    Ok(snap)
}

/// Create a missing note from the configured daily-note template before it is
/// opened. This deliberately skips carry-over: opening a future date must not
/// move unfinished todos out of the previous day.
fn prepare_note_for_open(vault: &Vault, date: NaiveDate) -> Result<Snapshot, VaultError> {
    let session = NoteSession::open(vault, date)?;
    session.ensure_exists()?;
    session.read_snapshot(None)
}

fn ensure_note_on(
    session: &NoteSession,
    heading: Option<&str>,
    undo: &UndoStore,
) -> Result<bool, VaultError> {
    let created = session.ensure_exists()?;
    if created {
        move_open_from_previous(session.vault(), session.date(), heading, undo)?;
    }
    Ok(created)
}

/// Create today's note (and parents) if missing, rolling the previous day's
/// open todos into it when created. Returns true when created.
pub fn ensure_note(
    vault: &Vault,
    config: &DailyNotesConfig,
    path: &Path,
    date: NaiveDate,
    heading: Option<&str>,
) -> Result<bool, VaultError> {
    let session = NoteSession::from_parts(vault, config.clone(), path, date);
    ensure_note_on(&session, heading, &UndoStore::from_env())
}

/// Append a new open todo. When `under_line` is set, nest one level under
/// that todo and insert immediately after it (the `heading` is ignored in
/// that case). Otherwise the todo is inserted under `heading` when it names
/// an existing markdown section, falling back to the default placement.
pub fn add_todo_under(
    vault: &Vault,
    date: NaiveDate,
    text: &str,
    under_line: Option<usize>,
    heading: Option<&str>,
) -> Result<Snapshot, VaultError> {
    let text = todo_text(text)?;
    let undo = UndoStore::from_env();
    match under_line {
        None => {
            let session = NoteSession::open(vault, date)?;
            add_todo_lines(&session, &[(0, false, text.to_string())], heading, &undo)?;
            session.read_snapshot(None)
        }
        Some(parent_line) => {
            if parent_line == 0 {
                return Err(VaultError::Io("under-line must be >= 1".into()));
            }
            let session = NoteSession::open(vault, date)?;
            ensure_note_on(&session, heading, &undo)?;
            let content = session.read_content()?;
            let doc = NoteDoc::parse(&content);
            let parent = doc
                .todos()
                .iter()
                .find(|t| t.line == parent_line)
                .ok_or_else(|| VaultError::Io(format!("under-line {parent_line} is not a todo")))?;
            let depth = parent.depth + 1;
            let insert_at = parent_line; // insert after this 1-based line
            let new_line = format!("{}- [ ] {}", "  ".repeat(depth), text);
            let mut lines: Vec<String> = content.lines().map(|s| s.to_string()).collect();
            lines.insert(insert_at, new_line);
            let next = join_body(&content, &lines);
            session.write_with_undo(&undo, &content, &next)?;
            session.read_snapshot(None)
        }
    }
}

fn todo_text(text: &str) -> Result<&str, VaultError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(VaultError::Io("todo text is empty".into()));
    }
    if text.contains('\n') || text.contains('\r') {
        return Err(VaultError::Io("todo text must be a single line".into()));
    }
    Ok(text)
}

/// Append the given `(depth, checked, text)` todos as indented checkbox lines.
/// Depths are clamped so each line nests at most one level deeper than the
/// previous inserted line. When `heading` names an existing markdown section,
/// items are inserted there; otherwise the default placement applies.
fn add_todo_lines(
    session: &NoteSession,
    items: &[(usize, bool, String)],
    heading: Option<&str>,
    undo: &UndoStore,
) -> Result<(), VaultError> {
    ensure_note_on(session, heading, undo)?;
    let content = session.read_content()?;
    let lines = format_checkbox_lines(items);
    let style = infer_todo_style(session.vault(), session.config(), session.date(), &content);
    let next = insert_todo_lines(&content, &lines, style, heading);
    session.write_with_undo(undo, &content, &next)
}

/// Toggle the checkbox on the given 1-based line.
pub fn toggle_todo(
    vault: &Vault,
    date: NaiveDate,
    line: usize,
    expect_text: Option<&str>,
) -> Result<Snapshot, VaultError> {
    check_line(line)?;
    let session = NoteSession::open(vault, date)?;
    session.edit_line(&UndoStore::from_env(), line, expect_text, LineEdit::Toggle)
}

pub fn edit_todo(
    vault: &Vault,
    date: NaiveDate,
    line: usize,
    expect_text: Option<&str>,
    new_text: &str,
) -> Result<Snapshot, VaultError> {
    check_line(line)?;
    let new_text = todo_text(new_text)?;
    let session = NoteSession::open(vault, date)?;
    session.edit_line(
        &UndoStore::from_env(),
        line,
        expect_text,
        LineEdit::Edit {
            new_text: new_text.to_string(),
        },
    )
}

pub fn delete_todo(
    vault: &Vault,
    date: NaiveDate,
    line: usize,
    expect_text: Option<&str>,
    with_children: bool,
) -> Result<Snapshot, VaultError> {
    check_line(line)?;
    let session = NoteSession::open(vault, date)?;
    session.edit_line(
        &UndoStore::from_env(),
        line,
        expect_text,
        LineEdit::Delete { with_children },
    )
}

/// Move a todo (and nested children) to the next calendar day.
///
/// Creates that note from the daily-note template when missing, without
/// rolling over the rest of the source day's open todos. A single `undo`
/// restores both notes (a tomorrow note created by the defer is deleted
/// again); if the source write fails after the destination append, the
/// destination is rolled back so the item is never duplicated.
///
/// When `heading` names a markdown section in the destination note, the item
/// is inserted there; otherwise the default placement applies.
pub fn defer_todo(
    vault: &Vault,
    date: NaiveDate,
    line: usize,
    expect_text: Option<&str>,
    with_children: bool,
    heading: Option<&str>,
) -> Result<Snapshot, VaultError> {
    defer_todo_with(
        vault,
        date,
        line,
        expect_text,
        with_children,
        heading,
        &UndoStore::from_env(),
    )
}

/// Like [`defer_todo`] but records undo through the given store (tests pass an
/// explicit-file store so parallel threads never share the global undo file).
pub(crate) fn defer_todo_with(
    vault: &Vault,
    date: NaiveDate,
    line: usize,
    expect_text: Option<&str>,
    with_children: bool,
    heading: Option<&str>,
    undo: &UndoStore,
) -> Result<Snapshot, VaultError> {
    check_line(line)?;
    let next_date = date
        .checked_add_days(chrono::Days::new(1))
        .ok_or_else(|| VaultError::Io("date overflow".into()))?;
    let session = NoteSession::open(vault, date)?;
    if !session.exists() {
        return Err(VaultError::Io(format!(
            "daily note does not exist: {}",
            session.path().display()
        )));
    }
    let content = session.read_content()?;
    let doc = NoteDoc::parse(&content);
    doc.expect_line_text(line, expect_text)?;
    let subtree = doc.subtree(line, with_children)?;
    let drop = line_set(&subtree);
    let mut moving: Vec<(usize, bool, String)> = subtree
        .into_iter()
        .map(|t| (t.depth, t.checked, t.text))
        .collect();
    let base_depth = moving[0].0;
    for item in &mut moving {
        item.0 = item.0.saturating_sub(base_depth);
    }

    let dest = session.with_date(next_date)?;
    if dest.path() == session.path() {
        return Err(VaultError::Io("cannot defer onto the same note".into()));
    }
    let dest_existed = dest.exists();
    let dest_before: Option<String> = if dest_existed {
        Some(dest.read_content()?)
    } else {
        None
    };

    // Record both `before` states before mutating anything, so one undo
    // restores both notes. The destination write below is plain atomic
    // (no second undo record to clobber this one) and the source write is
    // too — both are covered here.
    undo.record_before_multi(
        vault,
        date,
        &[
            (session.path(), Some(content.as_str())),
            (dest.path(), dest_before.as_deref()),
        ],
    )?;

    // Create the destination from the template when missing (no carry-over:
    // deferring one todo must not pull the rest of today's list along).
    if let Err(e) = dest.ensure_exists() {
        undo.discard();
        return Err(e);
    }
    let dest_content = dest.read_content()?;
    let dest_next = insert_todo_lines(
        &dest_content,
        &format_checkbox_lines(&moving),
        infer_todo_style(vault, dest.config(), next_date, &dest_content),
        heading,
    );
    if let Err(e) = write_atomic(vault.root(), dest.path(), &dest_next) {
        if !dest_existed {
            let _ = fs::remove_file(dest.path());
        }
        undo.discard();
        return Err(e);
    }

    let next = without_lines(&content, &drop);
    if let Err(e) = write_atomic(vault.root(), session.path(), &next) {
        // Roll the destination back so a failed defer never duplicates.
        match dest_before {
            Some(before) => {
                let _ = write_atomic(vault.root(), dest.path(), &before);
            }
            None => {
                let _ = fs::remove_file(dest.path());
            }
        }
        undo.discard();
        return Err(e);
    }
    session.read_snapshot(None)
}

pub fn set_indent(
    vault: &Vault,
    date: NaiveDate,
    line: usize,
    expect_text: Option<&str>,
    delta: i32,
) -> Result<Snapshot, VaultError> {
    check_line(line)?;
    if delta == 0 {
        return read_snapshot(vault, date);
    }
    let session = NoteSession::open(vault, date)?;
    session.edit_line(
        &UndoStore::from_env(),
        line,
        expect_text,
        LineEdit::Indent(delta),
    )
}

/// Roll the most recent previous daily note's open todos into `date`
/// (usually today): they are moved, so the source note keeps only its done
/// todos. When `heading` is set, carried items are inserted under that
/// markdown heading.
pub fn carry_over(
    vault: &Vault,
    date: NaiveDate,
    heading: Option<&str>,
) -> Result<Snapshot, VaultError> {
    let undo = UndoStore::from_env();
    move_open_from_previous(vault, date, heading, &undo)?;
    read_snapshot(vault, date)
}

/// Move still-open todos from the most recent previous daily note with open
/// todos ("last found", up to `CARRY_OVER_LOOKBACK_DAYS` back) into `date`
/// (usually today), preserving their nesting, and remove them from the source
/// note so it is left with only its done todos. Todos whose parent was not
/// carried are re-parented under the nearest carried ancestor (depth is
/// clamped to previous depth + 1).
/// Open todos that already exist in `date` are not duplicated. The source note
/// is emptied of at most as many lines per text as the target holds — enough to
/// complete a move that was interrupted between the append and the removal,
/// without deleting more identical-looking lines than the target can account
/// for. Returns the number of moved todos.
///
/// When `heading` names a markdown section (e.g. `Inbox`), carried items are
/// inserted there; otherwise the default placement (Tasks/Todos, first list,
/// after title) applies.
fn move_open_from_previous(
    vault: &Vault,
    date: NaiveDate,
    heading: Option<&str>,
    undo: &UndoStore,
) -> Result<usize, VaultError> {
    // Create the target note up front without rolling over, so add_todo_lines
    // cannot re-enter this function and append every carried todo twice.
    let session = NoteSession::open(vault, date)?;
    let config = session.config().clone();
    session.ensure_exists()?;
    let Some((prev, _)) = carry_source(vault, &config, date)? else {
        return Ok(0);
    };
    let items = open_todo_items(vault, &config, prev)?;
    if items.is_empty() {
        return Ok(0);
    }
    let existing: HashSet<String> = {
        let snap = read_snapshot(vault, date)?;
        snap.todos
            .unwrap_or_default()
            .into_iter()
            .filter(|t| !t.checked)
            .map(|t| t.text)
            .collect()
    };
    let to_move: Vec<(usize, bool, String)> = items
        .iter()
        .filter(|item| !existing.contains(&item.text))
        .map(|item| (item.depth, false, item.text.clone()))
        .collect();

    // Read both notes' pre-mutation contents before touching anything: a read
    // failure must leave the vault untouched, and the undo record needs both
    // bodies to restore them together.
    let prev_session = session.with_date(prev)?;
    let prev_path = prev_session.path().to_path_buf();
    let prev_before = prev_session.read_content()?;
    let target_before = session.read_content()?;

    if !to_move.is_empty()
        && let Err(e) = add_todo_lines(&session, &to_move, heading, undo)
    {
        // The append is atomic, so nothing changed and there is nothing to undo.
        undo.discard();
        return Err(e);
    }
    // Record both notes *before* the source is touched, so one undo restores
    // the pair. The record is deliberately kept if the removal below fails:
    // the vault is then half-moved and undo is the repair.
    undo.record_before_multi(
        vault,
        date,
        &[
            (&prev_path, Some(prev_before.as_str())),
            (session.path(), Some(target_before.as_str())),
        ],
    )?;
    // Reconcile against the target's current open todos instead of only the
    // lines added above: if an earlier run added to the target but failed
    // before removing from the previous note (crash, write error), the
    // stranded items are still open in both notes and complete here.
    let target_open: Vec<(usize, String)> = {
        let snap = read_snapshot(vault, date)?;
        snap.todos
            .unwrap_or_default()
            .into_iter()
            .filter(|t| !t.checked)
            .map(|t| (t.depth, t.text))
            .collect()
    };
    let budget = removal_budget(
        items.iter().map(|item| item.text.as_str()),
        target_open.iter().map(|(_, text)| text.as_str()),
    );
    remove_todos(vault, prev, &budget)?;
    Ok(to_move.len())
}

/// How many source lines may be removed per todo text: the target's count for
/// that text, capped by how many open lines the source actually has. Each
/// target line can account for at most one source line.
fn removal_budget<'a>(
    source: impl Iterator<Item = &'a str>,
    target: impl Iterator<Item = &'a str>,
) -> std::collections::HashMap<String, usize> {
    let mut available: std::collections::HashMap<&'a str, usize> = std::collections::HashMap::new();
    for text in source {
        *available.entry(text).or_default() += 1;
    }
    let mut budget: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for text in target {
        let left = available.get(text).copied().unwrap_or(0);
        if left == 0 {
            continue;
        }
        let entry = budget.entry(text.to_string()).or_insert(0);
        if *entry < left {
            *entry += 1;
        }
    }
    budget
}

/// Remove still-open todos from `date`'s note, at most as many lines per text
/// as `budget` allows. The budget bounds the reconcile: a text collision with a
/// todo the target already had must not delete every identical-looking line in
/// the source note.
fn remove_todos(
    vault: &Vault,
    date: NaiveDate,
    budget: &std::collections::HashMap<String, usize>,
) -> Result<(), VaultError> {
    let session = NoteSession::open(vault, date)?;
    if !session.exists() {
        return Ok(());
    }
    let content = session.read_content()?;
    let doc = NoteDoc::parse(&content);
    let mut remaining = budget.clone();
    // Walk the candidates from the last line to the first, so the budget is
    // spent on the deepest lines: when two lines share both text and nesting,
    // the outermost one survives with its children instead of the child being
    // left orphaned (or re-parented under an unrelated checked item).
    let drop: HashSet<usize> = doc
        .todos()
        .iter()
        .rev()
        .filter(|t| !t.checked)
        .filter(|t| match remaining.get_mut(&t.text) {
            Some(left) if *left > 0 => {
                *left -= 1;
                true
            }
            _ => false,
        })
        .map(|t| t.line)
        .collect();
    if drop.is_empty() {
        return Ok(());
    }
    let next = without_lines(&content, &drop);
    write_atomic(vault.root(), session.path(), &next)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{TestVault, day};
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::path::PathBuf;

    const TODAY: &str = "Daily/2026-08-20.md";
    const YESTERDAY: &str = "Daily/2026-08-19.md";
    const TOMORROW: &str = "Daily/2026-08-21.md";

    fn vault_with(content: &str) -> (TestVault, NaiveDate) {
        let vault = TestVault::daily("Daily");
        vault.write(TODAY, content);
        (vault, day(20))
    }

    fn templated_vault() -> TestVault {
        let vault = TestVault::new();
        vault.settings(r#"{"folder":"Daily","format":"YYYY-MM-DD","template":"Templates/Daily"}"#);
        vault.write(
            "Templates/Daily.md",
            "# {{date:YYYY-MM-DD}}\n\n## Tasks\n\n",
        );
        vault
    }

    /// Vault with an archive pattern configured and an archived note for
    /// `date` under `dailies/_archive/YYYY`, with no live note.
    fn archived_vault(date: NaiveDate, content: &str) -> (TestVault, PathBuf) {
        let vault = TestVault::daily("dailies").with_archive("dailies/_archive/YYYY");
        let rel = date.format("dailies/_archive/%Y/%Y-%m-%d.md").to_string();
        let archived = vault.write(&rel, content);
        (vault, archived)
    }

    #[test]
    fn parses_mixed_checkboxes() {
        let todos = parse_todos(
            "# Day\n\n- [ ] open\n* [x] done\n+ [X] also\nnot a todo\n  - [ ] indented\n",
        );
        assert_eq!(todos.len(), 4);
        assert!(!todos[0].checked);
        assert_eq!(todos[0].line, 3);
        assert!(todos[1].checked);
        assert!(todos[2].checked);
        assert_eq!(todos[3].line, 7);
        assert_eq!(todos[3].text, "indented");
    }

    #[test]
    fn parses_nested_todos() {
        let todos = parse_todos(
            "- [ ] parent\n\t- [ ] tab-child\n  - [ ] space-child\n    - [ ] grand-child\n- [ ] sibling\n",
        );
        assert_eq!(todos.len(), 5);
        assert_eq!(todos[0].depth, 0);
        assert_eq!(todos[0].parent_line, None);
        // Tab and two spaces are both one level.
        assert_eq!(todos[1].depth, 1);
        assert_eq!(todos[1].parent_line, Some(todos[0].line));
        assert_eq!(todos[2].depth, 1);
        assert_eq!(todos[2].parent_line, Some(todos[0].line));
        assert_eq!(todos[3].depth, 2);
        assert_eq!(todos[3].parent_line, Some(todos[2].line));
        assert_eq!(todos[4].depth, 0);
        assert_eq!(todos[4].parent_line, None);
    }

    #[test]
    fn normalizes_deep_indentation_and_lone_nested_todos() {
        // A todo can only nest one level deeper than the previous one, and an
        // indented first todo has no parent, so it becomes top-level.
        let todos = parse_todos("      - [ ] orphan\n- [ ] parent\n        - [ ] child\n");
        assert_eq!(todos[0].depth, 0);
        assert_eq!(todos[0].parent_line, None);
        assert_eq!(todos[1].depth, 0);
        assert_eq!(todos[2].depth, 1);
        assert_eq!(todos[2].parent_line, Some(todos[1].line));
    }

    #[test]
    fn add_placement() {
        let cases = [
            (
                "adds_under_todos_heading",
                "# Day\n\n## Todos\n\n- [ ] existing\n\n## Notes\n",
                None,
                "new one",
                "# Day\n\n## Todos\n\n- [ ] existing\n- [ ] new one\n\n## Notes\n",
            ),
            (
                "adds_under_tasks_heading",
                "# Day\n\n## Tasks\n\n- [ ] existing\n\n## Notes\n",
                None,
                "new one",
                "# Day\n\n## Tasks\n\n- [ ] existing\n- [ ] new one\n\n## Notes\n",
            ),
            (
                "appends_after_nested_content_in_todo_section",
                "# Day\n\n## Todos\n\n- [ ] first\n\n### Later\n\n- [ ] second\n\n## Notes\n",
                None,
                "last",
                "# Day\n\n## Todos\n\n- [ ] first\n\n### Later\n\n- [ ] second\n- [ ] last\n\n## Notes\n",
            ),
            (
                "ignores_heading_like_lines_inside_fenced_code_block",
                "# Day\n\n## Todos\n\n- [ ] first\n\n```\n## fake\n```\n\n## Notes\n",
                None,
                "last",
                "# Day\n\n## Todos\n\n- [ ] first\n\n```\n## fake\n```\n- [ ] last\n\n## Notes\n",
            ),
            (
                "fenced_section_ignores_shorter_and_mismatched_closers",
                "# Day\n\n## Todos\n\n- [ ] first\n\n````md\n```\n## fake\n~~~~\n```` still fenced\n## also fake\n`````   \n- [ ] second\n\n## Notes\n",
                None,
                "last",
                "# Day\n\n## Todos\n\n- [ ] first\n\n````md\n```\n## fake\n~~~~\n```` still fenced\n## also fake\n`````   \n- [ ] second\n- [ ] last\n\n## Notes\n",
            ),
            (
                "ignores_tasks_heading_inside_fenced_code_block",
                "# Day\n\n````md\n## Tasks\n```\n~~~~\n````\n\n## Tasks\n\n- [ ] existing\n\n## Notes\n",
                None,
                "new one",
                "# Day\n\n````md\n## Tasks\n```\n~~~~\n````\n\n## Tasks\n\n- [ ] existing\n- [ ] new one\n\n## Notes\n",
            ),
            (
                "preserves_blank_line_boundary_in_empty_section",
                "# Day\n\n## Todos\n\n## Notes\n",
                None,
                "new one",
                "# Day\n\n## Todos\n\n- [ ] new one\n\n## Notes\n",
            ),
            // The new item must land in Inbox, not after `## Notes`.
            (
                "adds_under_custom_heading",
                "# Day\n\n## Focus\n\ntext\n\n## Inbox\n\n- [ ] existing\n\n## Notes\n\nbody\n",
                Some("Inbox"),
                "new one",
                "# Day\n\n## Focus\n\ntext\n\n## Inbox\n\n- [ ] existing\n- [ ] new one\n\n## Notes\n\nbody\n",
            ),
            (
                "custom_heading_wins_over_tasks_section",
                "# Day\n\n## Inbox\n\n- [ ] in-inbox\n\n## Tasks\n\n- [ ] in-tasks\n\n## Notes\n",
                Some("Inbox"),
                "new one",
                "# Day\n\n## Inbox\n\n- [ ] in-inbox\n- [ ] new one\n\n## Tasks\n\n- [ ] in-tasks\n\n## Notes\n",
            ),
            (
                "custom_heading_matches_case_insensitively",
                "# Day\n\n## inbox\n\n- [ ] existing\n\n## Notes\n",
                Some("  Inbox  "),
                "new one",
                "# Day\n\n## inbox\n\n- [ ] existing\n- [ ] new one\n\n## Notes\n",
            ),
            (
                "custom_heading_matches_indented_atx_heading_with_closing_hashes",
                "# Day\n\n   ## Inbox ##\n\n- [ ] existing\n\n  ## Notes ##\n\nbody\n",
                Some("Inbox"),
                "new one",
                "# Day\n\n   ## Inbox ##\n\n- [ ] existing\n- [ ] new one\n\n  ## Notes ##\n\nbody\n",
            ),
            (
                "custom_heading_uses_first_match",
                "# Day\n\n## Inbox\n\n- [ ] first\n\n## Notes\n\n## Inbox\n\n- [ ] second\n",
                Some("Inbox"),
                "new one",
                "# Day\n\n## Inbox\n\n- [ ] first\n- [ ] new one\n\n## Notes\n\n## Inbox\n\n- [ ] second\n",
            ),
            (
                "missing_custom_heading_falls_back_to_tasks",
                "# Day\n\n## Tasks\n\n- [ ] existing\n\n## Notes\n",
                Some("Inbox"),
                "new one",
                "# Day\n\n## Tasks\n\n- [ ] existing\n- [ ] new one\n\n## Notes\n",
            ),
            (
                "missing_custom_heading_falls_back_to_first_list",
                "# Day\n\n- [ ] existing\n- [ ] also\n\n## Notes\n",
                Some("Inbox"),
                "new one",
                "# Day\n\n- [ ] existing\n- [ ] also\n- [ ] new one\n\n## Notes\n",
            ),
            // A `## Inbox` line inside a fence must not become the insert
            // target, and a peer-looking heading inside the custom section's
            // fence must not end the section early.
            (
                "custom_heading_ignores_fenced_code_block",
                "# Day\n\n```\n## Inbox\n```\n\n## Inbox\n\n- [ ] first\n\n```\n## Notes\n```\n- [ ] second\n\n## Notes\n",
                Some("Inbox"),
                "last",
                "# Day\n\n```\n## Inbox\n```\n\n## Inbox\n\n- [ ] first\n\n```\n## Notes\n```\n- [ ] second\n- [ ] last\n\n## Notes\n",
            ),
            (
                "blank_custom_heading_uses_default_placement",
                "# Day\n\n## Todos\n\n- [ ] existing\n\n## Notes\n",
                Some("   "),
                "new one",
                "# Day\n\n## Todos\n\n- [ ] existing\n- [ ] new one\n\n## Notes\n",
            ),
            (
                "appends_when_no_tasks_heading",
                "# Day\n\nhello\n",
                None,
                "solo",
                "# Day\n\n- [ ] solo\n\nhello\n",
            ),
            (
                "appends_to_first_todo_list_not_end_of_note",
                "# Day\n\n- [ ] existing\n- [ ] also\n\n## Notes\n\nbody\n\n- [ ] stray\n",
                None,
                "new one",
                "# Day\n\n- [ ] existing\n- [ ] also\n- [ ] new one\n\n## Notes\n\nbody\n\n- [ ] stray\n",
            ),
            (
                "keeps_compact_todo_spacing",
                "# Day\n\n- [ ] existing\n\n## Notes\n",
                None,
                "new one",
                "# Day\n\n- [ ] existing\n- [ ] new one\n\n## Notes\n",
            ),
            (
                "inserts_after_frontmatter_and_title",
                "---\ntags: daily\n---\n\n# Day\n\n## Notes\n\nbody\n",
                None,
                "solo",
                "---\ntags: daily\n---\n\n# Day\n\n- [ ] solo\n\n## Notes\n\nbody\n",
            ),
            // `## Day` as first content line is a date heading.
            (
                "inserts_below_h2_date_heading",
                "## Day\n",
                None,
                "solo",
                "## Day\n\n- [ ] solo\n",
            ),
        ];
        for (name, before, heading, text, after) in cases {
            let (vault, date) = vault_with(before);
            add_todo_under(&vault, date, text, None, heading).unwrap();
            assert_eq!(vault.read(TODAY), after, "{name}");
        }
    }

    #[test]
    fn add_under_line_ignores_custom_heading() {
        // An explicit parent wins over the configured section.
        let (vault, date) =
            vault_with("# Day\n\n## Inbox\n\n- [ ] inbox-item\n\n## Notes\n\n- [ ] parent\n");
        add_todo_under(&vault, date, "child", Some(9), Some("Inbox")).unwrap();
        let body = vault.read(TODAY);
        assert_eq!(
            body,
            "# Day\n\n## Inbox\n\n- [ ] inbox-item\n\n## Notes\n\n- [ ] parent\n  - [ ] child\n"
        );
    }

    #[test]
    fn line_addressed_mutations_reject_a_fenced_line() {
        // The read path ignores checkboxes inside a fence; a line-addressed
        // mutation without `--expect-text` must not rewrite one either.
        let body = "# Day\n\n```\n- [ ] sample\n```\n\n- [ ] real\n";
        let (vault, today) = vault_with(body);
        for (label, result) in [
            ("toggle", toggle_todo(&vault, today, 4, None).map(|_| ())),
            (
                "edit",
                edit_todo(&vault, today, 4, None, "changed").map(|_| ()),
            ),
            ("indent", set_indent(&vault, today, 4, None, 1).map(|_| ())),
        ] {
            let err = result.expect_err(&format!("{label} must reject a fenced line"));
            assert!(
                err.to_string().contains("fenced"),
                "{label}: unclear error {err}"
            );
            assert_eq!(vault.read(TODAY), body, "{label} rewrote the note");
        }
    }

    #[test]
    fn carry_over_keeps_the_parent_when_identical_text_lines_nest() {
        // Two candidates share the text and the nesting. The target can account
        // for one, so one line goes — and it must be the child, not the parent,
        // or the survivor is left orphaned at the top level.
        let (vault, today) = vault_with("- [ ] water\n");
        vault.write(YESTERDAY, "- [ ] water\n  - [ ] water\n");
        carry_over(&vault, today, None).unwrap();
        let ybody = vault.read(YESTERDAY);
        assert_eq!(
            ybody, "- [ ] water\n",
            "the parent must survive with its child removed: {ybody:?}"
        );
    }

    #[test]
    fn mutations_keep_the_trailing_blank_line() {
        // Every mutation must leave the tail byte-identical.
        let body = "# Day\n\n- [ ] a\n\n";
        let check = |label: &str, after: String| {
            assert!(
                after.ends_with("\n\n"),
                "{label} dropped the trailing blank line: {after:?}"
            );
        };

        let (vault, today) = vault_with(body);
        toggle_todo(&vault, today, 3, None).unwrap();
        check("toggle", vault.read(TODAY));

        let (vault, today) = vault_with(body);
        edit_todo(&vault, today, 3, None, "b").unwrap();
        check("edit", vault.read(TODAY));

        let (vault, today) = vault_with(body);
        set_indent(&vault, today, 3, None, 1).unwrap();
        check("indent", vault.read(TODAY));

        let (vault, today) = vault_with(body);
        add_todo_under(&vault, today, "child", Some(3), None).unwrap();
        check("add --under-line", vault.read(TODAY));
    }

    #[test]
    fn fenced_checkboxes_are_not_listed_or_counted() {
        let (vault, today) =
            vault_with("# Day\n\n```md\n- [ ] sample\n- [x] done-sample\n```\n\n- [ ] real\n");
        let snap = read_snapshot(&vault, today).unwrap();
        assert_eq!(
            snap.open_count,
            Some(1),
            "a fenced open checkbox was counted"
        );
        assert_eq!(
            snap.done_count,
            Some(0),
            "a fenced done checkbox was counted"
        );
        let texts: Vec<String> = snap.todos.unwrap().into_iter().map(|t| t.text).collect();
        assert_eq!(texts, vec!["real".to_string()]);
    }

    #[test]
    fn heading_filter_skips_fenced_lines() {
        // A fence inside the section must not become part of the todo run, and
        // a heading-looking line inside it must not end the section.
        let content = "# Day\n\n## Tasks\n\n```\n# Not a heading\n- [ ] fenced\n```\n\n- [ ] real\n\n# Later\n\n- [ ] outside\n";
        let filtered = NoteDoc::parse(content).filtered_todos(Some("Tasks"));
        let texts: Vec<&str> = filtered.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(texts, vec!["real"], "got {texts:?}");
    }

    #[test]
    fn add_without_a_heading_inserts_outside_a_fence() {
        let (vault, today) = vault_with("# Day\n\n```\n- [ ] sample\n```\n");
        add_todo_under(&vault, today, "new", None, None).unwrap();
        let body = vault.read(TODAY);
        let new_pos = body.find("- [ ] new").expect("todo was not written");
        let fence_pos = body.find("```").expect("fence disappeared");
        assert!(
            new_pos < fence_pos,
            "the new todo was written inside/after the fence: {body:?}"
        );
    }

    #[test]
    fn carry_over_keeps_duplicate_source_lines_beyond_the_target_count() {
        // Two identical open todos in the source, one same-text todo already in
        // the target. The target can account for one, so exactly one source
        // line may go — the other is not a stranded move and must survive.
        let (vault, today) = vault_with("- [ ] water\n");
        vault.write(YESTERDAY, "- [ ] water\n- [ ] water\n");
        carry_over(&vault, today, None).unwrap();
        let ybody = vault.read(YESTERDAY);
        assert_eq!(
            ybody.matches("water").count(),
            1,
            "only one source line may be removed: {ybody:?}"
        );
        let target = vault.read(TODAY);
        assert_eq!(
            target.matches("water").count(),
            1,
            "the target must not gain a duplicate: {target:?}"
        );
    }

    #[test]
    fn out_of_range_line_numbers_are_rejected_without_touching_the_note() {
        // `rewrite_line` indexes `line - 1` directly, so callers must validate first.
        let body = "# Day\n\n- [ ] a\n";
        let (vault, today) = vault_with(body);
        for line in [0usize, 99] {
            assert!(
                toggle_todo(&vault, today, line, None).is_err(),
                "toggle {line}"
            );
            assert!(
                edit_todo(&vault, today, line, None, "x").is_err(),
                "edit {line}"
            );
            assert!(
                set_indent(&vault, today, line, None, 1).is_err(),
                "indent {line}"
            );
            assert!(
                delete_todo(&vault, today, line, None, false).is_err(),
                "delete {line}"
            );
            assert!(
                defer_todo(&vault, today, line, None, false, None).is_err(),
                "defer {line}"
            );
            assert_eq!(vault.read(TODAY), body, "line {line} changed the note");
        }
    }

    #[test]
    fn read_and_insert_agree_on_indented_and_closed_headings() {
        // `add --heading Tasks` inserts under `  ## Tasks` or `# Tasks #`; the
        // read filter must see the same section, or the todo that was just
        // added is invisible (and repeated adds pile up).
        for heading in ["  ## Tasks", "# Tasks #", "## Tasks"] {
            let (vault, today) = vault_with(&format!(
                "# Day\n\n{heading}\n\n- [ ] existing\n\n# Later\n\n- [ ] outside\n"
            ));
            add_todo_under(&vault, today, "added", None, Some("Tasks")).unwrap();
            let snap = read_snapshot_filtered(&vault, today, Some("Tasks")).unwrap();
            let todos = snap.todos.unwrap();
            let texts: Vec<&str> = todos.iter().map(|t| t.text.as_str()).collect();
            assert!(
                texts.contains(&"added"),
                "todo added under {heading:?} is not visible: {texts:?}"
            );
            assert!(
                texts.contains(&"existing"),
                "existing todo under {heading:?} is not visible: {texts:?}"
            );
            assert!(
                !texts.contains(&"outside"),
                "the section for {heading:?} leaked past the next heading: {texts:?}"
            );
        }
    }

    #[test]
    fn carry_over_respects_custom_heading() {
        let (vault, today) =
            vault_with("# Day\n\n## Inbox\n\n- [ ] today-only\n\n## Notes\n\nbody\n");
        vault.write(YESTERDAY, "- [ ] leftover\n- [x] finished\n");
        carry_over(&vault, today, Some("Inbox")).unwrap();
        let body = vault.read(TODAY);
        assert_eq!(
            body,
            "# Day\n\n## Inbox\n\n- [ ] today-only\n- [ ] leftover\n\n## Notes\n\nbody\n"
        );
        assert_eq!(vault.read(YESTERDAY), "- [x] finished\n");
    }

    #[test]
    fn defer_respects_custom_heading() {
        let (vault, date) = vault_with("- [ ] keep\n- [ ] later\n");
        vault.write(
            TOMORROW,
            "# Next\n\n## Inbox\n\n- [ ] existing\n\n## Notes\n",
        );
        defer_todo(&vault, date, 2, Some("later"), false, Some("Inbox")).unwrap();
        assert_eq!(vault.read(TODAY), "- [ ] keep\n");
        let body = vault.read(TOMORROW);
        assert_eq!(
            body,
            "# Next\n\n## Inbox\n\n- [ ] existing\n- [ ] later\n\n## Notes\n"
        );
    }

    #[test]
    fn infers_compact_spacing_from_recent_notes() {
        let (vault, date) = vault_with("# Day\n\n## Notes\n");
        vault.write(YESTERDAY, "# Prev\n\n- [ ] one\n- [ ] two\n\n## Notes\n");
        add_todo_under(&vault, date, "new one", None, None).unwrap();
        let body = vault.read(TODAY);
        assert_eq!(body, "# Day\n\n- [ ] new one\n\n## Notes\n");
    }

    #[test]
    fn infers_spaced_todos_from_recent_notes() {
        let (vault, date) = vault_with("# Day\n");
        vault.write(YESTERDAY, "# Prev\n\n- [ ] one\n\n- [ ] two\n");
        add_todo_under(&vault, date, "new one", None, None).unwrap();
        let body = vault.read(TODAY);
        assert_eq!(body, "# Day\n\n- [ ] new one\n");
        add_todo_under(&vault, date, "second", None, None).unwrap();
        let body = vault.read(TODAY);
        assert_eq!(body, "# Day\n\n- [ ] new one\n\n- [ ] second\n");
    }

    #[test]
    fn toggles_checkbox() {
        let (vault, date) = vault_with("- [ ] open\n- [x] done\n");
        toggle_todo(&vault, date, 1, None).unwrap();
        let body = vault.read(TODAY);
        assert!(body.starts_with("- [x] open\n"));
        toggle_todo(&vault, date, 2, None).unwrap();
        let body = vault.read(TODAY);
        assert!(body.contains("- [ ] done\n"));
    }

    #[test]
    fn toggles_when_expected_text_matches() {
        let (vault, date) = vault_with("- [ ] open\n- [x] done\n");
        toggle_todo(&vault, date, 1, Some("open")).unwrap();
        assert!(vault.read(TODAY).starts_with("- [x] open\n"));
    }

    #[test]
    fn refuses_toggle_on_stale_line() {
        let (vault, date) = vault_with("- [ ] first\n- [ ] second\n");
        // The snapshot was rendered before a second todo was inserted above;
        // line 1 now holds different text than the caller saw.
        let err = toggle_todo(&vault, date, 1, Some("second")).unwrap_err();
        assert!(err.to_string().contains("stale view"), "err: {err}");
        assert_eq!(vault.read(TODAY), "- [ ] first\n- [ ] second\n");
        // A line that is no longer a todo at all is also refused.
        let err = toggle_todo(&vault, date, 1, Some("gone")).unwrap_err();
        assert!(err.to_string().contains("stale view"), "err: {err}");
    }

    #[test]
    fn creates_note_from_template_on_add() {
        let vault = templated_vault();
        add_todo_under(&vault, day(20), "first", None, None).unwrap();
        let body = vault.read(TODAY);
        assert!(body.contains("# 2026-08-20"));
        assert!(body.contains("## Tasks"));
        assert!(body.contains("- [ ] first"));
    }

    #[test]
    fn prepares_missing_note_from_template_before_open() {
        let vault = templated_vault();
        let snap = prepare_note_for_open(&vault, day(21)).unwrap();
        assert_eq!(snap.exists, Some(true));
        assert_eq!(vault.read(TOMORROW), "# 2026-08-21\n\n## Tasks\n\n");
    }

    #[test]
    fn preparing_future_note_does_not_carry_over_todos() {
        let (vault, _) = vault_with("- [ ] keep here\n");
        prepare_note_for_open(&vault, day(21)).unwrap();
        assert_eq!(vault.read(TODAY), "- [ ] keep here\n");
        assert_eq!(vault.read(TOMORROW), "# 2026-08-21\n");
    }

    #[test]
    fn preparing_archived_note_does_not_create_a_live_copy() {
        let date = day(20);
        let (vault, archived) = archived_vault(date, "# Archived\n");

        let snap = prepare_note_for_open(&vault, date).unwrap();

        assert_eq!(snap.path, Some(archived.display().to_string()));
        assert_eq!(fs::read_to_string(&archived).unwrap(), "# Archived\n");
        assert!(!vault.root().join("dailies/2026-08-20.md").exists());
    }

    #[test]
    fn carry_over_preserves_nesting() {
        let (vault, today) = vault_with("- [ ] keep\n");
        vault.write(
            YESTERDAY,
            "- [ ] parent\n  - [ ] child\n  - [x] done-child\n- [x] finished\n- [ ] solo\n",
        );
        let snap = carry_over(&vault, today, None).unwrap();
        let todos = snap.todos.unwrap();
        assert_eq!(todos.len(), 4);
        assert_eq!(todos[0].text, "keep");
        assert_eq!(todos[1].text, "parent");
        assert_eq!(todos[1].depth, 0);
        assert_eq!(todos[2].text, "child");
        assert_eq!(todos[2].depth, 1);
        assert_eq!(todos[2].parent_line, Some(todos[1].line));
        assert_eq!(todos[3].text, "solo");
        assert_eq!(todos[3].depth, 0);
        let body = vault.read(TODAY);
        assert!(body.contains("- [ ] parent\n  - [ ] child\n- [ ] solo\n"));
        assert!(!body.contains("done-child"));
        assert!(!body.contains("finished"));
    }

    #[test]
    fn carry_over_reparents_orphaned_children() {
        // Child of a checked parent: the parent is not carried, so the child
        // is clamped to one level under the previous carried todo.
        let (vault, today) = vault_with("");
        vault.write(YESTERDAY, "- [x] parent\n    - [ ] deep-child\n");
        let snap = carry_over(&vault, today, None).unwrap();
        let todos = snap.todos.unwrap();
        assert_eq!(todos.len(), 1);
        assert_eq!(todos[0].text, "deep-child");
        assert_eq!(todos[0].depth, 0);
    }

    #[test]
    fn ensure_note_is_noop_when_present() {
        let (vault, date) = vault_with("keep\n");
        let note = vault.root.join(TODAY);
        let config = vault.daily_notes_config().unwrap();
        assert!(!ensure_note(&vault, &config, &note, date, None).unwrap());
        assert_eq!(vault.read(TODAY), "keep\n");
    }

    #[test]
    fn carry_over_moves_open_from_previous_day() {
        let (vault, today) = vault_with("- [ ] today-only\n");
        vault.write(YESTERDAY, "- [ ] leftover\n- [x] finished\n");
        let snap = carry_over(&vault, today, None).unwrap();
        let texts: Vec<_> = snap.todos.unwrap().into_iter().map(|t| t.text).collect();
        assert!(texts.contains(&"leftover".to_string()));
        assert!(texts.contains(&"today-only".to_string()));
        assert!(!texts.iter().any(|t| t == "finished"));
        // Moved, not copied: the previous note keeps only its done todos.
        assert_eq!(vault.read(YESTERDAY), "- [x] finished\n");
        // Idempotent: second carry-over does not duplicate.
        let snap2 = carry_over(&vault, today, None).unwrap();
        assert_eq!(
            snap2
                .todos
                .unwrap()
                .iter()
                .filter(|t| t.text == "leftover")
                .count(),
            1
        );
    }

    #[test]
    fn carry_over_completes_interrupted_move() {
        // Simulate a crash between "add to today" and "remove from
        // yesterday": the todo is open in both notes. The next carry-over
        // must still empty the previous note instead of stranding it.
        let (vault, today) = vault_with("- [ ] ghost\n");
        vault.write(YESTERDAY, "- [ ] ghost\n- [x] done\n");
        carry_over(&vault, today, None).unwrap();
        assert_eq!(vault.read(YESTERDAY), "- [x] done\n");
        let texts: Vec<_> = read_snapshot(&vault, today)
            .unwrap()
            .todos
            .unwrap()
            .into_iter()
            .map(|t| t.text)
            .collect();
        assert_eq!(texts.iter().filter(|t| *t == "ghost").count(), 1);
    }

    #[test]
    fn carry_over_into_missing_note_does_not_duplicate() {
        // First mutation of the day: the target note does not exist yet.
        // Creating it must not re-enter the rollover and append every
        // carried item twice.
        let vault = TestVault::daily("Daily");
        vault.write(
            YESTERDAY,
            "- [ ] drag along\n  - [ ] nested\n- [x] done yesterday\n",
        );
        let date = day(20);
        let snap = carry_over(&vault, date, None).unwrap();
        let todos = snap.todos.unwrap();
        assert_eq!(todos.len(), 2);
        assert_eq!(todos[0].text, "drag along");
        assert_eq!(todos[0].depth, 0);
        assert_eq!(todos[1].text, "nested");
        assert_eq!(todos[1].depth, 1);
        let body = vault.read(TODAY);
        assert_eq!(body.matches("- [ ] drag along").count(), 1, "body: {body}");
        assert_eq!(body.matches("- [ ] nested").count(), 1, "body: {body}");
        assert_eq!(vault.read(YESTERDAY), "- [x] done yesterday\n");
    }

    #[test]
    fn creating_note_rolls_previous_day_over() {
        let vault = TestVault::daily("Daily");
        vault.write(
            YESTERDAY,
            "- [ ] drag along\n  - [ ] nested\n- [x] done yesterday\n",
        );
        let date = day(20);
        // First write of the new day creates the note and rolls yesterday's
        // open todos into it.
        add_todo_under(&vault, date, "fresh", None, None).unwrap();
        let body = vault.read(TODAY);
        assert!(body.contains("- [ ] drag along\n  - [ ] nested\n"));
        assert!(body.contains("- [ ] fresh"));
        assert_eq!(vault.read(YESTERDAY), "- [x] done yesterday\n");
    }

    #[test]
    fn defer_moves_todo_to_next_day() {
        for with_children in [false, true] {
            let (vault, date) = vault_with("- [ ] keep\n- [ ] later\n");
            defer_todo(&vault, date, 2, Some("later"), with_children, None).unwrap();
            assert_eq!(vault.read(TODAY), "- [ ] keep\n");
            let body = vault.read(TOMORROW);
            assert!(body.contains("- [ ] later"), "body: {body}");
            assert!(!body.contains("- [ ] keep"), "body: {body}");
        }
    }

    #[test]
    fn defer_moves_children_and_preserves_checked() {
        let (vault, date) =
            vault_with("- [ ] parent\n  - [x] child\n    - [ ] grand\n- [ ] sibling\n");
        defer_todo(&vault, date, 1, Some("parent"), true, None).unwrap();
        assert_eq!(vault.read(TODAY), "- [ ] sibling\n");
        let body = vault.read(TOMORROW);
        assert!(
            body.contains("- [ ] parent\n  - [x] child\n    - [ ] grand\n"),
            "body: {body}"
        );
    }

    #[test]
    fn defer_rebases_nested_item_to_top_level() {
        let (vault, date) = vault_with("- [ ] parent\n  - [ ] child\n");
        defer_todo(&vault, date, 2, Some("child"), true, None).unwrap();
        assert_eq!(vault.read(TODAY), "- [ ] parent\n");
        let next = vault.read(TOMORROW);
        assert!(next.contains("- [ ] child"), "next: {next}");
        assert!(!next.contains("  - [ ] child"), "next: {next}");
    }

    #[test]
    fn defer_to_archived_tomorrow_uses_archive_in_place() {
        // Tomorrow exists only in the archive folder: defer must append there
        // instead of creating a live duplicate.
        let (vault, _) = archived_vault(day(21), "# Archived\n");
        vault.write("dailies/2026-08-20.md", "- [ ] move me\n");
        defer_todo(&vault, day(20), 1, Some("move me"), false, None).unwrap();
        assert!(
            !vault.root.join("dailies/2026-08-21.md").exists(),
            "defer must not create a live copy when tomorrow is archived"
        );
        let body = vault.read("dailies/_archive/2026/2026-08-21.md");
        assert!(body.contains("- [ ] move me"), "archived: {body}");
        assert_eq!(vault.read("dailies/2026-08-20.md"), "");
    }

    #[test]
    fn add_todo_edits_archived_note_in_place() {
        // With only an archived
        // note present, adding must not spawn a live duplicate.
        let date = day(20);
        let (vault, archived) = archived_vault(date, "# Archived\n");
        add_todo_under(&vault, date, "new one", None, None).unwrap();
        assert!(
            !vault.root().join("dailies/2026-08-20.md").exists(),
            "add must not create a live copy when the note is archived"
        );
        let body = fs::read_to_string(&archived).unwrap();
        assert!(body.contains("- [ ] new one"), "archived: {body}");
    }

    #[test]
    fn write_atomic_preserves_note_permissions() {
        let (vault, date) = vault_with("- [ ] open\n");
        let note = vault.root.join(TODAY);
        fs::set_permissions(&note, fs::Permissions::from_mode(0o600)).unwrap();
        toggle_todo(&vault, date, 1, None).unwrap();
        let mode = fs::metadata(&note).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn atomic_temp_mode_matches_existing_note_or_owner_only() {
        let (vault, _date) = vault_with("- [ ] open\n");
        let note = vault.root.join(TODAY);
        fs::set_permissions(&note, fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(crate::vault_io::atomic_temp_mode(&note), 0o600);
        fs::set_permissions(&note, fs::Permissions::from_mode(0o640)).unwrap();
        assert_eq!(crate::vault_io::atomic_temp_mode(&note), 0o640);
        let missing = vault.root().join("Daily/does-not-exist-yet.md");
        assert_eq!(crate::vault_io::atomic_temp_mode(&missing), 0o600);
    }

    #[test]
    fn write_atomic_creates_new_notes_owner_only() {
        let vault = TestVault::daily("Daily");
        add_todo_under(&vault, day(20), "brand new", None, None).unwrap();
        let mode = fs::metadata(vault.root.join(TODAY))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn refuses_write_through_symlinked_note_folder() {
        let (vault, date) = vault_with("- [ ] open\n");
        let outside = TestVault::new();
        let daily = vault.root.join("Daily");
        fs::remove_dir_all(&daily).unwrap();
        symlink(&outside.root, &daily).unwrap();
        let err = add_todo_under(&vault, date, "nope", None, None).unwrap_err();
        assert!(err.to_string().contains("outside the vault"), "err: {err}");
        assert_eq!(fs::read_dir(&outside.root).unwrap().count(), 0);
    }

    #[test]
    fn refuses_note_creation_through_symlinked_folder_with_nested_format() {
        let vault = TestVault::new();
        vault.settings(r#"{"folder":"Daily","format":"YYYY/MM-DD"}"#);
        let outside = TestVault::new();
        symlink(&outside.root, vault.root.join("Daily")).unwrap();
        // Note creation must fail before any directory is created through
        // the symlinked folder outside the vault.
        let err = add_todo_under(&vault, day(20), "nope", None, None).unwrap_err();
        assert!(err.to_string().contains("outside the vault"), "err: {err}");
        assert_eq!(fs::read_dir(&outside.root).unwrap().count(), 0);
    }

    #[test]
    fn refuses_write_when_note_symlinks_outside() {
        let (vault, date) = vault_with("- [ ] open\n");
        let note = vault.root.join(TODAY);
        let outside = TestVault::new();
        let real = outside.write("target.md", "- [ ] precious\n");
        fs::remove_file(&note).unwrap();
        symlink(&real, &note).unwrap();
        let err = toggle_todo(&vault, date, 1, None).unwrap_err();
        // The daily-note path check resolves the symlink and refuses before
        // any write is attempted.
        assert!(err.to_string().contains("escapes vault root"), "err: {err}");
        assert_eq!(fs::read_to_string(&real).unwrap(), "- [ ] precious\n");
    }

    #[test]
    fn follows_in_vault_symlinked_note() {
        let (vault, date) = vault_with("- [ ] open\n");
        let note = vault.root.join(TODAY);
        let real = vault.write("Archive/2026-08-20.md", "- [ ] open\n");
        fs::remove_file(&note).unwrap();
        symlink(&real, &note).unwrap();
        toggle_todo(&vault, date, 1, None).unwrap();
        // The real in-vault file is updated and the user's symlink survives.
        assert!(fs::read_to_string(&real).unwrap().starts_with("- [x] open"));
        assert!(
            fs::symlink_metadata(&note)
                .unwrap()
                .file_type()
                .is_symlink()
        );
    }

    #[test]
    fn precreated_temp_symlink_cannot_redirect() {
        let (vault, date) = vault_with("- [ ] open\n");
        let note = vault.root.join(TODAY);
        let outside = TestVault::new();
        let victim = outside.write("victim.txt", "untouched\n");
        // The old predictable temp path, pre-created as a symlink to a file
        // outside the vault. The randomized temp name never collides with it.
        let stale = note.with_extension("md.tmp-obsidian-daily-qs");
        symlink(&victim, &stale).unwrap();
        toggle_todo(&vault, date, 1, None).unwrap();
        assert_eq!(fs::read_to_string(&victim).unwrap(), "untouched\n");
        assert!(
            fs::symlink_metadata(&stale)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert!(vault.read(TODAY).starts_with("- [x] open"));
    }

    #[test]
    fn read_snapshot_finds_archived_note() {
        let date = day(20);
        let (vault, archived) =
            archived_vault(date, "# 2026-08-20\n- [ ] old one\n- [x] old done\n");
        let snap = read_snapshot(&vault, date).unwrap();
        assert_eq!(snap.exists, Some(true));
        assert_eq!(snap.path, Some(archived.display().to_string()));
        let todos = snap.todos.unwrap();
        assert_eq!(todos.len(), 2);
        assert_eq!(todos[0].text, "old one");
        assert!(!todos[0].checked);
    }

    #[test]
    fn week_summary_counts_archived_days() {
        let date = day(19); // Wednesday
        let (vault, _) = archived_vault(date, "- [ ] open from archive\n- [x] done from archive\n");
        let week = week_summary_filtered(&vault, date, None).unwrap();
        let days = week.days.unwrap();
        let wed = days
            .iter()
            .find(|d| d.date == "2026-08-19")
            .expect("wednesday in week");
        assert!(wed.exists);
        assert_eq!(wed.open_count, 1);
        assert_eq!(wed.done_count, 1);
    }

    #[test]
    fn toggle_todo_edits_archived_note_in_place() {
        let date = day(20);
        let (vault, archived) = archived_vault(date, "- [ ] stale task\n");
        let snap = toggle_todo(&vault, date, 1, None).unwrap();
        assert_eq!(snap.exists, Some(true));
        assert_eq!(fs::read_to_string(&archived).unwrap(), "- [x] stale task\n");
        // The live path must not have been created.
        assert!(!vault.root().join("dailies/2026-08-20.md").exists());
    }

    #[test]
    fn carry_over_reads_open_todos_from_archived_previous_day() {
        let (vault, prev_path) = archived_vault(day(19), "- [ ] leftover\n- [x] finished\n");
        // Create today's live note so carry-over has a target.
        vault.write("dailies/2026-08-20.md", "- [ ] already here\n");
        carry_over(&vault, day(20), None).unwrap();
        let body = vault.read("dailies/2026-08-20.md");
        assert!(body.contains("leftover"));
        assert!(body.contains("already here"));
        // Archived note keeps only done todos after the move.
        assert_eq!(fs::read_to_string(&prev_path).unwrap(), "- [x] finished\n");
    }

    #[test]
    fn carry_over_skips_missing_yesterday_to_last_found() {
        // Yesterday missing, day before has open todos: the button count and
        // the move must use the last found note.
        let (vault, today) = vault_with("- [ ] today-only\n");
        vault.write(
            "Daily/2026-08-18.md",
            "- [ ] from-two-days-ago\n- [x] done\n",
        );
        assert!(!vault.root().join(YESTERDAY).exists());
        let snap = read_snapshot(&vault, today).unwrap();
        assert_eq!(snap.carry_over_count, Some(1));
        let snap = carry_over(&vault, today, None).unwrap();
        let texts: Vec<_> = snap.todos.unwrap().into_iter().map(|t| t.text).collect();
        assert!(texts.contains(&"from-two-days-ago".to_string()));
        assert_eq!(vault.read("Daily/2026-08-18.md"), "- [x] done\n");
    }

    #[test]
    fn carry_over_skips_done_yesterday_to_last_found() {
        // Yesterday exists but holds only done todos: look further back.
        let (vault, today) = vault_with("- [ ] today-only\n");
        vault.write(YESTERDAY, "- [x] finished yesterday\n");
        vault.write("Daily/2026-08-18.md", "- [ ] older leftover\n");
        let snap = read_snapshot(&vault, today).unwrap();
        assert_eq!(snap.carry_over_count, Some(1));
        carry_over(&vault, today, None).unwrap();
        assert!(vault.read(TODAY).contains("older leftover"));
        // Yesterday untouched, older note keeps only done (none left).
        assert_eq!(vault.read(YESTERDAY), "- [x] finished yesterday\n");
    }

    #[test]
    fn carry_over_prefers_nearest_day_with_open_todos() {
        // Both yesterday and the day before have open todos: carry the
        // nearest first; a second run drains the older backlog.
        let (vault, today) = vault_with("");
        vault.write(YESTERDAY, "- [ ] near\n");
        vault.write("Daily/2026-08-18.md", "- [ ] far\n");
        let snap = read_snapshot(&vault, today).unwrap();
        assert_eq!(snap.carry_over_count, Some(1));
        carry_over(&vault, today, None).unwrap();
        let body = vault.read(TODAY);
        assert!(body.contains("- [ ] near"), "body: {body}");
        assert!(!body.contains("- [ ] far"), "body: {body}");
        carry_over(&vault, today, None).unwrap();
        let body = vault.read(TODAY);
        assert!(body.contains("- [ ] far"), "body: {body}");
    }

    #[test]
    fn carry_over_with_no_previous_open_is_noop() {
        let (vault, today) = vault_with("- [ ] today-only\n");
        let snap = read_snapshot(&vault, today).unwrap();
        assert_eq!(snap.carry_over_count, Some(0));
        let snap = carry_over(&vault, today, None).unwrap();
        assert_eq!(snap.carry_over_count, Some(0));
    }
}
