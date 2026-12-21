export type EngineId =
  | "rust-core"
  | "rapidocr-rs"
  | "docling-rs"
  | "markitdown"
  | "docling";

export type ConversionStatus = "Converted" | "Skipped" | "Failed";

export interface ConversionJob {
  source: string;
  destination: string;
  extension: string;
  sizeBytes: number;
}

export interface EngineInfo {
  id: EngineId;
  name: string;
  description: string;
  installed: boolean;
  builtIn: boolean;
  estimatedSizeMb: number;
  version: string | null;
  cachePath: string | null;
  supportedExtensions: string[];
}

export interface EngineProgressEvent {
  engineId: string;
  stage: string;
  percent: number;
  message: string;
}

export interface ConversionProgressEvent {
  done: number;
  total: number;
  currentFile: string;
}

export interface ConversionResult {
  source: string;
  destination: string;
  status: ConversionStatus;
  engineUsed: string;
  details: string;
  durationMs: number;
}

export interface BatchSummary {
  total: number;
  converted: number;
  skipped: number;
  failed: number;
  engineId: string;
  cacheDir: string;
}

export interface StorageInfo {
  installerTargetMb: string;
  engineCacheDir: string;
  engineCacheBytes: number;
  pythonAvailable: boolean;
  pythonCommand: string | null;
}

export interface InstallEngineParams {
  engineId: string;
  downloadUrl?: string | null;
  localPath?: string | null;
}

export interface SetEnginePathParams {
  engineId: string;
  executablePath: string;
}

export interface StartConversionParams {
  inputs: string[];
  engineId: string;
  fallbackToRust: boolean;
}

export interface ExportReportParams {
  results: ConversionResult[];
  outputPath: string;
}

export interface DragDropPayload {
  type: "enter" | "over" | "drop" | "leave";
  paths: string[];
}

export interface ReleaseAssetInfo {
  name: string;
  sizeBytes: number;
  downloadUrl: string;
}

export interface UpdateCheckResult {
  currentVersion: string;
  latestVersion: string;
  updateAvailable: boolean;
  releaseUrl: string;
  releaseName: string;
  publishedAt: string;
  body: string;
  installerAsset: ReleaseAssetInfo | null;
}
