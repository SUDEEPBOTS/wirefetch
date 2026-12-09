import { ChildProcess } from "child_process";

export interface ClientOptions {
  baseUrl?: string;
  apiKey?: string;
  concurrency?: number;
  parallelThresholdBytes?: number;
  cacheMaxMb?: number;
  dnsTtlSecs?: number;
  timeoutSecs?: number;
  userAgent?: string;
}

export interface StreamOptions {
  mediaType?: "audio" | "video" | string;
  quality?: "360" | "480" | "720" | string;
  nocache?: boolean;
  chunkBytes?: number;
}

export interface DownloadMetrics {
  bytes: number;
  elapsedMs: number;
  mbps: number;
  parallelSegments: number;
  cacheStatus: string;
  contentType: string;
  ramHit: boolean;
  dnsCached: boolean;
}

export interface DownloadResult {
  data: Buffer;
  metrics: DownloadMetrics;
}

export interface ClientStats {
  totalRequests: number;
  ramHits: number;
  dnsLookups: number;
  dnsCacheHits: number;
  bytesDownloaded: number;
  ramCachedItems: number;
  ramCachedBytes: number;
}

export declare class YukiTurboClient {
  constructor(options?: ClientOptions);
  warm(connections?: number): Promise<number>;
  firstChunk(id: string, options?: StreamOptions): Promise<DownloadResult>;
  downloadBuffer(id: string, options?: StreamOptions): Promise<DownloadResult>;
  downloadFile(id: string, destPath: string, options?: StreamOptions): Promise<DownloadMetrics>;
  fetchJson(pathAndQuery: string): Promise<string>;
  info(id: string): Promise<Record<string, unknown>>;
  search(query: string, limit?: number): Promise<Record<string, unknown>>;
  stats(): Promise<ClientStats>;
}

export interface DaemonOptions {
  addr?: string;
  baseUrl?: string;
  apiKey?: string;
  concurrency?: number;
  cacheMaxMb?: number;
  stdio?: "inherit" | "pipe" | "ignore";
}

export declare function spawnDaemon(options?: DaemonOptions): ChildProcess;
export declare function resolveNativeAddonPath(): string;
export declare function resolveCliBinaryPath(): string;
