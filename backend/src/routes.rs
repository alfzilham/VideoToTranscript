//! URL table and the cross-site request guard.
use std::sync::Arc;

use axum::{
    extract::{DefaultBodyLimit, Request, State},
    http::{header, HeaderValue, Method, StatusCode},
    middleware::{from_fn_with_state, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use tower_http::cors::CorsLayer;

use crate::{
    config::Config,
    controllers::{jobs, process},
    models::store::JobStore,
    services::{language::LANGUAGES, queue::Queue, security::is_allowed_request},
    views::error::ApiError,
};

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<Config>,
    pub store: Arc<JobStore>,
    pub queue: Queue,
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
        .allow_methods([Method::GET, Method::POST])
        .allow_headers([header::CONTENT_TYPE]);
    Router::new()
        .route("/api/process/url", post(process::url))
        // The upload handler enforces its own size limit while streaming to disk.
        .route(
            "/api/process/upload",
            post(process::upload).layer(DefaultBodyLimit::disable()),
        )
        .route("/api/status/{id}", get(jobs::status))
        .route("/api/jobs", get(jobs::list))
        .route("/api/jobs/{id}", get(jobs::detail))
        .route("/api/jobs/{id}/cancel", post(jobs::cancel))
        .route("/api/result/{id}", get(jobs::result))
        .route("/api/result/{id}/json", get(jobs::export))
        .route("/api/worker/status", get(jobs::worker_status))
        .route(
            "/api/transcription/languages",
            get(|| async { Json(serde_json::json!({ "languages": &LANGUAGES[..] })) }),
        )
        .layer(cors)
        .layer(from_fn_with_state(state.clone(), guard))
        .with_state(state)
}
