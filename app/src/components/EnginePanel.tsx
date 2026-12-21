import { useEffect, useState } from "react";
import { formatBytes, pickEnginePath } from "../tauriApi";
import type {
  EngineId,
  EngineInfo,
  EngineProgressEvent,
  StorageInfo,
} from "../types";

interface EnginePanelProps {
  engines: EngineInfo[];
  selectedEngineId: EngineId;
  onSelectEngine: (id: EngineId) => void;
  fallbackToRust: boolean;
  onToggleFallback: (value: boolean) => void;
  storageInfo: StorageInfo | null;
  engineProgress: EngineProgressEvent | null;
  busy: boolean;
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
  onInstallEngine,
  onSetEnginePath,
  onRemoveEngine,
}: EnginePanelProps) {
  const [manageOpen, setManageOpen] = useState(false);
  const [downloadUrl, setDownloadUrl] = useState("");
  const [localPath, setLocalPath] = useState("");

  const selectedEngine = engines.find((e) => e.id === selectedEngineId) ?? engines[0];
  const isOptionalSelected = Boolean(selectedEngine && !selectedEngine.builtIn);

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

  return (
    <section className="panel engine-panel" aria-label="Conversion engines">
      <div className="engine-panel-header">
        <div className="engine-heading-group">
          <h2 className="section-title">Conversion engine</h2>
          {storageInfo && (
            <span className="meta-pill" title="Target size for the desktop installer itself">
              Installer target: {storageInfo.installerTargetMb}
            </span>
          )}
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
        {engines.map((engine) => {
          const isSelected = engine.id === selectedEngineId;
          const sizeLabel = engine.builtIn
            ? "0 MB extra"
            : `~${engine.estimatedSizeMb} MB`;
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
                      : "Optional"}
                </span>
              </div>
              <p className="engine-desc">{engine.description}</p>
              <div className="engine-meta">
                <span>{sizeLabel}</span>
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
        })}
      </div>

      <div className="engine-footer-row">
        <label className="checkbox-row">
          <input
            type="checkbox"
            checked={fallbackToRust}
            disabled={busy}
            onChange={(e) => onToggleFallback(e.target.checked)}
          />
          <span>Fall back to Built-in Rust core if engine unavailable</span>
        </label>

        {storageInfo && (
          <span
            className="muted small-text"
            title={
              storageInfo.pythonAvailable
                ? `Detected: ${storageInfo.pythonCommand ?? "python"}`
                : "No system Python detected; optional Python engines require Python or a standalone bundle."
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
                  Downloads or prepares the optional engine (~{selectedEngine.estimatedSizeMb}{" "}
                  MB) into the cache directory without enlarging the desktop installer.
                </p>
                <div className="input-row">
                  <input
                    type="url"
                    className="text-input"
                    placeholder="Optional archive URL (leave blank for default/manifest)"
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
                  Strategy B · Local Python or script path
                </div>
                <p className="muted small-text">
                  Point MarkdownConverter to a custom Python interpreter (<code>python.exe</code> /{" "}
                  <code>python3</code>) or a local <code>convert_cli.py</code> script path installed
                  separately on your machine.
                </p>
                <div className="input-row">
                  <input
                    type="text"
                    className="text-input"
                    placeholder="Path to convert_cli.py or Python interpreter"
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
              <strong>Built-in Rust core is active.</strong> It runs natively inside the app with
              zero extra downloads. Select <em>Microsoft MarkItDown</em> or{" "}
              <em>Docling (advanced)</em> above to install, configure a local path, or remove
              optional engine caches.
            </div>
          )}

          {storageInfo && (
            <div className="storage-summary">
              <div className="storage-path truncate" title={storageInfo.engineCacheDir}>
                <strong>Cache directory:</strong> {storageInfo.engineCacheDir}
              </div>
              <p className="storage-note">
                <strong>Installer size vs. disk usage:</strong> The {storageInfo.installerTargetMb}{" "}
                target applies to the core app installer only. Optional engines downloaded or cached
                later use separate post-install disk space.{" "}
                <strong>Strategies:</strong> <em>A</em> downloads engines on demand,{" "}
                <em>B</em> links a separate local install, and <em>C</em> bundles everything in a
                larger offline installer.
              </p>
            </div>
          )}
        </div>
      )}
    </section>
  );
}
