//! The `auth` commands against a local stand-in for Google and Twitch.
mod common;
mod server;
use std::{
    io::{Read, Write},
    net::TcpStream,
};

use common::temp_dir;
use serde_json::{json, Value};
use vtt_backend::services::downloader::{
    auth,
    net::{Fetcher, Guard},
};

fn local() -> Fetcher {
    Fetcher::new(Guard { allow_local: true })
}

fn read(path: &std::path::Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

#[test]
fn twitch_device_flow_saves_a_token_and_never_overwrites_one() {
    let dir = temp_dir();
    std::fs::write(dir.join("device"), json!({"device_code": "d", "user_code": "ABCD", "verification_uri": "https://www.twitch.tv/activate", "expires_in": 30, "interval": 1}).to_string()).unwrap();
    std::fs::write(dir.join("token"), json!({"access_token": "a", "refresh_token": "r", "expires_in": 100, "token_type": "bearer"}).to_string()).unwrap();
    let base = server::serve(dir.clone());
    let file = dir.join("twitch-token.json");
    let mut opened = Vec::new();
    auth::twitch(&local(), &base, "client", &file, &mut |url| {
        opened.push(url.to_string())
    })
    .unwrap();
    assert_eq!(opened, ["https://www.twitch.tv/activate"]);
    let saved = read(&file);
    assert_eq!(saved["client_id"], "client");
    assert_eq!(saved["refresh_token"], "r");
    assert!(saved["expires_at"].as_f64().unwrap() > 0.0);

    let error = auth::twitch(&local(), &base, "client", &file, &mut |_| {}).unwrap_err();
    assert!(error.contains("tidak akan ditimpa"), "{error}");
}

#[test]
fn google_loopback_flow_exchanges_the_code() {
    let dir = temp_dir();
    std::fs::write(
        dir.join("token"),
        json!({"access_token": "a", "refresh_token": "r"}).to_string(),
    )
    .unwrap();
    let base = server::serve(dir.clone());
    let client = dir.join("client.json");
    std::fs::write(&client, json!({"installed": {"client_id": "c", "client_secret": "s", "auth_uri": format!("{base}/auth"), "token_uri": format!("{base}/token")}}).to_string()).unwrap();
    let file = dir.join("drive-token.json");
    // Stands in for the browser: follow the redirect address with a code.
    let mut browser = |url: &str| {
        let url = url::Url::parse(url).unwrap();
        let query: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(query["code_challenge_method"], "S256");
        assert_eq!(
            query["scope"],
            "https://www.googleapis.com/auth/drive.readonly"
        );
        let address = query["redirect_uri"]
            .trim_start_matches("http://")
            .trim_end_matches('/')
            .to_string();
        let state = query["state"].clone();
        std::thread::spawn(move || {
            for path in [
                "/favicon.ico".to_string(),
                format!("/?state={state}&code=xyz"),
            ] {
                let mut stream = TcpStream::connect(&address).unwrap();
                write!(stream, "GET {path} HTTP/1.1\r\nHost: {address}\r\n\r\n").unwrap();
                let _ = stream.read_to_end(&mut Vec::new());
            }
        });
    };
    auth::google_drive(&local(), &client, &file, &mut browser).unwrap();
    let saved = read(&file);
    assert_eq!(saved["refresh_token"], "r");
    assert_eq!(saved["client_id"], "c");
    assert_eq!(saved["client_secret"], "s");
    assert_eq!(saved["token_uri"], format!("{base}/token"));
}
