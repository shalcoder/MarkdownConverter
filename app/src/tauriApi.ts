import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { open, save } from "@tauri-apps/plugin-dialog";
import type {
  BatchSummary,
  ConversionJob,
  ConversionProgressEvent,
  ConversionResult,
  DragDropPayload,
  EngineId,
  EngineInfo,
  EngineProgressEvent,
  ExportReportParams,
  InstallEngineParams,
  ReleaseAssetInfo,
  SetEnginePathParams,
  StartConversionParams,
  StorageInfo,
  UpdateCheckResult,
} from "./types";

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB"];
  let value = bytes;
  let unitIndex = 0;
  while (value >= 1024 && unitIndex < units.length - 1) {
    value /= 1024;
    unitIndex += 1;
  }
  const decimals = unitIndex === 0 ? 0 : value >= 100 ? 0 : 1;
  return `${value.toFixed(decimals)} ${units[unitIndex]}`;
}

export function formatDuration(ms: number): string {
  if (!Number.isFinite(ms) || ms < 0) return "0 ms";
  if (ms < 1000) return `${Math.round(ms)} ms`;
  return `${(ms / 1000).toFixed(2)} s`;
}

export function getBaseName(filePath: string): string {
  if (!filePath) return "";
  const parts = filePath.split(/[\\/]/);
  return parts[parts.length - 1] || filePath;
}

export function extractErrorMessage(err: unknown): string {
  if (err instanceof Error) return err.message;
  if (typeof err === "string") return err;
  try {
    return JSON.stringify(err);
  } catch {
    return String(err);
  }
}

// ---------------------------------------------------------------------------
// Browser preview mock state (only used outside the Tauri desktop shell)
// ---------------------------------------------------------------------------

const PREVIEW_CACHE_DIR = "AppData/Local/MarkdownConverter/engines";

let previewEngines: EngineInfo[] = [
  {
    id: "rust-core",
    name: "Built-in Rust Core (Layout v2)",
    description:
      "Instant pure-Rust spatial layout PDF, DOCX/PPTX/XLSX, and HTML converter. Zero extra download, zero Python.",
    installed: true,
    builtIn: true,
    estimatedSizeMb: 0,
    version: "0.3.1",
    cachePath: null,
    supportedExtensions: [".txt", ".csv", ".json", ".xml", ".html", ".docx", ".xlsx", ".pptx", ".pdf"],
  },
  {
    id: "rapidocr-rs",
    name: "Native Rust OCR (ocrs / rten)",
    description:
      "Zero-Python pure-Rust OCR (ocrs + rten) for scanned PDFs and images. Auto-downloads sidecar + ~12 MB models.",
    installed: false,
    builtIn: false,
    estimatedSizeMb: 15,
    version: null,
    cachePath: null,
    supportedExtensions: [".pdf", ".png", ".jpg", ".jpeg", ".bmp", ".webp"],
  },
  {
    id: "docling-rs",
    name: "Native Docling-ONNX (Rust)",
    description:
      "Optional native Rust layout sidecar with Heron layout detection, TableFormer, and RapidOCR. Zero Python.",
    installed: false,
    builtIn: false,
    estimatedSizeMb: 720,
    version: null,
    cachePath: null,
    supportedExtensions: [".pdf", ".docx", ".pptx", ".xlsx", ".html", ".png", ".jpg"],
  },
  {
    id: "markitdown",
    name: "Microsoft MarkItDown",
    description:
      "Optional legacy Python engine for broad office, PDF, HTML, and structured document conversion.",
    installed: false,
    builtIn: false,
    estimatedSizeMb: 180,
    version: null,
    cachePath: null,
    supportedExtensions: [".docx", ".pptx", ".xlsx", ".pdf", ".html", ".csv", ".json", ".xml", ".epub", ".zip"],
  },
  {
    id: "docling",
    name: "Docling (advanced)",
    description:
      "Optional legacy Python layout-aware engine with deep PDF structure, table, and OCR pipelines.",
    installed: false,
    builtIn: false,
    estimatedSizeMb: 1200,
    version: null,
    cachePath: null,
    supportedExtensions: [".pdf", ".docx", ".pptx", ".xlsx", ".html", ".png", ".jpg"],
  },
];

let previewStorage: StorageInfo = {
  installerTargetMb: "1.5–5 MB",
  engineCacheDir: PREVIEW_CACHE_DIR,
  engineCacheBytes: 0,
  pythonAvailable: true,
  pythonCommand: "python (preview)",
};

type PreviewListener<T> = (payload: T) => void;
const previewEngineProgressListeners = new Set<PreviewListener<EngineProgressEvent>>();
const previewConvProgressListeners = new Set<PreviewListener<ConversionProgressEvent>>();
const previewConvResultListeners = new Set<PreviewListener<ConversionResult>>();
const previewConvFinishedListeners = new Set<PreviewListener<BatchSummary>>();

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

function buildPreviewJobs(inputs: string[]): ConversionJob[] {
  const jobs: ConversionJob[] = [];
  for (const input of inputs) {
    const lower = input.toLowerCase();
    if (lower.endsWith(".md")) continue;
    const isFolder = !/\.[a-z0-9]{1,8}$/i.test(getBaseName(input));
    if (isFolder) {
      jobs.push(
        {
          source: `${input}/Q4_Report.docx`,
          destination: `${input}_Markdown/Q4_Report.md`,
          extension: ".docx",
          sizeBytes: 248_320,
        },
        {
          source: `${input}/Budget_2026.xlsx`,
          destination: `${input}_Markdown/Budget_2026.md`,
          extension: ".xlsx",
          sizeBytes: 112_640,
        },
        {
          source: `${input}/Overview.pdf`,
          destination: `${input}_Markdown/Overview.md`,
          extension: ".pdf",
          sizeBytes: 945_152,
        }
      );
    } else {
      const name = getBaseName(input);
      const dot = name.lastIndexOf(".");
      const stem = dot > 0 ? name.slice(0, dot) : name;
      const ext = dot > 0 ? name.slice(dot).toLowerCase() : "";
      const parent = input.slice(0, Math.max(0, input.length - name.length - 1));
      jobs.push({
        source: input,
        destination: `${parent || "."}/Markdown_Output/${stem}.md`,
        extension: ext,
        sizeBytes: 184_320,
      });
    }
  }
  return jobs;
}

function recalcPreviewCacheBytes(): void {
  const mb = previewEngines
    .filter((e) => !e.builtIn && e.installed && e.cachePath?.startsWith(PREVIEW_CACHE_DIR))
    .reduce((sum, e) => sum + e.estimatedSizeMb, 0);
  previewStorage = {
    ...previewStorage,
    engineCacheBytes: mb * 1024 * 1024,
  };
}

// ---------------------------------------------------------------------------
// IPC Commands
// ---------------------------------------------------------------------------

export async function scanInputs(inputs: string[]): Promise<ConversionJob[]> {
  if (!isTauriRuntime()) {
    return buildPreviewJobs(inputs);
  }
  return invoke<ConversionJob[]>("scan_inputs", { inputs });
}

export async function listEngines(): Promise<EngineInfo[]> {
  if (!isTauriRuntime()) {
    return previewEngines.map((e) => ({ ...e }));
  }
  return invoke<EngineInfo[]>("list_engines");
}

export async function installEngine(params: InstallEngineParams): Promise<EngineInfo> {
  if (!isTauriRuntime()) {
    const target = previewEngines.find((e) => e.id === params.engineId);
    if (!target || target.builtIn) {
      throw new Error(`Engine '${params.engineId}' does not require installation.`);
    }
    const stages = [
      { stage: "preparing", percent: 15, message: `Preparing ${target.name} (preview)...` },
      {
        stage: "downloading",
        percent: 55,
        message: params.downloadUrl
          ? `Fetching archive from ${params.downloadUrl} (simulated)`
          : params.localPath
            ? `Validating local path ${params.localPath} (simulated)`
            : `Downloading ~${target.estimatedSizeMb} MB package (simulated)...`,
      },
      { stage: "verifying", percent: 88, message: "Verifying checksum and manifest..." },
      { stage: "complete", percent: 100, message: `${target.name} ready (preview mode).` },
    ];
    for (const s of stages) {
      const evt: EngineProgressEvent = { engineId: target.id, ...s };
      previewEngineProgressListeners.forEach((cb) => cb(evt));
      await sleep(220);
    }
    const previewVersion =
      target.id === "rapidocr-rs" || target.id === "docling-rs"
        ? "0.3.1-preview"
        : target.id === "markitdown"
          ? "0.1.10-preview"
          : "2.15.0-preview";
    const updated: EngineInfo = {
      ...target,
      installed: true,
      version: previewVersion,
      cachePath: params.localPath || `${PREVIEW_CACHE_DIR}/${target.id}`,
    };
    previewEngines = previewEngines.map((e) => (e.id === updated.id ? updated : e));
    recalcPreviewCacheBytes();
    return { ...updated };
  }

  return invoke<EngineInfo>("install_engine", {
    engineId: params.engineId,
    downloadUrl: params.downloadUrl ?? null,
    localPath: params.localPath ?? null,
  });
}

export async function setEnginePath(params: SetEnginePathParams): Promise<EngineInfo> {
  if (!isTauriRuntime()) {
    const target = previewEngines.find((e) => e.id === params.engineId);
    if (!target || target.builtIn) {
      throw new Error(`Cannot override path for '${params.engineId}'.`);
    }
    const trimmed = params.executablePath.trim();
    if (!trimmed) {
      throw new Error("Please enter a valid script or executable path.");
    }
    const updated: EngineInfo = {
      ...target,
      installed: true,
      version: "local-preview",
      cachePath: trimmed,
    };
    previewEngines = previewEngines.map((e) => (e.id === updated.id ? updated : e));
    recalcPreviewCacheBytes();
    return { ...updated };
  }

  return invoke<EngineInfo>("set_engine_path", {
    engineId: params.engineId,
    executablePath: params.executablePath,
  });
}

export async function removeEngine(engineId: string): Promise<void> {
  if (!isTauriRuntime()) {
    previewEngines = previewEngines.map((e) =>
      e.id === engineId && !e.builtIn
        ? { ...e, installed: false, version: null, cachePath: null }
        : e
    );
    recalcPreviewCacheBytes();
    return;
  }
  return invoke<void>("remove_engine", { engineId });
}

export async function startConversion(params: StartConversionParams): Promise<BatchSummary> {
  if (!isTauriRuntime()) {
    const jobs = buildPreviewJobs(params.inputs);
    const chosen = previewEngines.find((e) => e.id === params.engineId);
    const canUseChosen = Boolean(chosen?.installed);
    const effectiveEngine: EngineId = canUseChosen
      ? (params.engineId as EngineId)
      : params.fallbackToRust
        ? "rust-core"
        : (params.engineId as EngineId);

    if (!canUseChosen && !params.fallbackToRust) {
      const failure: ConversionResult = {
        source: "",
        destination: "",
        status: "Failed",
        engineUsed: params.engineId,
        details: `${chosen?.name ?? params.engineId} is not installed. Enable fallback or install the engine first.`,
        durationMs: 0,
      };
      previewConvResultListeners.forEach((cb) => cb(failure));
      const summary: BatchSummary = {
        total: jobs.length,
        converted: 0,
        skipped: 0,
        failed: Math.max(1, jobs.length),
        engineId: params.engineId,
        cacheDir: previewStorage.engineCacheDir,
      };
      previewConvFinishedListeners.forEach((cb) => cb(summary));
      return summary;
    }

    let converted = 0;
    let skipped = 0;
    let failed = 0;

    for (let i = 0; i < jobs.length; i += 1) {
      const job = jobs[i];
      const progress: ConversionProgressEvent = {
        done: i,
        total: jobs.length,
        currentFile: getBaseName(job.source),
      };
      previewConvProgressListeners.forEach((cb) => cb(progress));
      await sleep(240);

      let result: ConversionResult;
      if (job.extension === ".xlsx") {
        skipped += 1;
        result = {
          source: job.source,
          destination: job.destination,
          status: "Skipped",
          engineUsed: effectiveEngine,
          details: "Markdown file already exists (preview simulation)",
          durationMs: 4,
        };
      } else if (job.extension === ".pdf" && effectiveEngine === "rust-core" && i === jobs.length - 1) {
        converted += 1;
        result = {
          source: job.source,
          destination: job.destination,
          status: "Converted",
          engineUsed: effectiveEngine,
          details: `${job.destination} (preview — no disk write)`,
          durationMs: 142,
        };
      } else {
        converted += 1;
        result = {
          source: job.source,
          destination: job.destination,
          status: "Converted",
          engineUsed: effectiveEngine,
          details: !canUseChosen && params.fallbackToRust
            ? `${job.destination} (fell back to rust-core · preview)`
            : `${job.destination} (preview — no disk write)`,
          durationMs: 28 + i * 19,
        };
      }

      previewConvResultListeners.forEach((cb) => cb(result));
      previewConvProgressListeners.forEach((cb) =>
        cb({ done: i + 1, total: jobs.length, currentFile: getBaseName(job.source) })
      );
    }

    const summary: BatchSummary = {
      total: jobs.length,
      converted,
      skipped,
      failed,
      engineId: effectiveEngine,
      cacheDir: previewStorage.engineCacheDir,
    };
    previewConvFinishedListeners.forEach((cb) => cb(summary));
    return summary;
  }

  return invoke<BatchSummary>("start_conversion", {
    inputs: params.inputs,
    engineId: params.engineId,
    fallbackToRust: params.fallbackToRust,
  });
}

export async function exportReport(params: ExportReportParams): Promise<string> {
  if (!isTauriRuntime()) {
    const content = JSON.stringify(
      {
        exportedAt: new Date().toISOString(),
        mode: "browser-preview",
        total: params.results.length,
        results: params.results,
      },
      null,
      2
    );
    const blob = new Blob([content], { type: "application/json;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const link = document.createElement("a");
    link.href = url;
    link.download = getBaseName(params.outputPath) || "conversion-report.json";
    document.body.appendChild(link);
    link.click();
    document.body.removeChild(link);
    URL.revokeObjectURL(url);
    return link.download;
  }

  return invoke<string>("export_report", {
    results: params.results,
    outputPath: params.outputPath,
  });
}

export async function getStorageInfo(): Promise<StorageInfo> {
  if (!isTauriRuntime()) {
    return { ...previewStorage };
  }
  return invoke<StorageInfo>("get_storage_info");
}

// ---------------------------------------------------------------------------
// Events
// ---------------------------------------------------------------------------

export async function onEngineProgress(
  callback: (event: EngineProgressEvent) => void
): Promise<UnlistenFn> {
  if (!isTauriRuntime()) {
    previewEngineProgressListeners.add(callback);
    return () => {
      previewEngineProgressListeners.delete(callback);
    };
  }
  return listen<EngineProgressEvent>("engine-progress", (e) => callback(e.payload));
}

export async function onConversionProgress(
  callback: (event: ConversionProgressEvent) => void
): Promise<UnlistenFn> {
  if (!isTauriRuntime()) {
    previewConvProgressListeners.add(callback);
    return () => {
      previewConvProgressListeners.delete(callback);
    };
  }
  return listen<ConversionProgressEvent>("conversion-progress", (e) => callback(e.payload));
}

export async function onConversionResult(
  callback: (event: ConversionResult) => void
): Promise<UnlistenFn> {
  if (!isTauriRuntime()) {
    previewConvResultListeners.add(callback);
    return () => {
      previewConvResultListeners.delete(callback);
    };
  }
  return listen<ConversionResult>("conversion-result", (e) => callback(e.payload));
}

export async function onConversionFinished(
  callback: (event: BatchSummary) => void
): Promise<UnlistenFn> {
  if (!isTauriRuntime()) {
    previewConvFinishedListeners.add(callback);
    return () => {
      previewConvFinishedListeners.delete(callback);
    };
  }
  return listen<BatchSummary>("conversion-finished", (e) => callback(e.payload));
}

export async function onDragDrop(
  callback: (payload: DragDropPayload) => void
): Promise<UnlistenFn> {
  if (!isTauriRuntime()) {
    return () => {};
  }

  try {
    const win = getCurrentWebviewWindow();
    return await win.onDragDropEvent((event) => {
      const payload = event.payload;
      if (payload.type === "enter") {
        callback({ type: "enter", paths: payload.paths });
      } else if (payload.type === "over") {
        callback({ type: "over", paths: [] });
      } else if (payload.type === "drop") {
        callback({ type: "drop", paths: payload.paths });
      } else {
        callback({ type: "leave", paths: [] });
      }
    });
  } catch {
    return listen<{ paths?: string[] }>("tauri://drag-drop", (e) => {
      callback({ type: "drop", paths: e.payload?.paths ?? [] });
    });
  }
}

// ---------------------------------------------------------------------------
// Native File Dialogs (with safe browser preview fallbacks)
// ---------------------------------------------------------------------------

export async function pickFiles(): Promise<string[]> {
  if (!isTauriRuntime()) {
    return ["C:/Sample/Project_Brief.docx", "C:/Sample/Architecture_Notes.pdf"];
  }
  const selected = await open({
    multiple: true,
    directory: false,
    title: "Choose documents",
  });
  if (!selected) return [];
  return Array.isArray(selected) ? selected : [selected];
}

export async function pickFolder(): Promise<string | null> {
  if (!isTauriRuntime()) {
    return "C:/Sample/Quarterly_Docs";
  }
  const selected = await open({
    multiple: false,
    directory: true,
    title: "Choose a folder",
  });
  return typeof selected === "string" ? selected : null;
}

export async function pickEnginePath(): Promise<string | null> {
  if (!isTauriRuntime()) {
    return "C:/Tools/markdown-engine/markdownconverter-ml.exe";
  }
  const selected = await open({
    multiple: false,
    directory: false,
    title: "Select markdownconverter-ml.exe, convert_cli.py, or Python interpreter",
    filters: [
      { name: "Engine binary / script / Python", extensions: ["exe", "py", "bat", "cmd", "sh"] },
      { name: "All files", extensions: ["*"] },
    ],
  });
  return typeof selected === "string" ? selected : null;
}

export async function pickReportSavePath(
  defaultName = "conversion-report.json"
): Promise<string | null> {
  if (!isTauriRuntime()) {
    return defaultName;
  }
  const selected = await save({
    title: "Export conversion report",
    defaultPath: defaultName,
    filters: [
      { name: "JSON report", extensions: ["json"] },
      { name: "CSV report", extensions: ["csv"] },
      { name: "Markdown summary", extensions: ["md"] },
    ],
  });
  return selected ?? null;
}

// ---------------------------------------------------------------------------
// Version & Auto-Update Helpers
// ---------------------------------------------------------------------------

const GITHUB_LATEST_RELEASE_URL =
  "https://api.github.com/repos/shalcoder/MarkdownConverter/releases/latest";
const FALLBACK_APP_VERSION = "0.3.1";

function normalizeVersion(version: string): string {
  return version.trim().replace(/^v/i, "");
}

function parseSemverParts(version: string): [number, number, number] {
  const cleaned = normalizeVersion(version).split(/[+-]/)[0] ?? "";
  const raw = cleaned.split(".");
  const major = Number.parseInt(raw[0] ?? "0", 10);
  const minor = Number.parseInt(raw[1] ?? "0", 10);
  const patch = Number.parseInt(raw[2] ?? "0", 10);
  return [
    Number.isFinite(major) ? major : 0,
    Number.isFinite(minor) ? minor : 0,
    Number.isFinite(patch) ? patch : 0,
  ];
}

export function isNewerVersion(latest: string, current: string): boolean {
  const [lMaj, lMin, lPat] = parseSemverParts(latest);
  const [cMaj, cMin, cPat] = parseSemverParts(current);
  if (lMaj !== cMaj) return lMaj > cMaj;
  if (lMin !== cMin) return lMin > cMin;
  return lPat > cPat;
}

export async function getAppVersion(): Promise<string> {
  if (!isTauriRuntime()) {
    return FALLBACK_APP_VERSION;
  }
  return invoke<string>("get_app_version");
}

export async function openExternalUrl(url: string): Promise<void> {
  if (!isTauriRuntime()) {
    window.open(url, "_blank", "noopener,noreferrer");
    return;
  }
  return invoke<void>("open_external_url", { url });
}

export async function downloadAndRunUpdate(
  downloadUrl: string,
  fileName: string
): Promise<string> {
  if (!isTauriRuntime()) {
    window.open(downloadUrl, "_blank", "noopener,noreferrer");
    return fileName;
  }
  return invoke<string>("download_and_run_update", { downloadUrl, fileName });
}

interface GitHubReleaseAsset {
  name?: unknown;
  size?: unknown;
  browser_download_url?: unknown;
}

interface GitHubReleasePayload {
  tag_name?: unknown;
  html_url?: unknown;
  name?: unknown;
  published_at?: unknown;
  body?: unknown;
  assets?: unknown;
}

function selectWindowsInstallerAsset(assets: unknown): ReleaseAssetInfo | null {
  if (!Array.isArray(assets)) return null;
  const parsed: ReleaseAssetInfo[] = [];
  for (const item of assets) {
    if (!item || typeof item !== "object") continue;
    const raw = item as GitHubReleaseAsset;
    if (typeof raw.name !== "string" || typeof raw.browser_download_url !== "string") continue;
    const sizeBytes = typeof raw.size === "number" && Number.isFinite(raw.size) ? raw.size : 0;
    parsed.push({
      name: raw.name,
      sizeBytes,
      downloadUrl: raw.browser_download_url,
    });
  }

  const nsisSetup = parsed.find((a) => /-setup\.exe$/i.test(a.name));
  if (nsisSetup) return nsisSetup;
  const msi = parsed.find((a) => /\.msi$/i.test(a.name));
  if (msi) return msi;
  const exe = parsed.find((a) => /\.exe$/i.test(a.name));
  return exe ?? null;
}

export async function checkForUpdates(currentVersion: string): Promise<UpdateCheckResult> {
  let response: Response;
  try {
    response = await fetch(GITHUB_LATEST_RELEASE_URL, {
      headers: {
        Accept: "application/vnd.github+json",
      },
    });
  } catch (err) {
    throw new Error(`Could not reach GitHub Releases: ${extractErrorMessage(err)}`);
  }

  if (response.status === 404) {
    throw new Error("No published releases found yet.");
  }
  if (response.status === 403 || response.status === 429) {
    throw new Error("GitHub API rate limit reached. Try again later.");
  }
  if (!response.ok) {
    throw new Error(`Update check failed (HTTP ${response.status}).`);
  }

  const data = (await response.json()) as GitHubReleasePayload;
  const rawTag = typeof data.tag_name === "string" ? data.tag_name : "";
  const latestVersion = normalizeVersion(rawTag || currentVersion);
  const releaseUrl =
    typeof data.html_url === "string" && data.html_url.startsWith("https://")
      ? data.html_url
      : "https://github.com/shalcoder/MarkdownConverter/releases/latest";

  return {
    currentVersion: normalizeVersion(currentVersion),
    latestVersion,
    updateAvailable: Boolean(rawTag) && isNewerVersion(latestVersion, currentVersion),
    releaseUrl,
    releaseName: typeof data.name === "string" && data.name.trim() ? data.name : `v${latestVersion}`,
    publishedAt: typeof data.published_at === "string" ? data.published_at : "",
    body: typeof data.body === "string" ? data.body : "",
    installerAsset: selectWindowsInstallerAsset(data.assets),
  };
}
