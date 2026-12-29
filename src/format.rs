//! Subset of moment.js date tokens used by Obsidian daily notes.

use chrono::{Datelike, NaiveDate};

/// Format `date` with a moment-style pattern.
///
/// Supported tokens (longest match first): `YYYY`, `YY`, `MMMM`, `MMM`, `MM`,
/// `M`, `dddd`, `ddd`, `DD`, `D`. Literal text is preserved.
pub fn format_moment(pattern: &str, date: NaiveDate) -> Result<String, String> {
    if pattern.is_empty() {
        return Err("format is empty".into());
    }
    let mut out = String::with_capacity(pattern.len() + 8);
    let mut rest = pattern;
    while let Some(c) = rest.chars().next() {
        if let Some(&(token, spec)) = TOKENS.iter().find(|(t, _)| rest.starts_with(t)) {
            match token {
                // chrono's `%Y`/`%y` differ outside 0..=9999.
                "YYYY" => out.push_str(&format!("{:04}", date.year())),
                "YY" => out.push_str(&format!("{:02}", date.year() % 100)),
                _ => out.push_str(&date.format(spec).to_string()),
            }
            rest = &rest[token.len()..];
        } else {
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    Ok(out)
}

const TOKENS: &[(&str, &str)] = &[
    ("YYYY", ""),
    ("MMMM", "%B"),
    ("dddd", "%A"),
    ("ddd", "%a"),
    ("MMM", "%b"),
    ("YY", ""),
    ("MM", "%m"),
    ("DD", "%d"),
    ("M", "%-m"),
    ("D", "%-d"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_default_iso() {
        let d = NaiveDate::from_ymd_opt(2026, 8, 20).unwrap();
        assert_eq!(format_moment("YYYY-MM-DD", d).unwrap(), "2026-08-20");
    }

    #[test]
    fn formats_nested_folders() {
        let d = NaiveDate::from_ymd_opt(2026, 1, 5).unwrap();
        assert_eq!(
            format_moment("YYYY/MMMM/YYYY-MMM-DD", d).unwrap(),
            "2026/January/2026-Jan-05"
        );
    }

    #[test]
    fn formats_weekday() {
        let d = NaiveDate::from_ymd_opt(2026, 8, 20).unwrap(); // Thursday
        assert_eq!(format_moment("dddd", d).unwrap(), "Thursday");
        assert_eq!(format_moment("ddd", d).unwrap(), "Thu");
    }
}
