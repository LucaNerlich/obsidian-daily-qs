//! Omarchy Quattro backend for Obsidian daily note todos.

use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use chrono::{Local, NaiveDate};
use clap::{Args, Parser, Subcommand};
use serde::Deserialize;

use obsidian_daily_qs::config::{Vault, VaultError};
use obsidian_daily_qs::status::{Snapshot, State, WeekSummary};
use obsidian_daily_qs::undo::UndoStore;
use obsidian_daily_qs::watch;
use obsidian_daily_qs::{
    add_todo_under, carry_over, defer_todo, delete_todo, edit_todo, open_in_obsidian,
    read_snapshot, read_snapshot_filtered, set_indent, toggle_todo, week_summary_filtered,
};

#[derive(Parser)]
#[command(
    name = "obsidian-daily-qs",
    version,
    about = "Backend for the Omarchy Obsidian Daily bar widget",
    long_about = "Reads and updates markdown checkbox todos in Obsidian daily \
                  notes for the Omarchy Quattro widget. Pass --vault or set \
                  OBSIDIAN_VAULT_ROOT, or hand the private fields over as one \
                  JSON object on stdin with --stdin (the widget path: nothing \
                  private in process arguments)."
)]
struct Cli {
    /// Absolute path to the Obsidian vault (overrides OBSIDIAN_VAULT_ROOT)
    #[arg(long, global = true)]
    vault: Option<PathBuf>,

    /// Optional archive folder pattern relative to the vault root
    /// (moment-style, e.g. dailies/_archive/YYYY) where old daily notes live
    #[arg(long, global = true)]
    archive_folder: Option<String>,

    /// Read private fields (`vault`, `archiveFolder`, `text`, `expectText`)
    /// as one JSON object from stdin instead of process arguments
    #[arg(long, global = true)]
    stdin: bool,

    #[command(subcommand)]
    command: Command,
}

#[derive(Args)]
struct LineArgs {
    #[arg(long)]
    line: usize,
    #[arg(long, conflicts_with = "stdin")]
    expect_text: Option<String>,
    #[arg(long)]
    date: Option<String>,
}

#[derive(Args)]
struct DayArgs {
    #[arg(long)]
    date: Option<String>,
    /// Markdown heading to filter or insert under (e.g. Todos); inserts fall
    /// back to the default Tasks/Todos placement when it is missing
    #[arg(long)]
    heading: Option<String>,
}

#[derive(Subcommand)]
enum Command {
    /// Print one status snapshot as a single JSON line and exit
    Status(DayArgs),
    /// Stream today's status snapshots as JSON lines when the note changes
    Watch {
        #[arg(long)]
        heading: Option<String>,
    },
    /// Add an open checkbox todo
    Add {
        /// Todo text (visible in process arguments; prefer --stdin from the widget)
        #[arg(long, conflicts_with = "stdin")]
        text: Option<String>,
        /// Nest under this 1-based todo line
        #[arg(long)]
        under_line: Option<usize>,
        #[command(flatten)]
        day: DayArgs,
    },
    /// Toggle a checkbox on the given 1-based source line
    Toggle(LineArgs),
    /// Rewrite the text of a todo on the given line
    Edit {
        /// New todo text (visible in process arguments; prefer --stdin)
        #[arg(long, conflicts_with = "stdin")]
        text: Option<String>,
        #[command(flatten)]
        at: LineArgs,
    },
    /// Delete a todo (optionally with nested children)
    Delete {
        #[command(flatten)]
        at: LineArgs,
        #[arg(long, default_value_t = false)]
        with_children: bool,
    },
    /// Move a todo to the next day's note (creates that note if missing)
    Defer {
        #[command(flatten)]
        at: LineArgs,
        #[arg(long, default_value_t = false)]
        with_children: bool,
        /// Insert under this markdown heading in the destination note
        #[arg(long)]
        heading: Option<String>,
    },
    /// Indent a todo one level
    Indent(LineArgs),
    /// Outdent a todo one level
    Outdent(LineArgs),
    /// Restore the previous note contents from the last mutation
    Undo,
    /// Print Mon–Sun open/done counts for the week containing `date`
    Week(DayArgs),
    /// Move the most recent previous daily note's still-open todos into the target day
    CarryOver(DayArgs),
    /// Create the daily note when missing, then open it in Obsidian
    Open {
        #[arg(long)]
        date: Option<String>,
    },
}

/// Private fields the widget sends on stdin so they never appear in argv.
///
/// `vault` and `archiveFolder` travel here too (#102): the widget's children
/// are long-lived (a watch runs for the whole session) and `/proc/<pid>/cmdline`
/// is readable by any local user on systems without `hidepid`.
///
/// `deny_unknown_fields` is load-bearing: an absent `expectText` means "no
/// stale-view check was requested", so a typo'd or snake_cased key would
/// otherwise be dropped silently and the mutation would run against a stale
/// view instead of erroring.
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StdinFields {
    text: Option<String>,
    expect_text: Option<String>,
    vault: Option<String>,
    archive_folder: Option<String>,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    // Read the private channel first, once. Every widget launch carries the
    // vault here, and a malformed payload must fail the command rather than
    // silently fall back to argv/env: a "no vault" fallback would read or
    // mutate the wrong vault.
    let stdin_fields = match cli.stdin.then(read_stdin_fields).transpose() {
        Ok(fields) => fields,
        Err(err) => return command_error(&cli.command, err),
    };
    // `Some` exactly when --stdin asked for the payload, so the field
    // resolution keeps treating "no stdin" as "argv only".
    let fields = stdin_fields.as_ref();
    if let Some(fields) = fields {
        let (takes_text, takes_expect) = command_fields(&cli.command);
        if let Err(err) = reject_unexpected(fields, takes_text, takes_expect) {
            return command_error(&cli.command, err);
        }
    }
    // Precedence: an explicit --vault wins over the payload, which wins over
    // OBSIDIAN_VAULT_ROOT inside Vault::resolve. Empty payload fields mean
    // "not sent".
    let vault_arg = cli.vault.or_else(|| {
        fields
            .and_then(|f| empty_to_none(f.vault.clone()))
            .map(PathBuf::from)
    });
    let archive_arg = cli
        .archive_folder
        .or_else(|| fields.and_then(|f| empty_to_none(f.archive_folder.clone())));
    let resolve = || Vault::resolve(vault_arg.clone(), archive_arg.clone());
    let run = |date: Option<String>, f: &SnapshotFn| {
        emit(watch::snapshot_for(
            resolve(),
            parse_date(date).map(Some),
            f,
        ))
    };
    let on_line = |at: LineArgs, f: &LineFn| {
        let expect_text = empty_to_none(match fields {
            Some(fields) => fields.expect_text.clone(),
            None => at.expect_text,
        });
        run(at.date, &|vault, d| {
            f(vault, d, at.line, expect_text.as_deref())
        })
    };
    // Resolve `text` before any vault lookup so `missing text` comes first.
    let text = match &cli.command {
        Command::Add { text, .. } | Command::Edit { text, .. } => {
            let resolved = match fields {
                Some(fields) => non_empty_field(fields.text.clone(), "text"),
                None => non_empty_field(text.clone(), "--text"),
            };
            match resolved {
                Ok(text) => text,
                Err(err) => return command_error(&cli.command, err),
            }
        }
        _ => String::new(),
    };
    match cli.command {
        Command::Status(DayArgs { date, heading }) => run(date, &|vault, d| {
            read_snapshot_filtered(vault, d, heading.as_deref())
        }),
        Command::Watch { heading } => {
            watch::watch(vault_arg, archive_arg, heading);
            // The restart heuristic watches the child, not its status; a
            // long-running watch has no meaningful exit code to report.
            ExitCode::SUCCESS
        }
        Command::Add {
            under_line,
            day: DayArgs { date, heading },
            ..
        } => run(date, &|vault, d| {
            add_todo_under(vault, d, &text, under_line, heading.as_deref())
        }),
        Command::Toggle(at) => on_line(at, &toggle_todo),
        Command::Edit { at, .. } => on_line(at, &|v, d, l, e| edit_todo(v, d, l, e, &text)),
        Command::Delete { at, with_children } => {
            on_line(at, &|v, d, l, e| delete_todo(v, d, l, e, with_children))
        }
        Command::Defer {
            at,
            with_children,
            heading,
        } => on_line(at, &|v, d, l, e| {
            defer_todo(v, d, l, e, with_children, heading.as_deref())
        }),
        Command::Indent(at) => on_line(at, &|v, d, l, e| set_indent(v, d, l, e, 1)),
        Command::Outdent(at) => on_line(at, &|v, d, l, e| set_indent(v, d, l, e, -1)),
        Command::Undo => {
            let undo = UndoStore::from_env();
            emit(
                resolve()
                    .and_then(|vault| {
                        let date = undo.undo(&vault)?;
                        read_snapshot(&vault, date)
                    })
                    .unwrap_or_else(Snapshot::from),
            )
        }
        Command::Week(DayArgs { date, heading }) => {
            let out = match resolve() {
                Ok(vault) => match parse_date(date) {
                    Ok(d) => {
                        week_summary_filtered(&vault, d, heading.as_deref()).unwrap_or_else(|err| {
                            WeekSummary::error(err.to_string(), err.error_code())
                        })
                    }
                    Err(err) => WeekSummary::error(err, "io"),
                },
                Err(err) => WeekSummary::error(err.to_string(), err.error_code()),
            };
            emit_json(&out, matches!(out.state, State::Error))
        }
        Command::CarryOver(DayArgs { date, heading }) => {
            run(date, &|vault, d| carry_over(vault, d, heading.as_deref()))
        }
        Command::Open { date } => run(date, &open_in_obsidian),
    }
}

type SnapshotFn<'a> = dyn Fn(&Vault, NaiveDate) -> Result<Snapshot, VaultError> + 'a;
type LineFn<'a> =
    dyn Fn(&Vault, NaiveDate, usize, Option<&str>) -> Result<Snapshot, VaultError> + 'a;

fn read_stdin_fields() -> Result<StdinFields, String> {
    let mut buf = String::new();
    io::stdin()
        .read_to_string(&mut buf)
        .map_err(|err| format!("failed to read stdin: {err}"))?;
    let trimmed = buf.trim();
    if trimmed.is_empty() {
        return Err("expected JSON fields on stdin".into());
    }
    // Parse to a value first: serde_derive also accepts a positional (array)
    // form for a struct, which `deny_unknown_fields` does not police — an array
    // body would decode positionally and a mistyped expectation would be
    // silently dropped, exactly the bug this guard exists to prevent.
    let value: serde_json::Value =
        serde_json::from_str(trimmed).map_err(|_| STDIN_SHAPE_ERROR.to_string())?;
    if !value.is_object() {
        return Err(STDIN_SHAPE_ERROR.into());
    }
    // Never format serde's error verbatim: its type errors quote the offending
    // value, which can be the user's private todo text, and this message is
    // surfaced by the widget.
    serde_json::from_value(value).map_err(|_| STDIN_SHAPE_ERROR.into())
}

const STDIN_SHAPE_ERROR: &str = "invalid stdin JSON: expected an object with \
     `vault`/`archiveFolder`/`text`/`expectText`";

/// Which todo fields each command accepts from the payload. The transport
/// fields (`vault`, `archiveFolder`) are accepted everywhere; a payload that
/// names a field the command does not use is rejected by
/// [`reject_unexpected`] rather than silently dropped.
fn command_fields(command: &Command) -> (bool, bool) {
    match command {
        Command::Add { .. } => (true, false),
        Command::Edit { .. } => (true, true),
        Command::Toggle(_)
        | Command::Delete { .. }
        | Command::Defer { .. }
        | Command::Indent(_)
        | Command::Outdent(_) => (false, true),
        Command::Status(_)
        | Command::Watch { .. }
        | Command::Week(_)
        | Command::Undo
        | Command::CarryOver(_)
        | Command::Open { .. } => (false, false),
    }
}

/// Reject a non-empty field the command does not take. Silently ignoring it
/// would let a producer that names the expected text `text` skip the
/// stale-view guard and mutate the wrong line with a success result (#53).
fn reject_unexpected(
    fields: &StdinFields,
    takes_text: bool,
    takes_expect: bool,
) -> Result<(), String> {
    if !takes_text && fields.text.as_deref().is_some_and(|t| !t.trim().is_empty()) {
        return Err(if takes_expect {
            "unexpected `text` on stdin: this command takes `expectText`".into()
        } else {
            "unexpected `text` on stdin: this command takes no todo text".into()
        });
    }
    if !takes_expect
        && fields
            .expect_text
            .as_deref()
            .is_some_and(|t| !t.trim().is_empty())
    {
        return Err(if takes_text {
            "unexpected `expectText` on stdin: this command takes only `text`".into()
        } else {
            "unexpected `expectText` on stdin: this command takes no expectation".into()
        });
    }
    Ok(())
}

/// The failure shape each command reports: `week` answers with a
/// [`WeekSummary`], everything else with a [`Snapshot`].
fn command_error(command: &Command, message: String) -> ExitCode {
    match command {
        Command::Week(_) => {
            let out = WeekSummary::error(message, "io");
            emit_json(&out, true)
        }
        _ => emit(Snapshot::error_with_code(message, "io")),
    }
}

fn non_empty_field(value: Option<String>, name: &str) -> Result<String, String> {
    empty_to_none(value).ok_or_else(|| format!("missing {name}"))
}

fn empty_to_none(value: Option<String>) -> Option<String> {
    value
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn parse_date(date: Option<String>) -> Result<NaiveDate, String> {
    match date {
        None => Ok(Local::now().date_naive()),
        Some(s) => NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d")
            .map_err(|_| format!("invalid --date {s:?}; expected YYYY-MM-DD")),
    }
}

fn emit(snap: Snapshot) -> ExitCode {
    let failed = matches!(snap.state, State::Error);
    emit_json(&snap, failed)
}

/// Write one JSON line to stdout and report the outcome as a process status.
///
/// A one-shot command that produced an error snapshot, or whose output did not
/// reach the caller, must not exit 0: `cmd || fallback`, CI steps and shell
/// wrappers would otherwise treat a failed mutation as success.
fn emit_json<T: serde::Serialize>(value: &T, failed: bool) -> ExitCode {
    let line = serde_json::to_string(value).expect("serializes");
    let mut out = io::stdout().lock();
    let written = writeln!(out, "{line}").and_then(|()| out.flush());
    if let Err(err) = written {
        // Never panic on a closed stdout (see #12). A reader that went away
        // (`cmd | head`) consumed what it asked for, so that is not a failure;
        // any other write error means the caller did not get the output.
        return if err.kind() == io::ErrorKind::BrokenPipe {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
