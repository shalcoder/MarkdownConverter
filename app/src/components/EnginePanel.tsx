import { useEffect, useState } from "react";
import { formatBytes, pickEnginePath } from "../tauriApi";
import type {
  EngineId,
  EngineInfo,
  EngineProgressEvent,
  StorageInfo,
} from "../types";

const NATIVE_ENGINE_IDS = new Set<EngineId>(["rust-core", "rapidocr-rs", "docling-rs"]);

interface EnginePanelProps {
  engines: EngineInfo[];
  selectedEngineId: EngineId;
  onSelectEngine: (id: EngineId) => void;
  fallbackToRust: boolean;
  onToggleFallback: (value: boolean) => void;
  storageInfo: StorageInfo | null;
  engineProgress: EngineProgressEvent | null;
  busy: boolean;
  manageOpen?: boolean;
  onManageOpenChange?: (open: boolean) => void;
  onInstallEngine: (engineId: EngineId, downloadUrl: string | null) => Promise<void>;
  onSetEnginePath: (engineId: EngineId, executablePath: string) => Promise<void>;
  onRemoveEngine: (engineId: EngineId) => Promise<void>;
}

export function EnginePanel({
  engines,
  selectedEngineId,
  onSelectEngine,
  fallbackToRust,
  onToggleFallback,
  storageInfo,
  engineProgress,
  busy,
  manageOpen: controlledManageOpen,
  onManageOpenChange,
  onInstallEngine,
  onSetEnginePath,
  onRemoveEngine,
}: EnginePanelProps) {
  const [internalManageOpen, setInternalManageOpen] = useState(false);
  const [downloadUrl, setDownloadUrl] = useState("");
  const [localPath, setLocalPath] = useState("");

  const manageOpen = controlledManageOpen ?? internalManageOpen;
  const setManageOpen = (next: boolean | ((prev: boolean) => boolean)) => {
    const resolved = typeof next === "function" ? next(manageOpen) : next;
    if (onManageOpenChange) {
      onManageOpenChange(resolved);
    } else {
      setInternalManageOpen(resolved);
    }
  };

  const nativeEngines = engines.filter((e) => NATIVE_ENGINE_IDS.has(e.id));
  const legacyPythonEngines = engines.filter((e) => !NATIVE_ENGINE_IDS.has(e.id));
  const shouldAutoExpandLegacy = legacyPythonEngines.some(
    (e) => e.id === selectedEngineId || e.installed
  );

  const [legacyOpen, setLegacyOpen] = useState(shouldAutoExpandLegacy);

  useEffect(() => {
    if (shouldAutoExpandLegacy) {
      setLegacyOpen(true);
    }
  }, [shouldAutoExpandLegacy]);

  const selectedEngine = engines.find((e) => e.id === selectedEngineId) ?? engines[0];
  const isOptionalSelected = Boolean(selectedEngine && !selectedEngine.builtIn);
  const isNativeSelected = Boolean(selectedEngine && NATIVE_ENGINE_IDS.has(selectedEngine.id));

  useEffect(() => {
    setLocalPath(selectedEngine?.cachePath ?? "");
  }, [selectedEngine?.id, selectedEngine?.cachePath]);

  const activeProgress =
    engineProgress && engineProgress.engineId === selectedEngine?.id
      ? engineProgress
      : null;

  const handleBrowsePath = async () => {
    const picked = await pickEnginePath();
    if (picked) {
      setLocalPath(picked);
    }
  };

  const handleInstall = async () => {
    if (!selectedEngine || selectedEngine.builtIn) return;
    await onInstallEngine(selectedEngine.id, downloadUrl.trim() || null);
  };

  const handleSavePath = async () => {
    if (!selectedEngine || selectedEngine.builtIn || !localPath.trim()) return;
    await onSetEnginePath(selectedEngine.id, localPath.trim());
  };

  const handleRemove = async () => {
    if (!selectedEngine || selectedEngine.builtIn) return;
    await onRemoveEngine(selectedEngine.id);
  };

  const renderEngineCard = (engine: EngineInfo) => {
    const isSelected = engine.id === selectedEngineId;
    const isNative = NATIVE_ENGINE_IDS.has(engine.id);
    const sizeLabel = engine.builtIn ? "0 MB extra" : `~${engine.estimatedSizeMb} MB`;
    return (
      <label
        key={engine.id}
        className={`engine-card ${isSelected ? "is-selected" : ""}`}
      >
        <input
          type="radio"
          name="conversion-engine"
          value={engine.id}
          checked={isSelected}
          disabled={busy}
          onChange={() => onSelectEngine(engine.id)}
          className="sr-only"
        />
        <div className="engine-card-top">
          <span className="radio-dot" aria-hidden="true" />
          <span className="engine-name">{engine.name}</span>
          <span
            className={`badge ${
              engine.builtIn
                ? "badge-builtin"
                : engine.installed
                  ? "badge-installed"
                  : "badge-optional"
            }`}
          >
            {engine.builtIn
              ? "Built-in"
              : engine.installed
                ? "Installed"
                : isNative
                  ? "Rust sidecar"
                  : "Optional"}
          </span>
        </div>
        <p className="engine-desc">{engine.description}</p>
        <div className="engine-meta">
          <span>{sizeLabel}</span>
          {isNative && !engine.builtIn && <span className="zero-python-tag">Zero Python</span>}
          {engine.version && <span>v{engine.version}</span>}
          <span className="engine-exts" title={engine.supportedExtensions.join(", ")}>
            {engine.supportedExtensions.slice(0, 4).join(" ")}
            {engine.supportedExtensions.length > 4
              ? ` +${engine.supportedExtensions.length - 4}`
              : ""}
          </span>
        </div>
      </label>
    );
  };

  return (
    <section className="panel engine-panel" aria-label="Conversion engines">
      <div className="engine-panel-header">
        <div className="engine-heading-group">
          <h2 className="section-title">Conversion engine</h2>
          <span
            className="meta-pill meta-pill-accent"
            title={
              storageInfo
                ? `Core desktop installer target: ${storageInfo.installerTargetMb} (zero Python bundled)`
                : "Core desktop installer target: 1.5–5 MB (zero Python bundled)"
            }
          >
            Core target: 1.5–5 MB · Zero Python
          </span>
          {storageInfo && (
            <span
              className="meta-pill"
              title={`Engine cache directory: ${storageInfo.engineCacheDir}`}
            >
              Cache: {formatBytes(storageInfo.engineCacheBytes)}
            </span>
          )}
        </div>

        <button
          type="button"
          className="btn-link"
          aria-expanded={manageOpen}
          onClick={() => setManageOpen((prev) => !prev)}
        >
          {manageOpen ? "Hide engine setup" : "Manage engines & storage"}
        </button>
      </div>

      <div className="engine-grid" role="radiogroup" aria-label="Choose conversion engine">
        {nativeEngines.map(renderEngineCard)}
      </div>

      {legacyPythonEngines.length > 0 && (
        <details
          className="legacy-engines-details"
          open={legacyOpen}
          onToggle={(e) => setLegacyOpen(e.currentTarget.open)}
        >
          <summary className="legacy-engines-summary">
            <span>Legacy Python engines (optional)</span>
            {storageInfo && (
              <span
                className="muted small-text"
                title={
                  storageInfo.pythonAvailable
                    ? `Detected: ${storageInfo.pythonCommand ?? "python"}`
                    : "No system Python detected; only needed for legacy Python engines."
                }
              >
                Python:{" "}
                <strong className={storageInfo.pythonAvailable ? "text-ok" : "text-muted"}>
                  {storageInfo.pythonAvailable
                    ? storageInfo.pythonCommand ?? "Available"
                    : "Not detected"}
                </strong>
              </span>
            )}
          </summary>
          <div className="engine-grid engine-grid-legacy">
            {legacyPythonEngines.map(renderEngineCard)}
          </div>
        </details>
      )}

      <div className="engine-footer-row">
        <label className="checkbox-row">
          <input
            type="checkbox"
            checked={fallbackToRust}
            disabled={busy}
            onChange={(e) => onToggleFallback(e.target.checked)}
          />
          <span>Fall back to Built-in Rust Core (Layout v2) if engine unavailable</span>
        </label>
      </div>

      {manageOpen && (
        <div className="engine-manage">
          {isOptionalSelected && selectedEngine ? (
            <div className="manage-grid">
              <div className="manage-block">
                <div className="manage-title">
                  Strategy A · On-demand install ({selectedEngine.name})
                </div>
                <p className="muted small-text">
                  {selectedEngine.id === "rapidocr-rs" ? (
                    <>
                      Auto-downloads the native <code>ocrs</code>/<code>rten</code> sidecar and
                      ~12 MB <code>.rten</code> OCR models (~{selectedEngine.estimatedSizeMb} MB
                      total) directly from GitHub Releases. Leave the URL blank for the default
                      release.
                    </>
                  ) : (
                    <>
                      Downloads or prepares the optional engine (~{selectedEngine.estimatedSizeMb}{" "}
                      MB) into the cache directory without enlarging the lean core installer.
                    </>
                  )}
                </p>
                <div className="input-row">
                  <input
                    type="url"
                    className="text-input"
                    placeholder="Leave blank for default GitHub release URL (or paste custom https:// .zip)"
                    value={downloadUrl}
                    disabled={busy}
                    onChange={(e) => setDownloadUrl(e.target.value)}
                  />
                  <button
                    type="button"
                    className="btn"
                    disabled={busy}
                    onClick={handleInstall}
                  >
                    {selectedEngine.installed ? "Reinstall" : "Install / Download"}
                  </button>
                </div>
                {activeProgress && (
                  <div className="engine-progress-wrap" aria-live="polite">
                    <div className="progress-track">
                      <div
                        className="progress-fill"
                        style={{ width: `${Math.min(100, Math.max(0, activeProgress.percent))}%` }}
                      />
                    </div>
                    <div className="muted small-text engine-progress-text">
                      <span className="stage-label">{activeProgress.stage}</span>
                      <span>{activeProgress.message}</span>
                      <span>{Math.round(activeProgress.percent)}%</span>
                    </div>
                  </div>
                )}
              </div>

              <div className="manage-block">
                <div className="manage-title">
                  Strategy B · Local sidecar binary or Python script path
                </div>
                <p className="muted small-text">
                  {isNativeSelected ? (
                    <>
                      Point MarkdownConverter to <code>markdownconverter-ml.exe</code> (native Rust
                      sidecar) installed separately on your machine. No Python needed.
                    </>
                  ) : (
                    <>
                      Point MarkdownConverter to <code>convert_cli.py</code> or a custom Python
                      interpreter (<code>python.exe</code> / <code>python3</code>) for legacy
                      Python engines.
                    </>
                  )}
                </p>
                <div className="input-row">
                  <input
                    type="text"
                    className="text-input"
                    placeholder={
                      isNativeSelected
                        ? "Path to markdownconverter-ml.exe"
                        : "Path to convert_cli.py or Python interpreter"
                    }
                    value={localPath}
                    disabled={busy}
                    onChange={(e) => setLocalPath(e.target.value)}
                  />
                  <button
                    type="button"
                    className="btn"
                    disabled={busy}
                    onClick={handleBrowsePath}
                  >
                    Browse…
                  </button>
                  <button
                    type="button"
                    className="btn"
                    disabled={busy || !localPath.trim()}
                    onClick={handleSavePath}
                  >
                    Save path
                  </button>
                </div>
                <div className="manage-bottom-actions">
                  <span
                    className="muted small-text truncate"
                    title={selectedEngine.cachePath ?? "Not cached locally"}
                  >
                    Location: {selectedEngine.cachePath ?? "Not configured"}
                  </span>
                  <button
                    type="button"
                    className="btn btn-danger-ghost"
                    disabled={busy || !selectedEngine.installed}
                    onClick={handleRemove}
                  >
                    Remove cached engine
                  </button>
                </div>
              </div>
            </div>
          ) : (
            <div className="manage-builtin-note">
              <strong>Built-in Rust Core (Layout v2) is active.</strong> It runs natively inside the
              app with zero extra downloads and zero Python. Select{" "}
              <em>Native Rust OCR (ocrs / rten)</em> (~15 MB) or{" "}
              <em>Native Docling-ONNX (Rust)</em> (~720 MB) above for scanned PDFs and deep ML
              layout pipelines.
            </div>
          )}

          {storageInfo && (
            <div className="storage-summary">
              <div className="storage-path truncate" title={storageInfo.engineCacheDir}>
                <strong>Cache directory:</strong> {storageInfo.engineCacheDir}
              </div>
              <p className="storage-note">
                <strong>Installer size vs. disk usage:</strong> The core app targets{" "}
                <strong>1.5–5 MB</strong> with zero bundled Python or ONNX weights. Optional native
                sidecars (<code>rapidocr-rs</code>, <code>docling-rs</code>) or legacy Python
                engines use separate post-install cache space. <strong>Strategies:</strong>{" "}
                <em>A</em> downloads on demand, <em>B</em> links a separate local install (
                <code>markdownconverter-ml.exe</code> or <code>convert_cli.py</code>), and{" "}
                <em>C</em> bundles everything in a larger offline installer.
              </p>
            </div>
          )}
        </div>
      )}
    </section>
  );
}
