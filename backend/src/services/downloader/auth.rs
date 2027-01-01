//! One-time authorization with the user's own Google and Twitch applications.
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    path::Path,
    process::Command,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use reqwest::{header::HeaderMap, Method};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::{net::Fetcher, storage::write_json};
use crate::services::engine::CancelToken;

const DRIVE_SCOPE: &str = "https://www.googleapis.com/auth/drive.readonly";
const TWITCH_SCOPE: &str = "editor:manage:clips";
const WAIT: Duration = Duration::from_secs(300);

/// Open a link in the default browser; the link is also printed in case this fails.
pub fn open_browser(url: &str) {
    let (program, args): (&str, &[&str]) = if cfg!(windows) {
        ("rundll32", &["url.dll,FileProtocolHandler"])
    } else {
        ("xdg-open", &[])
    };
    let _ = Command::new(program).args(args).arg(url).spawn();
}

/// A token file holds credentials, so an existing one is never replaced.
fn check_target(file: &Path) -> Result<(), String> {
    if file.exists() {
        return Err(format!(
            "File token sudah ada dan tidak akan ditimpa: {}",
            file.display()
        ));
    }
    match file.parent() {
        Some(parent) => std::fs::create_dir_all(parent).map_err(|e| e.to_string()),
        None => Ok(()),
    }
}

/// POST a form and return the HTTP status with the JSON reply.
fn post(fetcher: &Fetcher, url: &str, form: &[(&str, &str)]) -> Result<(u16, Value), String> {
    let cancel = CancelToken::default();
    let response = fetcher
        .send(Method::POST, url, HeaderMap::new(), Some(form), &cancel)
        .map_err(|e| e.message)?;
    let status = response.status();
    let body = response.body(64 * 1024, &cancel).map_err(|e| e.message)?;
    Ok((status, serde_json::from_slice(&body).unwrap_or_default()))
}

fn epoch() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}

/// Twitch device code flow. `base` is `https://id.twitch.tv/oauth2`.
pub fn twitch(
    fetcher: &Fetcher,
    base: &str,
    client_id: &str,
    file: &Path,
    open: &mut dyn FnMut(&str),
) -> Result<(), String> {
    if client_id.is_empty() {
        return Err(
            "Tetapkan VTT_TWITCH_CLIENT_ID (Client ID aplikasi Twitch Developer) terlebih dahulu."
                .into(),
        );
    }
    check_target(file)?;
    let (status, device) = post(
        fetcher,
        &format!("{base}/device"),
        &[("client_id", client_id), ("scopes", TWITCH_SCOPE)],
    )?;
    let Some(device_code) = device["device_code"].as_str() else {
        return Err(format!("Otorisasi Twitch tidak dapat dimulai (HTTP {status}). Periksa Client ID dan jenis aplikasinya."));
    };
    let uri = device["verification_uri"]
        .as_str()
        .unwrap_or("https://www.twitch.tv/activate");
    println!(
        "Buka {uri} lalu masukkan kode: {}",
        device["user_code"].as_str().unwrap_or_default()
    );
    open(uri);

    let expires = Instant::now() + Duration::from_secs(device["expires_in"].as_u64().unwrap_or(0));
    let mut interval = device["interval"].as_u64().unwrap_or(5).max(1);
    while Instant::now() < expires {
        std::thread::sleep(Duration::from_secs(interval));
        let form = [
            ("client_id", client_id),
            ("device_code", device_code),
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
        ];
        let (status, reply) = post(fetcher, &format!("{base}/token"), &form)?;
        if let Some(access) = reply["access_token"].as_str() {
            let token = json!({
                "client_id": client_id,
                "access_token": access,
                "refresh_token": reply["refresh_token"],
                "expires_at": epoch() + reply["expires_in"].as_f64().unwrap_or(0.0),
                "scope": reply["scope"],
                "token_type": reply["token_type"].as_str().unwrap_or("bearer"),
            });
            write_json(file, &token).map_err(|e| e.to_string())?;
            println!(
                "Token Twitch disimpan di {}. Jangan dibagikan.",
                file.display()
            );
            return Ok(());
        }
        match reply["message"]
            .as_str()
            .or(reply["error"].as_str())
            .unwrap_or_default()
        {
            "authorization_pending" => {}
            "slow_down" => interval += 5,
            other => {
                return Err(format!(
                    "Otorisasi Twitch berakhir (HTTP {status}): {other}"
                ))
            }
        }
    }
    Err("Kode Twitch kedaluwarsa sebelum disetujui. Jalankan perintah lagi.".into())
}

/// Wait for the browser to come back to the loopback address with a code.
fn receive_code(listener: &TcpListener, state: &str) -> Result<String, String> {
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let deadline = Instant::now() + WAIT;
    while Instant::now() < deadline {
        let Ok((mut stream, _)) = listener.accept() else {
            std::thread::sleep(Duration::from_millis(100));
            continue;
        };
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let mut line = String::new();
        if BufReader::new(&stream).read_line(&mut line).is_err() {
            continue;
        }
        let path = line.split_whitespace().nth(1).unwrap_or_default();
        let query: std::collections::HashMap<String, String> = url::Url::parse("http://127.0.0.1")
            .and_then(|base| base.join(path))
            .map(|url| url.query_pairs().into_owned().collect())
            .unwrap_or_default();
        let ours = query.get("state").is_some_and(|s| s == state);
        let page = if ours {
            "Selesai. Anda boleh menutup tab ini."
        } else {
            "Permintaan tidak dikenali."
        };
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
            page.len()
        );
        // Anything else (a favicon, a stranger) is ignored.
        if !ours {
            continue;
        }
        return match query.get("code") {
            Some(code) => Ok(code.clone()),
            None => Err(format!(
                "Otorisasi Google ditolak: {}",
                query.get("error").map_or("tanpa kode", |e| e.as_str())
            )),
        };
    }
    Err("Tidak ada persetujuan dalam 5 menit. Jalankan perintah lagi.".into())
}

fn random() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

/// Google installed-app flow with PKCE; the saved file matches the one google-auth wrote.
pub fn google_drive(
    fetcher: &Fetcher,
    client_file: &Path,
    file: &Path,
    open: &mut dyn FnMut(&str),
) -> Result<(), String> {
    check_target(file)?;
    let client: Value = std::fs::read(client_file)
        .ok()
        .and_then(|data| serde_json::from_slice(&data).ok())
        .ok_or_else(|| {
            format!(
                "File OAuth Desktop tidak dapat dibaca: {}",
                client_file.display()
            )
        })?;
    let client = &client["installed"];
    let field = |name: &str| {
        client[name]
            .as_str()
            .ok_or("File ini bukan klien OAuth jenis Desktop.")
    };
    let (id, secret, token_uri) = (
        field("client_id")?,
        field("client_secret")?,
        field("token_uri")?,
    );

    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let redirect = format!(
        "http://{}/",
        listener.local_addr().map_err(|e| e.to_string())?
    );
    let (state, verifier) = (random(), random());
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let mut url = url::Url::parse(field("auth_uri")?).map_err(|e| e.to_string())?;
    url.query_pairs_mut().extend_pairs([
        ("client_id", id),
        ("redirect_uri", &redirect),
        ("response_type", "code"),
        ("scope", DRIVE_SCOPE),
        ("state", &state),
        ("code_challenge", &challenge),
        ("code_challenge_method", "S256"),
        ("access_type", "offline"),
        ("prompt", "consent"),
    ]);
    println!("Setujui akses baca Google Drive di peramban. Jika tidak terbuka, buka:\n{url}");
    open(url.as_str());
    let code = receive_code(&listener, &state)?;

    let form = [
        ("grant_type", "authorization_code"),
        ("code", &code),
        ("client_id", id),
        ("client_secret", secret),
        ("redirect_uri", &redirect),
        ("code_verifier", &verifier),
    ];
    let (status, reply) = post(fetcher, token_uri, &form)?;
    let Some(refresh) = reply["refresh_token"].as_str() else {
        return Err(format!(
            "Google tidak memberikan refresh token (HTTP {status})."
        ));
    };
    let token = json!({
        "token": reply["access_token"],
        "refresh_token": refresh,
        "token_uri": token_uri,
        "client_id": id,
        "client_secret": secret,
        "scopes": [DRIVE_SCOPE],
    });
    write_json(file, &token).map_err(|e| e.to_string())?;
    println!(
        "Otorisasi Google Drive disimpan di {}. Jangan dibagikan.",
        file.display()
    );
    Ok(())
}
