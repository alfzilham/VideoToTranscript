//! Transcript text and output file names.
use crate::models::job::Word;

#[derive(Clone, Debug)]
pub struct Segment {
    pub start: f64,
    pub text: String,
    pub words: Vec<Word>,
}

/// `HH:MM:SS`, hours unbounded.
pub fn format_timestamp(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    format!(
        "{:02}:{:02}:{:02}",
        total / 3600,
        total % 3600 / 60,
        total % 60
    )
}

pub fn format_segments(segments: &[Segment]) -> String {
    segments
        .iter()
        .filter(|s| !s.text.trim().is_empty())
        .map(|s| format!("[{}] {}", format_timestamp(s.start), s.text.trim()))
        .collect::<Vec<_>>()
        .join("\n")
}

/// A portable, non-empty `.txt` name derived from a media title.
pub fn safe_filename(title: &str) -> String {
    let name = title.rsplit(['/', '\\']).next().unwrap_or_default();
    let stem = match name.rsplit_once('.') {
        Some((stem, ext))
            if (1..=5).contains(&ext.len()) && ext.bytes().all(|b| b.is_ascii_alphanumeric()) =>
        {
            stem
        }
        _ => name,
    };
    let cleaned: String = stem
        .chars()
        .filter(|c| !matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') && *c >= ' ')
        .collect();
    let joined = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed: String = joined.trim_matches([' ', '.']).chars().take(100).collect();
    let base = trimmed.trim_end_matches([' ', '.']);
    let upper = base.to_ascii_uppercase();
    let reserved = matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (upper.len() == 4
            && (upper.starts_with("COM") || upper.starts_with("LPT"))
            && matches!(upper.as_bytes()[3], b'1'..=b'9'));
    format!(
        "{}.txt",
        if base.is_empty() || reserved {
            "transcript"
        } else {
            base
        }
    )
}
