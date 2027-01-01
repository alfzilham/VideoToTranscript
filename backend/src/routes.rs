//! URL table and the cross-site request guard.
use std::sync::Arc;

use axum::{
    extract::{DefaultBodyLimit, Request, State},
    http::{header, HeaderName, HeaderValue, Method, StatusCode},
    middleware::{from_fn_with_state, Next},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
    Json, Router,
};
use tower_http::{cors::CorsLayer, services::ServeDir};

use crate::{
    config::Config,
    controllers::{downloader, jobs, process, system},
    models::store::JobStore,
    services::{
        components::{catalogue, Components},
        device,
        downloader::{
            jobs::DownloadManager,
            net::{Fetcher, Guard},
            Downloader,
        },
        language::LANGUAGES,
        queue::Queue,
        security::is_allowed_request,
        settings::Settings,
    },
    views::error::ApiError,
};

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<Config>,
    pub store: Arc<JobStore>,
    pub queue: Queue,
    pub downloader: Arc<dyn Downloader>,
    pub downloads: DownloadManager,
    pub inspections: downloader::Inspections,
    pub components: Arc<Components>,
    pub settings: Arc<Settings>,
}

impl AppState {
    pub fn new(
        config: Arc<Config>,
        store: Arc<JobStore>,
        queue: Queue,
        downloader: Arc<dyn Downloader>,
    ) -> Self {
        let downloads = DownloadManager::new(&config, downloader.clone());
        let components = Arc::new(Components::new(
            config.data_dir.join("components"),
            catalogue(&config),
            Fetcher::new(Guard::public()),
        ));
        let settings = Arc::new(Settings::load(
            config.data_dir.join("settings.json"),
            device::list(),
        ));
        Self {
            config,
            store,
            queue,
            downloader,
            downloads,
            inspections: Default::default(),
            components,
            settings,
        }
    }
}

fn allowed(config: &Config, request: &Request) -> bool {
    let value = |name| {
        request
            .headers()
            .get(name)
            .map(|v: &HeaderValue| v.to_str().unwrap_or("invalid"))
    };
    is_allowed_request(
        value(header::HOST),
        value(header::ORIGIN),
        config.port,
        &config.origins,
    )
}

async fn guard(State(state): State<AppState>, request: Request, next: Next) -> Response {
    if !allowed(&state.config, &request) {
        return ApiError::new(StatusCode::FORBIDDEN, "Permintaan dari situs lain ditolak.")
            .into_response();
    }
    next.run(request).await
}

pub fn app(state: AppState) -> Router {
    let origins: Vec<HeaderValue> = state
        .config
        .origins
        .iter()
        .filter_map(|o| o.parse().ok())
        .collect();
    let cors = CorsLayer::new()
        .allow_origin(origins)
        .allow_methods([Method::GET, Method::POST, Method::DELETE])
        .allow_headers([header::CONTENT_TYPE])
        // The frontend dev server reads the downloader's error codes.
        .expose_headers([HeaderName::from_static("x-error-code")]);
    Router::new()
        .route("/api/process/url", post(process::url))
        // The upload handler enforces its own size limit while streaming to disk.
        .route(
            "/api/process/upload",
            post(process::upload).layer(DefaultBodyLimit::disable()),
        )
        .route("/api/status/{id}", get(jobs::status))
        .route("/api/jobs", get(jobs::list))
        .route("/api/jobs/{id}", get(jobs::detail).delete(jobs::delete))
        .route("/api/history", get(jobs::history))
        .route("/api/result/{id}/srt", get(jobs::srt))
        .route("/api/result/{id}/vtt", get(jobs::vtt))
        .route("/api/jobs/{id}/cancel", post(jobs::cancel))
        .route("/api/result/{id}", get(jobs::result))
        .route("/api/result/{id}/json", get(jobs::export))
        .route("/api/worker/status", get(jobs::worker_status))
        .route(
            "/api/transcription/languages",
            get(|| async { Json(serde_json::json!({ "languages": &LANGUAGES[..] })) }),
        )
        .route(
            "/openapi.json",
            get(|| async { Json(crate::views::openapi::document()) }),
        )
        .route("/api/system", get(system::status))
        .route("/api/system/device", post(system::device))
        .route("/api/system/components/{key}", post(system::download))
        .route("/api/system/ytdlp/update", post(system::update_ytdlp))
        .nest("/api/downloader", downloader_routes())
        // Everything else is a page or asset of the built frontend.
        .fallback_service(ServeDir::new(&state.config.frontend_dir))
        .layer(cors)
        .layer(from_fn_with_state(state.clone(), guard))
        .with_state(state)
}

fn downloader_routes() -> Router<AppState> {
    Router::new()
        .route("/inspect", post(downloader::inspect))
        .route("/download", post(downloader::download))
        .route("/status/{id}", get(downloader::status))
        .route("/result/{id}", get(downloader::result))
        .route("/file/{id}", get(downloader::file))
        .route("/preview/{id}", get(downloader::preview))
        .route("/metadata/{id}", get(downloader::metadata))
        .route("/cancel/{id}", post(downloader::cancel))
        .route("/transcribe/{id}", post(downloader::transcribe))
        .route("/history", get(downloader::history))
        .route("/history/{id}", delete(downloader::delete))
        .route("/queue", get(downloader::queue))
}
