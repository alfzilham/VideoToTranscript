//! DASH MPD: single static period, SegmentList, SegmentTemplate or a single file.
use std::collections::HashMap;

use roxmltree::{Document, Node};
use url::Url;

use super::{join, label, sort, unsupported, Parsed, StreamChoice, MAX_SEGMENTS};
use crate::services::downloader::{DownloadError, FormatInfo};

fn child<'a, 'b>(node: Node<'a, 'b>, name: &'static str) -> Option<Node<'a, 'b>> {
    children(node, name).next()
}

fn children<'a, 'b>(node: Node<'a, 'b>, name: &'static str) -> impl Iterator<Item = Node<'a, 'b>> {
    node.children()
        .filter(move |c| c.is_element() && c.tag_name().name() == name)
}

fn number<T: std::str::FromStr>(node: Node, name: &str) -> Option<T> {
    node.attribute(name)?.parse().ok()
}

/// `PT1H2M3.5S`.
fn seconds(value: &str) -> Option<f64> {
    let mut rest = value.strip_prefix("PT")?;
    let mut total = 0.0;
    for (unit, scale) in [('H', 3600.0), ('M', 60.0), ('S', 1.0)] {
        if let Some((amount, after)) = rest.split_once(unit) {
            total += amount.parse::<f64>().ok()? * scale;
            rest = after;
        }
    }
    rest.is_empty().then_some(total)
}

/// Expand `$RepresentationID$`, `$Bandwidth$`, `$Number%05d$`, `$Time$` and `$$`.
fn expand(
    template: &str,
    id: &str,
    bandwidth: u64,
    number: Option<(u64, u64)>,
) -> Result<String, DownloadError> {
    let mut out = String::new();
    for (index, part) in template.split('$').enumerate() {
        if index % 2 == 0 {
            out += part;
            continue;
        }
        if part.is_empty() {
            out.push('$');
            continue;
        }
        let (key, format) = part.split_once('%').unwrap_or((part, ""));
        let value = match key {
            "RepresentationID" => id.to_string(),
            "Bandwidth" => bandwidth.to_string(),
            "Number" => number.map(|n| n.0.to_string()).unwrap_or_default(),
            "Time" => number.map(|n| n.1.to_string()).unwrap_or_default(),
            _ => String::new(),
        };
        if value.is_empty() {
            return Err(unsupported(format!(
                "DASH SegmentTemplate placeholder {key} cannot be expanded."
            )));
        }
        let width: usize = format
            .strip_suffix('d')
            .and_then(|f| f.parse().ok())
            .unwrap_or(0);
        out += &format!("{value:0>width$}", width = width.min(20));
    }
    Ok(out)
}

/// `(number, time)` of every segment named by a SegmentTemplate.
fn timeline(
    template: &HashMap<&str, &str>,
    line: Option<Node>,
    period: Option<f64>,
) -> Result<Vec<(u64, u64)>, DownloadError> {
    let get = |name: &str, default: u64| {
        template
            .get(name)
            .and_then(|v| v.parse().ok())
            .unwrap_or(default)
    };
    let timescale = get("timescale", 1);
    let start = get("startNumber", 1);
    let too_many = || unsupported("DASH manifest exceeds the 20,000 segment limit.");
    let mut values = Vec::new();
    let Some(line) = line else {
        let duration = get("duration", 0);
        let Some(period) = period.filter(|_| duration > 0) else {
            return Err(unsupported(
                "DASH template requires duration and static period duration, or a SegmentTimeline.",
            ));
        };
        let count = (period * timescale as f64 / duration as f64).ceil() as i64;
        if count > MAX_SEGMENTS {
            return Err(too_many());
        }
        return Ok((0..count.max(0) as u64)
            .map(|i| (start + i, i * duration))
            .collect());
    };
    let items: Vec<Node> = children(line, "S").collect();
    let mut time = 0u64;
    for (index, item) in items.iter().enumerate() {
        let duration: u64 = number(*item, "d").unwrap_or(0);
        time = number(*item, "t").unwrap_or(time);
        let mut repeat: i64 = number(*item, "r").unwrap_or(0);
        if duration == 0 {
            return Err(unsupported("DASH timeline segment duration is invalid."));
        }
        if repeat < 0 {
            let end = items
                .get(index + 1)
                .and_then(|next| number(*next, "t"))
                .or_else(|| period.map(|p| (p * timescale as f64) as u64))
                .ok_or_else(|| {
                    unsupported("DASH negative-repeat timeline requires a known period duration.")
                })?;
            repeat = (end.saturating_sub(time).div_ceil(duration) as i64 - 1).max(0);
        }
        if repeat >= MAX_SEGMENTS || values.len() as i64 + repeat >= MAX_SEGMENTS {
            return Err(too_many());
        }
        for _ in 0..=repeat {
            values.push((start + values.len() as u64, time));
            time = time.saturating_add(duration);
        }
    }
    Ok(values)
}

/// The URLs of one representation (initialization first) and their extension.
/// `chain` runs from the MPD root down to the Representation.
fn segments(
    chain: [Node; 4],
    base: &Url,
    period: Option<f64>,
) -> Result<(Vec<String>, &'static str), DownloadError> {
    let mut base = base.clone();
    let (mut template, mut line, mut list) = (HashMap::new(), None, None);
    for node in chain {
        if let Some(text) = child(node, "BaseURL").and_then(|b| b.text()) {
            base = base
                .join(text.trim())
                .map_err(|_| unsupported("Manifest berisi URL yang tidak valid."))?;
        }
        if let Some(found) = child(node, "SegmentTemplate") {
            template.extend(found.attributes().map(|a| (a.name(), a.value())));
            line = child(found, "SegmentTimeline").or(line);
        }
        list = child(node, "SegmentList").or(list);
    }
    let rep = chain[3];
    let mut urls = Vec::new();
    if let Some(list) = list {
        if let Some(init) = child(list, "Initialization") {
            if init.attribute("range").is_some() {
                return Err(unsupported(
                    "DASH byte-range initialization is unsupported.",
                ));
            }
            if let Some(source) = init.attribute("sourceURL") {
                urls.push(join(&base, source)?);
            }
        }
        let first = urls.len();
        for segment in children(list, "SegmentURL") {
            if segment.attribute("mediaRange").is_some() {
                return Err(unsupported("DASH byte-range segments are unsupported."));
            }
            if let Some(media) = segment.attribute("media") {
                urls.push(join(&base, media)?);
            }
        }
        if urls.len() == first {
            return Err(unsupported("DASH SegmentList contains no media segments."));
        }
        return Ok((urls, ".mp4"));
    }
    if !template.is_empty() {
        let media = template
            .get("media")
            .ok_or_else(|| unsupported("DASH SegmentTemplate is missing media template."))?;
        let id = rep.attribute("id").unwrap_or("");
        let bandwidth = number(rep, "bandwidth").unwrap_or(0);
        if let Some(init) = template.get("initialization") {
            urls.push(join(&base, &expand(init, id, bandwidth, None)?)?);
        }
        let numbers = timeline(&template, line, period)?;
        if numbers.is_empty() {
            return Err(unsupported(
                "DASH SegmentTemplate produced no segment URLs.",
            ));
        }
        for value in numbers {
            urls.push(join(&base, &expand(media, id, bandwidth, Some(value))?)?);
        }
        return Ok((urls, ".mp4"));
    }
    let path = base.path().to_ascii_lowercase();
    for ext in [".mp4", ".m4v", ".mkv", ".webm"] {
        if path.ends_with(ext) {
            return Ok((vec![base.to_string()], ext));
        }
    }
    Err(unsupported(
        "DASH representation has no supported SegmentList or SegmentTemplate.",
    ))
}

pub fn parse(text: &str, base: Url) -> Result<Parsed, DownloadError> {
    let upper = text.to_ascii_uppercase();
    if upper.contains("<!DOCTYPE") || upper.contains("<!ENTITY") {
        return Err(unsupported(
            "DASH XML DTD/entity declarations are rejected.",
        ));
    }
    let document = Document::parse(text)
        .map_err(|e| unsupported(format!("DASH MPD is not valid XML: {e}")))?;
    let root = document.root_element();
    if root.tag_name().name() != "MPD" {
        return Err(unsupported("URL does not contain a DASH MPD manifest."));
    }
    if root.attribute("type") == Some("dynamic") {
        return Err(unsupported(
            "Live/dynamic DASH MPDs are not supported; provide a complete static VOD MPD.",
        ));
    }
    if root
        .descendants()
        .any(|n| n.tag_name().name() == "ContentProtection")
    {
        return Err(unsupported(
            "DASH ContentProtection is present; protected/DRM media is rejected and not decrypted.",
        ));
    }
    let mut periods = children(root, "Period");
    let (Some(period), None) = (periods.next(), periods.next()) else {
        return Err(unsupported(
            "Only single-period static DASH presentations are supported.",
        ));
    };
    let duration = period
        .attribute("duration")
        .or_else(|| root.attribute("mediaPresentationDuration"))
        .and_then(seconds);
    let (mut videos, mut audios) = (Vec::new(), Vec::new());
    for set in children(period, "AdaptationSet") {
        for rep in children(set, "Representation") {
            let mime = rep
                .attribute("mimeType")
                .or_else(|| set.attribute("mimeType"))
                .unwrap_or("");
            let kind = set.attribute("contentType").unwrap_or("");
            if kind == "video" || mime.starts_with("video/") {
                videos.push((set, rep));
            } else if kind == "audio" || mime.starts_with("audio/") {
                audios.push((set, rep));
            }
        }
    }
    if videos.is_empty() {
        return Err(unsupported("DASH MPD provides no video representation."));
    }
    let best_audio = audios
        .into_iter()
        .max_by_key(|(_, rep)| number::<u64>(*rep, "bandwidth").unwrap_or(0));
    let (mut formats, mut choices) = (Vec::new(), HashMap::new());
    for (index, (set, rep)) in videos.into_iter().enumerate() {
        let bandwidth: Option<u64> = number(rep, "bandwidth").filter(|b| *b > 0);
        let (width, height) = (number(rep, "width"), number(rep, "height"));
        let fps = rep
            .attribute("frameRate")
            .or_else(|| set.attribute("frameRate"))
            .and_then(|v| v.split('/').next()?.parse::<f64>().ok())
            .filter(|f| *f > 0.0);
        let codec = rep.attribute("codecs").or_else(|| set.attribute("codecs"));
        let (video, video_ext) = segments([root, period, set, rep], &base, duration)?;
        let mut choice = StreamChoice {
            video,
            video_ext,
            ..StreamChoice::default()
        };
        if let Some((set, rep)) = best_audio {
            (choice.audio, choice.audio_ext) = segments([root, period, set, rep], &base, duration)?;
        }
        let mut name = label("DASH", width, height, fps, codec);
        if let Some(bandwidth) = bandwidth {
            name += &format!(" · video {} kbps", bandwidth / 1000);
        }
        if best_audio.is_some() {
            name += " + separate audio";
        }
        let format_id = format!("dash:{}:{index}", rep.attribute("id").unwrap_or("video"));
        choices.insert(format_id.clone(), choice);
        formats.push(FormatInfo {
            format_id,
            label: name,
            width,
            height,
            fps,
            video_codec: codec.map(String::from),
            video_bitrate_bps: bandwidth,
            container: Some("matroska".into()),
            native_original: true,
            ..FormatInfo::default()
        });
    }
    sort(&mut formats);
    Ok((formats, choices, duration))
}
