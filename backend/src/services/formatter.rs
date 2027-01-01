//! Transcript text and output file names.
use crate::models::job::Word;

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Segment {
    pub start: f64,
    pub end: f64,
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

/// Text on one line, without the arrow that separates cue times.
fn cues(segments: &[Segment]) -> impl Iterator<Item = (&Segment, String)> {
    segments.iter().filter_map(|segment| {
        let text = segment
            .text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .replace("-->", "->");
        (!text.is_empty()).then_some((segment, text))
    })
}

fn cue_time(seconds: f64, separator: char) -> String {
    let millis = (seconds.max(0.0) * 1000.0).round() as u64;
    format!(
        "{}{separator}{:03}",
        format_timestamp((millis / 1000) as f64),
        millis % 1000
    )
}

fn cue_range(segment: &Segment, separator: char) -> String {
    let end = segment.end.max(segment.start);
    format!(
        "{} --> {}",
        cue_time(segment.start, separator),
        cue_time(end, separator)
    )
}

pub fn to_srt(segments: &[Segment]) -> String {
    cues(segments)
        .enumerate()
        .map(|(index, (segment, text))| {
            format!("{}\n{}\n{text}\n", index + 1, cue_range(segment, ','))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn to_vtt(segments: &[Segment]) -> String {
    let body = cues(segments)
        .map(|(segment, text)| {
            let text = text
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;");
            format!("{}\n{text}\n", cue_range(segment, '.'))
        })
        .collect::<Vec<_>>()
        .join("\n");
    format!("WEBVTT\n\n{body}")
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
