//! Language codes Whisper accepts.

pub const LANGUAGES: [&str; 100] = [
    "af", "am", "ar", "as", "az", "ba", "be", "bg", "bn", "bo", "br", "bs", "ca", "cs", "cy", "da",
    "de", "el", "en", "es", "et", "eu", "fa", "fi", "fo", "fr", "gl", "gu", "ha", "haw", "he",
    "hi", "hr", "ht", "hu", "hy", "id", "is", "it", "ja", "jw", "ka", "kk", "km", "kn", "ko", "la",
    "lb", "ln", "lo", "lt", "lv", "mg", "mi", "mk", "ml", "mn", "mr", "ms", "mt", "my", "ne", "nl",
    "nn", "no", "oc", "pa", "pl", "ps", "pt", "ro", "ru", "sa", "sd", "si", "sk", "sl", "sn", "so",
    "sq", "sr", "su", "sv", "sw", "ta", "te", "tg", "th", "tk", "tl", "tr", "tt", "uk", "ur", "uz",
    "vi", "yi", "yo", "zh", "yue",
];

#[derive(Debug)]
pub struct UnsupportedLanguage;

/// `None` means automatic detection.
pub fn normalize_language(value: Option<&str>) -> Result<Option<String>, UnsupportedLanguage> {
    let code = value.unwrap_or_default().trim().to_ascii_lowercase();
    match code.as_str() {
        "" | "auto" => Ok(None),
        _ if LANGUAGES.contains(&code.as_str()) => Ok(Some(code)),
        _ => Err(UnsupportedLanguage),
    }
}
