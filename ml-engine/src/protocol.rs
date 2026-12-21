use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

pub const SUPPORTED_ENGINES: [&str; 2] = ["rapidocr-rs", "docling-rs"];

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct CheckOutput {
    pub engine: String,
    pub available: bool,
    pub version: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ConversionOutput {
    pub status: &'static str,
    pub engine: String,
    pub source: String,
    pub destination: String,
    pub details: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BatchInputLine {
    pub source: String,
    pub destination: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteOutcome {
    Converted,
    Skipped,
}

pub fn is_supported_engine(engine: &str) -> bool {
    SUPPORTED_ENGINES.contains(&engine)
}

pub fn emit_json<T: Serialize>(payload: &T) {
    let serialized = serde_json::to_string(payload).unwrap_or_else(|err| {
        format!(
            "{{\"status\":\"failed\",\"details\":\"JSON serialization error: {}\"}}",
            err.to_string().replace('"', "'")
        )
    });
    let mut stdout = io::stdout().lock();
    let _ = writeln!(stdout, "{serialized}");
    let _ = stdout.flush();
}

pub fn conversion_result(
    status: &'static str,
    engine: &str,
    source: &str,
    destination: &str,
    details: impl Into<String>,
) -> ConversionOutput {
    ConversionOutput {
        status,
        engine: engine.to_string(),
        source: source.to_string(),
        destination: destination.to_string(),
        details: details.into(),
    }
}

/// Exclusively create `destination` so existing Markdown files are never overwritten.
pub fn write_markdown_exclusive(destination: &Path, markdown: &str) -> Result<WriteOutcome, String> {
    if destination.exists() {
        return Ok(WriteOutcome::Skipped);
    }

    if let Some(parent) = destination.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|err| format!("Failed to create output directory {}: {err}", parent.display()))?;
        }
    }

    match OpenOptions::new().write(true).create_new(true).open(destination) {
        Ok(mut file) => {
            file.write_all(markdown.as_bytes())
                .map_err(|err| format!("Failed to write {}: {err}", destination.display()))?;
            if !markdown.is_empty() && !markdown.ends_with('\n') {
                file.write_all(b"\n")
                    .map_err(|err| format!("Failed to finalize {}: {err}", destination.display()))?;
            }
            Ok(WriteOutcome::Converted)
        }
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => Ok(WriteOutcome::Skipped),
        Err(err) => Err(format!("Failed to create {}: {err}", destination.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(label: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("mdconv_ml_{label}_{nanos}"));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn supports_exact_native_engine_ids() {
        assert!(is_supported_engine("rapidocr-rs"));
        assert!(is_supported_engine("docling-rs"));
        assert!(!is_supported_engine("rust-core"));
        assert!(!is_supported_engine("markitdown"));
        assert!(!is_supported_engine("docling"));
    }

    #[test]
    fn check_and_conversion_json_match_cli_contract() {
        let check = CheckOutput {
            engine: "rapidocr-rs".into(),
            available: false,
            version: None,
            error: Some("missing models".into()),
        };
        let v: serde_json::Value = serde_json::to_value(&check).expect("serialize check");
        assert_eq!(v["engine"], "rapidocr-rs");
        assert_eq!(v["available"], false);
        assert!(v["version"].is_null());
        assert_eq!(v["error"], "missing models");

        let res = conversion_result("skipped", "docling-rs", "a.pdf", "a.md", "exists");
        let r: serde_json::Value = serde_json::to_value(&res).expect("serialize result");
        assert_eq!(r["status"], "skipped");
        assert_eq!(r["engine"], "docling-rs");
        assert_eq!(r["source"], "a.pdf");
        assert_eq!(r["destination"], "a.md");
        assert_eq!(r["details"], "exists");
    }

    #[test]
    fn write_markdown_exclusive_never_overwrites() {
        let dir = unique_temp_dir("exclusive");
        let dst = dir.join("nested").join("out.md");

        let first = write_markdown_exclusive(&dst, "# Hello").expect("first write");
        assert_eq!(first, WriteOutcome::Converted);
        assert_eq!(fs::read_to_string(&dst).expect("read"), "# Hello\n");

        let second = write_markdown_exclusive(&dst, "OVERWRITE").expect("second write");
        assert_eq!(second, WriteOutcome::Skipped);
        assert_eq!(fs::read_to_string(&dst).expect("read"), "# Hello\n");

        let _ = fs::remove_dir_all(&dir);
    }
}
