//! Use a video's own subtitles instead of listening to it.
use serde_json::Value;

use super::formatter::Segment;

#[derive(Debug, PartialEq, Eq)]
pub struct Track {
    /// The key yt-dlp knows the track by.
    pub language: String,
    pub automatic: bool,
}

/// Uploaded subtitles first, then the recognition of the spoken language.
/// Machine translations are never used: they are not what was said.
pub fn choose_track(info: &Value, language: Option<&str>) -> Option<Track> {
    let spoken = info["language"].as_str();
    let wanted = language.or(spoken)?;
    let primary = |code: &str| code.split('-').next().unwrap_or_default().to_string();
    let keys = |name: &str| -> Vec<&str> {
        info[name].as_object().map_or_else(Vec::new, |map| {
            map.keys()
                .map(String::as_str)
                .filter(|k| *k != "live_chat")
                .collect()
        })
    };
    let manual = keys("subtitles");
    let found = manual
        .iter()
        .find(|k| **k == wanted)
        .or_else(|| manual.iter().find(|k| primary(k) == primary(wanted)));
    if let Some(key) = found {
        return Some(Track {
            language: key.to_string(),
            automatic: false,
        });
    }
    let automatic = keys("automatic_captions");
    let original = format!("{}-orig", primary(wanted));
    let is_spoken = spoken.is_some_and(|s| primary(s) == primary(wanted));
    let found = [original.as_str(), wanted]
        .into_iter()
        .find(|key| automatic.contains(key) && (key.ends_with("-orig") || is_spoken))
        .map(|key| Track {
            language: key.to_string(),
            automatic: true,
        });
    found
}

/// YouTube's `json3` caption format.
pub fn parse_json3(text: &str) -> Result<Vec<Segment>, String> {
    let data: Value =
        serde_json::from_str(text).map_err(|e| format!("Subtitle tidak terbaca: {e}"))?;
    let events = data["events"].as_array().ok_or("Subtitle tidak terbaca.")?;
    let mut segments: Vec<Segment> = Vec::new();
    for event in events {
        let pieces: String = event["segs"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|s| s["utf8"].as_str())
            .collect();
        let text = pieces.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() {
            continue;
        }
        let start = event["tStartMs"].as_f64().unwrap_or(0.0) / 1000.0;
        let end = start + event["dDurationMs"].as_f64().unwrap_or(0.0) / 1000.0;
        // Rolling captions overlap; each ends where the next begins.
        if let Some(previous) = segments.last_mut() {
            previous.end = previous.end.min(start);
        }
        segments.push(Segment {
            start,
            end,
            text,
            words: Vec::new(),
        });
    }
    Ok(segments)
}
