import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { EnginePanel } from "./components/EnginePanel";
import { ResultsTable } from "./components/ResultsTable";
import {
  checkForUpdates,
  downloadAndRunUpdate,
  exportReport,
  extractErrorMessage,
  formatBytes,
  getAppVersion,
  getBaseName,
  getStorageInfo,
  installEngine,
  isTauriRuntime,
  listEngines,
  onConversionFinished,
  onConversionProgress,
  onConversionResult,
  onDragDrop,
  onEngineProgress,
  openExternalUrl,
  pickFiles,
  pickFolder,
  pickReportSavePath,
  removeEngine,
  scanInputs,
  setEnginePath,
  startConversion,
} from "./tauriApi";
import type {
  BatchSummary,
  ConversionJob,
  ConversionProgressEvent,
  ConversionResult,
  EngineId,
  EngineInfo,
  EngineProgressEvent,
  StorageInfo,
  UpdateCheckResult,
} from "./types";

const FALLBACK_STORAGE_KEY = "markdownconverter.fallbackToRust";
const ENGINE_STORAGE_KEY = "markdownconverter.selectedEngine";
const AUTO_UPDATE_STORAGE_KEY = "markdownconverter.autoCheckUpdates";

const VALID_ENGINE_IDS = new Set<string>([
  "rust-core",
  "rapidocr-rs",
  "docling-rs",
  "markitdown",
  "docling",
]);

function loadInitialEngine(): EngineId {
  try {
    const saved = localStorage.getItem(ENGINE_STORAGE_KEY);
    if (saved && VALID_ENGINE_IDS.has(saved)) {
      return saved as EngineId;
    }
  } catch {
    // Ignore storage access errors.
  }
  return "rust-core";
}

function loadInitialFallback(): boolean {
  try {
    const saved = localStorage.getItem(FALLBACK_STORAGE_KEY);
    if (saved !== null) return saved === "true";
  } catch {
    // Ignore storage access errors.
  }
  return true;
}

function loadInitialAutoUpdate(): boolean {
  try {
    const saved = localStorage.getItem(AUTO_UPDATE_STORAGE_KEY);
    if (saved !== null) return saved === "true";
  } catch {
    // Ignore storage access errors.
  }
  return true;
}

type UpdateState = "idle" | "checking" | "up-to-date" | "available" | "error";

export function App() {
  const isTauri = isTauriRuntime();
  const [inputs, setInputs] = useState<string[]>([]);
  const [jobs, setJobs] = useState<ConversionJob[]>([]);
  const [engines, setEngines] = useState<EngineInfo[]>([]);
  const [selectedEngineId, setSelectedEngineId] = useState<EngineId>(loadInitialEngine);
  const [fallbackToRust, setFallbackToRust] = useState<boolean>(loadInitialFallback);
  const [storageInfo, setStorageInfo] = useState<StorageInfo | null>(null);
  const [engineProgress, setEngineProgress] = useState<EngineProgressEvent | null>(null);

  const [appVersion, setAppVersion] = useState<string>("0.3.0");
  const [manageEnginesOpen, setManageEnginesOpen] = useState<boolean>(false);
  const [autoCheckUpdates, setAutoCheckUpdates] = useState<boolean>(loadInitialAutoUpdate);
  const [updateState, setUpdateState] = useState<UpdateState>("idle");
  const [updateInfo, setUpdateInfo] = useState<UpdateCheckResult | null>(null);
  const [updateBannerDismissed, setUpdateBannerDismissed] = useState(false);
  const [updateError, setUpdateError] = useState<string | null>(null);
  const [downloadingUpdate, setDownloadingUpdate] = useState(false);

  const [results, setResults] = useState<ConversionResult[]>([]);
  const [progress, setProgress] = useState<ConversionProgressEvent>({
    done: 0,
    total: 0,
    currentFile: "",
  });
  const [summary, setSummary] = useState<BatchSummary | null>(null);
  const [statusMessage, setStatusMessage] = useState("Choose files or folders to get started.");
  const [notice, setNotice] = useState<{ kind: "error" | "info"; text: string } | null>(null);
  const [converting, setConverting] = useState(false);
  const [managingEngine, setManagingEngine] = useState(false);
  const [dragActive, setDragActive] = useState(false);
  const [showInputsList, setShowInputsList] = useState(false);

  const inputsRef = useRef<string[]>([]);
  inputsRef.current = inputs;
  const convertingRef = useRef(false);
  convertingRef.current = converting;
  const autoCheckedRef = useRef(false);

  const busy = converting || managingEngine;

  const refreshEngineState = useCallback(async () => {
    const [engineList, storage] = await Promise.all([listEngines(), getStorageInfo()]);
    setEngines(engineList);
    setStorageInfo(storage);
  }, []);

  const addPaths = useCallback(async (newPaths: string[]) => {
    const cleaned = newPaths.map((p) => p.trim()).filter(Boolean);
    if (cleaned.length === 0) return;

    const current = inputsRef.current;
    const known = new Set(current);
    const additions = cleaned.filter((p) => !known.has(p));
    if (additions.length === 0) {
      setStatusMessage("Selected path(s) are already in the queue.");
      return;
    }

    const nextInputs = [...current, ...additions];
    setInputs(nextInputs);
    setSummary(null);
    setNotice(null);

    try {
      const scanned = await scanInputs(nextInputs);
      setJobs(scanned);
      setStatusMessage(
        scanned.length > 0
          ? `Ready to convert ${scanned.length} file(s). Existing Markdown files will be skipped.`
          : "No convertible files found in the selected location(s)."
      );
    } catch (err) {
      setNotice({ kind: "error", text: `Scan failed: ${extractErrorMessage(err)}` });
      setStatusMessage("Ready to convert. Existing Markdown files will be skipped.");
    }
  }, []);

  useEffect(() => {
    refreshEngineState().catch((err) => {
      setNotice({ kind: "error", text: `Could not load engines: ${extractErrorMessage(err)}` });
    });
  }, [refreshEngineState]);

  const runUpdateCheck = useCallback(async (versionToCheck: string, silent: boolean) => {
    setUpdateState("checking");
    setUpdateError(null);
    try {
      const result = await checkForUpdates(versionToCheck);
      setUpdateInfo(result);
      if (result.updateAvailable) {
        setUpdateState("available");
        setUpdateBannerDismissed(false);
      } else {
        setUpdateState("up-to-date");
      }
    } catch (err) {
      const msg = extractErrorMessage(err);
      setUpdateError(msg);
      setUpdateState(silent ? "idle" : "error");
    }
  }, []);

  useEffect(() => {
    let active = true;
    const shouldAutoCheck = autoCheckUpdates && !autoCheckedRef.current;
    getAppVersion()
      .then((version) => {
        if (!active) return;
        const normalized = version.trim().replace(/^v/i, "") || "0.3.0";
        setAppVersion(normalized);
        document.title = `MarkdownConverter v${normalized}`;
        if (shouldAutoCheck) {
          autoCheckedRef.current = true;
          void runUpdateCheck(normalized, true);
        }
      })
      .catch(() => {
        if (!active) return;
        document.title = "MarkdownConverter v0.3.0";
      });
    return () => {
      active = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [runUpdateCheck]);

  useEffect(() => {
    let active = true;
    const unlisteners: Array<() => void> = [];

    const register = async () => {
      const subs = await Promise.all([
        onEngineProgress((evt) => {
          if (active) setEngineProgress(evt);
        }),
        onConversionProgress((evt) => {
          if (!active) return;
          setProgress(evt);
          if (evt.total > 0) {
            const step = Math.min(evt.done + 1, evt.total);
            setStatusMessage(`Converting ${step} of ${evt.total}: ${evt.currentFile}`);
          }
        }),
        onConversionResult((res) => {
          if (active) {
            setResults((prev) => [...prev, res]);
          }
        }),
        onConversionFinished((sum) => {
          if (!active) return;
          setSummary(sum);
          setConverting(false);
          setProgress((prev) => ({ ...prev, done: sum.total, total: Math.max(1, sum.total) }));
          setStatusMessage(
            `Finished · ${sum.converted} converted · ${sum.skipped} skipped · ${sum.failed} failed`
          );
        }),
        onDragDrop((payload) => {
          if (!active) return;
          if (payload.type === "enter" || payload.type === "over") {
            setDragActive(true);
          } else if (payload.type === "leave") {
            setDragActive(false);
          } else if (payload.type === "drop") {
            setDragActive(false);
            if (!convertingRef.current && payload.paths.length > 0) {
              void addPaths(payload.paths);
            }
          }
        }),
      ]);

      if (!active) {
        subs.forEach((fn) => fn());
      } else {
        unlisteners.push(...subs);
      }
    };

    void register();

    return () => {
      active = false;
      unlisteners.forEach((fn) => fn());
    };
  }, [addPaths]);

  const handleSelectEngine = (id: EngineId) => {
    setSelectedEngineId(id);
    try {
      localStorage.setItem(ENGINE_STORAGE_KEY, id);
    } catch {
      // Ignore storage errors.
    }
  };

  const handleToggleFallback = (value: boolean) => {
    setFallbackToRust(value);
    try {
      localStorage.setItem(FALLBACK_STORAGE_KEY, String(value));
    } catch {
      // Ignore storage errors.
    }
  };

  const handleToggleAutoUpdate = (value: boolean) => {
    setAutoCheckUpdates(value);
    try {
      localStorage.setItem(AUTO_UPDATE_STORAGE_KEY, String(value));
    } catch {
      // Ignore storage errors.
    }
  };

  const handleCheckForUpdates = async () => {
    await runUpdateCheck(appVersion, false);
  };

  const handleDownloadAndInstallUpdate = async () => {
    if (!updateInfo) return;
    if (!isTauri || !updateInfo.installerAsset) {
      try {
        await openExternalUrl(updateInfo.releaseUrl);
      } catch (err) {
        setNotice({ kind: "error", text: `Could not open release page: ${extractErrorMessage(err)}` });
      }
      return;
    }

    setDownloadingUpdate(true);
    setNotice(null);
    try {
      const savedPath = await downloadAndRunUpdate(
        updateInfo.installerAsset.downloadUrl,
        updateInfo.installerAsset.name
      );
      setNotice({
        kind: "info",
        text: `Downloaded update to ${savedPath} and launched installer.`,
      });
    } catch (err) {
      setNotice({
        kind: "error",
        text: `Update download failed: ${extractErrorMessage(err)}`,
      });
    } finally {
      setDownloadingUpdate(false);
    }
  };

  const handleOpenReleaseNotes = async () => {
    if (!updateInfo) return;
    try {
      await openExternalUrl(updateInfo.releaseUrl);
    } catch (err) {
      setNotice({ kind: "error", text: `Could not open release notes: ${extractErrorMessage(err)}` });
    }
  };

  const handleAddFiles = async () => {
    try {
      const picked = await pickFiles();
      if (picked.length > 0) await addPaths(picked);
    } catch (err) {
      setNotice({ kind: "error", text: `File dialog error: ${extractErrorMessage(err)}` });
    }
  };

  const handleAddFolder = async () => {
    try {
      const picked = await pickFolder();
      if (picked) await addPaths([picked]);
    } catch (err) {
      setNotice({ kind: "error", text: `Folder dialog error: ${extractErrorMessage(err)}` });
    }
  };

  const handleRemoveInput = async (pathToRemove: string) => {
    const nextInputs = inputs.filter((p) => p !== pathToRemove);
    setInputs(nextInputs);
    if (nextInputs.length === 0) {
      setJobs([]);
      setStatusMessage("Choose files or folders to get started.");
      return;
    }
    try {
      const scanned = await scanInputs(nextInputs);
      setJobs(scanned);
      setStatusMessage(
        scanned.length > 0
          ? `Ready to convert ${scanned.length} file(s). Existing Markdown files will be skipped.`
          : "No convertible files found in the selected location(s)."
      );
    } catch (err) {
      setNotice({ kind: "error", text: `Scan failed: ${extractErrorMessage(err)}` });
    }
  };

  const handleClear = () => {
    setInputs([]);
    setJobs([]);
    setResults([]);
    setSummary(null);
    setNotice(null);
    setShowInputsList(false);
    setProgress({ done: 0, total: 0, currentFile: "" });
    setStatusMessage("Choose files or folders to get started.");
  };

  const handleConvert = async () => {
    if (inputs.length === 0) {
      setNotice({
        kind: "info",
        text: "Choose a folder containing files or select one or more files first.",
      });
      return;
    }

    setResults([]);
    setSummary(null);
    setNotice(null);
    setConverting(true);
    setProgress({ done: 0, total: Math.max(1, jobs.length), currentFile: "" });
    setStatusMessage(`Preparing ${jobs.length || inputs.length} input(s)…`);

    try {
      const finished = await startConversion({
        inputs,
        engineId: selectedEngineId,
        fallbackToRust,
      });
      setSummary(finished);
      setProgress({
        done: finished.total,
        total: Math.max(1, finished.total),
        currentFile: "",
      });
      setStatusMessage(
        `Finished · ${finished.converted} converted · ${finished.skipped} skipped · ${finished.failed} failed`
      );
    } catch (err) {
      const message = extractErrorMessage(err);
      setNotice({ kind: "error", text: `Conversion failed: ${message}` });
      setStatusMessage("Conversion stopped with an error.");
    } finally {
      setConverting(false);
    }
  };

  const handleInstallEngine = async (engineId: EngineId, downloadUrl: string | null) => {
    setManagingEngine(true);
    setNotice(null);
    setEngineProgress({ engineId, stage: "starting", percent: 5, message: "Starting engine setup…" });
    try {
      const updated = await installEngine({ engineId, downloadUrl, localPath: null });
      await refreshEngineState();
      setNotice({
        kind: "info",
        text: `${updated.name} is ready${updated.version ? ` (v${updated.version})` : ""}.`,
      });
    } catch (err) {
      setNotice({ kind: "error", text: `Engine install failed: ${extractErrorMessage(err)}` });
    } finally {
      setManagingEngine(false);
    }
  };

  const handleSetEnginePath = async (engineId: EngineId, executablePath: string) => {
    setManagingEngine(true);
    setNotice(null);
    try {
      const updated = await setEnginePath({ engineId, executablePath });
      await refreshEngineState();
      setNotice({
        kind: "info",
        text: `Configured ${updated.name} path successfully.`,
      });
    } catch (err) {
      setNotice({ kind: "error", text: `Could not set engine path: ${extractErrorMessage(err)}` });
    } finally {
      setManagingEngine(false);
    }
  };

  const handleRemoveEngine = async (engineId: EngineId) => {
    setManagingEngine(true);
    setNotice(null);
    try {
      await removeEngine(engineId);
      setEngineProgress(null);
      await refreshEngineState();
      setNotice({ kind: "info", text: `Removed cached engine files for ${engineId}.` });
    } catch (err) {
      setNotice({ kind: "error", text: `Could not remove engine: ${extractErrorMessage(err)}` });
    } finally {
      setManagingEngine(false);
    }
  };

  const handleExportReport = async () => {
    if (results.length === 0) return;
    try {
      const outputPath = await pickReportSavePath("conversion-report.json");
      if (!outputPath) return;
      const savedTo = await exportReport({ results, outputPath });
      setNotice({ kind: "info", text: `Report exported to ${savedTo}.` });
    } catch (err) {
      setNotice({ kind: "error", text: `Export failed: ${extractErrorMessage(err)}` });
    }
  };

  const totalJobBytes = useMemo(
    () => jobs.reduce((sum, job) => sum + (job.sizeBytes || 0), 0),
    [jobs]
  );

  const progressPercent =
    progress.total > 0 ? Math.min(100, Math.round((progress.done / progress.total) * 100)) : 0;

  const activeEngine = engines.find((e) => e.id === selectedEngineId);

  return (
    <div
      className={`app-shell ${dragActive ? "is-drag-active" : ""}`}
      onDragOver={(e) => {
        if (!isTauri) {
          e.preventDefault();
          setDragActive(true);
        }
      }}
      onDragLeave={(e) => {
        if (!isTauri && e.currentTarget === e.target) {
          setDragActive(false);
        }
      }}
      onDrop={(e) => {
        if (!isTauri) {
          e.preventDefault();
          setDragActive(false);
          const dropped = Array.from(e.dataTransfer.files).map((f) => f.name);
          if (dropped.length > 0) void addPaths(dropped);
        }
      }}
    >
      <header className="app-header">
        <div className="brand">
          <div className="brand-icon" aria-hidden="true">
            <svg viewBox="0 0 256 256" width="38" height="38">
              <rect x="12" y="12" width="232" height="232" rx="48" fill="#176b4a" />
              <path d="M72 43h77l42 42v128H72z" fill="#fffdf7" />
              <path d="M149 43v43h42" fill="#e5eee7" />
              <path
                d="M149 43v43h42"
                fill="none"
                stroke="#176b4a"
                strokeWidth="5"
                strokeLinejoin="round"
              />
              <path
                d="M91 116h76M91 134h49"
                fill="none"
                stroke="#c5d3c8"
                strokeWidth="8"
                strokeLinecap="round"
              />
              <path
                d="M91 172l17-24 17 24 17-24 17 24"
                fill="none"
                stroke="#e18747"
                strokeWidth="10"
                strokeLinecap="round"
                strokeLinejoin="round"
              />
            </svg>
          </div>
          <div>
            <div className="title-row">
              <h1 className="app-title">MarkdownConverter</h1>
              <span className="version-badge" title={`MarkdownConverter version ${appVersion}`}>
                v{appVersion}
              </span>
            </div>
            <p className="app-subtitle">Turn documents into Markdown, in batches.</p>
          </div>
        </div>

        <div className="header-controls">
          <div className="header-badges">
            {!isTauri && (
              <span
                className="preview-badge"
                title="Running outside the Tauri desktop shell with simulated data"
              >
                Browser preview
              </span>
            )}
            {activeEngine && (
              <span className="meta-pill">
                Engine: {activeEngine.name}
              </span>
            )}
          </div>

          <div className="update-controls">
            <label className="checkbox-row update-toggle">
              <input
                type="checkbox"
                checked={autoCheckUpdates}
                onChange={(e) => handleToggleAutoUpdate(e.target.checked)}
              />
              <span>Auto-update check</span>
            </label>
            <button
              type="button"
              className="btn btn-compact"
              disabled={updateState === "checking"}
              title={updateError ?? undefined}
              onClick={() => void handleCheckForUpdates()}
            >
              {updateState === "checking"
                ? "Checking…"
                : updateState === "up-to-date"
                  ? "Up to date"
                  : updateState === "available"
                    ? "Update available"
                    : updateState === "error"
                      ? "Check failed"
                      : "Check for updates"}
            </button>
          </div>
        </div>
      </header>

      {updateInfo && updateInfo.updateAvailable && !updateBannerDismissed && (
        <div className="update-banner" role="status">
          <div className="update-banner-text">
            <strong>Update available:</strong> v{updateInfo.currentVersion} → v
            {updateInfo.latestVersion}
            {updateInfo.installerAsset && updateInfo.installerAsset.sizeBytes > 0 && (
              <span className="muted">
                {" "}
                ({formatBytes(updateInfo.installerAsset.sizeBytes)})
              </span>
            )}
          </div>
          <div className="update-banner-actions">
            <button
              type="button"
              className="btn btn-primary btn-compact"
              disabled={downloadingUpdate}
              onClick={() => void handleDownloadAndInstallUpdate()}
            >
              {downloadingUpdate
                ? "Downloading…"
                : isTauri && updateInfo.installerAsset
                  ? "Download & install"
                  : "Open release"}
            </button>
            <button
              type="button"
              className="btn-link"
              onClick={() => void handleOpenReleaseNotes()}
            >
              Release notes
            </button>
            <button
              type="button"
              className="notice-close"
              aria-label="Dismiss update banner"
              onClick={() => setUpdateBannerDismissed(true)}
            >
              ×
            </button>
          </div>
        </div>
      )}

      {notice && (
        <div
          className={`notice notice-${notice.kind}`}
          role={notice.kind === "error" ? "alert" : "status"}
        >
          <span>{notice.text}</span>
          <button
            type="button"
            className="notice-close"
            aria-label="Dismiss message"
            onClick={() => setNotice(null)}
          >
            ×
          </button>
        </div>
      )}

      <section
        className={`panel action-panel ${dragActive ? "is-drop-target" : ""}`}
        aria-label="Batch input and conversion controls"
      >
        <div className="action-row">
          <div className="action-left">
            <button type="button" className="btn" disabled={busy} onClick={handleAddFiles}>
              Add files
            </button>
            <button type="button" className="btn" disabled={busy} onClick={handleAddFolder}>
              Add folder
            </button>
            <button type="button" className="btn" disabled={busy} onClick={handleClear}>
              Clear
            </button>
          </div>

          <button
            type="button"
            className="btn btn-primary"
            disabled={busy || inputs.length === 0}
            onClick={handleConvert}
          >
            {converting ? "Converting…" : "Convert"}
          </button>
        </div>

        <div className="input-summary-row">
          <span className="muted">
            {inputs.length === 0
              ? "No files or folders selected — drop files here or use the buttons above."
              : `${inputs.length} input location(s) selected${
                  jobs.length > 0
                    ? ` · ${jobs.length} convertible file(s) (${formatBytes(totalJobBytes)})`
                    : ""
                }`}
          </span>
          {inputs.length > 0 && (
            <button
              type="button"
              className="btn-link"
              onClick={() => setShowInputsList((prev) => !prev)}
            >
              {showInputsList ? "Hide paths" : "Show paths"}
            </button>
          )}
        </div>

        {showInputsList && inputs.length > 0 && (
          <ul className="inputs-list">
            {inputs.map((item) => (
              <li key={item} className="input-chip">
                <span className="truncate" title={item}>
                  {getBaseName(item)} <span className="muted">({item})</span>
                </span>
                <button
                  type="button"
                  className="chip-remove"
                  disabled={busy}
                  aria-label={`Remove ${item}`}
                  onClick={() => void handleRemoveInput(item)}
                >
                  ×
                </button>
              </li>
            ))}
          </ul>
        )}

        <div
          className="progress-track"
          role="progressbar"
          aria-valuenow={progressPercent}
          aria-valuemin={0}
          aria-valuemax={100}
          aria-label="Conversion progress"
        >
          <div className="progress-fill" style={{ width: `${progressPercent}%` }} />
        </div>

        <div className="status-row">
          <span
            className={`status-text ${summary && summary.failed > 0 ? "has-errors" : ""}`}
            title={
              summary && summary.failed > 0
                ? "Filter the results table by Failed to inspect conversion errors."
                : undefined
            }
          >
            {statusMessage}
          </span>
          {progress.total > 0 && (
            <span className="muted small-text tabular">{progressPercent}%</span>
          )}
        </div>
      </section>

      <EnginePanel
        engines={engines}
        selectedEngineId={selectedEngineId}
        onSelectEngine={handleSelectEngine}
        fallbackToRust={fallbackToRust}
        onToggleFallback={handleToggleFallback}
        storageInfo={storageInfo}
        engineProgress={engineProgress}
        busy={busy}
        manageOpen={manageEnginesOpen}
        onManageOpenChange={setManageEnginesOpen}
        onInstallEngine={handleInstallEngine}
        onSetEnginePath={handleSetEnginePath}
        onRemoveEngine={handleRemoveEngine}
      />

      <ResultsTable
        results={results}
        busy={busy}
        onExportReport={handleExportReport}
        onManageEngines={() => {
          handleSelectEngine("rapidocr-rs");
          setManageEnginesOpen(true);
        }}
      />

      <footer className="app-footer">
        MarkdownConverter v{appVersion} · Modular conversion shell · folder inputs create{" "}
        <code>*_Markdown</code>; loose files go to <code>Markdown_Output</code>. Existing{" "}
        <code>.md</code> files are never overwritten.
      </footer>

      {dragActive && (
        <div className="drag-overlay" aria-hidden="true">
          <div className="drag-overlay-card">Drop files or folders to add them to the queue</div>
        </div>
      )}
    </div>
  );
}
export default App;
