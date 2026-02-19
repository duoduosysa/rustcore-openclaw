use axum::http::{StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use rust_embed::Embed;

/// Embedded SPA UI assets compiled from the TypeScript Lit+Vite frontend.
/// These files are baked into the binary at compile time from `ui-dist/`.
#[derive(Embed)]
#[folder = "ui-dist/"]
pub struct UiAssets;

/// Serve the SPA index.html for the root path and any unmatched routes (SPA fallback).
pub async fn spa_index_handler() -> impl IntoResponse {
    match UiAssets::get("index.html") {
        Some(content) => Html(
            std::str::from_utf8(content.data.as_ref())
                .unwrap_or("")
                .to_string(),
        )
        .into_response(),
        None => (StatusCode::NOT_FOUND, "UI not embedded").into_response(),
    }
}

/// Serve an embedded static file by path (e.g. `assets/index-xxx.js`, `favicon.svg`).
pub async fn spa_asset_handler(
    axum::extract::Path(path): axum::extract::Path<String>,
) -> impl IntoResponse {
    match UiAssets::get(&path) {
        Some(content) => {
            let mime = mime_guess::from_path(&path)
                .first_or_octet_stream()
                .to_string();
            Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, mime)
                .header(header::CACHE_CONTROL, "public, max-age=31536000, immutable")
                .body(axum::body::Body::from(content.data.to_vec()))
                .unwrap_or_else(|_| {
                    (StatusCode::INTERNAL_SERVER_ERROR, "response build error")
                        .into_response()
                })
        }
        None => (StatusCode::NOT_FOUND, "not found").into_response(),
    }
}
