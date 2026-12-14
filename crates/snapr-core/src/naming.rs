//! Output file names from a template such as `Snapr {date} at {time}`.

use time::OffsetDateTime;
use time::macros::format_description;

pub const DEFAULT_TEMPLATE: &str = "Snapr {date} at {time}";

/// Fills `{date}` (2026-12-14), `{time}` (09.41.07), `{year}`, `{month}`, `{day}`, `{hour}`,
/// `{minute}`, `{second}`, `{counter}` and `{kind}` (Screenshot, Recording). Characters that
/// filesystems reject are replaced with `-`. An empty result falls back to the default template.
pub fn file_stem(template: &str, at: OffsetDateTime, counter: u32, kind: &str) -> String {
    let date = at.format(format_description!("[year]-[month]-[day]")).unwrap_or_default();
    let clock = at.format(format_description!("[hour].[minute].[second]")).unwrap_or_default();
    let two = |v: u8| format!("{v:02}");
    let mut out = template
        .replace("{date}", &date)
        .replace("{time}", &clock)
        .replace("{year}", &at.year().to_string())
        .replace("{month}", &two(u8::from(at.month())))
        .replace("{day}", &two(at.day()))
        .replace("{hour}", &two(at.hour()))
        .replace("{minute}", &two(at.minute()))
        .replace("{second}", &two(at.second()))
        .replace("{counter}", &counter.to_string())
        .replace("{kind}", kind);
    out = out.chars().map(|c| if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() { '-' } else { c }).collect();
    let trimmed = out.trim().trim_end_matches('.').to_owned();
    if trimmed.is_empty() { file_stem(DEFAULT_TEMPLATE, at, counter, kind) } else { trimmed }
}

/// `dir/stem.ext`, adding ` (2)`, ` (3)`… when the name is taken.
pub fn unique_path(dir: &std::path::Path, stem: &str, ext: &str) -> std::path::PathBuf {
    let first = dir.join(format!("{stem}.{ext}"));
    if !first.exists() { return first; }
    (2..).map(|n| dir.join(format!("{stem} ({n}).{ext}"))).find(|p| !p.exists()).expect("a free name")
}

/// Current local time, or UTC when the local offset can't be read.
pub fn now() -> OffsetDateTime { OffsetDateTime::now_local().unwrap_or_else(|_| OffsetDateTime::now_utc()) }

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    #[test]
    fn default_template() {
        let at = datetime!(2026-12-14 09:05:07 +7);
        assert_eq!(file_stem(DEFAULT_TEMPLATE, at, 1, "Screenshot"), "Snapr 2026-12-14 at 09.05.07");
    }

    #[test]
    fn placeholders_and_bad_characters() {
        let at = datetime!(2026-01-02 03:04:05 UTC);
        assert_eq!(file_stem("{kind}/{year}{month}{day}-{counter}:x", at, 7, "Recording"), "Recording-20260102-7-x");
    }

    #[test]
    fn empty_template_falls_back() {
        let at = datetime!(2026-01-02 03:04:05 UTC);
        assert!(file_stem("  ", at, 1, "Screenshot").starts_with("Snapr 2026-01-02"));
    }

    #[test]
    fn unique_path_counts_up() {
        let dir = std::env::temp_dir().join(format!("snapr-naming-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = unique_path(&dir, "shot", "png");
        std::fs::write(&a, b"x").unwrap();
        let b = unique_path(&dir, "shot", "png");
        assert_eq!(b.file_name().unwrap(), "shot (2).png");
        std::fs::remove_dir_all(&dir).ok();
    }
}
