use std::env;
use std::path::{Path, PathBuf};

pub const RAPIDOCR_MODEL_FILES: [&str; 3] = [
    "ocr_det.onnx",
    "ocr_rec_v6.onnx",
    "ppocr_keys.txt",
];

pub const DOCLING_MODEL_FILES: [&str; 3] = [
    "layout_heron_int8.onnx",
    "tableformer/encoder.onnx",
    "tableformer/decoder.onnx",
];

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
            "Missing required ONNX model file(s) in {}: {}",
            self.models_dir.display(),
            self.missing.join(", ")
        )
    }
}

pub fn estimated_size_mb(engine: &str) -> Option<u32> {
    match engine {
        "rapidocr-rs" => Some(30),
        "docling-rs" => Some(720),
        _ => None,
    }
}

pub fn required_files(engine: &str) -> Vec<&'static str> {
    match engine {
        "rapidocr-rs" => RAPIDOCR_MODEL_FILES.to_vec(),
        "docling-rs" => {
            let mut files = Vec::with_capacity(DOCLING_MODEL_FILES.len() + RAPIDOCR_MODEL_FILES.len());
            files.extend_from_slice(&DOCLING_MODEL_FILES);
            files.extend_from_slice(&RAPIDOCR_MODEL_FILES);
            files
        }
        _ => Vec::new(),
    }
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
        assert_eq!(estimated_size_mb("rapidocr-rs"), Some(30));
        assert_eq!(estimated_size_mb("docling-rs"), Some(720));
        assert_eq!(estimated_size_mb("unknown"), None);
    }

    #[test]
    fn docling_requires_layout_tableformer_and_rapidocr_files() {
        let files = required_files("docling-rs");
        assert_eq!(files.len(), 6);
        assert!(files.contains(&"layout_heron_int8.onnx"));
        assert!(files.contains(&"tableformer/encoder.onnx"));
        assert!(files.contains(&"tableformer/decoder.onnx"));
        assert!(files.contains(&"ocr_det.onnx"));
        assert!(files.contains(&"ocr_rec_v6.onnx"));
        assert!(files.contains(&"ppocr_keys.txt"));
    }

    #[test]
    fn check_models_reports_missing_and_ready_states() {
        let dir = unique_temp_dir("check");
        let missing = check_models("rapidocr-rs", &dir);
        assert!(!missing.is_ready());
        assert_eq!(missing.missing.len(), 3);
        assert!(missing.missing_summary().contains("ocr_det.onnx"));

        for file in RAPIDOCR_MODEL_FILES {
            fs::write(dir.join(file), b"stub").expect("write stub model");
        }
        let ready = check_models("rapidocr-rs", &dir);
        assert!(ready.is_ready());
        assert_eq!(ready.present.len(), 3);

        let _ = fs::remove_dir_all(&dir);
    }
}
