//! Pure Rust high-throughput client core for media & API edge delivery.
//!
//! Built for VPS and Heroku runtimes to eliminate repeated DNS lookups, cold TLS handshakes,
//! and single-stream TCP throttling using:
//! - In-memory TTL DNS pre-resolution
//! - Pre-warmed `rustls` HTTP/2 Keep-Alive connection pool (`TCP_NODELAY`)
//! - Adaptive parallel `206 Partial Content` range chunking
//! - Strict binary media magic validation + optional in-memory hot LRU cache

use bytes::Bytes;
use futures_util::future::try_join_all;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::header::{HeaderMap, HeaderValue, ACCEPT_RANGES, CONTENT_RANGE, CONTENT_TYPE, RANGE};
use reqwest::{Client, StatusCode};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use thiserror::Error;
use tokio::io::AsyncWriteExt;
use tokio::sync::RwLock;

const DEFAULT_BASE_URL: &str = "https://apiwirefetch.com";
const DEFAULT_USER_AGENT: &str = "wirefetch-rust/0.1";
const MIN_MEDIA_BYTES: usize = 32 * 1024;
const INITIAL_PROBE_CHUNK_BYTES: usize = 512 * 1024;

#[derive(Debug, Error)]
pub enum WirefetchError {
    #[error("invalid configuration: {0}")]
    Config(String),
    #[error("invalid media id: {0}")]
    InvalidMediaId(String),
    #[error("network error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("upstream returned HTTP {status}: {detail}")]
    UpstreamStatus { status: u16, detail: String },
    #[error("invalid media payload: {0}")]
    InvalidPayload(String),
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClientConfig {
    pub base_url: String,
    pub api_key: String,
    /// Number of parallel Range requests for files larger than `parallel_threshold_bytes`.
    pub concurrency: usize,
    /// Minimum size (bytes) before activating multi-stream Range fetching.
    pub parallel_threshold_bytes: usize,
    /// In-memory hot LRU cache capacity (0 disables RAM caching).
    pub cache_max_bytes: usize,
    /// DNS cache TTL in seconds.
    pub dns_ttl_secs: u64,
    /// Per-request timeout in seconds.
    pub timeout_secs: u64,
    /// Optional custom User-Agent string.
    pub user_agent: String,
}

impl Default for ClientConfig {
    fn default() -> Self {
        Self {
            base_url: DEFAULT_BASE_URL.to_string(),
            api_key: String::new(),
            concurrency: 4,
            parallel_threshold_bytes: 1_536 * 1024, // 1.5 MB
            cache_max_bytes: 64 * 1024 * 1024,      // 64 MB
            dns_ttl_secs: 300,
            timeout_secs: 60,
            user_agent: DEFAULT_USER_AGENT.to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StreamRequest {
    pub id: String,
    pub media_type: String,
    pub quality: String,
    pub nocache: bool,
}

impl StreamRequest {
    pub fn audio(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            media_type: "audio".to_string(),
            quality: String::new(),
            nocache: false,
        }
    }

    pub fn video(id: impl Into<String>, quality: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            media_type: "video".to_string(),
            quality: quality.into(),
            nocache: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadMetrics {
    pub bytes: usize,
    pub elapsed_ms: f64,
    pub mbps: f64,
    pub parallel_segments: usize,
    pub cache_status: String,
    pub content_type: String,
    pub ram_hit: bool,
    pub dns_cached: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClientStats {
    pub total_requests: u64,
    pub ram_hits: u64,
    pub dns_lookups: u64,
    pub dns_cache_hits: u64,
    pub bytes_downloaded: u64,
    pub ram_cached_items: usize,
    pub ram_cached_bytes: usize,
}

struct CachedDnsEntry {
    addrs: Vec<SocketAddr>,
    expires_at: Instant,
}

struct CachedDnsResolver {
    ttl: Duration,
    entries: RwLock<HashMap<String, CachedDnsEntry>>,
    lookups: AtomicU64,
    hits: AtomicU64,
}

impl CachedDnsResolver {
    fn new(ttl: Duration) -> Self {
        Self {
            ttl,
            entries: RwLock::new(HashMap::new()),
            lookups: AtomicU64::new(0),
            hits: AtomicU64::new(0),
        }
    }

    async fn resolve_cached(&self, host: &str) -> Result<Vec<SocketAddr>, std::io::Error> {
        let now = Instant::now();
        {
            let guard = self.entries.read().await;
            if let Some(entry) = guard.get(host) {
                if entry.expires_at > now && !entry.addrs.is_empty() {
                    self.hits.fetch_add(1, Ordering::Relaxed);
                    return Ok(entry.addrs.clone());
                }
            }
        }

        self.lookups.fetch_add(1, Ordering::Relaxed);
        let target = format!("{host}:0");
        let resolved: Vec<SocketAddr> = tokio::net::lookup_host(&target).await?.collect();
        if resolved.is_empty() {
            let guard = self.entries.read().await;
            if let Some(stale) = guard.get(host) {
                return Ok(stale.addrs.clone());
            }
            return Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("DNS returned no addresses for {host}"),
            ));
        }

        let mut guard = self.entries.write().await;
        guard.insert(
            host.to_string(),
            CachedDnsEntry {
                addrs: resolved.clone(),
                expires_at: Instant::now() + self.ttl,
            },
        );
        Ok(resolved)
    }
}

impl Resolve for CachedDnsResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_string();
        // SAFETY: reqwest holds Arc<CachedDnsResolver>; self lives for the entire client lifetime.
        let resolver_ptr = self as *const CachedDnsResolver as usize;
        Box::pin(async move {
            let resolver = unsafe { &*(resolver_ptr as *const CachedDnsResolver) };
            let addrs = resolver.resolve_cached(&host).await?;
            let iter: Addrs = Box::new(addrs.into_iter());
            Ok(iter)
        })
    }
}

#[derive(Clone)]
struct CachedMediaEntry {
    bytes: Bytes,
    content_type: String,
    last_access: u64,
}

struct HotLruCache {
    max_bytes: usize,
    total_bytes: usize,
    tick: u64,
    items: HashMap<String, CachedMediaEntry>,
}

impl HotLruCache {
    fn new(max_bytes: usize) -> Self {
        Self {
            max_bytes,
            total_bytes: 0,
            tick: 0,
            items: HashMap::new(),
        }
    }

    fn get(&mut self, key: &str) -> Option<CachedMediaEntry> {
        self.tick = self.tick.wrapping_add(1);
        let t = self.tick;
        if let Some(entry) = self.items.get_mut(key) {
            entry.last_access = t;
            return Some(entry.clone());
        }
        None
    }

    fn put(&mut self, key: String, bytes: Bytes, content_type: String) {
        if self.max_bytes == 0 || bytes.is_empty() || bytes.len() > self.max_bytes / 2 {
            return;
        }
        self.tick = self.tick.wrapping_add(1);
        if let Some(prev) = self.items.remove(&key) {
            self.total_bytes = self.total_bytes.saturating_sub(prev.bytes.len());
        }
        while self.total_bytes + bytes.len() > self.max_bytes && !self.items.is_empty() {
            let oldest_key = self
                .items
                .iter()
                .min_by_key(|(_, v)| v.last_access)
                .map(|(k, _)| k.clone());
            if let Some(ok) = oldest_key {
                if let Some(removed) = self.items.remove(&ok) {
                    self.total_bytes = self.total_bytes.saturating_sub(removed.bytes.len());
                }
            } else {
                break;
            }
        }
        self.total_bytes += bytes.len();
        self.items.insert(
            key,
            CachedMediaEntry {
                bytes,
                content_type,
                last_access: self.tick,
            },
        );
    }
}

pub struct WirefetchClient {
    config: ClientConfig,
    http: Client,
    dns: Arc<CachedDnsResolver>,
    lru: Arc<RwLock<HotLruCache>>,
    base_host: String,
    total_requests: AtomicU64,
    ram_hits: AtomicU64,
    bytes_downloaded: AtomicU64,
}

impl WirefetchClient {
    pub fn new(mut config: ClientConfig) -> Result<Self, WirefetchError> {
        let trimmed = config.base_url.trim().trim_end_matches('/').to_string();
        if trimmed.is_empty() {
            return Err(WirefetchError::Config(
                "base_url must not be empty".to_string(),
            ));
        }
        let parsed = url::Url::parse(&trimmed)
            .map_err(|e| WirefetchError::Config(format!("invalid base_url: {e}")))?;
        let base_host = parsed
            .host_str()
            .ok_or_else(|| WirefetchError::Config("base_url missing host".to_string()))?
            .to_string();
        config.base_url = trimmed;
        config.concurrency = config.concurrency.clamp(1, 8);

        let dns = Arc::new(CachedDnsResolver::new(Duration::from_secs(
            config.dns_ttl_secs.max(30),
        )));

        let mut default_headers = HeaderMap::new();
        if !config.api_key.trim().is_empty() {
            if let Ok(hv) = HeaderValue::from_str(config.api_key.trim()) {
                default_headers.insert("X-API-Key", hv);
            }
        }

        let http = Client::builder()
            .user_agent(&config.user_agent)
            .default_headers(default_headers)
            .dns_resolver(dns.clone())
            .use_rustls_tls()
            .tcp_nodelay(true)
            .tcp_keepalive(Some(Duration::from_secs(30)))
            .pool_idle_timeout(Some(Duration::from_secs(90)))
            .pool_max_idle_per_host(config.concurrency.max(4) * 2)
            .http2_adaptive_window(true)
            .http2_keep_alive_interval(Some(Duration::from_secs(15)))
            .http2_keep_alive_timeout(Duration::from_secs(10))
            .http2_keep_alive_while_idle(true)
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(config.timeout_secs.max(10)))
            .build()?;

        let lru = Arc::new(RwLock::new(HotLruCache::new(config.cache_max_bytes)));
        Ok(Self {
            config,
            http,
            dns,
            lru,
            base_host,
            total_requests: AtomicU64::new(0),
            ram_hits: AtomicU64::new(0),
            bytes_downloaded: AtomicU64::new(0),
        })
    }

    pub fn stream_url(&self, req: &StreamRequest) -> Result<String, WirefetchError> {
        let clean_id = sanitize_media_id(&req.id)
            .ok_or_else(|| WirefetchError::InvalidMediaId(req.id.clone()))?;
        let mut out = format!("{}/stream/{}?", self.config.base_url, clean_id);
        let mut params = Vec::new();
        if !req.media_type.trim().is_empty() {
            params.push(format!(
                "type={}",
                req.media_type.trim().to_ascii_lowercase()
            ));
        }
        if !req.quality.trim().is_empty() {
            params.push(format!("quality={}", req.quality.trim()));
        }
        if req.nocache {
            params.push("nocache=true".to_string());
        }
        if !self.config.api_key.trim().is_empty() {
            params.push(format!("key={}", self.config.api_key.trim()));
        }
        out.push_str(&params.join("&"));
        Ok(out)
    }

    fn cache_key(&self, req: &StreamRequest) -> String {
        let t = if req.media_type.trim().is_empty() {
            "audio"
        } else {
            req.media_type.trim()
        };
        let q = if req.quality.trim().is_empty() {
            "default"
        } else {
            req.quality.trim()
        };
        format!("{}:{}:{}", t, q, req.id.trim())
    }

    /// Pre-resolves DNS and establishes warm TLS + HTTP/2 multiplexed sockets.
    pub async fn warm(&self, connections: usize) -> Result<f64, WirefetchError> {
        let started = Instant::now();
        let _ = self.dns.resolve_cached(&self.base_host).await;
        let health_url = format!("{}/health", self.config.base_url);
        let n = connections.clamp(1, 8);
        let futs = (0..n).map(|_| async {
            let res = self.http.get(&health_url).send().await;
            if let Ok(resp) = res {
                let _ = resp.bytes().await;
            }
            Ok::<(), WirefetchError>(())
        });
        let _ = try_join_all(futs).await;
        Ok(started.elapsed().as_secs_f64() * 1000.0)
    }

    /// Fetches only the opening slice (`bytes=0..chunk_bytes-1`) for ultra-low TTFC playback start.
    pub async fn first_chunk(
        &self,
        req: &StreamRequest,
        chunk_bytes: usize,
    ) -> Result<(Bytes, DownloadMetrics), WirefetchError> {
        let started = Instant::now();
        self.total_requests.fetch_add(1, Ordering::Relaxed);
        let size = chunk_bytes.clamp(16 * 1024, 2 * 1024 * 1024);

        if !req.nocache {
            let ck = self.cache_key(req);
            if let Some(hit) = self.lru.write().await.get(&ck) {
                self.ram_hits.fetch_add(1, Ordering::Relaxed);
                let end = hit.bytes.len().min(size);
                let slice = hit.bytes.slice(0..end);
                let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
                return Ok((
                    slice.clone(),
                    DownloadMetrics {
                        bytes: slice.len(),
                        elapsed_ms,
                        mbps: calc_mbps(slice.len(), elapsed_ms),
                        parallel_segments: 1,
                        cache_status: "LOCAL-RAM-HIT".to_string(),
                        content_type: hit.content_type,
                        ram_hit: true,
                        dns_cached: true,
                    },
                ));
            }
        }

        let dns_before = self.dns.hits.load(Ordering::Relaxed);
        let url = self.stream_url(req)?;
        let mut resp = self
            .http
            .get(&url)
            .header(RANGE, format!("bytes=0-{}", size - 1))
            .send()
            .await?;

        let status = resp.status();
        let ct = header_str(resp.headers(), CONTENT_TYPE);
        let cache_status = extract_cache_header(resp.headers());
        if !status.is_success() {
            let detail = resp.text().await.unwrap_or_default();
            return Err(WirefetchError::UpstreamStatus {
                status: status.as_u16(),
                detail: truncate_detail(&detail),
            });
        }
        let mut collected = Vec::with_capacity(size);
        while collected.len() < size {
            match resp.chunk().await? {
                Some(chunk) => {
                    let take = (size - collected.len()).min(chunk.len());
                    collected.extend_from_slice(&chunk[..take]);
                }
                None => break,
            }
        }
        let slice = Bytes::from(collected);
        if !is_valid_media_magic(&ct, &slice) {
            return Err(WirefetchError::InvalidPayload(format!(
                "rejected non-media response (content-type={ct})"
            )));
        }
        self.bytes_downloaded
            .fetch_add(slice.len() as u64, Ordering::Relaxed);
        let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
        let dns_cached = self.dns.hits.load(Ordering::Relaxed) > dns_before;

        Ok((
            slice.clone(),
            DownloadMetrics {
                bytes: slice.len(),
                elapsed_ms,
                mbps: calc_mbps(slice.len(), elapsed_ms),
                parallel_segments: 1,
                cache_status,
                content_type: ct,
                ram_hit: false,
                dns_cached,
            },
        ))
    }

    /// Downloads the complete track into memory, auto-upgrading large files to parallel HTTP/2 Range streams.
    pub async fn download_bytes(
        &self,
        req: &StreamRequest,
    ) -> Result<(Bytes, DownloadMetrics), WirefetchError> {
        let started = Instant::now();
        self.total_requests.fetch_add(1, Ordering::Relaxed);
        let ck = self.cache_key(req);

        if !req.nocache {
            if let Some(hit) = self.lru.write().await.get(&ck) {
                self.ram_hits.fetch_add(1, Ordering::Relaxed);
                let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
                return Ok((
                    hit.bytes.clone(),
                    DownloadMetrics {
                        bytes: hit.bytes.len(),
                        elapsed_ms,
                        mbps: calc_mbps(hit.bytes.len(), elapsed_ms),
                        parallel_segments: 1,
                        cache_status: "LOCAL-RAM-HIT".to_string(),
                        content_type: hit.content_type,
                        ram_hit: true,
                        dns_cached: true,
                    },
                ));
            }
        }

        let dns_before = self.dns.hits.load(Ordering::Relaxed);
        let url = self.stream_url(req)?;

        // Single-stream path when concurrency == 1
        if self.config.concurrency <= 1 {
            let (bytes, ct, cache_status) = self.fetch_full_single(&url).await?;
            return self
                .finalize_download(
                    ck,
                    bytes,
                    ct,
                    cache_status,
                    1,
                    started,
                    dns_before,
                    req.nocache,
                )
                .await;
        }

        // Probe first 512 KB with Range so small/uncached tracks complete cleanly in 1 request,
        // while large Range-enabled streams immediately fan out across concurrent HTTP/2 workers.
        let first_end = INITIAL_PROBE_CHUNK_BYTES - 1;
        let first_resp = self
            .http
            .get(&url)
            .header(RANGE, format!("bytes=0-{first_end}"))
            .send()
            .await?;

        let status = first_resp.status();
        let ct = header_str(first_resp.headers(), CONTENT_TYPE);
        let cache_status = extract_cache_header(first_resp.headers());
        let accept_ranges = header_str(first_resp.headers(), ACCEPT_RANGES).to_ascii_lowercase();
        let content_range = header_str(first_resp.headers(), CONTENT_RANGE);

        if !status.is_success() {
            let detail = first_resp.text().await.unwrap_or_default();
            return Err(WirefetchError::UpstreamStatus {
                status: status.as_u16(),
                detail: truncate_detail(&detail),
            });
        }

        if status == StatusCode::OK {
            let bytes = first_resp.bytes().await?;
            return self
                .finalize_download(
                    ck,
                    bytes,
                    ct,
                    cache_status,
                    1,
                    started,
                    dns_before,
                    req.nocache,
                )
                .await;
        }

        let total_opt = parse_content_range_total(&content_range);
        let first_bytes = first_resp.bytes().await?;
        let Some(total_len) = total_opt else {
            // Origin returned 206 without parseable total -> fall back to full single stream cleanly.
            let (bytes, ct2, cs2) = self.fetch_full_single(&url).await?;
            return self
                .finalize_download(ck, bytes, ct2, cs2, 1, started, dns_before, req.nocache)
                .await;
        };

        if first_bytes.len() >= total_len {
            return self
                .finalize_download(
                    ck,
                    first_bytes,
                    ct,
                    cache_status,
                    1,
                    started,
                    dns_before,
                    req.nocache,
                )
                .await;
        }

        let remaining_start = first_bytes.len();
        let supports_ranges = accept_ranges.contains("bytes") || !content_range.is_empty();
        let segments = if supports_ranges && total_len >= self.config.parallel_threshold_bytes {
            self.config.concurrency
        } else {
            1
        };

        let ranges = split_byte_ranges(remaining_start, total_len, segments);
        let total_segments = 1 + ranges.len();
        let mut tasks = Vec::with_capacity(ranges.len());
        for (start, end) in ranges {
            let client = self.http.clone();
            let target = url.clone();
            tasks.push(tokio::spawn(async move {
                let resp = client
                    .get(&target)
                    .header(RANGE, format!("bytes={start}-{end}"))
                    .send()
                    .await?;
                if resp.status() != StatusCode::PARTIAL_CONTENT {
                    return Err(WirefetchError::InvalidPayload(format!(
                        "range segment returned HTTP {}",
                        resp.status().as_u16()
                    )));
                }
                let data = resp.bytes().await?;
                let expected = end - start + 1;
                if data.len() != expected {
                    return Err(WirefetchError::InvalidPayload(format!(
                        "range length mismatch at {start}-{end}: got {} expected {expected}",
                        data.len()
                    )));
                }
                Ok::<(usize, Bytes), WirefetchError>((start, data))
            }));
        }

        let mut assembled = vec![0u8; total_len];
        assembled[0..first_bytes.len()].copy_from_slice(&first_bytes);
        let mut range_failed = false;
        for handle in tasks {
            match handle.await {
                Ok(Ok((offset, part))) => {
                    assembled[offset..offset + part.len()].copy_from_slice(&part);
                }
                _ => {
                    range_failed = true;
                    break;
                }
            }
        }
        if range_failed {
            // Edge PoP shard did not serve consistent 206 slices; recover cleanly via single stream.
            let (bytes, ct2, cs2) = self.fetch_full_single(&url).await?;
            return self
                .finalize_download(ck, bytes, ct2, cs2, 1, started, dns_before, req.nocache)
                .await;
        }

        self.finalize_download(
            ck,
            Bytes::from(assembled),
            ct,
            cache_status,
            total_segments,
            started,
            dns_before,
            req.nocache,
        )
        .await
    }

    pub async fn download_to_file(
        &self,
        req: &StreamRequest,
        dest: impl AsRef<Path>,
    ) -> Result<DownloadMetrics, WirefetchError> {
        let (bytes, metrics) = self.download_bytes(req).await?;
        let dest_path = dest.as_ref();
        if let Some(parent) = dest_path.parent() {
            if !parent.as_os_str().is_empty() {
                tokio::fs::create_dir_all(parent).await?;
            }
        }
        let mut f = tokio::fs::File::create(dest_path).await?;
        f.write_all(&bytes).await?;
        f.flush().await?;
        Ok(metrics)
    }

    pub async fn fetch_json(
        &self,
        path_and_query: &str,
    ) -> Result<serde_json::Value, WirefetchError> {
        let sep = if path_and_query.contains('?') {
            '&'
        } else {
            '?'
        };
        let clean_path = if path_and_query.starts_with('/') {
            path_and_query.to_string()
        } else {
            format!("/{path_and_query}")
        };
        let url = if self.config.api_key.trim().is_empty() {
            format!("{}{}", self.config.base_url, clean_path)
        } else {
            format!(
                "{}{}{}key={}",
                self.config.base_url,
                clean_path,
                sep,
                self.config.api_key.trim()
            )
        };
        let resp = self.http.get(&url).send().await?;
        let st = resp.status();
        if !st.is_success() {
            let detail = resp.text().await.unwrap_or_default();
            return Err(WirefetchError::UpstreamStatus {
                status: st.as_u16(),
                detail: truncate_detail(&detail),
            });
        }
        Ok(resp.json().await?)
    }

    pub async fn stats(&self) -> ClientStats {
        let lru = self.lru.read().await;
        ClientStats {
            total_requests: self.total_requests.load(Ordering::Relaxed),
            ram_hits: self.ram_hits.load(Ordering::Relaxed),
            dns_lookups: self.dns.lookups.load(Ordering::Relaxed),
            dns_cache_hits: self.dns.hits.load(Ordering::Relaxed),
            bytes_downloaded: self.bytes_downloaded.load(Ordering::Relaxed),
            ram_cached_items: lru.items.len(),
            ram_cached_bytes: lru.total_bytes,
        }
    }

    async fn fetch_full_single(
        &self,
        url: &str,
    ) -> Result<(Bytes, String, String), WirefetchError> {
        let resp = self.http.get(url).send().await?;
        let st = resp.status();
        let ct = header_str(resp.headers(), CONTENT_TYPE);
        let cache_status = extract_cache_header(resp.headers());
        if !st.is_success() {
            let detail = resp.text().await.unwrap_or_default();
            return Err(WirefetchError::UpstreamStatus {
                status: st.as_u16(),
                detail: truncate_detail(&detail),
            });
        }
        let bytes = resp.bytes().await?;
        Ok((bytes, ct, cache_status))
    }

    #[allow(clippy::too_many_arguments)]
    async fn finalize_download(
        &self,
        cache_key: String,
        bytes: Bytes,
        ct: String,
        cache_status: String,
        parallel_segments: usize,
        started: Instant,
        dns_before: u64,
        nocache: bool,
    ) -> Result<(Bytes, DownloadMetrics), WirefetchError> {
        if bytes.len() < MIN_MEDIA_BYTES {
            return Err(WirefetchError::InvalidPayload(format!(
                "payload too small ({} bytes)",
                bytes.len()
            )));
        }
        if !is_valid_media_magic(&ct, &bytes) {
            return Err(WirefetchError::InvalidPayload(format!(
                "invalid media magic bytes (content-type={ct})"
            )));
        }
        self.bytes_downloaded
            .fetch_add(bytes.len() as u64, Ordering::Relaxed);
        if !nocache {
            self.lru
                .write()
                .await
                .put(cache_key, bytes.clone(), ct.clone());
        }
        let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
        let dns_cached = self.dns.hits.load(Ordering::Relaxed) > dns_before;
        let metrics = DownloadMetrics {
            bytes: bytes.len(),
            elapsed_ms,
            mbps: calc_mbps(bytes.len(), elapsed_ms),
            parallel_segments,
            cache_status,
            content_type: ct,
            ram_hit: false,
            dns_cached,
        };
        Ok((bytes, metrics))
    }
}

pub fn sanitize_media_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return None;
    }
    if trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Some(trimmed.to_string());
    }
    None
}

pub fn parse_content_range_total(header_val: &str) -> Option<usize> {
    let (_, total_str) = header_val.trim().split_once('/')?;
    if total_str == "*" {
        return None;
    }
    total_str.trim().parse::<usize>().ok().filter(|&n| n > 0)
}

pub fn split_byte_ranges(start: usize, total: usize, parts: usize) -> Vec<(usize, usize)> {
    if start >= total {
        return Vec::new();
    }
    let remaining = total - start;
    let count = parts.clamp(1, 8).min(remaining.div_ceil(256 * 1024).max(1));
    let step = remaining.div_ceil(count);
    let mut ranges = Vec::with_capacity(count);
    let mut cur = start;
    while cur < total {
        let end = (cur + step - 1).min(total - 1);
        ranges.push((cur, end));
        cur = end + 1;
    }
    ranges
}

pub fn is_valid_media_magic(content_type: &str, data: &[u8]) -> bool {
    let ct = content_type.to_ascii_lowercase();
    if ct.contains("text/") || ct.contains("html") || ct.contains("json") || ct.contains("xml") {
        return false;
    }
    if data.len() < 12 {
        return false;
    }
    let ascii_head = String::from_utf8_lossy(&data[..data.len().min(32)]).to_ascii_lowercase();
    let trimmed = ascii_head.trim_start();
    if trimmed.starts_with("<!doctype") || trimmed.starts_with("<html") || trimmed.starts_with('{')
    {
        return false;
    }
    let is_mp4 = data.len() >= 8 && &data[4..8] == b"ftyp";
    let is_ebml = data.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]);
    let is_id3 = data.starts_with(b"ID3");
    let is_adts_or_mp3 = data[0] == 0xff && (data[1] & 0xe0) == 0xe0;
    let is_ogg = data.starts_with(b"OggS");
    let is_flac = data.starts_with(b"fLaC");
    is_mp4 || is_ebml || is_id3 || is_adts_or_mp3 || is_ogg || is_flac
}

fn header_str(headers: &HeaderMap, name: reqwest::header::HeaderName) -> String {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string()
}

fn extract_cache_header(headers: &HeaderMap) -> String {
    for h in ["x-yuki-edge-cache", "x-y2jar-cache", "cf-cache-status"] {
        if let Some(val) = headers.get(h).and_then(|v| v.to_str().ok()) {
            if !val.trim().is_empty() {
                return val.trim().to_string();
            }
        }
    }
    "UNKNOWN".to_string()
}

fn calc_mbps(bytes: usize, elapsed_ms: f64) -> f64 {
    if elapsed_ms <= 0.001 {
        return 0.0;
    }
    (bytes as f64 * 8.0) / (elapsed_ms / 1000.0) / 1_000_000.0
}

fn truncate_detail(s: &str) -> String {
    s.chars().take(180).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_remaining_ranges_without_gaps_or_overlaps() {
        let ranges = split_byte_ranges(524_288, 3_000_000, 4);
        assert!(!ranges.is_empty());
        assert_eq!(ranges.first().unwrap().0, 524_288);
        assert_eq!(ranges.last().unwrap().1, 2_999_999);
        for w in ranges.windows(2) {
            assert_eq!(w[0].1 + 1, w[1].0);
        }
    }

    #[test]
    fn parses_content_range_and_validates_media_magic() {
        assert_eq!(
            parse_content_range_total("bytes 0-524287/47308463"),
            Some(47_308_463)
        );
        assert_eq!(parse_content_range_total("bytes 0-10/*"), None);

        let mut mp4 = vec![0u8; 32];
        mp4[4..8].copy_from_slice(b"ftyp");
        assert!(is_valid_media_magic("audio/mp4", &mp4));
        assert!(!is_valid_media_magic("text/html", &mp4));
        assert!(!is_valid_media_magic(
            "audio/mp4",
            b"<html><body>err</body></html>"
        ));
    }

    #[test]
    fn lru_evicts_least_recently_used_items() {
        let mut lru = HotLruCache::new(100);
        lru.put(
            "a".to_string(),
            Bytes::from_static(&[1u8; 40]),
            "audio/mp4".to_string(),
        );
        lru.put(
            "b".to_string(),
            Bytes::from_static(&[2u8; 40]),
            "audio/mp4".to_string(),
        );
        assert!(lru.get("a").is_some()); // touch "a"
        lru.put(
            "c".to_string(),
            Bytes::from_static(&[3u8; 40]),
            "audio/mp4".to_string(),
        );
        assert!(lru.get("a").is_some());
        assert!(lru.get("b").is_none());
        assert!(lru.get("c").is_some());
    }
}
