use std::{
    net::Ipv4Addr,
    path::Path,
    process::{Command, ExitCode},
    sync::Arc,
};

use vtt_backend::{
    config::{packaged_dir, Config},
    models::store::JobStore,
    routes::{app, AppState},
    services::{
        components::{bin_dir, catalogue, Components},
        device,
        downloader::{
            auth,
            drive::Drive,
            net::{Fetcher, Guard},
            system::SystemDownloader,
            twitch::Twitch,
        },
        engine::{CancelToken, Engine},
        envfile,
        queue::Queue,
        settings::Settings,
        system::SystemEngine,
    },
};

async fn serve(config: Arc<Config>, browser: bool) -> Result<(), String> {
    let address = format!("http://127.0.0.1:{}", config.port);
    // Take the port first: a second copy must not mark the first one's jobs as interrupted.
    let listener = match tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, config.port)).await {
        Ok(listener) => listener,
        Err(error) if browser && error.kind() == std::io::ErrorKind::AddrInUse => {
            // A second double-click: the app is most likely running already.
            println!("Port {} sudah dipakai. Membuka {address}.", config.port);
            auth::open_browser(&address);
            return Ok(());
        }
        Err(error) => return Err(format!("Port {} tidak bisa dipakai: {error}", config.port)),
    };
    let store = Arc::new(
        JobStore::open(&config.database).map_err(|e| format!("Database antrean gagal: {e}"))?,
    );
    store
        .recover()
        .map_err(|e| format!("Database antrean gagal: {e}"))?;
    let components = Arc::new(Components::new(
        config.data_dir.join("components"),
        catalogue(&config),
        Fetcher::new(Guard::public()),
    ));
    let settings = Arc::new(Settings::load(
        config.data_dir.join("settings.json"),
        device::list(),
    ));
    let engine: Arc<dyn Engine> = Arc::new(SystemEngine::new(
        config.clone(),
        components.clone(),
        settings.clone(),
    ));
    let queue = Queue::start(store.clone(), engine);
    let downloader = Arc::new(SystemDownloader::new(&config, Guard::public()));
    let mut state = AppState::new(config.clone(), store.clone(), queue, downloader);
    state.components = components.clone();
    state.settings = settings;
    if config.retention_days > 0 {
        let age = std::time::Duration::from_secs(config.retention_days.saturating_mul(86_400));
        let transcripts = store
            .purge_older_than(age)
            .map_err(|e| format!("Database antrean gagal: {e}"))?;
        let downloads = state.downloads.purge_older_than(age);
        println!("Pembersihan otomatis: {transcripts} transkrip dan {downloads} unduhan dihapus.");
    }
    // Missing programs are fetched in the background; models wait until first use.
    if browser {
        std::thread::spawn(move || {
            for key in ["ffmpeg", "yt-dlp", "deno", "model-vad"] {
                if let Err(error) = components.ensure(key, &CancelToken::default(), &mut |_| {}) {
                    eprintln!("{error}");
                }
            }
        });
        auth::open_browser(&address);
    }
    println!("Video to Transcript: {address}");
    println!("Biarkan jendela ini terbuka. Tekan Ctrl+C untuk berhenti.");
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

/// On processors without AVX2 the packaged `vtt-compat.exe` does the work.
fn compat_build() -> Option<std::path::PathBuf> {
    #[cfg(target_arch = "x86_64")]
    if !std::arch::is_x86_feature_detected!("avx2") {
        let current = std::env::current_exe().ok()?;
        let compat = current.with_file_name("vtt-compat.exe");
        return (compat != current && compat.is_file()).then_some(compat);
    }
    None
}

/// Programs downloaded by the app are found like installed ones.
fn extend_path(folder: &Path) {
    let current = std::env::var_os("PATH").unwrap_or_default();
    let parts = std::iter::once(folder.to_path_buf()).chain(std::env::split_paths(&current));
    if let Ok(joined) = std::env::join_paths(parts) {
        std::env::set_var("PATH", joined);
    }
}

fn run() -> Result<(), String> {
    if let Some(compat) = compat_build() {
        let status = Command::new(compat)
            .args(std::env::args_os().skip(1))
            .status()
            .map_err(|e| e.to_string())?;
        return status
            .success()
            .then_some(())
            .ok_or_else(|| "vtt-compat berhenti.".into());
    }
    // Environment changes happen here, before any thread exists.
    let packaged = packaged_dir();
    if let Some(folder) = &packaged {
        envfile::load(&folder.join(".env"));
    }
    envfile::load(Path::new(".env"));
    envfile::load(Path::new("backend/.env"));
    let config = Arc::new(Config::from_env()?);
    extend_path(&bin_dir(&config));

    let mut args = std::env::args().skip(1);
    if args.next().as_deref() == Some("auth") {
        return authorize(args.next().as_deref());
    }
    // Without this, whisper.cpp prints its internal log to the console.
    whisper_rs::install_logging_hooks();
    let browser = packaged.is_some() && std::env::var_os("VTT_NO_BROWSER").is_none();
    tokio::runtime::Runtime::new()
        .map_err(|e| e.to_string())?
        .block_on(serve(config, browser))
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
