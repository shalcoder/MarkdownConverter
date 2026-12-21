mod converters;
mod engine_manager;
mod scanner;
mod updater;

use converters::WriteOutcome;
use engine_manager::{EngineInfo, StorageInfo, ENGINE_RUST_CORE};
use scanner::ConversionJob;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;
use tauri::{AppHandle, Emitter};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum ConversionStatus {
    Converted,
    Skipped,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversionResult {
    pub source: String,
    pub destination: String,
    pub status: ConversionStatus,
    pub engine_used: String,
    pub details: String,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversionProgressEvent {
    pub done: usize,
    pub total: usize,
    pub current_file: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchSummary {
    pub total: usize,
    pub converted: usize,
    pub skipped: usize,
    pub failed: usize,
    pub engine_id: String,
    pub cache_dir: String,
}

#[tauri::command]
fn scan_inputs(inputs: Vec<String>) -> Result<Vec<ConversionJob>, String> {
    let paths: Vec<PathBuf> = inputs.into_iter().map(PathBuf::from).collect();
    Ok(scanner::collect_jobs(&paths))
}

#[tauri::command]
fn list_engines(app: AppHandle) -> Result<Vec<EngineInfo>, String> {
    Ok(engine_manager::list_engines(&app))
}

#[tauri::command]
async fn install_engine(
    app: AppHandle,
    engine_id: String,
    download_url: Option<String>,
    local_path: Option<String>,
) -> Result<EngineInfo, String> {
    engine_manager::install_engine(&app, engine_id, download_url, local_path).await
}

#[tauri::command]
fn set_engine_path(
    app: AppHandle,
    engine_id: String,
    executable_path: String,
) -> Result<EngineInfo, String> {
    engine_manager::set_engine_path(&app, &engine_id, &executable_path)
}

#[tauri::command]
fn remove_engine(app: AppHandle, engine_id: String) -> Result<(), String> {
    engine_manager::remove_engine(&app, &engine_id)
}

#[tauri::command]
async fn start_conversion(
    app: AppHandle,
    inputs: Vec<String>,
    engine_id: String,
    fallback_to_rust: bool,
) -> Result<BatchSummary, String> {
    engine_manager::validate_engine_id(&engine_id)?;
    let app_handle = app.clone();

    tauri::async_runtime::spawn_blocking(move || {
        run_batch(&app_handle, inputs, engine_id, fallback_to_rust)
    })
    .await
    .map_err(|e| format!("Conversion worker failed: {e}"))?
}

fn run_batch(
    app: &AppHandle,
    inputs: Vec<String>,
    engine_id: String,
    fallback_to_rust: bool,
) -> Result<BatchSummary, String> {
    let paths: Vec<PathBuf> = inputs.into_iter().map(PathBuf::from).collect();
    let jobs = scanner::collect_jobs(&paths);
    let total = jobs.len();
    let cache_dir = engine_manager::engines_cache_root(app)?
        .to_string_lossy()
        .into_owned();

    let mut converted = 0usize;
    let mut skipped = 0usize;
    let mut failed = 0usize;

    for (idx, job) in jobs.iter().enumerate() {
        let src = Path::new(&job.source);
        let dst = Path::new(&job.destination);
        let file_name = src
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&job.source)
            .to_string();

        let _ = app.emit(
            "conversion-progress",
            ConversionProgressEvent {
                done: idx,
                total,
                current_file: file_name.clone(),
            },
        );

        let started = Instant::now();
        let result = convert_single_job(app, src, dst, &engine_id, fallback_to_rust, started);

        match result.status {
            ConversionStatus::Converted => converted += 1,
            ConversionStatus::Skipped => skipped += 1,
            ConversionStatus::Failed => failed += 1,
        }

        let _ = app.emit("conversion-result", &result);
        let _ = app.emit(
            "conversion-progress",
            ConversionProgressEvent {
                done: idx + 1,
                total,
                current_file: file_name,
            },
        );
    }

    let summary = BatchSummary {
        total,
        converted,
        skipped,
        failed,
        engine_id,
        cache_dir,
    };
    let _ = app.emit("conversion-finished", &summary);
    Ok(summary)
}

fn convert_single_job(
    app: &AppHandle,
    source: &Path,
    destination: &Path,
    engine_id: &str,
    fallback_to_rust: bool,
    started: Instant,
) -> ConversionResult {
    // Skip existing output files before invoking any engine.
    if destination.exists() {
        return ConversionResult {
            source: source.to_string_lossy().into_owned(),
            destination: destination.to_string_lossy().into_owned(),
            status: ConversionStatus::Skipped,
            engine_used: engine_id.to_string(),
            details: "Markdown file already exists".to_string(),
            duration_ms: started.elapsed().as_millis() as u64,
        };
    }

    if engine_id != ENGINE_RUST_CORE {
        match engine_manager::run_external_conversion(app, engine_id, source, destination) {
            Ok(outcome) => {
                let status = match outcome.status.as_str() {
                    "Converted" => ConversionStatus::Converted,
                    "Skipped" => ConversionStatus::Skipped,
                    _ => ConversionStatus::Failed,
                };
                return ConversionResult {
                    source: source.to_string_lossy().into_owned(),
                    destination: destination.to_string_lossy().into_owned(),
                    status,
                    engine_used: engine_id.to_string(),
                    details: outcome.details,
                    duration_ms: started.elapsed().as_millis() as u64,
                };
            }
            Err(err) if !fallback_to_rust => {
                return ConversionResult {
                    source: source.to_string_lossy().into_owned(),
                    destination: destination.to_string_lossy().into_owned(),
                    status: ConversionStatus::Failed,
                    engine_used: engine_id.to_string(),
                    details: err,
                    duration_ms: started.elapsed().as_millis() as u64,
                };
            }
            Err(err) => {
                let mut fallback_result = convert_with_rust_core(source, destination, started);
                fallback_result.details =
                    format!("{} (fallback from {engine_id}: {err})", fallback_result.details);
                return fallback_result;
            }
        }
    }

    convert_with_rust_core(source, destination, started)
}

fn convert_with_rust_core(
    source: &Path,
    destination: &Path,
    started: Instant,
) -> ConversionResult {
    let outcome = converters::convert_to_payload(source).and_then(|payload| {
        converters::write_markdown_exclusive(destination, &payload.markdown)
            .map(|write_status| (write_status, payload.warnings))
    });

    match outcome {
        Ok((WriteOutcome::Created, warnings)) => {
            let details = if warnings.is_empty() {
                destination.to_string_lossy().into_owned()
            } else {
                format!(
                    "{} — Warning: {}",
                    destination.display(),
                    warnings.join("; ")
                )
            };
            ConversionResult {
                source: source.to_string_lossy().into_owned(),
                destination: destination.to_string_lossy().into_owned(),
                status: ConversionStatus::Converted,
                engine_used: ENGINE_RUST_CORE.to_string(),
                details,
                duration_ms: started.elapsed().as_millis() as u64,
            }
        }
        Ok((WriteOutcome::SkippedExists, _)) => ConversionResult {
            source: source.to_string_lossy().into_owned(),
            destination: destination.to_string_lossy().into_owned(),
            status: ConversionStatus::Skipped,
            engine_used: ENGINE_RUST_CORE.to_string(),
            details: "Markdown file already exists".to_string(),
            duration_ms: started.elapsed().as_millis() as u64,
        },
        Err(err) => ConversionResult {
            source: source.to_string_lossy().into_owned(),
            destination: destination.to_string_lossy().into_owned(),
            status: ConversionStatus::Failed,
            engine_used: ENGINE_RUST_CORE.to_string(),
            details: err,
            duration_ms: started.elapsed().as_millis() as u64,
        },
    }
}

#[tauri::command]
fn export_report(results: Vec<ConversionResult>, output_path: String) -> Result<String, String> {
    let trimmed = output_path.trim();
    if trimmed.is_empty() {
        return Err("Output path cannot be empty.".to_string());
    }
    let path = Path::new(trimmed);
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create report directory: {e}"))?;
        }
    }

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();

    let content = match ext.as_str() {
        "json" => serde_json::to_string_pretty(&results)
            .map_err(|e| format!("Failed to serialize report JSON: {e}"))?,
        "md" => render_markdown_report(&results),
        _ => render_csv_report(&results),
    };

    fs::write(path, content)
        .map_err(|e| format!("Failed to write report to {}: {e}", path.display()))?;
    Ok(trimmed.to_string())
}

fn csv_escape(value: &str) -> String {
    if value.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

fn render_csv_report(results: &[ConversionResult]) -> String {
    let mut out = String::from("source,destination,status,engineUsed,durationMs,details\n");
    for r in results {
        let status = match r.status {
            ConversionStatus::Converted => "Converted",
            ConversionStatus::Skipped => "Skipped",
            ConversionStatus::Failed => "Failed",
        };
        out.push_str(&format!(
            "{},{},{},{},{},{}\n",
            csv_escape(&r.source),
            csv_escape(&r.destination),
            status,
            csv_escape(&r.engine_used),
            r.duration_ms,
            csv_escape(&r.details)
        ));
    }
    out
}

fn render_markdown_report(results: &[ConversionResult]) -> String {
    let mut out = String::from(
        "# Conversion Report\n\n| Source | Status | Engine | Time (ms) | Details |\n| --- | --- | --- | --- | --- |\n",
    );
    for r in results {
        let status = match r.status {
            ConversionStatus::Converted => "Converted",
            ConversionStatus::Skipped => "Skipped",
            ConversionStatus::Failed => "Failed",
        };
        let details = r.details.replace('|', "\\|").replace('\n', " ");
        let src = r.source.replace('|', "\\|");
        out.push_str(&format!(
            "| {src} | {status} | {} | {} | {details} |\n",
            r.engine_used, r.duration_ms
        ));
    }
    out
}

#[tauri::command]
fn get_storage_info(app: AppHandle) -> Result<StorageInfo, String> {
    engine_manager::get_storage_info(&app)
}

#[tauri::command]
fn get_app_version() -> String {
    updater::get_app_version()
}

#[tauri::command]
fn open_external_url(url: String) -> Result<(), String> {
    updater::open_external_url(&url)
}

#[tauri::command]
async fn download_and_run_update(
    download_url: String,
    file_name: String,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        updater::download_and_run_update(&download_url, &file_name)
    })
    .await
    .map_err(|e| format!("Update worker failed: {e}"))?
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            scan_inputs,
            list_engines,
            install_engine,
            set_engine_path,
            remove_engine,
            start_conversion,
            export_report,
            get_storage_info,
            get_app_version,
            open_external_url,
            download_and_run_update,
        ])
        .run(tauri::generate_context!())
        .expect("error while running MarkdownConverter");
}
