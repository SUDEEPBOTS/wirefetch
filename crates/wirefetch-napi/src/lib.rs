use napi::bindgen_prelude::*;
use napi_derive::napi;
use std::sync::Arc;
use wirefetch_core::{ClientConfig, DownloadMetrics, StreamRequest, WirefetchClient as CoreClient};

#[napi(object)]
pub struct JsClientOptions {
    pub base_url: Option<String>,
    pub api_key: Option<String>,
    pub concurrency: Option<u32>,
    pub parallel_threshold_bytes: Option<u32>,
    pub cache_max_mb: Option<u32>,
    pub dns_ttl_secs: Option<u32>,
    pub timeout_secs: Option<u32>,
    pub user_agent: Option<String>,
}

#[napi(object)]
pub struct JsStreamOptions {
    pub media_type: Option<String>,
    pub quality: Option<String>,
    pub nocache: Option<bool>,
    pub chunk_bytes: Option<u32>,
}

#[napi(object)]
pub struct JsDownloadMetrics {
    pub bytes: u32,
    pub elapsed_ms: f64,
    pub mbps: f64,
    pub parallel_segments: u32,
    pub cache_status: String,
    pub content_type: String,
    pub ram_hit: bool,
    pub dns_cached: bool,
}

#[napi(object)]
pub struct JsDownloadResult {
    pub data: Buffer,
    pub metrics: JsDownloadMetrics,
}

#[napi(object)]
pub struct JsClientStats {
    pub total_requests: f64,
    pub ram_hits: f64,
    pub dns_lookups: f64,
    pub dns_cache_hits: f64,
    pub bytes_downloaded: f64,
    pub ram_cached_items: u32,
    pub ram_cached_bytes: u32,
}

fn map_metrics(m: DownloadMetrics) -> JsDownloadMetrics {
    JsDownloadMetrics {
        bytes: m.bytes.min(u32::MAX as usize) as u32,
        elapsed_ms: m.elapsed_ms,
        mbps: m.mbps,
        parallel_segments: m.parallel_segments as u32,
        cache_status: m.cache_status,
        content_type: m.content_type,
        ram_hit: m.ram_hit,
        dns_cached: m.dns_cached,
    }
}

fn build_stream_req(id: String, opts: Option<JsStreamOptions>) -> StreamRequest {
    let o = opts.unwrap_or(JsStreamOptions {
        media_type: None,
        quality: None,
        nocache: None,
        chunk_bytes: None,
    });
    StreamRequest {
        id,
        media_type: o.media_type.unwrap_or_else(|| "audio".to_string()),
        quality: o.quality.unwrap_or_default(),
        nocache: o.nocache.unwrap_or(false),
    }
}

#[napi]
pub struct WirefetchClient {
    inner: Arc<CoreClient>,
}

#[napi]
impl WirefetchClient {
    #[napi(constructor)]
    pub fn new(options: Option<JsClientOptions>) -> Result<Self> {
        let mut cfg = ClientConfig::default();
        if let Some(opts) = options {
            if let Some(v) = opts.base_url {
                cfg.base_url = v;
            }
            if let Some(v) = opts.api_key {
                cfg.api_key = v;
            }
            if let Some(v) = opts.concurrency {
                cfg.concurrency = v as usize;
            }
            if let Some(v) = opts.parallel_threshold_bytes {
                cfg.parallel_threshold_bytes = v as usize;
            }
            if let Some(v) = opts.cache_max_mb {
                cfg.cache_max_bytes = (v as usize) * 1024 * 1024;
            }
            if let Some(v) = opts.dns_ttl_secs {
                cfg.dns_ttl_secs = v as u64;
            }
            if let Some(v) = opts.timeout_secs {
                cfg.timeout_secs = v as u64;
            }
            if let Some(v) = opts.user_agent {
                cfg.user_agent = v;
            }
        }
        let client = CoreClient::new(cfg).map_err(|e| Error::from_reason(e.to_string()))?;
        Ok(Self {
            inner: Arc::new(client),
        })
    }

    /// Pre-resolves DNS and opens HTTP/2 Keep-Alive TLS sockets to the edge PoP.
    #[napi]
    pub async fn warm(&self, connections: Option<u32>) -> Result<f64> {
        self.inner
            .warm(connections.unwrap_or(4) as usize)
            .await
            .map_err(|e| Error::from_reason(e.to_string()))
    }

    /// Fetches the opening slice (`bytes=0..chunkBytes-1`) for instant playback startup.
    #[napi]
    pub async fn first_chunk(
        &self,
        id: String,
        options: Option<JsStreamOptions>,
    ) -> Result<JsDownloadResult> {
        let chunk_bytes = options
            .as_ref()
            .and_then(|o| o.chunk_bytes)
            .unwrap_or(131_072) as usize;
        let req = build_stream_req(id, options);
        let (bytes, metrics) = self
            .inner
            .first_chunk(&req, chunk_bytes)
            .await
            .map_err(|e| Error::from_reason(e.to_string()))?;
        Ok(JsDownloadResult {
            data: Buffer::from(bytes.to_vec()),
            metrics: map_metrics(metrics),
        })
    }

    /// Downloads the complete stream into a Node Buffer using HTTP/2 Keep-Alive + parallel Ranges.
    #[napi]
    pub async fn download_buffer(
        &self,
        id: String,
        options: Option<JsStreamOptions>,
    ) -> Result<JsDownloadResult> {
        let req = build_stream_req(id, options);
        let (bytes, metrics) = self
            .inner
            .download_bytes(&req)
            .await
            .map_err(|e| Error::from_reason(e.to_string()))?;
        Ok(JsDownloadResult {
            data: Buffer::from(bytes.to_vec()),
            metrics: map_metrics(metrics),
        })
    }

    /// Downloads directly to disk on Rust worker threads without crossing V8 heap.
    #[napi]
    pub async fn download_file(
        &self,
        id: String,
        dest_path: String,
        options: Option<JsStreamOptions>,
    ) -> Result<JsDownloadMetrics> {
        let req = build_stream_req(id, options);
        let metrics = self
            .inner
            .download_to_file(&req, dest_path)
            .await
            .map_err(|e| Error::from_reason(e.to_string()))?;
        Ok(map_metrics(metrics))
    }

    #[napi]
    pub async fn fetch_json(&self, path_and_query: String) -> Result<String> {
        let val = self
            .inner
            .fetch_json(&path_and_query)
            .await
            .map_err(|e| Error::from_reason(e.to_string()))?;
        serde_json::to_string(&val).map_err(|e| Error::from_reason(e.to_string()))
    }

    #[napi]
    pub async fn stats(&self) -> Result<JsClientStats> {
        let s = self.inner.stats().await;
        Ok(JsClientStats {
            total_requests: s.total_requests as f64,
            ram_hits: s.ram_hits as f64,
            dns_lookups: s.dns_lookups as f64,
            dns_cache_hits: s.dns_cache_hits as f64,
            bytes_downloaded: s.bytes_downloaded as f64,
            ram_cached_items: s.ram_cached_items as u32,
            ram_cached_bytes: s.ram_cached_bytes as u32,
        })
    }
}
