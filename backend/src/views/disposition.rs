//! `Content-Disposition` values for file names of any language.
use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};

/// Everything but the characters Python's `quote` leaves alone.
const FILENAME: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'_')
    .remove(b'.')
    .remove(b'-')
    .remove(b'~')
    .remove(b'/');

pub fn encoded(name: &str) -> String {
    utf8_percent_encode(name, FILENAME).to_string()
}

pub fn attachment(name: &str) -> String {
    let encoded = encoded(name);
    // A space is fine inside quotes.
    if name.is_ascii() && !name.contains(['"', '\\']) && !name.contains(char::is_control) {
        format!("attachment; filename=\"{name}\"")
    } else {
        format!("attachment; filename*=utf-8''{encoded}")
    }
}
