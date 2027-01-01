//! URL guard, file names and the on-disk library.
mod common;
use common::temp_dir;
use serde_json::json;
use vtt_backend::services::downloader::{
    naming::safe_media_filename,
    net::{is_global, Guard},
    storage::Library,
};

#[test]
fn only_public_addresses_are_global() {
    for ip in [
        "1.1.1.1",
        "8.8.8.8",
        "93.184.216.34",
        "2606:4700:4700::1111",
    ] {
        assert!(is_global(ip.parse().unwrap()), "{ip}");
    }
    for ip in [
        "127.0.0.1",
        "10.1.2.3",
        "172.16.0.1",
        "192.168.1.1",
        "169.254.169.254",
        "100.64.0.1",
        "0.0.0.0",
        "192.0.2.1",
        "198.18.0.1",
        "224.0.0.1",
        "240.0.0.1",
        "255.255.255.255",
        "::",
        "::1",
        "fe80::1",
        "fc00::1",
        "ff02::1",
        "2001:db8::1",
        "::ffff:127.0.0.1",
        "::ffff:8.8.8.8",
        "64:ff9b::7f00:1",
        "2002:7f00:1::1",
    ] {
        assert!(!is_global(ip.parse().unwrap()), "{ip}");
    }
}

#[test]
fn guard_rejects_what_the_legacy_backend_rejected() {
    let guard = Guard::public();
    assert!(guard.check("https://example.com/a.mp4").is_ok());
    for (url, message) in [
        (
            "ftp://example.com/a.mp4",
            "Gunakan URL HTTP/HTTPS publik tanpa kredensial.",
        ),
        (
            "https://u:p@example.com/a.mp4",
            "Gunakan URL HTTP/HTTPS publik tanpa kredensial.",
        ),
        (
            "https://example.com:8443/a.mp4",
            "Port URL tidak diizinkan.",
        ),
        ("nonsense", "URL tidak valid."),
        (
            "http://127.0.0.1/a.mp4",
            "Alamat privat atau jaringan internal tidak diizinkan.",
        ),
        (
            "http://[::1]/a.mp4",
            "Alamat privat atau jaringan internal tidak diizinkan.",
        ),
        (
            "http://2130706433/a.mp4",
            "Alamat privat atau jaringan internal tidak diizinkan.",
        ),
    ] {
        assert_eq!(guard.check(url).unwrap_err().message, message, "{url}");
    }
}

#[test]
fn media_names_stay_inside_the_job_folder() {
    assert_eq!(safe_media_filename("../../evil.MP4"), "evil.mp4");
    assert_eq!(
        safe_media_filename("C:\\x\\Rapat: ke-2?.mkv"),
        "Rapat ke-2.mkv"
    );
    assert_eq!(safe_media_filename("日本語.webm"), "日本語.webm");
    assert_eq!(safe_media_filename("CON.mp4"), "video.mp4");
    assert_eq!(safe_media_filename(".."), "video.mp4");
    assert_eq!(safe_media_filename("noext"), "noext.mp4");
}

#[test]
fn reads_legacy_manifests_and_ignores_foreign_paths() {
    let root = temp_dir();
    let id = "8b59ca72-de70-464e-bad9-40815a055c58";
    let dir = root.join("2026-10-01").join(id);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("clip.mp4"), b"video").unwrap();
    std::fs::write(root.join("outside.mp4"), b"secret").unwrap();
    let mut manifest = json!({"job_id": id, "status": "done", "filename": "clip.mp4",
        "relative_path": "clip.mp4", "completed_at": "2026-10-01T00:00:00+00:00", "manifest_schema": 1});
    let library = Library::new(root.clone());
    library.save(&dir, &manifest).unwrap();

    assert_eq!(library.read(id).unwrap().0["filename"], "clip.mp4");
    assert_eq!(
        library.media(id).unwrap().0.file_name().unwrap(),
        "clip.mp4"
    );
    assert_eq!(library.list().len(), 1);
    assert!(library.read("not-a-uuid").is_none());

    manifest["relative_path"] = json!("../../outside.mp4");
    library.save(&dir, &manifest).unwrap();
    assert!(library.media(id).is_none());
}
