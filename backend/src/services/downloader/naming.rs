//! Portable file names for downloaded media.

const RESERVED: &str = "<>:\"/\\|?*";

/// Strip characters Windows refuses and keep at most 100 characters.
pub fn clean_stem(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .filter(|c| !RESERVED.contains(*c) && !c.is_control())
        .collect();
    cleaned
        .trim_matches([' ', '.'])
        .chars()
        .take(100)
        .collect::<String>()
        .trim_end_matches([' ', '.'])
        .to_string()
}

fn reserved_device(stem: &str) -> bool {
    let upper = stem
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (upper.len() == 4
            && (upper.starts_with("COM") || upper.starts_with("LPT"))
            && upper.ends_with(|c: char| ('1'..='9').contains(&c)))
}

/// `stem` and `suffix` (with its dot) of the last path component of `name`.
pub fn split_name(name: &str) -> (&str, &str) {
    let base = name.rsplit(['/', '\\']).next().unwrap_or_default();
    match base.rfind('.') {
        Some(dot) if dot > 0 && dot + 1 < base.len() => base.split_at(dot),
        _ => (base, ""),
    }
}

pub fn join_name(stem: &str, suffix: &str) -> String {
    let stem = clean_stem(stem);
    let stem = if stem.is_empty() || reserved_device(&stem) {
        "video"
    } else {
        &stem
    };
    format!("{stem}{suffix}")
}

pub fn safe_media_filename(name: &str) -> String {
    let (stem, suffix) = split_name(name);
    let suffix = suffix.to_lowercase();
    let valid =
        (2..=9).contains(&suffix.len()) && suffix[1..].bytes().all(|b| b.is_ascii_alphanumeric());
    join_name(stem, if valid { &suffix } else { ".mp4" })
}
