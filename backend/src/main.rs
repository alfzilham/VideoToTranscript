use std::{net::Ipv4Addr, process::ExitCode, sync::Arc};

use vtt_backend::{
    config::Config,
    models::store::JobStore,
    routes::{app, AppState},
    services::{
        downloader::{
            auth,
            drive::Drive,
            net::{Fetcher, Guard},
            system::SystemDownloader,
            twitch::Twitch,
        },
        queue::Queue,
        system::SystemEngine,
    },
};

async fn serve() -> Result<(), String> {
    let config = Arc::new(Config::from_env()?);
    // Take the port first: a second copy must not mark the first one's jobs as interrupted.
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, config.port))
        .await
        .map_err(|e| format!("Port {} tidak bisa dipakai: {e}", config.port))?;
    let store = Arc::new(
        JobStore::open(&config.database).map_err(|e| format!("Database antrean gagal: {e}"))?,
    );
    store
        .recover()
        .map_err(|e| format!("Database antrean gagal: {e}"))?;
    let queue = Queue::start(store.clone(), Arc::new(SystemEngine::new(config.clone())));
    println!("Video to Transcript: http://127.0.0.1:{}", config.port);
    let downloader = Arc::new(SystemDownloader::new(&config, Guard::public()));
    let state = AppState::new(config.clone(), store.clone(), queue, downloader);
    if config.retention_days > 0 {
        let age = std::time::Duration::from_secs(config.retention_days.saturating_mul(86_400));
        let transcripts = store
            .purge_older_than(age)
            .map_err(|e| format!("Database antrean gagal: {e}"))?;
        let downloads = state.downloads.purge_older_than(age);
        println!("Pembersihan otomatis: {transcripts} transkrip dan {downloads} unduhan dihapus.");
    }
    axum::serve(listener, app(state))
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
        .map_err(|e| e.to_string())
}

/// `vtt-backend auth google-drive|twitch`
fn authorize(service: Option<&str>) -> Result<(), String> {
    let fetcher = Fetcher::new(Guard::public());
    match service {
        Some("google-drive") => {
            let drive = Drive::from_env();
            let client = drive.client_file.ok_or(
                "Tetapkan VTT_GOOGLE_DRIVE_OAUTH_CLIENT_FILE ke file JSON klien OAuth Desktop terlebih dahulu.",
            )?;
            auth::google_drive(
                &fetcher,
                &client,
                &drive.token_file,
                &mut auth::open_browser,
            )
        }
        Some("twitch") => {
            let twitch = Twitch::from_env();
            auth::twitch(
                &fetcher,
                &twitch.id,
                &twitch.client_id,
                &twitch.token_file,
                &mut auth::open_browser,
            )
        }
        _ => Err("Pemakaian: vtt-backend auth google-drive|twitch".into()),
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() == Some("auth") {
        let service = args.next();
        // The flows block, so they stay off the async threads.
        let result = tokio::task::spawn_blocking(move || authorize(service.as_deref())).await;
        return match result.unwrap_or_else(|e| Err(e.to_string())) {
            Ok(()) => ExitCode::SUCCESS,
            Err(message) => {
                eprintln!("{message}");
                ExitCode::FAILURE
            }
        };
    }
    // Without this, whisper.cpp prints its internal log to the console.
    whisper_rs::install_logging_hooks();
    match serve().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
