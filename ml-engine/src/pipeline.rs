use crate::models;
use image::imageops::FilterType;
use ndarray::Array4;
use ort::session::builder::GraphOptimizationLevel;
use ort::session::Session;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionBackend {
    Cpu,
    DirectMl,
}

impl ExecutionBackend {
    pub fn as_str(self) -> &'static str {
        match self {
            ExecutionBackend::Cpu => "CPU",
            ExecutionBackend::DirectMl => "DirectML",
        }
    }
}

/// Initialize an ONNX Runtime session.
///
/// When compiled with `--features directml` on Windows, tries DirectML (DX12 GPU)
/// first and falls back cleanly to CPU if the provider is unavailable.
pub fn init_session(model_path: &Path) -> Result<(Session, ExecutionBackend), String> {
    #[cfg(all(feature = "directml", target_os = "windows"))]
    {
        if let Ok(builder) = Session::builder() {
            if let Ok(builder) = builder.with_optimization_level(GraphOptimizationLevel::Level3) {
                if let Ok(builder) = builder.with_execution_providers([ort::ep::DirectML::default().build()]) {
                    if let Ok(session) = builder.commit_from_file(model_path) {
                        return Ok((session, ExecutionBackend::DirectMl));
                    }
                }
            }
        }
    }

    let session = Session::builder()
        .map_err(|err| format!("Failed to create ONNX Runtime session builder: {err}"))?
        .with_optimization_level(GraphOptimizationLevel::Level3)
        .map_err(|err| format!("Failed to configure ONNX optimization level: {err}"))?
        .commit_from_file(model_path)
        .map_err(|err| format!("Failed to load ONNX model {}: {err}", model_path.display()))?;

    Ok((session, ExecutionBackend::Cpu))
}

/// Load a PNG/JPEG image, resize to `(target_w, target_h)`, and pack into a
/// normalized NCHW `Array4<f32>` tensor ready for ONNX inference.
pub fn preprocess_image_chw(
    path: &Path,
    target_w: u32,
    target_h: u32,
    mean: [f32; 3],
    std: [f32; 3],
) -> Result<Array4<f32>, String> {
    let img = image::open(path)
        .map_err(|err| format!("Failed to decode image {}: {err}", path.display()))?;
    let resized = img
        .resize_exact(target_w, target_h, FilterType::Triangle)
        .to_rgb8();

    let mut tensor = Array4::<f32>::zeros((1, 3, target_h as usize, target_w as usize));
    for (x, y, pixel) in resized.enumerate_pixels() {
        let [r, g, b] = pixel.0;
        tensor[[0, 0, y as usize, x as usize]] = (f32::from(r) / 255.0 - mean[0]) / std[0];
        tensor[[0, 1, y as usize, x as usize]] = (f32::from(g) / 255.0 - mean[1]) / std[1];
        tensor[[0, 2, y as usize, x as usize]] = (f32::from(b) / 255.0 - mean[2]) / std[2];
    }
    Ok(tensor)
}

/// Entry point for optional native ML/OCR conversions.
///
/// This scaffold validates models, runtime session initialization, and image
/// preprocessing without fabricating fake Markdown output when full model
/// post-processing decoders or PDF rasterization are not yet attached.
pub fn run_conversion(engine: &str, source: &Path, models_dir: &Path) -> Result<String, String> {
    if !source.is_file() {
        return Err(format!("Source file does not exist: {}", source.display()));
    }

    let status = models::check_models(engine, models_dir);
    if !status.is_ready() {
        return Err(status.missing_summary());
    }

    let ext = source
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    let primary_model = match engine {
        "rapidocr-rs" => models_dir.join("ocr_det.onnx"),
        "docling-rs" => models_dir.join("layout_heron_int8.onnx"),
        _ => return Err(format!("Unsupported engine: {engine}")),
    };

    match ext.as_str() {
        "pdf" => Err(format!(
            "Engine '{engine}' models are present, but PDF page rasterization and layout/OCR decoding are not yet wired in markdownconverter-ml v{}. Use Built-in Rust Core (Layout v2) or the optional Python engine in the meantime.",
            env!("CARGO_PKG_VERSION")
        )),
        "png" | "jpg" | "jpeg" => {
            let tensor = preprocess_image_chw(
                source,
                640,
                640,
                [0.485, 0.456, 0.406],
                [0.229, 0.224, 0.225],
            )?;
            let (_session, backend) = init_session(&primary_model)?;
            Err(format!(
                "Loaded {} via {} (preprocessed input shape {:?}), but model post-processing decoders (CTC/TableFormer) are not yet wired in markdownconverter-ml v{}. No output file was written.",
                primary_model.display(),
                backend.as_str(),
                tensor.shape(),
                env!("CARGO_PKG_VERSION")
            ))
        }
        other => Err(format!(
            "Unsupported input extension '.{other}' for native engine '{engine}'. Expected .pdf, .png, .jpg, or .jpeg."
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, Rgb};
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn preprocess_image_produces_normalized_nchw_tensor() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!("mdconv_ml_img_{nanos}.png"));
        let img: ImageBuffer<Rgb<u8>, Vec<u8>> =
            ImageBuffer::from_fn(4, 3, |_, _| Rgb([255, 0, 128]));
        img.save(&path).expect("save test png");

        let tensor = preprocess_image_chw(&path, 8, 6, [0.5, 0.5, 0.5], [0.5, 0.5, 0.5])
            .expect("preprocess image");
        assert_eq!(tensor.shape(), &[1, 3, 6, 8]);
        assert!((tensor[[0, 0, 0, 0]] - 1.0).abs() < 1e-4);
        assert!((tensor[[0, 1, 0, 0]] + 1.0).abs() < 1e-4);
        assert!(tensor[[0, 2, 0, 0]].abs() < 0.02);

        let _ = fs::remove_file(&path);
    }
}
