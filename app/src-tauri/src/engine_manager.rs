use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use tauri::{AppHandle, Emitter, Manager};
use walkdir::WalkDir;
use zip::ZipArchive;

use crate::converters;

pub const ENGINE_RUST_CORE: &str = "rust-core";
pub const ENGINE_RAPIDOCR_RS: &str = "rapidocr-rs";
pub const ENGINE_DOCLING_RS: &str = "docling-rs";
pub const ENGINE_MARKITDOWN: &str = "markitdown";
pub const ENGINE_DOCLING: &str = "docling";

pub const RAPIDOCR_SIDECAR_URL: &str =
    "https://github.com/shalcoder/MarkdownConverter/releases/download/ml-v0.3.1/markdownconverter-ml-x86_64-pc-windows-msvc.zip";

pub const RAPIDOCR_MODELS: &[(&str, &str)] = &[
    (
        "text-detection.rten",
        "https://ocrs-models.s3.amazonaws.com/text-detection.rten",
    ),
    (
        "text-recognition.rten",
        "https://ocrs-models.s3.amazonaws.com/text-recognition.rten",
    ),
];

const INSTALLER_TARGET_MB: &str = "1.5–5 MB";

#[cfg(target_os = "windows")]
const NATIVE_SIDECAR_BIN: &str = "markdownconverter-ml.exe";
#[cfg(not(target_os = "windows"))]
const NATIVE_SIDECAR_BIN: &str = "markdownconverter-ml";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineInfo {
    pub id: String,
    pub name: String,
    pub description: String,
    pub installed: bool,
    pub built_in: bool,
    pub estimated_size_mb: u32,
    pub version: Option<String>,
    pub cache_path: Option<String>,
    pub supported_extensions: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineProgressEvent {
    pub engine_id: String,
    pub stage: String,
    pub percent: u8,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageInfo {
    pub installer_target_mb: String,
    pub engine_cache_dir: String,
    pub engine_cache_bytes: u64,
    pub python_available: bool,
    pub python_command: Option<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct EngineConfig {
    custom_paths: HashMap<String, String>,
}

#[derive(Debug, Deserialize)]
struct CliCheckResponse {
    available: bool,
    version: Option<String>,
    error: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CliConvertResponse {
    status: String,
    details: String,
}

pub struct PythonInvocation {
    pub program: String,
    pub prefix_args: Vec<String>,
    pub display: String,
}

pub struct ExternalConvertOutcome {
    pub status: String, // "Converted" | "Skipped" | "Failed"
    pub details: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EngineRuntimeKind {
    NativeSidecar,
    LegacyPython,
}

struct EngineSpec {
    id: &'static str,
    name: &'static str,
    description: &'static str,
    runtime: EngineRuntimeKind,
    estimated_size_mb: u32,
    supported_extensions: &'static [&'static str],
}

const EXTERNAL_ENGINES: &[EngineSpec] = &[
    EngineSpec {
        id: ENGINE_RAPIDOCR_RS,
        name: "Native Rust OCR (ocrs / rten)",
        description: "Zero-Python pure-Rust OCR (ocrs + rten) for scanned PDFs and images. Auto-downloads sidecar + ~12 MB models.",
        runtime: EngineRuntimeKind::NativeSidecar,
        estimated_size_mb: 15,
        supported_extensions: &[".pdf", ".png", ".jpg", ".jpeg", ".bmp", ".webp"],
    },
    EngineSpec {
        id: ENGINE_DOCLING_RS,
        name: "Native Docling-ONNX (Rust)",
        description: "Optional zero-Python Rust sidecar combining Heron layout analysis, TableFormer tables, and RapidOCR.",
        runtime: EngineRuntimeKind::NativeSidecar,
        estimated_size_mb: 720,
        supported_extensions: &[".pdf", ".png", ".jpg", ".jpeg"],
    },
    EngineSpec {
        id: ENGINE_MARKITDOWN,
        name: "Microsoft MarkItDown (Python)",
        description: "Optional legacy Python engine matching historical output with broad format extras.",
        runtime: EngineRuntimeKind::LegacyPython,
        estimated_size_mb: 180,
        supported_extensions: &[
            ".pdf", ".docx", ".pptx", ".xlsx", ".xls", ".html", ".htm", ".csv", ".json", ".xml",
            ".txt", ".zip", ".epub",
        ],
    },
    EngineSpec {
        id: ENGINE_DOCLING,
        name: "Docling (Python)",
        description: "Optional legacy Python layout & OCR engine for complex PDFs, academic papers, and scanned documents.",
        runtime: EngineRuntimeKind::LegacyPython,
        estimated_size_mb: 1200,
        supported_extensions: &[".pdf", ".docx", ".pptx", ".xlsx", ".html", ".htm", ".png", ".jpg", ".tiff"],
    },
];

fn engine_runtime_kind(engine_id: &str) -> Option<EngineRuntimeKind> {
    EXTERNAL_ENGINES
        .iter()
        .find(|spec| spec.id == engine_id)
        .map(|spec| spec.runtime)
}

pub fn validate_engine_id(engine_id: &str) -> Result<(), String> {
    match engine_id {
        ENGINE_RUST_CORE
        | ENGINE_RAPIDOCR_RS
        | ENGINE_DOCLING_RS
        | ENGINE_MARKITDOWN
        | ENGINE_DOCLING => Ok(()),
        other => Err(format!("Unknown conversion engine: '{other}'")),
    }
}

pub fn engines_cache_root(app: &AppHandle) -> Result<PathBuf, String> {
    let base = app
        .path()
        .app_local_data_dir()
        .map_err(|e| format!("Failed to resolve app local data directory: {e}"))?;
    Ok(base.join("engines"))
}

fn engine_cache_dir(app: &AppHandle, engine_id: &str) -> Result<PathBuf, String> {
    Ok(engines_cache_root(app)?.join(engine_id))
}

fn config_path(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(engines_cache_root(app)?.join("config.json"))
}

fn load_config(app: &AppHandle) -> EngineConfig {
    let Ok(path) = config_path(app) else {
        return EngineConfig::default();
    };
    let Ok(content) = fs::read_to_string(path) else {
        return EngineConfig::default();
    };
    serde_json::from_str(&content).unwrap_or_default()
}

fn save_config(app: &AppHandle, config: &EngineConfig) -> Result<(), String> {
    let path = config_path(app)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create engine config directory: {e}"))?;
    }
    let json = serde_json::to_string_pretty(config)
        .map_err(|e| format!("Failed to serialize engine config: {e}"))?;
    fs::write(&path, json).map_err(|e| format!("Failed to write engine config: {e}"))
}

fn configure_hidden_window(cmd: &mut Command) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = cmd;
    }
}

fn probe_python(program: &str, prefix_args: &[&str]) -> Option<PythonInvocation> {
    let mut cmd = Command::new(program);
    cmd.args(prefix_args).arg("--version");
    configure_hidden_window(&mut cmd);

    let output = cmd.output().ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    // Microsoft Store alias stubs exit non-zero or fail to print "Python ".
    if stdout.trim_start().starts_with("Python ") || stderr.trim_start().starts_with("Python ") {
        let display = if prefix_args.is_empty() {
            program.to_string()
        } else {
            format!("{program} {}", prefix_args.join(" "))
        };
        return Some(PythonInvocation {
            program: program.to_string(),
            prefix_args: prefix_args.iter().map(|s| s.to_string()).collect(),
            display,
        });
    }
    None
}

pub fn detect_python() -> Option<PythonInvocation> {
    if let Some(found) = probe_python("python", &[]) {
        return Some(found);
    }
    #[cfg(target_os = "windows")]
    if let Some(found) = probe_python("py", &["-3"]) {
        return Some(found);
    }
    probe_python("python3", &[])
}

fn venv_python_in(dir: &Path) -> Option<PathBuf> {
    let candidates = [
        dir.join(".venv").join("Scripts").join("python.exe"),
        dir.join("venv").join("Scripts").join("python.exe"),
        dir.join(".venv").join("bin").join("python"),
        dir.join("venv").join("bin").join("python"),
    ];
    candidates.into_iter().find(|p| p.is_file())
}

fn locate_default_cli_script(app: &AppHandle) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();

    if let Ok(res_dir) = app.path().resource_dir() {
        candidates.push(res_dir.join("engine").join("convert_cli.py"));
    }
    if let Ok(exe) = std::env::current_exe() {
        let mut cursor = exe.parent();
        for _ in 0..6 {
            if let Some(dir) = cursor {
                candidates.push(dir.join("engine").join("convert_cli.py"));
                cursor = dir.parent();
            } else {
                break;
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        let mut cursor = Some(cwd.as_path());
        for _ in 0..4 {
            if let Some(dir) = cursor {
                candidates.push(dir.join("engine").join("convert_cli.py"));
                cursor = dir.parent();
            } else {
                break;
            }
        }
    }

    candidates.into_iter().find(|p| p.is_file())
}

/// Resolve the `(PythonInvocation, convert_cli.py)` pair for an external engine.
fn resolve_engine_runtime(
    app: &AppHandle,
    engine_id: &str,
) -> Option<(PythonInvocation, PathBuf, Option<PathBuf>)> {
    let config = load_config(app);
    let cache_dir = engine_cache_dir(app, engine_id).ok();
    let default_script = locate_default_cli_script(app);

    let mut chosen_script: Option<PathBuf> = None;
    let mut chosen_python: Option<PythonInvocation> = None;
    let mut active_cache: Option<PathBuf> = None;

    // 1. User-configured path (Strategy B)
    if let Some(custom) = config.custom_paths.get(engine_id) {
        let path = PathBuf::from(custom);
        if path.is_file() {
            let is_py_script = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("py"))
                .unwrap_or(false);
            if is_py_script {
                chosen_script = Some(path.clone());
                if let Some(parent) = path.parent() {
                    active_cache = Some(parent.to_path_buf());
                    if let Some(repo_root) = parent.parent() {
                        if let Some(vp) = venv_python_in(repo_root) {
                            chosen_python = probe_python(&vp.to_string_lossy(), &[]);
                        }
                    }
                }
            } else {
                // Treat as custom Python interpreter path
                chosen_python = probe_python(&path.to_string_lossy(), &[]);
                active_cache = path.parent().map(|p| p.to_path_buf());
            }
        } else if path.is_dir() {
            active_cache = Some(path.clone());
            let script = path.join("convert_cli.py");
            if script.is_file() {
                chosen_script = Some(script);
            } else if path.join("engine").join("convert_cli.py").is_file() {
                chosen_script = Some(path.join("engine").join("convert_cli.py"));
            }
            if let Some(vp) = venv_python_in(&path) {
                chosen_python = probe_python(&vp.to_string_lossy(), &[]);
            }
        }
    }

    // 2. Cached engine directory (Strategy A)
    if let Some(ref cdir) = cache_dir {
        if cdir.is_dir() {
            if active_cache.is_none() {
                active_cache = Some(cdir.clone());
            }
            if chosen_script.is_none() {
                let cached_script = cdir.join("convert_cli.py");
                if cached_script.is_file() {
                    chosen_script = Some(cached_script);
                } else if cdir.join("engine").join("convert_cli.py").is_file() {
                    chosen_script = Some(cdir.join("engine").join("convert_cli.py"));
                }
            }
            if chosen_python.is_none() {
                if let Some(vp) = venv_python_in(cdir) {
                    chosen_python = probe_python(&vp.to_string_lossy(), &[]);
                }
            }
        }
    }

    // 3. Discovered engine/convert_cli.py (repo root / resource dir / app dir)
    if chosen_script.is_none() {
        chosen_script = default_script;
    }

    let script = chosen_script?;

    // Check for sibling `.venv` next to `engine/` before falling back to system Python.
    if chosen_python.is_none() {
        if let Some(repo_root) = script.parent().and_then(|p| p.parent()) {
            if let Some(vp) = venv_python_in(repo_root) {
                chosen_python = probe_python(&vp.to_string_lossy(), &[]);
            }
        }
    }
    if chosen_python.is_none() {
        chosen_python = detect_python();
    }

    let python = chosen_python?;
    Some((python, script, active_cache))
}

fn resolve_native_sidecar(app: &AppHandle, engine_id: &str) -> Option<(PathBuf, Option<PathBuf>)> {
    let config = load_config(app);
    let cache_dir = engine_cache_dir(app, engine_id).ok();

    // 1. Custom path configured via Strategy B
    if let Some(custom) = config.custom_paths.get(engine_id) {
        let path = PathBuf::from(custom);
        if path.is_file() {
            let parent = path.parent().map(|p| p.to_path_buf());
            return Some((path, parent));
        }
        if path.is_dir() {
            let candidate = path.join(NATIVE_SIDECAR_BIN);
            if candidate.is_file() {
                return Some((candidate, Some(path)));
            }
        }
    }

    // 2. Cached engine dir (Strategy A)
    if let Some(ref cdir) = cache_dir {
        let candidate = cdir.join(NATIVE_SIDECAR_BIN);
        if candidate.is_file() {
            return Some((candidate, Some(cdir.clone())));
        }
    }

    // 3. Resource dir / dev repo ml-engine/target/{release,debug}
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(res_dir) = app.path().resource_dir() {
        candidates.push(res_dir.join("ml-engine").join(NATIVE_SIDECAR_BIN));
        candidates.push(res_dir.join(NATIVE_SIDECAR_BIN));
    }
    if let Ok(exe) = std::env::current_exe() {
        let mut cursor = exe.parent();
        for _ in 0..6 {
            if let Some(dir) = cursor {
                candidates.push(
                    dir.join("ml-engine")
                        .join("target")
                        .join("release")
                        .join(NATIVE_SIDECAR_BIN),
                );
                candidates.push(
                    dir.join("ml-engine")
                        .join("target")
                        .join("debug")
                        .join(NATIVE_SIDECAR_BIN),
                );
                candidates.push(dir.join(NATIVE_SIDECAR_BIN));
                cursor = dir.parent();
            } else {
                break;
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        let mut cursor = Some(cwd.as_path());
        for _ in 0..4 {
            if let Some(dir) = cursor {
                candidates.push(
                    dir.join("ml-engine")
                        .join("target")
                        .join("release")
                        .join(NATIVE_SIDECAR_BIN),
                );
                candidates.push(
                    dir.join("ml-engine")
                        .join("target")
                        .join("debug")
                        .join(NATIVE_SIDECAR_BIN),
                );
                cursor = dir.parent();
            } else {
                break;
            }
        }
    }

    let found = candidates.into_iter().find(|p| p.is_file())?;
    let active_cache = cache_dir.filter(|d| d.is_dir()).or_else(|| found.parent().map(|p| p.to_path_buf()));
    Some((found, active_cache))
}

fn check_external_engine(
    app: &AppHandle,
    engine_id: &str,
) -> (bool, Option<String>, Option<String>, Option<String>) {
    let is_native = engine_runtime_kind(engine_id) == Some(EngineRuntimeKind::NativeSidecar);
    let (mut cmd, cache_path) = if is_native {
        let Some((bin, cache_path)) = resolve_native_sidecar(app, engine_id) else {
            return (
                false,
                None,
                None,
                Some(format!("{NATIVE_SIDECAR_BIN} sidecar not installed.")),
            );
        };
        let mut c = Command::new(&bin);
        c.arg("--check").arg("--engine").arg(engine_id);
        (c, cache_path)
    } else {
        let Some((python, script, cache_path)) = resolve_engine_runtime(app, engine_id) else {
            return (
                false,
                None,
                None,
                Some("Python runtime or engine/convert_cli.py not found.".to_string()),
            );
        };
        let mut c = Command::new(&python.program);
        c.args(&python.prefix_args)
            .arg(&script)
            .arg("--check")
            .arg("--engine")
            .arg(engine_id);
        (c, cache_path)
    };
    configure_hidden_window(&mut cmd);

    let output = match cmd.output() {
        Ok(out) => out,
        Err(e) => {
            return (
                false,
                None,
                cache_path.map(|p| p.to_string_lossy().into_owned()),
                Some(format!("Failed to execute engine check: {e}")),
            );
        }
    };

    let stdout = String::from_utf8_lossy(&output.stdout);
    match serde_json::from_str::<CliCheckResponse>(stdout.trim()) {
        Ok(resp) => (
            resp.available,
            resp.version,
            cache_path.map(|p| p.to_string_lossy().into_owned()),
            resp.error,
        ),
        Err(e) => (
            false,
            None,
            cache_path.map(|p| p.to_string_lossy().into_owned()),
            Some(format!("Invalid JSON from {engine_id} --check: {e}")),
        ),
    }
}

pub fn list_engines(app: &AppHandle) -> Vec<EngineInfo> {
    let mut engines = Vec::with_capacity(1 + EXTERNAL_ENGINES.len());

    engines.push(EngineInfo {
        id: ENGINE_RUST_CORE.to_string(),
        name: "Built-in Rust Core (Layout v2)".to_string(),
        description: "Zero-Python built-in engine with layout-aware PDF (pdf_oxide), enhanced DOCX/PPTX/XLSX, HTML tables, and code/text formats.".to_string(),
        installed: true,
        built_in: true,
        estimated_size_mb: 0,
        version: Some(env!("CARGO_PKG_VERSION").to_string()),
        cache_path: None,
        supported_extensions: converters::supported_extensions(),
    });

    for spec in EXTERNAL_ENGINES {
        let (installed, version, cache_path, _err) = check_external_engine(app, spec.id);
        engines.push(EngineInfo {
            id: spec.id.to_string(),
            name: spec.name.to_string(),
            description: spec.description.to_string(),
            installed,
            built_in: false,
            estimated_size_mb: spec.estimated_size_mb,
            version,
            cache_path,
            supported_extensions: spec
                .supported_extensions
                .iter()
                .map(|s| s.to_string())
                .collect(),
        });
    }

    engines
}

pub fn get_engine_info(app: &AppHandle, engine_id: &str) -> Result<EngineInfo, String> {
    validate_engine_id(engine_id)?;
    list_engines(app)
        .into_iter()
        .find(|e| e.id == engine_id)
        .ok_or_else(|| format!("Engine '{engine_id}' not found"))
}

pub fn run_external_conversion(
    app: &AppHandle,
    engine_id: &str,
    source: &Path,
    destination: &Path,
) -> Result<ExternalConvertOutcome, String> {
    let is_native = engine_runtime_kind(engine_id) == Some(EngineRuntimeKind::NativeSidecar);
    let mut cmd = if is_native {
        let Some((bin, _)) = resolve_native_sidecar(app, engine_id) else {
            return Err(format!(
                "Native sidecar engine '{engine_id}' is not installed ({NATIVE_SIDECAR_BIN} not found)."
            ));
        };
        let mut c = Command::new(&bin);
        c.arg("--engine")
            .arg(engine_id)
            .arg("--input")
            .arg(source)
            .arg("--output")
            .arg(destination);
        c
    } else {
        let Some((python, script, _)) = resolve_engine_runtime(app, engine_id) else {
            return Err(format!(
                "Engine '{engine_id}' is not available (Python runtime or convert_cli.py not found)."
            ));
        };
        let mut c = Command::new(&python.program);
        c.args(&python.prefix_args)
            .arg(&script)
            .arg("--engine")
            .arg(engine_id)
            .arg("--input")
            .arg(source)
            .arg("--output")
            .arg(destination);
        c
    };
    configure_hidden_window(&mut cmd);

    let output = cmd
        .output()
        .map_err(|e| format!("Failed to invoke {engine_id}: {e}"))?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let last_line = stdout.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("");

    if let Ok(resp) = serde_json::from_str::<CliConvertResponse>(last_line) {
        let status = match resp.status.to_ascii_lowercase().as_str() {
            "converted" => "Converted".to_string(),
            "skipped" => "Skipped".to_string(),
            _ => "Failed".to_string(),
        };
        if output.status.code() == Some(2) && status == "Failed" {
            return Err(resp.details);
        }
        return Ok(ExternalConvertOutcome {
            status,
            details: resp.details,
        });
    }

    let stderr = String::from_utf8_lossy(&output.stderr);
    let detail = if !stderr.trim().is_empty() {
        stderr.trim().to_string()
    } else if !last_line.is_empty() {
        last_line.to_string()
    } else {
        format!("Engine exited with status {}", output.status)
    };

    if output.status.code() == Some(2) {
        Err(detail)
    } else {
        Ok(ExternalConvertOutcome {
            status: "Failed".to_string(),
            details: detail,
        })
    }
}

pub fn set_engine_path(
    app: &AppHandle,
    engine_id: &str,
    executable_path: &str,
) -> Result<EngineInfo, String> {
    validate_engine_id(engine_id)?;
    if engine_id == ENGINE_RUST_CORE {
        return Err("Built-in Rust core does not use an external path.".to_string());
    }

    let trimmed = executable_path.trim();
    if trimmed.is_empty() {
        return Err("Executable or script path cannot be empty.".to_string());
    }
    let path = Path::new(trimmed);
    if !path.exists() {
        return Err(format!("Configured path does not exist: {trimmed}"));
    }

    let mut config = load_config(app);
    config
        .custom_paths
        .insert(engine_id.to_string(), trimmed.to_string());
    save_config(app, &config)?;

    get_engine_info(app, engine_id)
}

pub fn remove_engine(app: &AppHandle, engine_id: &str) -> Result<(), String> {
    validate_engine_id(engine_id)?;
    if engine_id == ENGINE_RUST_CORE {
        return Err("Cannot remove the built-in Rust core engine.".to_string());
    }

    let cache_dir = engine_cache_dir(app, engine_id)?;
    if cache_dir.exists() {
        fs::remove_dir_all(&cache_dir).map_err(|e| {
            format!(
                "Failed to remove cached engine directory {}: {e}",
                cache_dir.display()
            )
        })?;
    }

    let mut config = load_config(app);
    if config.custom_paths.remove(engine_id).is_some() {
        save_config(app, &config)?;
    }

    Ok(())
}

pub fn emit_progress(app: &AppHandle, engine_id: &str, stage: &str, percent: u8, message: &str) {
    let payload = EngineProgressEvent {
        engine_id: engine_id.to_string(),
        stage: stage.to_string(),
        percent,
        message: message.to_string(),
    };
    let _ = app.emit("engine-progress", payload);
}

/// Safely extract a ZIP archive into `dest_dir`, rejecting zip-slip path traversal entries.
pub fn extract_zip_safely(archive_path: &Path, dest_dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dest_dir)
        .map_err(|e| format!("Failed to create cache dir {}: {e}", dest_dir.display()))?;
    let file = File::open(archive_path)
        .map_err(|e| format!("Failed to open archive {}: {e}", archive_path.display()))?;
    let mut archive = ZipArchive::new(file)
        .map_err(|e| format!("Invalid engine archive {}: {e}", archive_path.display()))?;

    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("Failed to read zip entry #{i}: {e}"))?;
        let Some(rel_path) = entry.enclosed_name() else {
            let display_name = match entry.name() {
                Ok(n) => n.into_owned(),
                Err(_) => format!("<invalid entry #{i}>"),
            };
            return Err(format!("Archive contains unsafe path entry: {display_name}"));
        };
        let out_path = dest_dir.join(rel_path);
        if entry.is_dir() {
            fs::create_dir_all(&out_path)
                .map_err(|e| format!("Failed to create directory {}: {e}", out_path.display()))?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent).map_err(|e| {
                    format!("Failed to create directory {}: {e}", parent.display())
                })?;
            }
            let mut outfile = File::create(&out_path)
                .map_err(|e| format!("Failed to create file {}: {e}", out_path.display()))?;
            io::copy(&mut entry, &mut outfile)
                .map_err(|e| format!("Failed to extract file {}: {e}", out_path.display()))?;
        }
    }

    Ok(())
}

pub fn validate_https_download_url(url: &str) -> Result<String, String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err("Download URL cannot be empty.".to_string());
    }
    if !trimmed.starts_with("https://") {
        return Err("Download URL must start with https://".to_string());
    }
    if trimmed
        .chars()
        .any(|c| c.is_whitespace() || c.is_control())
    {
        return Err("Download URL must not contain whitespace or control characters.".to_string());
    }
    let after_scheme = &trimmed["https://".len()..];
    let host = after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("");
    if host.is_empty() {
        return Err("Download URL must include a valid host.".to_string());
    }
    Ok(trimmed.to_string())
}

fn download_file_with_curl(url: &str, dest: &Path) -> Result<(), String> {
    let safe_url = validate_https_download_url(url)?;
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create directory {}: {e}", parent.display()))?;
    }
    let _ = fs::remove_file(dest);

    let dest_str = dest.to_string_lossy().into_owned();
    #[cfg(target_os = "windows")]
    let curl_bin = "curl.exe";
    #[cfg(not(target_os = "windows"))]
    let curl_bin = "curl";

    let mut cmd = Command::new(curl_bin);
    cmd.args(["-fsSL", "-o", &dest_str, &safe_url]);
    configure_hidden_window(&mut cmd);

    let output = match cmd.output() {
        Ok(out) => out,
        Err(e) => {
            let _ = fs::remove_file(dest);
            return Err(format!("Failed to launch {curl_bin} for download: {e}"));
        }
    };

    if !output.status.success() {
        let _ = fs::remove_file(dest);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail = stderr.trim();
        return Err(if detail.is_empty() {
            format!("Download failed (exit status {}).", output.status)
        } else {
            format!("Download failed: {detail}")
        });
    }

    let size = fs::metadata(dest).map(|m| m.len()).unwrap_or(0);
    if size == 0 {
        let _ = fs::remove_file(dest);
        return Err("Downloaded file is empty.".to_string());
    }

    Ok(())
}

async fn download_and_extract_zip(
    app: &AppHandle,
    engine_id: &str,
    url: String,
    cache_dir: PathBuf,
    archive_name: String,
) -> Result<(), String> {
    let archive_path = cache_dir.join(archive_name);
    let url_clone = url.clone();
    let dl_dir = cache_dir.clone();
    let dl_path = archive_path.clone();

    let dl_res = tauri::async_runtime::spawn_blocking(move || {
        fs::create_dir_all(&dl_dir)
            .map_err(|e| format!("Failed to create cache dir {}: {e}", dl_dir.display()))?;
        download_file_with_curl(&url_clone, &dl_path)
    })
    .await
    .map_err(|e| format!("Download task failed: {e}"))?;
    dl_res?;

    emit_progress(app, engine_id, "extracting", 45, "Extracting sidecar archive...");
    let ex_path = archive_path.clone();
    let ex_res = tauri::async_runtime::spawn_blocking(move || {
        let res = extract_zip_safely(&ex_path, &cache_dir);
        let _ = fs::remove_file(&ex_path);
        res
    })
    .await
    .map_err(|e| format!("Extraction task failed: {e}"))?;
    ex_res
}

async fn ensure_rapidocr_models(app: &AppHandle, cache_dir: &Path) -> Result<(), String> {
    let models_dir = cache_dir.join("models");
    fs::create_dir_all(&models_dir)
        .map_err(|e| format!("Failed to create models dir {}: {e}", models_dir.display()))?;

    let progress_points: [u8; 2] = [60, 82];
    for (idx, (filename, url)) in RAPIDOCR_MODELS.iter().enumerate() {
        let dest = models_dir.join(filename);
        let already_present = fs::metadata(&dest).map(|m| m.len() > 0).unwrap_or(false);
        let pct = progress_points.get(idx).copied().unwrap_or(80);
        if already_present {
            emit_progress(
                app,
                ENGINE_RAPIDOCR_RS,
                "downloading",
                pct,
                &format!("Model {filename} already cached."),
            );
            continue;
        }

        emit_progress(
            app,
            ENGINE_RAPIDOCR_RS,
            "downloading",
            pct,
            &format!("Downloading OCR model {filename}..."),
        );
        let model_url = (*url).to_string();
        let dest_clone = dest.clone();
        let res = tauri::async_runtime::spawn_blocking(move || {
            download_file_with_curl(&model_url, &dest_clone)
        })
        .await
        .map_err(|e| format!("Model download task failed: {e}"))?;
        if let Err(err) = res {
            let msg = format!("Failed to download {filename}: {err}");
            emit_progress(app, ENGINE_RAPIDOCR_RS, "error", 0, &msg);
            return Err(msg);
        }
    }

    Ok(())
}

pub async fn install_engine(
    app: &AppHandle,
    engine_id: String,
    download_url: Option<String>,
    local_path: Option<String>,
) -> Result<EngineInfo, String> {
    validate_engine_id(&engine_id)?;
    if engine_id == ENGINE_RUST_CORE {
        return get_engine_info(app, &engine_id);
    }

    emit_progress(app, &engine_id, "preparing", 5, "Preparing engine installation...");

    // Strategy B / local archive path install
    if let Some(local) = local_path.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
        let path = PathBuf::from(&local);
        if !path.exists() {
            let msg = format!("Local engine path does not exist: {local}");
            emit_progress(app, &engine_id, "error", 0, &msg);
            return Err(msg);
        }

        let is_zip = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("zip"))
            .unwrap_or(false);

        if is_zip {
            let cache_dir = engine_cache_dir(app, &engine_id)?;
            emit_progress(app, &engine_id, "extracting", 40, "Extracting local engine archive...");
            let extract_res = tauri::async_runtime::spawn_blocking(move || {
                extract_zip_safely(&path, &cache_dir)
            })
            .await
            .map_err(|e| format!("Extraction task failed: {e}"))?;
            if let Err(err) = extract_res {
                emit_progress(app, &engine_id, "error", 0, &err);
                return Err(err);
            }
        } else {
            let _ = set_engine_path(app, &engine_id, &local)?;
        }

        emit_progress(app, &engine_id, "verifying", 85, "Verifying engine...");
        let info = get_engine_info(app, &engine_id)?;
        if info.installed {
            emit_progress(app, &engine_id, "done", 100, "Engine ready.");
        } else {
            let note = if engine_runtime_kind(&engine_id) == Some(EngineRuntimeKind::NativeSidecar) {
                "Files staged. Ensure required OCR model files are present in models/."
            } else {
                "Files staged. Install Python package dependencies to activate this engine."
            };
            emit_progress(app, &engine_id, "done", 100, note);
        }
        return Ok(info);
    }

    // Strategy A download URL install (custom URL or default bundle for rapidocr-rs)
    let custom_url = download_url
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let effective_url = if let Some(url) = custom_url {
        Some(url)
    } else if engine_id == ENGINE_RAPIDOCR_RS {
        // Skip downloading if the engine is already installed and passing --check.
        let (installed, _ver, _cache, _err) = check_external_engine(app, &engine_id);
        if installed {
            emit_progress(app, &engine_id, "done", 100, "Native Rust OCR is already installed.");
            return get_engine_info(app, &engine_id);
        }
        Some(RAPIDOCR_SIDECAR_URL.to_string())
    } else {
        None
    };

    if let Some(url) = effective_url {
        if let Err(err) = validate_https_download_url(&url) {
            emit_progress(app, &engine_id, "error", 0, &err);
            return Err(err);
        }

        let cache_dir = engine_cache_dir(app, &engine_id)?;
        emit_progress(
            app,
            &engine_id,
            "downloading",
            10,
            if engine_id == ENGINE_RAPIDOCR_RS {
                "Downloading Native Rust OCR sidecar..."
            } else {
                "Downloading engine archive..."
            },
        );

        let archive_name = format!("{engine_id}-bundle.zip");
        if let Err(err) =
            download_and_extract_zip(app, &engine_id, url, cache_dir.clone(), archive_name).await
        {
            emit_progress(app, &engine_id, "error", 0, &err);
            return Err(err);
        }

        if engine_id == ENGINE_RAPIDOCR_RS {
            ensure_rapidocr_models(app, &cache_dir).await?;
        }

        emit_progress(app, &engine_id, "verifying", 95, "Verifying engine...");
        let (installed, _ver, _cache, check_err) = check_external_engine(app, &engine_id);
        let info = get_engine_info(app, &engine_id)?;
        if installed {
            emit_progress(app, &engine_id, "done", 100, "Engine installed and ready.");
            return Ok(info);
        }
        let msg = check_err.unwrap_or_else(|| {
            format!("Engine '{engine_id}' was extracted but failed verification (--check).")
        });
        emit_progress(app, &engine_id, "error", 0, &msg);
        return Err(msg);
    }

    // No URL or local path provided: check whether already installed locally.
    emit_progress(app, &engine_id, "verifying", 50, "Checking local engine environment...");
    let (installed, _ver, _cache, check_err) = check_external_engine(app, &engine_id);
    if installed {
        emit_progress(app, &engine_id, "done", 100, "Engine detected locally.");
        return get_engine_info(app, &engine_id);
    }

    let hint = match engine_id.as_str() {
        ENGINE_RAPIDOCR_RS => format!("Use Strategy A auto-download or place {NATIVE_SIDECAR_BIN} and models locally via Strategy B"),
        ENGINE_DOCLING_RS => format!("Place {NATIVE_SIDECAR_BIN} and Docling-ONNX models locally via Strategy B"),
        ENGINE_MARKITDOWN => "pip install \"markitdown[pdf,docx,pptx,xlsx]\"".to_string(),
        ENGINE_DOCLING => "pip install docling".to_string(),
        _ => "Install engine package".to_string(),
    };
    let msg = format!(
        "No download URL configured for '{engine_id}'. Provide a bundle URL, select a local archive/executable ({hint}). {}",
        check_err.unwrap_or_default()
    )
    .trim()
    .to_string();
    emit_progress(app, &engine_id, "error", 0, &msg);
    Err(msg)
}

pub fn directory_size_bytes(dir: &Path) -> u64 {
    if !dir.exists() {
        return 0;
    }
    WalkDir::new(dir)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
        .filter_map(|e| e.metadata().ok())
        .map(|m| m.len())
        .sum()
}

pub fn get_storage_info(app: &AppHandle) -> Result<StorageInfo, String> {
    let cache_dir = engines_cache_root(app)?;
    let bytes = directory_size_bytes(&cache_dir);
    let python = detect_python();

    Ok(StorageInfo {
        installer_target_mb: INSTALLER_TARGET_MB.to_string(),
        engine_cache_dir: cache_dir.to_string_lossy().into_owned(),
        engine_cache_bytes: bytes,
        python_available: python.is_some(),
        python_command: python.map(|p| p.display),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::time::{SystemTime, UNIX_EPOCH};
    use zip::write::SimpleFileOptions;
    use zip::ZipWriter;

    fn temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("mdconv_eng_{label}_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn directory_size_sums_nested_files() {
        let dir = temp_dir("size");
        let sub = dir.join("nested");
        fs::create_dir_all(&sub).unwrap();
        fs::write(dir.join("a.bin"), vec![0u8; 10]).unwrap();
        fs::write(sub.join("b.bin"), vec![0u8; 25]).unwrap();
        assert_eq!(directory_size_bytes(&dir), 35);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn extract_zip_safely_rejects_zip_slip() {
        let dir = temp_dir("zipslip");
        let zip_path = dir.join("evil.zip");
        {
            let file = File::create(&zip_path).unwrap();
            let mut zip = ZipWriter::new(file);
            zip.start_file("../escape.txt", SimpleFileOptions::default())
                .unwrap();
            zip.write_all(b"nope").unwrap();
            zip.finish().unwrap();
        }
        let dest = dir.join("out");
        let err = extract_zip_safely(&zip_path, &dest).unwrap_err();
        assert!(err.to_lowercase().contains("unsafe"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn https_download_url_validation_and_rapidocr_defaults() {
        assert!(validate_https_download_url(RAPIDOCR_SIDECAR_URL).is_ok());
        assert!(RAPIDOCR_SIDECAR_URL.contains("ml-v0.3.1/markdownconverter-ml-x86_64-pc-windows-msvc.zip"));
        assert_eq!(RAPIDOCR_MODELS.len(), 2);
        assert_eq!(RAPIDOCR_MODELS[0].0, "text-detection.rten");
        assert_eq!(RAPIDOCR_MODELS[1].0, "text-recognition.rten");
        for (_, url) in RAPIDOCR_MODELS {
            assert!(validate_https_download_url(url).is_ok());
        }

        assert!(validate_https_download_url("http://example.com/a.zip").is_err());
        assert!(validate_https_download_url("file:///tmp/a.zip").is_err());
        assert!(validate_https_download_url("https://").is_err());
        assert!(validate_https_download_url("https://example.com/bad url.zip").is_err());
        assert!(validate_https_download_url("").is_err());
    }
}
