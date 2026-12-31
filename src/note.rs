//! Parsed-note value and note session: markdown checkbox parsing, fence and
//! heading agreement, snapshot enrichment, and the note read/mutate protocol.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use chrono::{Datelike, NaiveDate};
use regex::Regex;

use crate::config::{DailyNotesConfig, Vault, VaultError};
use crate::open;
use crate::status::{DaySummary, Snapshot, State, TodoItem, WeekSummary};
use crate::undo::UndoStore;
use crate::vault_io::{create_dir_all_in_vault, write_atomic};

// Compiled once per process; parsing runs on every poll of the bar widget.

static CHECKBOX_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\s*)([-*+])\s+\[([ xX])\](\s+)(.*)$").expect("checkbox regex"));

static TASKS_HEADING_RE: LazyLock<Regex> = LazyLock::new(|| {
    // Accept both "Tasks" and "Todos" headings (case-insensitive).
    Regex::new(r"(?i)^#{1,6}\s+(tasks|todos)\s*$").expect("tasks heading regex")
});

/// Matcher for markdown ATX headings (up to 3 leading spaces, optional closing
/// hashes). Shared by the heading filter and the insert path so both agree on
/// which lines delimit a section.
static ANY_HEADING_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^ {0,3}(#{1,6})[ \t]+(.*?)(?:[ \t]+#+)?[ \t]*$").expect("heading regex")
});

#[derive(Default)]
struct FenceScanner {
    open: Option<(u8, usize)>,
}

impl FenceScanner {
    /// Returns `true` for an opening/closing fence or a line inside one.
    fn is_fenced(&mut self, line: &str) -> bool {
        let bytes = line.as_bytes();
        let indent = bytes.iter().take_while(|&&byte| byte == b' ').count();
        if indent > 3 {
            return self.open.is_some();
        }

        let Some(&marker) = bytes.get(indent) else {
            return self.open.is_some();
        };
        if marker != b'`' && marker != b'~' {
            return self.open.is_some();
        }
        let length = bytes[indent..]
            .iter()
            .take_while(|&&byte| byte == marker)
            .count();

        if let Some((open_marker, open_length)) = self.open {
            if marker == open_marker
                && length >= open_length
                && bytes[indent + length..].iter().all(u8::is_ascii_whitespace)
            {
                self.open = None;
            }
            return true;
        }

        if length < 3 || (marker == b'`' && bytes[indent + length..].contains(&b'`')) {
            return false;
        }
        self.open = Some((marker, length));
        true
    }
}

/// Lines that are a fence marker or sit inside a fenced code block.
///
/// A checkbox-looking line in a code sample is not a todo. The read path, the
/// heading filter and the insert placement all consult this mask so they agree
/// on where the note's real todos are; otherwise the widget lists code lines,
/// counts them, and writes new todos inside the fence.
fn fence_mask(lines: &[&str]) -> Vec<bool> {
    let mut scanner = FenceScanner::default();
    lines.iter().map(|line| scanner.is_fenced(line)).collect()
}

/// Count indentation levels of a checkbox prefix: every tab is one level,
/// every two spaces one level (matches Obsidian's list indentation).
fn indent_level(indent: &str) -> usize {
    let tabs = indent.chars().filter(|c| *c == '\t').count();
    let spaces = indent.chars().filter(|c| *c == ' ').count();
    tabs + spaces / 2
}

/// A parsed note: lines, fenced-line mask and normalized checkbox todos.
///
/// Every consumer (read, heading filter, style inference, insertion, line
/// checks) queries this one value so fence and heading agreement cannot drift
/// between call sites, and each operation parses the note once.
pub(crate) struct NoteDoc<'a> {
    lines: Vec<&'a str>,
    fenced: Vec<bool>,
    todos: Vec<TodoItem>,
}

impl<'a> NoteDoc<'a> {
    pub fn parse(content: &'a str) -> Self {
        let lines: Vec<&str> = content.lines().collect();
        let fenced = fence_mask(&lines);
        let mut todos = Vec::new();
        // Line numbers of open ancestors, indexed by depth (stack[d] has depth d).
        let mut stack: Vec<usize> = Vec::new();
        let mut last_depth = 0usize;
        for (idx, line) in lines.iter().enumerate() {
            if fenced[idx] {
                continue;
            }
            let Some(caps) = CHECKBOX_RE.captures(line) else {
                continue;
            };
            let line_no = idx + 1;
            let checked = !caps[3].eq(" ");
            let text = caps[5].to_string();
            let raw = indent_level(&caps[1]);
            let depth = if stack.is_empty() {
                0
            } else {
                raw.min(last_depth + 1)
            };
            while stack.len() > depth {
                stack.pop();
            }
            let parent_line = stack.last().copied();
            stack.push(line_no);
            last_depth = depth;
            todos.push(TodoItem {
                line: line_no,
                checked,
                text,
                depth,
                parent_line,
            });
        }
        Self {
            lines,
            fenced,
            todos,
        }
    }

    pub fn lines(&self) -> &[&'a str] {
        &self.lines
    }

    pub fn todos(&self) -> &[TodoItem] {
        &self.todos
    }

    pub fn into_todos(self) -> Vec<TodoItem> {
        self.todos
    }

    /// Todos under `heading` when set, otherwise every todo in the note.
    pub fn filtered_todos(&self, heading: Option<&str>) -> Vec<TodoItem> {
        let Some(want) = heading.map(str::trim).filter(|s| !s.is_empty()) else {
            return self.todos.clone();
        };
        let want_l = want.to_lowercase();
        let ranges: Vec<(usize, usize)> = (0..self.lines.len())
            .filter(|&i| !self.fenced[i] && heading_is(self.lines[i], &want_l))
            .filter_map(|i| self.section_range_from(i))
            .collect();
        self.todos
            .iter()
            .filter(|t| ranges.iter().any(|&(a, b)| (a..b).contains(&(t.line - 1))))
            .cloned()
            .collect()
    }

    fn find_section(&self, matches: impl Fn(&str) -> bool) -> Option<(usize, usize)> {
        let idx = (0..self.lines.len()).find(|&i| !self.fenced[i] && matches(self.lines[i]))?;
        self.section_range_from(idx)
    }

    /// Section content range starting after the heading at `idx`: until the
    /// next same-or-higher heading, ignoring heading-like lines inside fenced
    /// code blocks.
    fn section_range_from(&self, idx: usize) -> Option<(usize, usize)> {
        let level = ANY_HEADING_RE.captures(self.lines[idx])?[1].len();
        let section_start = idx + 1;
        let section_end = (section_start..self.lines.len())
            .find(|&i| {
                !self.fenced[i]
                    && ANY_HEADING_RE
                        .captures(self.lines[i])
                        .is_some_and(|next| next[1].len() <= level)
            })
            .unwrap_or(self.lines.len());
        Some((section_start, section_end))
    }

    /// First checkbox run in `[from, to)`, including single blank lines between
    /// items. Stops at headings, paragraphs, or other non-todo content.
    fn first_todo_region(&self, from: usize, to: usize) -> Option<(usize, usize)> {
        let start = (from..to).find(|&i| !self.fenced[i] && CHECKBOX_RE.is_match(self.lines[i]))?;
        let mut last = start;
        let mut i = start + 1;
        while i < to {
            if self.fenced[i] {
                break;
            }
            if CHECKBOX_RE.is_match(self.lines[i]) {
                last = i;
                i += 1;
                continue;
            }
            if self.lines[i].trim().is_empty() {
                i += 1;
                continue;
            }
            break;
        }
        Some((start, last + 1))
    }

    /// `true` when at least one adjacent todo pair has no blank line between
    /// them. `None` when the range has fewer than two checkboxes.
    fn compact_between(&self, start: usize, end: usize) -> Option<bool> {
        let todos: Vec<usize> = (start..end)
            .filter(|&i| !self.fenced[i] && CHECKBOX_RE.is_match(self.lines[i]))
            .collect();
        (todos.len() >= 2).then(|| {
            todos
                .windows(2)
                .any(|w| !(w[0] + 1..w[1]).any(|j| self.lines[j].trim().is_empty()))
        })
    }

    /// Capture the checkbox on a 1-based line. Lines inside a fenced code
    /// block are rejected: the read path ignores them, so a mutation must not
    /// rewrite them either.
    pub fn checkbox_at(
        &self,
        line: usize,
        report_len: bool,
    ) -> Result<regex::Captures<'a>, VaultError> {
        let Some(current) = line
            .checked_sub(1)
            .and_then(|idx| self.lines.get(idx))
            .copied()
        else {
            return Err(VaultError::Io(if report_len {
                format!(
                    "line {line} is past end of file ({} lines)",
                    self.lines.len()
                )
            } else {
                format!("line {line} is past end of file")
            }));
        };
        if self.fenced[line - 1] {
            return Err(VaultError::Io(format!(
                "line {line} is inside a fenced code block"
            )));
        }
        CHECKBOX_RE
            .captures(current)
            .ok_or_else(|| VaultError::Io(format!("line {line} is not a checkbox todo")))
    }

    pub fn expect_line_text(
        &self,
        line: usize,
        expect_text: Option<&str>,
    ) -> Result<(), VaultError> {
        let Some(expected) = expect_text.map(str::trim).filter(|t| !t.is_empty()) else {
            return Ok(());
        };
        let at_line = self
            .todos
            .iter()
            .find(|t| t.line == line)
            .map(|t| t.text.as_str());
        match at_line {
            Some(actual) if actual.trim() == expected => Ok(()),
            Some(actual) => Err(VaultError::Io(format!(
                "stale view: line {line} now holds {:?} instead of {:?}; refetch and retry",
                actual.trim(),
                expected
            ))),
            None => Err(VaultError::Io(format!(
                "stale view: line {line} is no longer a todo; refetch and retry"
            ))),
        }
    }

    /// The todo at `line`, followed by its nested children when asked.
    pub fn subtree(&self, line: usize, with_children: bool) -> Result<Vec<TodoItem>, VaultError> {
        let mut todos = self.todos.iter().skip_while(|t| t.line != line);
        let target = todos
            .next()
            .cloned()
            .ok_or_else(|| VaultError::Io(format!("line {line} is not a todo")))?;
        let parent_depth = target.depth;
        let mut subtree = vec![target];
        if with_children {
            subtree.extend(todos.take_while(|t| t.depth > parent_depth).cloned());
        }
        Ok(subtree)
    }
}

pub fn parse_todos(content: &str) -> Vec<TodoItem> {
    NoteDoc::parse(content).into_todos()
}

pub(crate) fn check_line(line: usize) -> Result<(), VaultError> {
    if line == 0 {
        return Err(VaultError::Io("line must be >= 1".into()));
    }
    Ok(())
}

pub(crate) fn line_set(todos: &[TodoItem]) -> HashSet<usize> {
    todos.iter().map(|t| t.line).collect()
}

/// How checkbox lists are laid out in this vault's recent daily notes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TodoStyle {
    /// No blank line between sibling todos.
    pub compact: bool,
    /// One blank line between a heading and the first todo.
    pub blank_after_heading: bool,
}

const DEFAULT_TODO_STYLE: TodoStyle = TodoStyle {
    compact: true,
    blank_after_heading: true,
};

/// Look back this many calendar days when the current note has no list yet.
const TODO_STYLE_LOOKBACK_DAYS: u64 = 14;

pub(crate) fn format_checkbox_lines(items: &[(usize, bool, String)]) -> Vec<String> {
    let mut prev_depth: Option<usize> = None;
    items
        .iter()
        .map(|(depth, checked, text)| {
            let d = match prev_depth {
                None => 0,
                Some(p) => (*depth).min(p + 1),
            };
            prev_depth = Some(d);
            let mark = if *checked { "x" } else { " " };
            format!("{}- [{mark}] {text}", "  ".repeat(d))
        })
        .collect()
}

pub(crate) fn infer_todo_style(
    vault: &Vault,
    config: &DailyNotesConfig,
    date: NaiveDate,
    current: &str,
) -> TodoStyle {
    let mut style = DEFAULT_TODO_STYLE;
    let mut compact_known = false;
    let mut heading_gap_known = false;
    let earlier = (1..=TODO_STYLE_LOOKBACK_DAYS)
        .map_while(|offset| date.checked_sub_days(chrono::Days::new(offset)))
        .filter_map(|prev| note_body(vault, config, prev));
    for body in std::iter::once(current.to_string()).chain(earlier) {
        if apply_style_from_content(
            &body,
            &mut style,
            &mut compact_known,
            &mut heading_gap_known,
        ) {
            break;
        }
    }
    style
}

fn note_body(vault: &Vault, config: &DailyNotesConfig, date: NaiveDate) -> Option<String> {
    let path = vault.resolved_note_path(config, date).ok()?;
    if !path.exists() {
        return None;
    }
    fs::read_to_string(path).ok()
}

/// Update the style from one note body; `true` once both style facts are known.
fn apply_style_from_content(
    content: &str,
    style: &mut TodoStyle,
    compact_known: &mut bool,
    heading_gap_known: &mut bool,
) -> bool {
    let doc = NoteDoc::parse(content);
    let Some((start, end)) = doc.first_todo_region(0, doc.lines().len()) else {
        return false;
    };
    if !*heading_gap_known {
        style.blank_after_heading = start > 0 && doc.lines()[start - 1].trim().is_empty();
        *heading_gap_known = true;
    }
    if !*compact_known && let Some(compact) = doc.compact_between(start, end) {
        style.compact = compact;
        *compact_known = true;
    }
    *compact_known && *heading_gap_known
}

fn is_title_heading(line: &str) -> bool {
    // Any heading level counts as the date/title heading when it is the
    // note's first content line (e.g. `## 2026-08-20` in daily-notes
    // templates). The caller only checks the first line after frontmatter
    // and blank lines, so H1-only matching would insert above `##` titles.
    let t = line.trim();
    let hashes = t.chars().take_while(|c| *c == '#').count();
    (1..=6).contains(&hashes) && t[hashes..].starts_with([' ', '\t'])
}

fn skip_frontmatter(lines: &[&str]) -> usize {
    if lines.first().is_none_or(|l| l.trim() != "---") {
        return 0;
    }
    for (idx, line) in lines.iter().enumerate().skip(1) {
        if line.trim() == "---" {
            return idx + 1;
        }
    }
    0
}

fn insert_items(out: &mut Vec<String>, at: usize, items: &[String], compact: bool) -> usize {
    let mut pos = at;
    if !compact && pos > 0 && !out[pos - 1].trim().is_empty() {
        out.insert(pos, String::new());
        pos += 1;
    }
    for (offset, item) in items.iter().enumerate() {
        if !compact && offset > 0 {
            out.insert(pos, String::new());
            pos += 1;
        }
        out.insert(pos, item.clone());
        pos += 1;
    }
    pos
}

fn ensure_blank_before_following(out: &mut Vec<String>, after: usize) {
    if after < out.len() && !out[after].trim().is_empty() {
        out.insert(after, String::new());
    }
}

pub(crate) fn insert_todo_lines(
    content: &str,
    items: &[String],
    style: TodoStyle,
    heading: Option<&str>,
) -> String {
    let doc = NoteDoc::parse(content);
    let lines = doc.lines();
    let mut out: Vec<String> = lines.iter().map(|s| (*s).to_string()).collect();

    // A configured heading wins when it names an existing section. A blank
    // or missing heading falls through to the default placement below, so
    // existing notes keep their behavior.
    let custom = heading
        .map(|h| h.trim().to_lowercase())
        .filter(|h| !h.is_empty())
        .and_then(|want| doc.find_section(|l| heading_is(l, &want)));
    if let Some((sec_start, sec_end)) =
        custom.or_else(|| doc.find_section(|l| TASKS_HEADING_RE.is_match(l)))
    {
        let compact = doc
            .first_todo_region(sec_start, sec_end)
            .and_then(|(start, end)| doc.compact_between(start, end))
            .unwrap_or(style.compact);
        let (at, needs_boundary_blank) = tasks_section_insert_at(lines, sec_start, sec_end);
        let after = insert_items(&mut out, at, items, compact);
        if needs_boundary_blank {
            ensure_blank_before_following(&mut out, after);
        }
        return finish_body(out);
    }

    if let Some((start, end)) = doc.first_todo_region(0, lines.len()) {
        let compact = doc.compact_between(start, end).unwrap_or(style.compact);
        let after = insert_items(&mut out, end, items, compact);
        ensure_blank_before_following(&mut out, after);
        return finish_body(out);
    }

    let mut at = skip_frontmatter(lines);
    while at < lines.len() && lines[at].trim().is_empty() {
        at += 1;
    }
    if at < lines.len() && is_title_heading(lines[at]) {
        at += 1;
    }
    let after_title = at;
    if style.blank_after_heading {
        if after_title < lines.len() && lines[after_title].trim().is_empty() {
            at = after_title + 1;
        } else if after_title > 0 {
            out.insert(after_title, String::new());
            at = after_title + 1;
        }
    } else {
        at = after_title;
    }
    let after = insert_items(&mut out, at, items, style.compact);
    ensure_blank_before_following(&mut out, after);
    finish_body(out)
}

/// Whether `line` is a heading whose trimmed title equals `want_l`,
/// case-insensitively, at any `#` level.
fn heading_is(line: &str, want_l: &str) -> bool {
    ANY_HEADING_RE
        .captures(line)
        .is_some_and(|caps| caps[2].trim().to_lowercase() == want_l)
}

fn tasks_section_insert_at(
    lines: &[&str],
    section_start: usize,
    section_end: usize,
) -> (usize, bool) {
    let mut at = section_end;
    while at > section_start && lines[at - 1].trim().is_empty() {
        at -= 1;
    }
    let mut needs_boundary_blank = false;
    if at == section_start && section_start < section_end && lines[section_start].trim().is_empty()
    {
        at += 1;
        if at == section_end {
            needs_boundary_blank = true;
        }
    }
    (at, needs_boundary_blank)
}

/// Re-join a body's lines, preserving the file's trailing-newline byte: a body
/// that ended with a blank line keeps it.
pub(crate) fn join_body(content: &str, lines: &[String]) -> String {
    let mut next = lines.join("\n");
    if content.ends_with('\n') && !next.is_empty() {
        next.push('\n');
    }
    next
}

/// Rewrite one 1-based line, leaving every other byte as it was.
pub(crate) fn rewrite_line(content: &str, line: usize, new_line: &str) -> String {
    let mut lines: Vec<String> = content.lines().map(|s| s.to_string()).collect();
    lines[line - 1] = new_line.to_string();
    join_body(content, &lines)
}

/// Drop the given 1-based lines, leaving every other byte as it was.
pub(crate) fn without_lines(content: &str, drop: &HashSet<usize>) -> String {
    let lines: Vec<String> = content
        .lines()
        .enumerate()
        .filter(|(i, _)| !drop.contains(&(i + 1)))
        .map(|(_, line)| line.to_string())
        .collect();
    join_body(content, &lines)
}

fn finish_body(out: Vec<String>) -> String {
    let mut body = out.join("\n");
    if !body.ends_with('\n') {
        body.push('\n');
    }
    body
}

fn expand_template(raw: &str, date: NaiveDate) -> String {
    // Minimal Obsidian template tokens used in daily note templates.
    raw.replace("{{date}}", &date.format("%Y-%m-%d").to_string())
        .replace("{{date:YYYY-MM-DD}}", &date.format("%Y-%m-%d").to_string())
        .replace("{{time}}", "")
}

fn load_template_body(vault: &Vault, config: &DailyNotesConfig, date: NaiveDate) -> String {
    if let Some(template_path) = vault.template_path(config)
        && let Ok(raw) = fs::read_to_string(&template_path)
    {
        return expand_template(&raw, date);
    }
    format!("# {}\n", date.format("%Y-%m-%d"))
}

/// How far back carry-over looks for the most recent previous daily note with
/// open todos. Covers weekend/vacation gaps without scanning forever; each
/// candidate is one small file read.
const CARRY_OVER_LOOKBACK_DAYS: u64 = 30;

/// Open count of the most recent previous day before `date` that still holds
/// open todos (the "last found" daily note), or `None` when no such note
/// exists in the lookback window.
pub(crate) fn carry_source(
    vault: &Vault,
    config: &DailyNotesConfig,
    date: NaiveDate,
) -> Result<Option<(NaiveDate, usize)>, VaultError> {
    for offset in 1..=CARRY_OVER_LOOKBACK_DAYS {
        let Some(prev) = date.checked_sub_days(chrono::Days::new(offset)) else {
            break;
        };
        let count = open_todo_items(vault, config, prev)?.len();
        if count > 0 {
            return Ok(Some((prev, count)));
        }
    }
    Ok(None)
}

pub(crate) fn open_todo_items(
    vault: &Vault,
    config: &DailyNotesConfig,
    date: NaiveDate,
) -> Result<Vec<TodoItem>, VaultError> {
    let path = vault.resolved_note_path(config, date)?;
    if !path.exists() {
        return Ok(Vec::new());
    }
    let content = fs::read_to_string(&path)
        .map_err(|e| VaultError::Io(format!("failed to read {}: {e}", path.display())))?;
    Ok(parse_todos(&content)
        .into_iter()
        .filter(|t| !t.checked)
        .collect())
}

/// Line mutation kinds understood by [`NoteSession::edit_line`].
pub(crate) enum LineEdit {
    Toggle,
    Edit { new_text: String },
    Indent(i32),
    Delete { with_children: bool },
}

/// An open, resolved daily note. This module owns the note protocol —
/// resolving config and path, reading, parsing, guarding the expected text,
/// recording undo, writing atomically and returning a fresh snapshot — so
/// callers issue one operation instead of re-running the steps themselves.
pub(crate) struct NoteSession<'v> {
    vault: &'v Vault,
    config: DailyNotesConfig,
    date: NaiveDate,
    path: PathBuf,
}

impl<'v> NoteSession<'v> {
    pub fn open(vault: &'v Vault, date: NaiveDate) -> Result<Self, VaultError> {
        let config = vault.daily_notes_config()?;
        let path = vault.resolved_note_path(&config, date)?;
        Ok(Self {
            vault,
            config,
            date,
            path,
        })
    }

    /// Build a session from an already-resolved vault, config and note path.
    pub fn from_parts(
        vault: &'v Vault,
        config: DailyNotesConfig,
        path: &Path,
        date: NaiveDate,
    ) -> Self {
        Self {
            vault,
            config,
            date,
            path: path.to_path_buf(),
        }
    }

    /// Same vault and config, resolved for another date.
    pub fn with_date(&self, date: NaiveDate) -> Result<Self, VaultError> {
        let path = self.vault.resolved_note_path(&self.config, date)?;
        Ok(Self {
            vault: self.vault,
            config: self.config.clone(),
            date,
            path,
        })
    }

    pub fn vault(&self) -> &'v Vault {
        self.vault
    }

    pub fn config(&self) -> &DailyNotesConfig {
        &self.config
    }

    pub fn date(&self) -> NaiveDate {
        self.date
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn exists(&self) -> bool {
        self.path.exists()
    }

    pub fn read_content(&self) -> Result<String, VaultError> {
        fs::read_to_string(&self.path)
            .map_err(|e| VaultError::Io(format!("failed to read {}: {e}", self.path.display())))
    }

    /// Create the note from the configured template when missing. Returns
    /// `true` when it created the file.
    pub fn ensure_exists(&self) -> Result<bool, VaultError> {
        if self.path.exists() {
            return Ok(false);
        }
        if let Some(parent) = self.path.parent() {
            create_dir_all_in_vault(self.vault.root(), parent)?;
        }
        let body = load_template_body(self.vault, &self.config, self.date);
        write_atomic(self.vault.root(), &self.path, &body)?;
        Ok(true)
    }

    /// Record the pre-mutation body and atomically replace it.
    pub fn write_with_undo(
        &self,
        undo: &UndoStore,
        before: &str,
        after: &str,
    ) -> Result<(), VaultError> {
        undo.record_before(self.vault, self.date, &self.path, before)?;
        write_atomic(self.vault.root(), &self.path, after)
    }

    /// Write a mutation with undo and return the fresh snapshot.
    pub fn commit(
        &self,
        undo: &UndoStore,
        before: &str,
        after: String,
    ) -> Result<Snapshot, VaultError> {
        self.write_with_undo(undo, before, &after)?;
        self.read_snapshot(None)
    }

    /// One line-addressed mutation protocol: validate the line, require the
    /// note, check the stale-view guard, parse once, rewrite, undo-record,
    /// write atomically and return the fresh snapshot.
    pub fn edit_line(
        &self,
        undo: &UndoStore,
        line: usize,
        expect_text: Option<&str>,
        edit: LineEdit,
    ) -> Result<Snapshot, VaultError> {
        check_line(line)?;
        if !self.exists() {
            return Err(VaultError::Io(format!(
                "daily note does not exist: {}",
                self.path.display()
            )));
        }
        let content = self.read_content()?;
        let doc = NoteDoc::parse(&content);
        doc.expect_line_text(line, expect_text)?;
        let next = match edit {
            LineEdit::Toggle => {
                let caps = doc.checkbox_at(line, true)?;
                let mark = if caps[3].eq(" ") { "x" } else { " " };
                let new_line = format!(
                    "{}{} [{}]{}{}",
                    &caps[1], &caps[2], mark, &caps[4], &caps[5]
                );
                rewrite_line(&content, line, &new_line)
            }
            LineEdit::Edit { new_text } => {
                let caps = doc.checkbox_at(line, false)?;
                let new_line = format!(
                    "{}{} [{}]{}{}",
                    &caps[1], &caps[2], &caps[3], &caps[4], new_text
                );
                rewrite_line(&content, line, &new_line)
            }
            LineEdit::Indent(delta) => {
                let caps = doc.checkbox_at(line, false)?;
                let mut level = indent_level(&caps[1]) as i32;
                level = (level + delta).max(0);
                let indent = "  ".repeat(level as usize);
                let new_line = format!(
                    "{}{} [{}]{}{}",
                    indent, &caps[2], &caps[3], &caps[4], &caps[5]
                );
                rewrite_line(&content, line, &new_line)
            }
            LineEdit::Delete { with_children } => {
                let drop = line_set(&doc.subtree(line, with_children)?);
                without_lines(&content, &drop)
            }
        };
        self.commit(undo, &content, next)
    }

    /// Read this note's snapshot, optionally filtering to a markdown heading.
    pub fn read_snapshot(&self, heading: Option<&str>) -> Result<Snapshot, VaultError> {
        let date_str = self.date.format("%Y-%m-%d").to_string();
        let path_str = self.path.display().to_string();
        let exists = self.exists();
        let todos = if exists {
            let content = self.read_content()?;
            NoteDoc::parse(&content).filtered_todos(heading)
        } else {
            Vec::new()
        };
        let mut snap = Snapshot::ok(date_str, path_str, exists, todos);
        self.enrich(&mut snap)?;
        Ok(snap)
    }

    fn enrich(&self, snap: &mut Snapshot) -> Result<(), VaultError> {
        snap.obsidian_uri = Some(open::open_uri(self.vault.root(), &self.path));
        let today = chrono::Local::now().date_naive();
        snap.is_today = Some(self.date == today);
        snap.carry_over_count =
            Some(carry_source(self.vault, &self.config, self.date)?.map_or(0, |(_, count)| count));
        if let Some(name) = self.config.template.clone() {
            snap.template_name = Some(name);
            let has_template = self
                .vault
                .template_path(&self.config)
                .is_some_and(|p| p.exists());
            snap.created_from_template = Some(has_template && self.path.exists());
        }
        Ok(())
    }
}

pub fn read_snapshot(vault: &Vault, date: NaiveDate) -> Result<Snapshot, VaultError> {
    NoteSession::open(vault, date)?.read_snapshot(None)
}

/// Like [`read_snapshot`], but when `heading` is set only todos under a
/// matching markdown heading (until the next same-or-higher heading) are
/// included.
pub fn read_snapshot_filtered(
    vault: &Vault,
    date: NaiveDate,
    heading: Option<&str>,
) -> Result<Snapshot, VaultError> {
    NoteSession::open(vault, date)?.read_snapshot(heading)
}

/// Mon–Sun counts for the week containing `anchor`. When `heading` is set each
/// day counts only the todos under a matching markdown heading — the same
/// filter the day view uses, so the week strip cannot report work the panel
/// says does not exist.
pub fn week_summary_filtered(
    vault: &Vault,
    anchor: NaiveDate,
    heading: Option<&str>,
) -> Result<WeekSummary, VaultError> {
    let today = chrono::Local::now().date_naive();
    let days_from_mon = anchor.weekday().num_days_from_monday();
    let monday = anchor
        .checked_sub_days(chrono::Days::new(days_from_mon as u64))
        .unwrap_or(anchor);
    let mut days = Vec::with_capacity(7);
    for offset in 0..7u64 {
        let d = monday
            .checked_add_days(chrono::Days::new(offset))
            .unwrap_or(monday);
        let snap = read_snapshot_filtered(vault, d, heading)?;
        days.push(DaySummary {
            date: d.format("%Y-%m-%d").to_string(),
            open_count: snap.open_count.unwrap_or(0),
            done_count: snap.done_count.unwrap_or(0),
            exists: snap.exists.unwrap_or(false),
            is_today: d == today,
        });
    }
    Ok(WeekSummary {
        state: State::Ok,
        days: Some(days),
        error_code: None,
        error: None,
    })
}
