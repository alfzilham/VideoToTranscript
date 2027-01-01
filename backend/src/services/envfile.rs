//! `.env` files, so settings need no system environment variables.
use std::path::Path;

pub fn parse(text: &str) -> Vec<(String, String)> {
    text.trim_start_matches('\u{feff}')
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            let line = line.strip_prefix("export ").unwrap_or(line);
            let (key, value) = line.split_once('=')?;
            let key = key.trim();
            if key.is_empty() || key.starts_with('#') {
                return None;
            }
            let value = value.trim();
            let value = match value.chars().next() {
                Some(quote @ ('"' | '\'')) => value[1..].split(quote).next().unwrap_or_default(),
                _ => value.split(" #").next().unwrap_or_default().trim_end(),
            };
            Some((key.to_string(), value.to_string()))
        })
        .collect()
}

/// Apply a file without overriding what is already set. A missing file is fine.
///
/// Call before any thread is started.
pub fn load(path: &Path) {
    let Ok(text) = std::fs::read_to_string(path) else {
        return;
    };
    for (key, value) in parse(&text) {
        if std::env::var_os(&key).is_none() && !key.contains('\0') && !value.contains('\0') {
            std::env::set_var(key, value);
        }
    }
}
