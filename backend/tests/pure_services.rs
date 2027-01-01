use vtt_backend::services::formatter::{format_segments, safe_filename, Segment};
use vtt_backend::services::security::{is_allowed_request, is_youtube_url};

fn segment(start: f64, text: &str) -> Segment {
    Segment {
        end: start + 1.0,
        start,
        text: text.into(),
        words: Vec::new(),
    }
}

#[test]
fn formats_timestamps_and_skips_empty_segments() {
    let out = format_segments(&[
        segment(0.9, " Hello "),
        segment(2.0, "  "),
        segment(3661.0, "bye"),
    ]);
    assert_eq!(out, "[00:00:00] Hello\n[01:01:01] bye");
}

#[test]
fn filenames_are_portable() {
    assert_eq!(safe_filename("speech.wav"), "speech.txt");
    assert_eq!(safe_filename("C:\\a\\Rapat  ke-2?.mp4"), "Rapat ke-2.txt");
    assert_eq!(safe_filename("日本語 video.mkv"), "日本語 video.txt");
    assert_eq!(safe_filename("CON.mp3"), "transcript.txt");
    assert_eq!(safe_filename("lpt1"), "transcript.txt");
    assert_eq!(safe_filename("???"), "transcript.txt");
    assert_eq!(safe_filename(&"a".repeat(300)).len(), 104);
}

#[test]
fn accepts_only_plain_youtube_urls() {
    for ok in [
        "https://youtu.be/abc",
        "http://www.youtube.com/watch?v=abc",
        " https://m.youtube.com/watch?v=a ",
    ] {
        assert!(is_youtube_url(ok), "{ok}");
    }
    for bad in [
        "https://example.com/video",
        "https://youtube.com.evil.com/x",
        "https://user@youtube.com/x",
        "https://youtube.com:8080/x",
        "https://youtube.com/",
        "ftp://youtube.com/x",
        "-https://youtu.be/a",
        "nonsense",
    ] {
        assert!(!is_youtube_url(bad), "{bad}");
    }
}

#[test]
fn rejects_foreign_host_and_origin() {
    let extra = vec!["http://localhost:3000".to_string()];
    let allowed = |host, origin| is_allowed_request(host, origin, 8000, &extra);
    assert!(allowed(Some("127.0.0.1:8000"), None));
    assert!(allowed(
        Some("localhost:8000"),
        Some("http://localhost:8000")
    ));
    assert!(allowed(Some("[::1]:8000"), None));
    assert!(allowed(
        Some("127.0.0.1:8000"),
        Some("http://localhost:3000")
    ));
    assert!(!allowed(Some("evil.example"), None));
    assert!(!allowed(
        Some("127.0.0.1:8000"),
        Some("https://evil.example")
    ));
    assert!(!allowed(Some("127.0.0.1:8000"), Some("null")));
    assert!(!allowed(
        Some("evil.example:8000"),
        Some("http://evil.example:8000")
    ));
    assert!(!allowed(None, None));
}
