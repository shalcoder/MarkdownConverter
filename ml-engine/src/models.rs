use std::env;
use std::path::{Path, PathBuf};

pub const TEXT_DETECTION_MODEL: &str = "text-detection.rten";
pub const TEXT_RECOGNITION_MODEL: &str = "text-recognition.rten";

pub const TEXT_DETECTION_MODEL_URL: &str =
    "https://ocrs-models.s3.amazonaws.com/text-detection.rten";
pub const TEXT_RECOGNITION_MODEL_URL: &str =
    "https://ocrs-models.s3.amazonaws.com/text-recognition.rten";

pub const RAPIDOCR_MODEL_FILES: [&str; 2] = [TEXT_DETECTION_MODEL, TEXT_RECOGNITION_MODEL];

pub const DOCLING_UNAVAILABLE_MSG: &str =
    "ONNX layout/TableFormer packs for docling-rs are not yet bundled in the lightweight ocrs sidecar binary. Use rapidocr-rs for OCR or the optional Python docling engine.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelsStatus {
    pub models_dir: PathBuf,
    pub present: Vec<String>,
    pub missing: Vec<String>,
}

impl ModelsStatus {
    pub fn is_ready(&self) -> bool {
        self.missing.is_empty()
    }

    pub fn missing_summary(&self) -> String {
        format!(
            "Missing required ocrs/rten model file(s) in {}: {}. Download from {} and {}.",
            self.models_dir.display(),
            self.missing.join(", "),
            TEXT_DETECTION_MODEL_URL,
            TEXT_RECOGNITION_MODEL_URL
        )
    }
}

pub fn estimated_size_mb(engine: &str) -> Option<u32> {
    match engine {
        "rapidocr-rs" => Some(15),
        "docling-rs" => Some(720),
        _ => None,
    }
}

pub fn required_files(engine: &str) -> Vec<&'static str> {
    match engine {
        "rapidocr-rs" => RAPIDOCR_MODEL_FILES.to_vec(),
        _ => Vec::new(),
    }
}

pub fn model_download_urls() -> [(&'static str, &'static str); 2] {
    [
        (TEXT_DETECTION_MODEL, TEXT_DETECTION_MODEL_URL),
        (TEXT_RECOGNITION_MODEL, TEXT_RECOGNITION_MODEL_URL),
    ]
}

pub fn resolve_models_dir(explicit: Option<&Path>) -> PathBuf {
    if let Some(dir) = explicit {
        return dir.to_path_buf();
    }

    if let Ok(env_dir) = env::var("MDCONV_MODELS_DIR") {
        let trimmed = env_dir.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }

    if let Ok(exe_path) = env::current_exe() {
        if let Some(exe_dir) = exe_path.parent() {
            return exe_dir.join("models");
        }
    }

    PathBuf::from("models")
}

pub fn check_models(engine: &str, models_dir: &Path) -> ModelsStatus {
    let mut present = Vec::new();
    let mut missing = Vec::new();

    for rel in required_files(engine) {
        let full = models_dir.join(rel);
        if full.is_file() {
            present.push(rel.to_string());
        } else {
            missing.push(rel.to_string());
        }
    }

    ModelsStatus {
        models_dir: models_dir.to_path_buf(),
        present,
        missing,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = env::temp_dir().join(format!("mdconv_models_{label}_{nanos}"));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn size_estimates_match_shared_contract() {
        assert_eq!(estimated_size_mb("rapidocr-rs"), Some(15));
        assert_eq!(estimated_size_mb("docling-rs"), Some(720));
        assert_eq!(estimated_size_mb("unknown"), None);
    }

    #[test]
    fn rapidocr_urls_match_required_model_files() {
        let urls = model_download_urls();
        assert_eq!(urls.len(), 2);
        assert_eq!(urls[0].0, "text-detection.rten");
        assert!(urls[0].1.starts_with("https://ocrs-models.s3.amazonaws.com/"));
        assert_eq!(urls[1].0, "text-recognition.rten");
        assert!(urls[1].1.starts_with("https://ocrs-models.s3.amazonaws.com/"));
    }

    #[test]
    fn check_models_reports_missing_and_ready_states() {
        let dir = unique_temp_dir("check");
        let missing = check_models("rapidocr-rs", &dir);
        assert!(!missing.is_ready());
        assert_eq!(missing.missing.len(), 2);
        assert!(missing.missing_summary().contains("text-detection.rten"));
        assert!(missing.missing_summary().contains("text-recognition.rten"));

        for file in RAPIDOCR_MODEL_FILES {
            fs::write(dir.join(file), b"stub").expect("write stub model");
        }
        let ready = check_models("rapidocr-rs", &dir);
        assert!(ready.is_ready());
        assert_eq!(ready.present.len(), 2);

        let _ = fs::remove_dir_all(&dir);
    }
}
