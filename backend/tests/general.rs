//! Setup: `.env`, component downloads, device choice, the system API.
mod common;
mod server;
use std::{path::PathBuf, process::Command};

use common::temp_dir;
use vtt_backend::services::{
    components::{Component, Components},
    device::{choose, Gpu},
    downloader::net::{Fetcher, Guard},
    engine::CancelToken,
    envfile::parse,
};

#[test]
fn reads_env_files() {
    let text = "\u{feff}# comment\r\nVTT_PORT=9000\r\n  export A = \"with # and space\"  \nB='x'\nC=plain # trailing\nnot a line\n=nokey\n";
    let values = parse(text);
    let get = |k: &str| {
        values
            .iter()
            .find(|(key, _)| key == k)
            .map(|(_, v)| v.as_str())
    };
    assert_eq!(get("VTT_PORT"), Some("9000"));
    assert_eq!(get("A"), Some("with # and space"));
    assert_eq!(get("B"), Some("x"));
    assert_eq!(get("C"), Some("plain"));
    assert_eq!(values.len(), 4);
}

fn gpu(index: usize, name: &str, vram_mb: u64) -> Gpu {
    Gpu {
        index,
        name: name.into(),
        vram_mb,
    }
}

#[test]
fn prefers_a_discrete_gpu_and_obeys_the_users_choice() {
    let gpus = [
        gpu(0, "AMD Radeon(TM) Graphics", 8000),
        gpu(1, "NVIDIA GeForce RTX 3050", 4000),
    ];
    assert_eq!(choose("auto", &gpus), Some(1));
    assert_eq!(choose("0", &gpus), Some(0));
    assert_eq!(choose("cpu", &gpus), None);
    // A saved choice for a card that is gone falls back to automatic.
    assert_eq!(choose("7", &gpus), Some(1));
    assert_eq!(choose("auto", &gpus[..1]), Some(0));
    assert_eq!(choose("auto", &[]), None);
}

fn sha256(path: &std::path::Path) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(std::fs::read(path).unwrap())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn components(
    base: &str,
    source: &std::path::Path,
    name: &str,
    checksum: String,
    entries: Vec<&str>,
) -> (Components, PathBuf) {
    let dir = temp_dir().join("Folder dengan spasi é");
    let component = Component {
        key: "thing".into(),
        label: "Thing".into(),
        files: if entries.is_empty() {
            vec![dir.join("one.bin")]
        } else {
            vec![dir.join("bin").join("tool.exe")]
        },
        url: format!("{base}/{name}"),
        sha256: checksum,
        size: std::fs::metadata(source).unwrap().len(),
        entries: entries.into_iter().map(String::from).collect(),
        program: None,
    };
    (
        Components::new(
            dir.clone(),
            vec![component],
            Fetcher::new(Guard { allow_local: true }),
        ),
        dir,
    )
}

#[test]
fn downloads_a_component_once_and_checks_it() {
    let source = temp_dir();
    std::fs::write(source.join("model.bin"), b"weights").unwrap();
    let base = server::serve(source.clone());
    let (good, dir) = components(
        &base,
        &source.join("model.bin"),
        "model.bin",
        sha256(&source.join("model.bin")),
        vec![],
    );
    assert!(!good.present("thing"));
    let mut seen = 0;
    good.ensure("thing", &CancelToken::default(), &mut |p| seen = p)
        .unwrap();
    assert!(good.present("thing"));
    assert_eq!(seen, 100);
    assert_eq!(std::fs::read(dir.join("one.bin")).unwrap(), b"weights");
    // Already there: no server needed.
    std::fs::remove_file(source.join("model.bin")).unwrap();
    good.ensure("thing", &CancelToken::default(), &mut |_| {})
        .unwrap();

    std::fs::write(source.join("bad.bin"), b"tampered").unwrap();
    let (bad, dir) = components(
        &base,
        &source.join("bad.bin"),
        "bad.bin",
        "0".repeat(64),
        vec![],
    );
    let error = bad
        .ensure("thing", &CancelToken::default(), &mut |_| {})
        .unwrap_err();
    assert!(error.contains("checksum"), "{error}");
    assert!(!bad.present("thing"));
    assert_eq!(
        std::fs::read_dir(&dir).unwrap().count(),
        0,
        "a partial download was left behind"
    );
    assert!(bad.status()[0]
        .error
        .as_deref()
        .unwrap()
        .contains("checksum"));
}

#[cfg(windows)]
#[test]
fn unpacks_the_wanted_files_from_a_zip() {
    let source = temp_dir();
    std::fs::create_dir_all(source.join("pkg/bin")).unwrap();
    std::fs::write(source.join("pkg/bin/tool.exe"), b"program").unwrap();
    std::fs::write(source.join("pkg/readme.txt"), b"skip me").unwrap();
    let status = Command::new(r"C:\Windows\System32\tar.exe")
        .args(["-a", "-cf", "pkg.zip", "pkg"])
        .current_dir(&source)
        .status()
        .unwrap();
    assert!(status.success());
    let base = server::serve(source.clone());
    let (parts, dir) = components(
        &base,
        &source.join("pkg.zip"),
        "pkg.zip",
        sha256(&source.join("pkg.zip")),
        vec!["pkg/bin/tool.exe"],
    );
    parts
        .ensure("thing", &CancelToken::default(), &mut |_| {})
        .unwrap();
    assert_eq!(std::fs::read(dir.join("bin/tool.exe")).unwrap(), b"program");
    assert!(!dir.join("pkg").exists());
}
