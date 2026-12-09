use axum::{
    body::Body,
    extract::{Path as AxumPath, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode},
    response::IntoResponse,
    routing::get,
    Json, Router,
};
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;
use wirefetch_core::{ClientConfig, StreamRequest, WirefetchClient};

fn env_any(keys: &[&str], default_val: &str) -> String {
    for key in keys {
        if let Ok(v) = std::env::var(key) {
            let trimmed = v.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
    }
    default_val.to_string()
}

fn build_client(
    base_url: String,
    api_key: String,
    concurrency: usize,
    cache_mb: usize,
) -> Arc<WirefetchClient> {
    let cfg = ClientConfig {
        base_url,
        api_key,
        concurrency,
        cache_max_bytes: cache_mb * 1024 * 1024,
        ..Default::default()
    };
    Arc::new(WirefetchClient::new(cfg).expect("valid client config"))
}

async fn daemon_health(State(client): State<Arc<WirefetchClient>>) -> impl IntoResponse {
    let stats = client.stats().await;
    Json(json!({
        "ok": true,
        "engine": "wirefetch-daemon-rust",
        "stats": stats
    }))
}

async fn daemon_stream(
    State(client): State<Arc<WirefetchClient>>,
    AxumPath(id): AxumPath<String>,
    Query(params): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> impl IntoResponse {
    let media_type = params
        .get("type")
        .cloned()
        .unwrap_or_else(|| "audio".to_string());
    let quality = params.get("quality").cloned().unwrap_or_default();
    let nocache = params
        .get("nocache")
        .or_else(|| params.get("refresh"))
        .map(|v| v == "true" || v == "1")
        .unwrap_or(false);

    let req = StreamRequest {
        id,
        media_type,
        quality,
        nocache,
    };

    if params
        .get("first_chunk")
        .map(|v| v == "1" || v == "true")
        .unwrap_or(false)
    {
        let size = params
            .get("chunk_bytes")
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(131_072);
        return match client.first_chunk(&req, size).await {
            Ok((bytes, metrics)) => {
                let mut h = HeaderMap::new();
                if let Ok(v) = HeaderValue::from_str(&metrics.content_type) {
                    h.insert("content-type", v);
                }
                if let Ok(v) = HeaderValue::from_str(&bytes.len().to_string()) {
                    h.insert("content-length", v);
                }
                if let Ok(v) = HeaderValue::from_str(&metrics.cache_status) {
                    h.insert("x-yuki-local-cache", v);
                }
                (StatusCode::OK, h, Body::from(bytes)).into_response()
            }
            Err(e) => (
                StatusCode::BAD_GATEWAY,
                Json(json!({ "error": e.to_string() })),
            )
                .into_response(),
        };
    }

    match client.download_bytes(&req).await {
        Ok((bytes, metrics)) => {
            let total = bytes.len();
            let mut h = HeaderMap::new();
            if let Ok(v) = HeaderValue::from_str(&metrics.content_type) {
                h.insert("content-type", v);
            }
            h.insert("accept-ranges", HeaderValue::from_static("bytes"));
            if let Ok(v) = HeaderValue::from_str(&metrics.cache_status) {
                h.insert("x-yuki-local-cache", v);
            }
            if let Ok(v) = HeaderValue::from_str(&format!("{:.2}", metrics.mbps)) {
                h.insert("x-yuki-client-mbps", v);
            }
            if let Some(range_hdr) = headers.get("range").and_then(|v| v.to_str().ok()) {
                if let Some((s, e)) = parse_byte_range(range_hdr, total) {
                    let slice = bytes.slice(s..=e);
                    if let Ok(v) = HeaderValue::from_str(&slice.len().to_string()) {
                        h.insert("content-length", v);
                    }
                    if let Ok(v) = HeaderValue::from_str(&format!("bytes {s}-{e}/{total}")) {
                        h.insert("content-range", v);
                    }
                    return (StatusCode::PARTIAL_CONTENT, h, Body::from(slice)).into_response();
                }
            }
            if let Ok(v) = HeaderValue::from_str(&total.to_string()) {
                h.insert("content-length", v);
            }
            (StatusCode::OK, h, Body::from(bytes)).into_response()
        }
        Err(e) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

async fn daemon_meta(
    State(client): State<Arc<WirefetchClient>>,
    axum::extract::OriginalUri(uri): axum::extract::OriginalUri,
) -> impl IntoResponse {
    let pq = uri
        .path_and_query()
        .map(|v| v.as_str().to_string())
        .unwrap_or_else(|| "/health".to_string());
    match client.fetch_json(&pq).await {
        Ok(val) => (StatusCode::OK, Json(val)).into_response(),
        Err(e) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

fn parse_byte_range(raw: &str, total: usize) -> Option<(usize, usize)> {
    let spec = raw.trim().strip_prefix("bytes=")?.split(',').next()?.trim();
    let (start_s, end_s) = spec.split_once('-')?;
    let start = if start_s.is_empty() {
        total.saturating_sub(end_s.parse::<usize>().ok()?)
    } else {
        start_s.parse::<usize>().ok()?
    };
    let end = if end_s.is_empty() || start_s.is_empty() {
        total.checked_sub(1)?
    } else {
        end_s.parse::<usize>().ok()?.min(total.checked_sub(1)?)
    };
    if start <= end && end < total {
        Some((start, end))
    } else {
        None
    }
}

fn usage() {
    eprintln!(
        "wirefetch (Pure Rust VPS/Heroku Accelerator)
Commands:
  wirefetch daemon [--addr 127.0.0.1:8787] [--base-url URL] [--key KEY] [--concurrency 4] [--cache-mb 64]
  wirefetch get <ID> [-o OUT] [--video] [--quality 720] [--first-chunk] [--base-url URL] [--key KEY]
  wirefetch bench <ID> [--video] [--quality 360] [--iterations 3] [--base-url URL] [--key KEY]"
    );
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        usage();
        std::process::exit(1);
    }

    let mut base_url = env_any(
        &["WIREFETCH_API_URL", "YUKI_API_URL"],
        "https://apiwirefetch.com",
    );
    let mut api_key = env_any(&["WIREFETCH_API_KEY", "YUKI_API_KEY"], "");
    let mut addr = env_any(
        &["WIREFETCH_DAEMON_ADDR", "YUKI_DAEMON_ADDR"],
        "127.0.0.1:8787",
    );
    let mut concurrency: usize = 4;
    let mut cache_mb: usize = 64;
    let mut out_path = String::new();
    let mut quality = String::new();
    let mut is_video = false;
    let mut first_chunk_only = false;
    let mut iterations: usize = 3;
    let mut positional = Vec::new();

    let mut i = 2;
    while i < args.len() {
        match args[i].as_str() {
            "--base-url" => {
                i += 1;
                if i < args.len() {
                    base_url = args[i].clone();
                }
            }
            "--key" => {
                i += 1;
                if i < args.len() {
                    api_key = args[i].clone();
                }
            }
            "--addr" => {
                i += 1;
                if i < args.len() {
                    addr = args[i].clone();
                }
            }
            "--concurrency" => {
                i += 1;
                if i < args.len() {
                    concurrency = args[i].parse().unwrap_or(4);
                }
            }
            "--cache-mb" => {
                i += 1;
                if i < args.len() {
                    cache_mb = args[i].parse().unwrap_or(64);
                }
            }
            "-o" | "--out" => {
                i += 1;
                if i < args.len() {
                    out_path = args[i].clone();
                }
            }
            "--quality" => {
                i += 1;
                if i < args.len() {
                    quality = args[i].clone();
                }
            }
            "--iterations" => {
                i += 1;
                if i < args.len() {
                    iterations = args[i].parse().unwrap_or(3).max(1);
                }
            }
            "--video" => is_video = true,
            "--first-chunk" => first_chunk_only = true,
            s if !s.starts_with('-') => positional.push(s.to_string()),
            _ => {}
        }
        i += 1;
    }

    let client = build_client(base_url, api_key, concurrency, cache_mb);
    match args[1].as_str() {
        "daemon" => {
            let warm_ms = client.warm(concurrency).await.unwrap_or(0.0);
            println!("wirefetch daemon listening on http://{addr} (pre-warmed in {warm_ms:.1} ms)");
            let app = Router::new()
                .route("/health", get(daemon_health))
                .route("/stream/:id", get(daemon_stream))
                .route("/download/:id", get(daemon_stream))
                .route("/info/:id", get(daemon_meta))
                .route("/search", get(daemon_meta))
                .with_state(client);
            let listener = tokio::net::TcpListener::bind(&addr)
                .await
                .expect("bind addr");
            axum::serve(listener, app).await.expect("serve daemon");
        }
        "get" => {
            let Some(id) = positional.first().cloned() else {
                eprintln!("Missing <ID>");
                std::process::exit(1);
            };
            let _ = client.warm(concurrency).await;
            let req = if is_video {
                StreamRequest::video(
                    id.clone(),
                    if quality.is_empty() { "720" } else { &quality },
                )
            } else {
                StreamRequest::audio(id.clone())
            };
            if first_chunk_only {
                let (bytes, m) = client
                    .first_chunk(&req, 131_072)
                    .await
                    .expect("first_chunk");
                if !out_path.is_empty() {
                    std::fs::write(&out_path, &bytes).expect("write");
                }
                println!("{}", serde_json::to_string_pretty(&m).unwrap());
            } else {
                let target = if out_path.is_empty() {
                    format!("{}.{}", id, if is_video { "mp4" } else { "m4a" })
                } else {
                    out_path
                };
                let m = client
                    .download_to_file(&req, &target)
                    .await
                    .expect("download");
                println!("{}", serde_json::to_string_pretty(&m).unwrap());
            }
        }
        "bench" => {
            let Some(id) = positional.first().cloned() else {
                eprintln!("Missing <ID>");
                std::process::exit(1);
            };
            let warm_ms = client.warm(concurrency).await.unwrap_or(0.0);
            let req = if is_video {
                StreamRequest::video(id, if quality.is_empty() { "360" } else { &quality })
            } else {
                StreamRequest::audio(id)
            };
            let (_, fc) = client
                .first_chunk(&req, 131_072)
                .await
                .expect("first_chunk");
            println!(
                "prewarm_ms={warm_ms:.1} | first_chunk={} bytes in {:.1} ms",
                fc.bytes, fc.elapsed_ms
            );
            for run in 1..=iterations {
                let mut nocache_req = req.clone();
                if run == 1 {
                    // Keep edge cache warm while bypassing local RAM on run 1.
                    nocache_req.nocache = false;
                }
                let (_, m) = client.download_bytes(&nocache_req).await.expect("download");
                println!(
                    "run#{run}: {} bytes | {:.1} ms | {:.1} Mbps | segs={} | cache={} | ram_hit={}",
                    m.bytes, m.elapsed_ms, m.mbps, m.parallel_segments, m.cache_status, m.ram_hit
                );
            }
        }
        _ => {
            usage();
            std::process::exit(1);
        }
    }
}
