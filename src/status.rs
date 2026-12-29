//! JSON snapshot types shared by the CLI and QML frontend.

use serde::Serialize;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    #[default]
    Ok,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TodoItem {
    /// 1-based source line number in the daily note.
    pub line: usize,
    pub checked: bool,
    pub text: String,
    /// Nesting level under its parent todo: 0 = top-level, 1 = first level
    /// of indentation, … Raw indentation is normalized so a todo never nests
    /// more than one level deeper than the todo before it.
    pub depth: usize,
    /// 1-based line of the nearest preceding todo at a shallower depth
    /// (the parent), if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_line: Option<usize>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub state: State,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exists: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open_count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub done_count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub todos: Option<Vec<TodoItem>>,
    /// `obsidian://open?vault=…&file=…` for the daily note, or the absolute
    /// `obsidian://open?path=…` fallback when the vault-relative form cannot be
    /// used (see `open_uri` in `open.rs`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub obsidian_uri: Option<String>,
    /// Open todos on the most recent previous daily note with open items
    /// (for carry-over UI).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub carry_over_count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_today: Option<bool>,
    /// Relative template path from daily-notes.json when configured.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub template_name: Option<String>,
    /// True when a template is configured and the note exists.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_from_template: Option<bool>,
    /// Machine-stable error class for UI empty states (`missing_vault`, …).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DaySummary {
    pub date: String,
    pub open_count: usize,
    pub done_count: usize,
    pub exists: bool,
    pub is_today: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WeekSummary {
    pub state: State,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub days: Option<Vec<DaySummary>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl Snapshot {
    pub fn error_with_code(message: impl Into<String>, code: impl Into<String>) -> Self {
        Self {
            state: State::Error,
            error_code: Some(code.into()),
            error: Some(message.into()),
            ..Self::default()
        }
    }

    pub fn ok(date: String, path: String, exists: bool, todos: Vec<TodoItem>) -> Self {
        let done_count = todos.iter().filter(|t| t.checked).count();
        Self {
            date: Some(date),
            path: Some(path),
            exists: Some(exists),
            open_count: Some(todos.len() - done_count),
            done_count: Some(done_count),
            todos: Some(todos),
            ..Self::default()
        }
    }
}

impl From<crate::config::VaultError> for Snapshot {
    fn from(err: crate::config::VaultError) -> Self {
        Self::error_with_code(err.to_string(), err.error_code())
    }
}

impl WeekSummary {
    pub fn error(message: impl Into<String>, code: impl Into<String>) -> Self {
        Self {
            state: State::Error,
            days: None,
            error_code: Some(code.into()),
            error: Some(message.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_ok_snapshot() {
        let todo = |line, depth, parent_line| TodoItem {
            line,
            checked: false,
            text: "Ship".into(),
            depth,
            parent_line,
        };
        let snap = Snapshot::ok(
            "2026-08-20".into(),
            "/vault/2026-08-20.md".into(),
            true,
            vec![todo(3, 0, None), todo(4, 1, Some(3))],
        );
        let json = serde_json::to_value(&snap).unwrap();
        assert_eq!(json["state"], "ok");
        assert_eq!(json["openCount"], 2);
        assert_eq!(json["doneCount"], 0);
        assert_eq!(json["todos"][0]["line"], 3);
        assert_eq!(json["todos"][0]["depth"], 0);
        assert!(json["todos"][0].get("parentLine").is_none());
        assert_eq!(json["todos"][1]["depth"], 1);
        assert_eq!(json["todos"][1]["parentLine"], 3);
    }

    #[test]
    fn serializes_error_snapshot() {
        let json =
            serde_json::to_string(&Snapshot::error_with_code("missing vault", "io")).unwrap();
        assert!(json.contains(r#""state":"error""#));
        assert!(json.contains("missing vault"));
    }
}
