//! Request and URL checks.
use url::Url;

/// Only explicit YouTube domains, without credentials or unusual ports.
pub fn is_youtube_url(value: &str) -> bool {
    let Ok(url) = Url::parse(value.trim()) else {
        return false;
    };
    let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
    matches!(url.scheme(), "http" | "https")
        && (host == "youtube.com" || host.ends_with(".youtube.com") || host == "youtu.be")
        && url.username().is_empty()
        && url.password().is_none()
        && matches!(url.port(), None | Some(80) | Some(443))
        && !url.path().trim_matches('/').is_empty()
}

/// Blocks web pages from driving the local server (foreign Origin, or a rebound DNS name in Host).
/// Local programs send no Origin and are accepted.
pub fn is_allowed_request(
    host: Option<&str>,
    origin: Option<&str>,
    port: u16,
    extra_origins: &[String],
) -> bool {
    let local = [
        format!("127.0.0.1:{port}"),
        format!("localhost:{port}"),
        format!("[::1]:{port}"),
    ];
    let Some(host) = host else { return false };
    if !local.iter().any(|h| h.eq_ignore_ascii_case(host)) {
        return false;
    }
    origin.is_none_or(|origin| {
        extra_origins.iter().any(|o| o == origin)
            || local
                .iter()
                .any(|h| origin.eq_ignore_ascii_case(&format!("http://{h}")))
    })
}
