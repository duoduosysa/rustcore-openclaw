use axum::http::{StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use rust_embed::Embed;

/// Embedded SPA UI assets compiled from the TypeScript Lit+Vite frontend.
/// These files are baked into the binary at compile time from `ui-dist/`.
#[derive(Embed)]
#[folder = "ui-dist/"]
pub struct UiAssets;

/// Serve the SPA index.html, injecting a script to set the default WebSocket URL to `/ws`.
/// The SPA's storage.ts computes `ws://host:port` (root path), but Rust serves WS on `/ws`.
/// This script patches localStorage before the SPA JS loads so it connects to the right path.
pub async fn spa_index_handler() -> impl IntoResponse {
    match UiAssets::get("index.html") {
        Some(content) => {
            let html = std::str::from_utf8(content.data.as_ref()).unwrap_or("");
            // Inject gateway URL patch before </head> so it runs before the SPA bundle
            let patched = html.replace(
                "</head>",
                r#"<script>
(function(){
  var K="openclaw.control.settings.v1";
  try{
    var p=location.protocol==="https:"?"wss":"ws";
    var root=p+"://"+location.host;
    var ws=root+"/ws";
    var raw=localStorage.getItem(K);
    if(!raw){localStorage.setItem(K,JSON.stringify({gatewayUrl:ws}));return;}
    var s=JSON.parse(raw);
    if(!s.gatewayUrl||s.gatewayUrl===root){s.gatewayUrl=ws;localStorage.setItem(K,JSON.stringify(s));}
  }catch(e){}
})();
</script>
</head>"#,
            );
            Html(patched).into_response()
        }
        None => (StatusCode::NOT_FOUND, "UI not embedded").into_response(),
    }
}

/// Serve an embedded static file by path (e.g. `assets/index-xxx.js`, `favicon.svg`).
/// If the file is not found, fall back to index.html for SPA client-side routing
/// (e.g. /chat, /skills, /settings all need index.html so the SPA router handles them).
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
                    (StatusCode::INTERNAL_SERVER_ERROR, "response build error").into_response()
                })
        }
        // SPA fallback: serve index.html for any unmatched path
        None => spa_index_handler().await.into_response(),
    }
}
