//! yt-dlp, Google Drive and Twitch handling without the real services.
mod common;
mod server;

use common::temp_dir;
use serde_json::json;
use vtt_backend::services::downloader::{
    drive::{self, Drive},
    net::{Fetcher, Guard},
    system::{platform, select},
    twitch::{self, Twitch},
    youtube::{parse_info, Tracks},
    Plan,
};

#[test]
fn detects_platforms() {
    for (url, expected) in [
        ("https://youtu.be/x", "youtube"),
        ("https://m.youtube.com/watch?v=x", "youtube"),
        ("https://clips.twitch.tv/x", "twitch"),
        ("https://whop.com/x", "whop"),
        ("https://drive.google.com/file/d/x/view", "google_drive"),
        ("https://cdn.example.com/a/index.M3U8?t=1", "hls_dash"),
        ("https://example.com/a.mp4", "direct"),
        ("https://notyoutube.com/a.mp4", "direct"),
    ] {
        assert_eq!(platform(&url::Url::parse(url).unwrap()), expected, "{url}");
    }
}

#[test]
fn offers_youtube_formats_and_names_the_chosen_container() {
    let info = json!({"title": "Me: at the zoo", "duration": 19, "thumbnail": "https://i.ytimg.com/x.jpg", "formats": [
        {"format_id": "sb0", "vcodec": "none", "acodec": "none", "ext": "mhtml"},
        {"format_id": "140", "vcodec": "none", "acodec": "mp4a.40.2", "abr": 128.0, "ext": "m4a", "filesize": 100},
        {"format_id": "139", "vcodec": "none", "acodec": "mp4a.40.5", "abr": 48.0, "ext": "m4a", "filesize": 40},
        {"format_id": "18", "vcodec": "avc1.42001E", "acodec": "mp4a.40.2", "width": 320, "height": 240, "ext": "mp4", "filesize": 500},
        {"format_id": "136", "vcodec": "avc1.4d401f", "acodec": "none", "width": 1280, "height": 720, "fps": 30, "ext": "mp4", "filesize": 900},
    ]});
    let mut source = parse_info("https://youtu.be/x", &info).unwrap();
    assert_eq!(source.formats.len(), 2);
    assert_eq!(source.formats[0].format_id, "yt:136");
    assert_eq!(
        source.formats[0].label,
        "1280×720 · avc1.4d401f · MP4 + audio stream-copy"
    );
    assert_eq!(source.formats[0].estimated_size_bytes, Some(1000));
    assert_eq!(source.formats[0].audio_codec.as_deref(), Some("mp4a.40.2"));
    assert_eq!(
        source.formats[1].label,
        "320×240 · avc1.42001E · MP4 progressive"
    );
    assert_eq!(source.filename, "Me at the zoo.mkv");
    let Plan::YouTube(selectors) = &source.plan else {
        panic!()
    };
    assert_eq!(selectors["yt:136"], "136+140");
    select(&mut source, "yt:18");
    assert_eq!(source.filename, "Me at the zoo.mp4");
}

#[test]
fn adds_up_the_progress_of_both_youtube_tracks() {
    let mut tracks = Tracks::default();
    assert_eq!(tracks.read("VTT 10 100"), Some((10, Some(100))));
    assert_eq!(tracks.read("VTT 100 100"), Some((100, Some(100))));
    assert_eq!(tracks.read("VTT 5 NA"), Some((105, None)));
    assert_eq!(tracks.read("[youtube] noise"), None);
}

#[test]
fn reads_drive_and_twitch_links() {
    let id = "1AbCdEfGhIjKlMnOp";
    assert_eq!(
        drive::file_id(&format!("https://drive.google.com/file/d/{id}/view")).unwrap(),
        id
    );
    assert_eq!(
        drive::file_id(&format!("https://drive.google.com/open?id={id}")).unwrap(),
        id
    );
    assert!(drive::file_id("https://drive.google.com/file/d/../view").is_err());
    assert_eq!(
        twitch::clip_slug("https://www.twitch.tv/someone/clip/Funny-Clip_1").unwrap(),
        "Funny-Clip_1"
    );
    assert_eq!(
        twitch::clip_slug("https://clips.twitch.tv/Funny").unwrap(),
        "Funny"
    );
    assert!(twitch::clip_slug("https://www.twitch.tv/videos/123").is_err());
}

#[test]
fn reads_drive_metadata_with_the_users_token() {
    let dir = temp_dir();
    std::fs::create_dir_all(dir.join("files")).unwrap();
    std::fs::write(dir.join("client.json"), "{}").unwrap();
    std::fs::write(
        dir.join("files/1AbCdEfGhIjKlMnOp"),
        json!({"name": "Rapat.mp4", "mimeType": "video/mp4", "size": "2048", "capabilities": {"canDownload": true},
               "videoMediaMetadata": {"width": 1280, "height": 720, "durationMillis": "5000"}}).to_string(),
    )
    .unwrap();
    std::fs::write(dir.join("token"), json!({"access_token": "t"}).to_string()).unwrap();
    let base = server::serve(dir.clone());
    let token_file = dir.join("stored.json");
    std::fs::write(&token_file, json!({"refresh_token": "r", "client_id": "c", "client_secret": "s", "token_uri": format!("{base}/token")}).to_string()).unwrap();
    let drive = Drive {
        api: base,
        client_file: Some(dir.join("client.json")),
        token_file,
    };
    let fetcher = Fetcher::new(Guard { allow_local: true });
    let source = drive::inspect(
        &fetcher,
        &drive,
        "https://drive.google.com/file/d/1AbCdEfGhIjKlMnOp/view",
    )
    .unwrap();
    assert_eq!(source.filename, "Rapat.mp4");
    assert_eq!(source.size_bytes, Some(2048));
    assert_eq!(source.duration_seconds, Some(5.0));
    assert_eq!(source.formats[0].height, Some(720));
}

#[test]
fn says_what_to_configure_when_credentials_are_missing() {
    let fetcher = Fetcher::new(Guard::public());
    let drive = Drive {
        api: drive::API.into(),
        client_file: None,
        token_file: "none".into(),
    };
    let error = drive::inspect(
        &fetcher,
        &drive,
        "https://drive.google.com/open?id=1AbCdEfGhIjKlMnOp",
    )
    .unwrap_err();
    assert!(
        error.message.contains("VTT_GOOGLE_DRIVE_OAUTH_CLIENT_FILE"),
        "{error}"
    );
    let twitch = Twitch {
        api: twitch::API.into(),
        id: twitch::ID.into(),
        client_id: String::new(),
        access_token: String::new(),
        token_file: "none".into(),
    };
    let error = twitch::inspect(&fetcher, &twitch, "https://clips.twitch.tv/Funny").unwrap_err();
    assert!(error.message.contains("VTT_TWITCH_CLIENT_ID"), "{error}");
}
