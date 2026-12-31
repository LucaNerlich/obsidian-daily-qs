//! Obsidian daily-notes backend for the Omarchy Quattro bar widget.

pub mod config;
pub mod format;
mod note;
pub mod open;
pub mod status;
#[cfg(test)]
mod test_util;
pub mod todos;
pub mod undo;
mod vault_io;
pub mod watch;

pub use config::{DailyNotesConfig, Vault, VaultError};
pub use status::{DaySummary, Snapshot, State, TodoItem, WeekSummary};
pub use todos::{
    add_todo_under, carry_over, defer_todo, delete_todo, edit_todo, ensure_note, open_in_obsidian,
    read_snapshot, read_snapshot_filtered, set_indent, toggle_todo, week_summary_filtered,
};

/// Restore the previous note contents from the last mutation.
pub fn undo_last(vault: &Vault) -> Result<Snapshot, VaultError> {
    let date = undo::UndoStore::from_env().undo(vault)?;
    todos::read_snapshot(vault, date)
}
