use std::{net::Ipv4Addr, process::ExitCode, sync::Arc};

use vtt_backend::{
    config::Config,
    models::store::JobStore,
    routes::{app, AppState},
    services::{queue::Queue, system::SystemEngine},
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
    axum::serve(
        listener,
        app(AppState {
            config,
            store,
            queue,
        }),
    )
    .with_graceful_shutdown(async {
        let _ = tokio::signal::ctrl_c().await;
    })
    .await
    .map_err(|e| e.to_string())
}

#[tokio::main]
async fn main() -> ExitCode {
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
