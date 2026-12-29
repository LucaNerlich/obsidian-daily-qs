//! Resolve the Obsidian vault and daily-notes plugin settings.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use chrono::NaiveDate;
use serde::Deserialize;

use crate::format;

pub const VAULT_ENV: &str = "OBSIDIAN_VAULT_ROOT";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vault {
    pub root: PathBuf,
    /// Optional archive folder pattern (moment-style, e.g.
    /// `dailies/_archive/YYYY`) relative to the vault root, from the
    /// `--archive-folder` flag / `archiveFolder` bar setting.
    pub archive: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DailyNotesConfig {
    /// Relative folder under the vault root (may be empty).
    pub folder: String,
    /// Moment-style date format used for the note path/name.
    pub format: String,
    /// Optional template note path relative to the vault root (no `.md`).
    pub template: Option<String>,
}

impl Default for DailyNotesConfig {
    fn default() -> Self {
        Self {
            folder: String::new(),
            format: "YYYY-MM-DD".to_string(),
            template: None,
        }
    }
}

#[derive(Debug, Deserialize)]
struct DailyNotesJson {
    folder: Option<String>,
    format: Option<String>,
    template: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VaultError {
    MissingEnv,
    EmptyEnv,
    NotADirectory(PathBuf),
    Io(String),
    BadFormat(String),
}

impl std::fmt::Display for VaultError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingEnv => write!(
                f,
                "{VAULT_ENV} is not set (or pass --vault / set vaultPath in bar settings)"
            ),
            Self::EmptyEnv => write!(f, "vault path is empty"),
            Self::NotADirectory(p) => write!(f, "vault root is not a directory: {}", p.display()),
            Self::Io(msg) => write!(f, "{msg}"),
            Self::BadFormat(msg) => write!(f, "daily note format: {msg}"),
        }
    }
}

impl VaultError {
    pub fn error_code(&self) -> &'static str {
        match self {
            Self::MissingEnv | Self::EmptyEnv => "missing_vault",
            Self::NotADirectory(_) => "bad_vault",
            Self::BadFormat(_) => "bad_format",
            Self::Io(_) => "io",
        }
    }
}

impl Vault {
    /// Resolve vault from an optional CLI `--vault` path, else
    /// `OBSIDIAN_VAULT_ROOT`, plus an optional `--archive-folder` pattern.
    pub fn resolve(
        cli_vault: Option<PathBuf>,
        cli_archive: Option<String>,
    ) -> Result<Self, VaultError> {
        let vault = match cli_vault {
            Some(path) => Self::from_path(path)?,
            None => Self::from_env()?,
        };
        Ok(Self {
            archive: cli_archive
                .map(|s| sanitize_rel(s.trim().trim_matches('/').to_string()))
                .filter(|s| !s.is_empty()),
            ..vault
        })
    }

    pub fn from_path(path: impl AsRef<Path>) -> Result<Self, VaultError> {
        let trimmed = path.as_ref().to_string_lossy();
        let trimmed = trimmed.trim();
        if trimmed.is_empty() {
            return Err(VaultError::EmptyEnv);
        }
        let root = PathBuf::from(trimmed);
        if !root.is_dir() {
            return Err(VaultError::NotADirectory(root));
        }
        Ok(Self {
            root,
            archive: None,
        })
    }

    pub fn from_env() -> Result<Self, VaultError> {
        match env::var(VAULT_ENV) {
            Err(env::VarError::NotPresent) => Err(VaultError::MissingEnv),
            Err(env::VarError::NotUnicode(_)) => Err(VaultError::EmptyEnv),
            Ok(value) => Self::from_path(value),
        }
    }

    pub fn daily_notes_config(&self) -> Result<DailyNotesConfig, VaultError> {
        let path = self.root.join(".obsidian").join("daily-notes.json");
        if !path.exists() {
            return Ok(DailyNotesConfig::default());
        }
        let raw = fs::read_to_string(&path)
            .map_err(|e| VaultError::Io(format!("failed to read {}: {e}", path.display())))?;
        let parsed: DailyNotesJson = serde_json::from_str(&raw)
            .map_err(|e| VaultError::Io(format!("failed to parse {}: {e}", path.display())))?;
        Ok(DailyNotesConfig {
            folder: sanitize_rel(
                parsed
                    .folder
                    .map(|s| s.trim().trim_matches('/').to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_default(),
            ),
            format: parsed
                .format
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "YYYY-MM-DD".to_string()),
            template: parsed
                .template
                .map(|s| s.trim().trim_end_matches(".md").to_string())
                .filter(|s| !s.is_empty())
                .map(sanitize_rel)
                .filter(|s| !s.is_empty()),
        })
    }

    pub fn daily_note_path(
        &self,
        config: &DailyNotesConfig,
        date: NaiveDate,
    ) -> Result<PathBuf, VaultError> {
        let relative =
            format::format_moment(&config.format, date).map_err(VaultError::BadFormat)?;
        self.note_path(&config.folder, &relative)
    }

    /// Resolve where `date`'s note actually lives. The primary path wins when
    /// it exists; otherwise an archive pattern set via `--archive-folder`
    /// (e.g. `dailies/_archive/YYYY`) is checked. When neither exists the
    /// primary path is returned so note creation keeps targeting the live
    /// folder.
    pub fn resolved_note_path(
        &self,
        config: &DailyNotesConfig,
        date: NaiveDate,
    ) -> Result<PathBuf, VaultError> {
        let primary = self.daily_note_path(config, date)?;
        if self.archive.is_some() && !primary.is_file() {
            let archive = self.archive_note_path(config, date)?;
            if archive.is_file() {
                return Ok(archive);
            }
        }
        Ok(primary)
    }

    /// Build the archived location of `date`'s note from the configured
    /// moment-style folder pattern (e.g. `dailies/_archive/YYYY`) relative to
    /// the vault root, appending the formatted note file name from
    /// `config.format`.
    pub fn archive_note_path(
        &self,
        config: &DailyNotesConfig,
        date: NaiveDate,
    ) -> Result<PathBuf, VaultError> {
        let pattern = self
            .archive
            .as_deref()
            .ok_or_else(|| VaultError::BadFormat("archive pattern is not configured".into()))?;
        let relative = format::format_moment(pattern, date).map_err(VaultError::BadFormat)?;
        let name = format::format_moment(&config.format, date).map_err(VaultError::BadFormat)?;
        self.note_path(&relative, &name)
    }

    pub fn template_path(&self, config: &DailyNotesConfig) -> Option<PathBuf> {
        self.note_path("", config.template.as_ref()?).ok()
    }

    /// Join `folder/name` under the vault root, rejecting escaping components.
    /// Either part may include `/` for subfolders.
    fn note_path(&self, folder: &str, name: &str) -> Result<PathBuf, VaultError> {
        let mut path = self.root.clone();
        for part in folder.split('/').chain(name.split('/')) {
            push_safe_component(&mut path, part)?;
        }
        with_md_suffix(&mut path);
        ensure_under_root(&self.root, &path)?;
        Ok(path)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }
}

/// Drop empty / `.` / `..` path segments so settings cannot escape the vault.
fn sanitize_rel(value: String) -> String {
    value
        .split('/')
        .filter(|p| !p.is_empty() && *p != "." && *p != "..")
        .collect::<Vec<_>>()
        .join("/")
}

/// Append the note extension unless the file name already carries it.
///
/// `Path::extension()` cannot be used as an "is it suffixed" test on its own: a
/// daily-notes format like `DD.MM.YYYY` renders "20.08.2026", whose extension
/// is "2026", and `set_extension("md")` would rewrite that to "20.08.md"
/// instead of appending. Comparing the extension to `md` and *appending* keeps
/// both cases right, and a format that already ends in `.md` is not doubled.
fn with_md_suffix(path: &mut PathBuf) {
    let already_md = path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("md"));
    if already_md {
        return;
    }
    if let Some(name) = path.file_name() {
        let mut suffixed = name.to_os_string();
        suffixed.push(".md");
        path.set_file_name(suffixed);
    }
}

fn push_safe_component(path: &mut PathBuf, part: &str) -> Result<(), VaultError> {
    if part.is_empty() || part == "." {
        return Ok(());
    }
    if part == ".." || part.contains('\0') {
        return Err(VaultError::Io(format!(
            "refusing path component that escapes the vault: {part:?}"
        )));
    }
    path.push(part);
    Ok(())
}

fn ensure_under_root(root: &Path, path: &Path) -> Result<(), VaultError> {
    // Construction-time guard: paths are built from the vault root with `..`
    // rejected, so a component-wise prefix check must hold. For paths that
    // already exist this also resolves symlinks (including a symlinked root
    // or daily-notes folder) and verifies the real location, so reads cannot
    // be redirected outside the vault. Write paths re-verify the resolved
    // target at the filesystem operation in `todos.rs`, where it is
    // race-free.
    if !path.starts_with(root) {
        return Err(VaultError::Io(format!(
            "resolved path escapes vault root: {}",
            path.display()
        )));
    }
    if let (Ok(real), Ok(real_root)) = (path.canonicalize(), root.canonicalize())
        && !real.starts_with(&real_root)
    {
        return Err(VaultError::Io(format!(
            "resolved path escapes vault root: {} resolves to {}",
            path.display(),
            real.display()
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{TestVault, day};

    fn vault_with(json: &str) -> (TestVault, DailyNotesConfig) {
        let vault = TestVault::new();
        vault.settings(json);
        let cfg = vault.daily_notes_config().unwrap();
        (vault, cfg)
    }

    fn archived(pattern: &str) -> (TestVault, DailyNotesConfig) {
        let vault = TestVault::daily("dailies").with_archive(pattern);
        let cfg = vault.daily_notes_config().unwrap();
        (vault, cfg)
    }

    const LIVE: &str = "dailies/2026-08-20.md";
    const ARCHIVED: &str = "dailies/_archive/2026/2026-08-20.md";

    #[test]
    fn defaults_when_settings_missing() {
        let vault = TestVault::new();
        let cfg = vault.daily_notes_config().unwrap();
        assert_eq!(cfg.folder, "");
        assert_eq!(cfg.format, "YYYY-MM-DD");
        assert!(cfg.template.is_none());
        let path = vault.daily_note_path(&cfg, day(20)).unwrap();
        assert_eq!(path, vault.root.join("2026-08-20.md"));
    }

    #[test]
    fn dotted_date_format_still_gets_md_suffix() {
        let (vault, cfg) = vault_with(r#"{"folder":"Daily","format":"DD.MM.YYYY"}"#);
        assert_eq!(
            vault.daily_note_path(&cfg, day(20)).unwrap(),
            vault.root.join("Daily/20.08.2026.md")
        );
    }

    #[test]
    fn year_first_dotted_format_gets_md_suffix() {
        let (vault, cfg) = vault_with(r#"{"format":"YYYY.MM.DD"}"#);
        assert_eq!(
            vault.daily_note_path(&cfg, day(20)).unwrap(),
            vault.root.join("2026.08.20.md")
        );
    }

    #[test]
    fn an_existing_md_suffix_is_not_doubled() {
        let (vault, cfg) =
            vault_with(r#"{"format":"YYYY-MM-DD.md","template":"Templates/Daily.md"}"#);
        assert_eq!(
            vault.daily_note_path(&cfg, day(20)).unwrap(),
            vault.root.join("2026-08-20.md")
        );
        assert_eq!(
            vault.template_path(&cfg).unwrap(),
            vault.root.join("Templates/Daily.md")
        );
    }

    #[test]
    fn reads_folder_format_and_nested_date() {
        let (vault, cfg) = vault_with(
            r#"{"folder":"Daily","format":"YYYY/MM/YYYY-MM-DD","template":"Templates/Daily"}"#,
        );
        assert_eq!(cfg.folder, "Daily");
        assert_eq!(cfg.format, "YYYY/MM/YYYY-MM-DD");
        assert_eq!(cfg.template.as_deref(), Some("Templates/Daily"));
        let path = vault.daily_note_path(&cfg, day(20)).unwrap();
        assert_eq!(path, vault.root.join("Daily/2026/08/2026-08-20.md"));
    }

    #[test]
    fn strips_parent_dir_segments_from_folder() {
        let (vault, cfg) = vault_with(r#"{"folder":"../outside","format":"YYYY-MM-DD"}"#);
        assert_eq!(cfg.folder, "outside");
        let path = vault.daily_note_path(&cfg, day(20)).unwrap();
        assert!(path.starts_with(&vault.root));
        assert_eq!(path, vault.root.join("outside/2026-08-20.md"));
    }

    #[test]
    fn resolve_applies_and_sanitizes_archive_pattern() {
        let dir = TestVault::new();
        let vault = Vault::resolve(Some(dir.root.clone()), Some("../outside/YYYY".into())).unwrap();
        assert_eq!(vault.archive.as_deref(), Some("outside/YYYY"));
        let cfg = vault.daily_notes_config().unwrap();
        assert_eq!(
            vault.archive_note_path(&cfg, day(20)).unwrap(),
            dir.root.join("outside/2026/2026-08-20.md")
        );
    }

    #[test]
    fn resolve_ignores_blank_archive_pattern() {
        let dir = TestVault::new();
        let vault = Vault::resolve(Some(dir.root.clone()), Some("   ".into())).unwrap();
        assert_eq!(vault.archive, None);
    }

    #[test]
    fn resolves_archive_path_when_primary_is_missing() {
        let (vault, cfg) = archived("dailies/_archive/YYYY");
        // Nothing exists yet: resolved falls back to primary.
        assert_eq!(
            vault.resolved_note_path(&cfg, day(20)).unwrap(),
            vault.root.join(LIVE)
        );
        let archived = vault.write(ARCHIVED, "- [ ] old\n");
        assert_eq!(vault.resolved_note_path(&cfg, day(20)).unwrap(), archived);
    }

    #[test]
    fn primary_path_wins_over_archive() {
        let (vault, cfg) = archived("dailies/_archive/YYYY");
        let live = vault.write(LIVE, "- [ ] live\n");
        vault.write(ARCHIVED, "- [ ] archived\n");
        assert_eq!(vault.resolved_note_path(&cfg, day(20)).unwrap(), live);
    }

    #[test]
    fn archive_pattern_supports_full_date_tokens() {
        let (vault, cfg) = archived("dailies/_archive/YYYY/MM");
        assert_eq!(
            vault.resolved_note_path(&cfg, day(20)).unwrap(),
            vault.root.join(LIVE)
        );
        assert_eq!(
            vault.root.join("dailies/_archive/2026/08/2026-08-20.md"),
            vault.archive_note_path(&cfg, day(20)).unwrap()
        );
    }

    #[test]
    fn no_archive_config_keeps_primary_resolution() {
        let vault = TestVault::daily("Daily");
        let cfg = vault.daily_notes_config().unwrap();
        let live = vault.root.join("Daily/2026-08-20.md");
        let resolved = || vault.resolved_note_path(&cfg, day(20)).unwrap();

        assert_eq!(resolved(), live);
        vault.write("Daily/2026-08-20.md", "- [ ] x\n");
        assert_eq!(resolved(), live);

        // Even a folder that looks like an archive must be ignored without
        // an explicit archive pattern.
        vault.write("Daily/_archive/2026/2026-08-20.md", "- [ ] decoy\n");
        assert_eq!(resolved(), live);
    }

    #[test]
    fn resolution_skips_directories_named_like_notes() {
        let (vault, cfg) = archived("dailies/_archive/YYYY");
        // A directory at the live note path must not be resolved as a note;
        // the real archived file wins instead.
        let dir_as_note = vault.root.join(LIVE);
        fs::create_dir_all(&dir_as_note).unwrap();
        let archived = vault.write(ARCHIVED, "- [ ] archived\n");
        assert_eq!(vault.resolved_note_path(&cfg, day(20)).unwrap(), archived);

        // A directory at the archive path must not win over the (missing)
        // primary: resolved falls back to primary.
        fs::remove_dir_all(&dir_as_note).unwrap();
        fs::remove_file(&archived).unwrap();
        fs::create_dir_all(&archived).unwrap();
        assert_eq!(
            vault.resolved_note_path(&cfg, day(20)).unwrap(),
            dir_as_note
        );
    }

    #[test]
    fn rejects_note_path_escaping_via_symlink() {
        let vault = TestVault::daily("Daily");
        let outside = TestVault::new();
        // Daily folder is a symlink to an outside directory holding the note.
        std::os::unix::fs::symlink(&outside.root, vault.root.join("Daily")).unwrap();
        outside.write("2026-08-20.md", "- [ ] x\n");
        let cfg = vault.daily_notes_config().unwrap();
        let err = vault.daily_note_path(&cfg, day(20)).unwrap_err();
        assert!(err.to_string().contains("escapes vault root"), "err: {err}");
    }
}
