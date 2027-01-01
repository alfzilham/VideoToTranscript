//! Serves a folder on 127.0.0.1; `/redirect/x` answers 302 to `/x`.
use std::{net::TcpListener, path::PathBuf, sync::Arc};

use axum::{
    extract::{Request, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    Router,
};

async fn file(State(root): State<Arc<PathBuf>>, request: Request) -> Response {
    let path = percent_encoding::percent_decode_str(request.uri().path())
        .decode_utf8_lossy()
        .into_owned();
    let name = path.trim_start_matches('/');
    if let Some(rest) = name.strip_prefix("redirect/") {
        let location = format!("/{}", rest.replace(' ', "%20"));
        return (StatusCode::FOUND, [(header::LOCATION, location)]).into_response();
    }
    let Ok(data) = std::fs::read(root.join(name)) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let kind = match name.rsplit('.').next() {
        Some("mp4") => "video/mp4",
        Some("html") => "text/html",
        _ => "application/octet-stream",
    };
    // hyper drops the body of a HEAD reply and keeps Content-Length.
    ([(header::CONTENT_TYPE, kind)], data).into_response()
}

/// Returns the base URL; the server lives until the test process ends.
pub fn serve(root: PathBuf) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    listener.set_nonblocking(true).unwrap();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async move {
            let app = Router::new().fallback(file).with_state(Arc::new(root));
            let listener = tokio::net::TcpListener::from_std(listener).unwrap();
            axum::serve(listener, app).await.unwrap();
        });
    });
    base
}
