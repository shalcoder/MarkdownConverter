use crate::models::{
    self, DOCLING_UNAVAILABLE_MSG, TEXT_DETECTION_MODEL, TEXT_RECOGNITION_MODEL,
};
use ocrs::{ImageSource, OcrEngine, OcrEngineParams};
use pdf_oxide::converters::ConversionOptions;
use pdf_oxide::PdfDocument;
use rten::Model;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const MIN_TEXT_CHARS_PER_PAGE: usize = 15;

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn create(prefix: &str) -> Result<Self, String> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let pid = std::process::id();
        let path = std::env::temp_dir().join(format!("{prefix}_{pid}_{nanos}"));
        fs::create_dir_all(&path)
            .map_err(|err| format!("Failed to create temp directory {}: {err}", path.display()))?;
        Ok(Self { path })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn non_whitespace_char_count(text: &str) -> usize {
    text.chars().filter(|c| !c.is_whitespace()).count()
}

fn has_pdf_header(path: &Path) -> Result<bool, String> {
    let mut header = [0u8; 5];
    let mut file = fs::File::open(path)
        .map_err(|err| format!("Failed to open {}: {err}", path.display()))?;
    use std::io::Read;
    let read = file
        .read(&mut header)
        .map_err(|err| format!("Failed to read header of {}: {err}", path.display()))?;
    Ok(read == 5 && &header == b"%PDF-")
}

/// Load `ocrs` detection and recognition `.rten` models from `models_dir`.
pub fn load_ocr_engine(models_dir: &Path) -> Result<OcrEngine, String> {
    let det_path = models_dir.join(TEXT_DETECTION_MODEL);
    let rec_path = models_dir.join(TEXT_RECOGNITION_MODEL);

    let detection_model = Model::load_file(&det_path)
        .map_err(|err| format!("Failed to load detection model {}: {err}", det_path.display()))?;
    let recognition_model = Model::load_file(&rec_path)
        .map_err(|err| format!("Failed to load recognition model {}: {err}", rec_path.display()))?;

    OcrEngine::new(OcrEngineParams {
        detection_model: Some(detection_model),
        recognition_model: Some(recognition_model),
        ..Default::default()
    })
    .map_err(|err| format!("Failed to initialize ocrs OcrEngine: {err}"))
}

/// Run `ocrs` on packed RGB8 pixel bytes.
pub fn ocr_image_bytes(
    engine: &OcrEngine,
    rgb_bytes: &[u8],
    dimensions: (u32, u32),
) -> Result<String, String> {
    let img_source = ImageSource::from_bytes(rgb_bytes, dimensions)
        .map_err(|err| format!("Invalid image buffer for OCR: {err}"))?;
    let input = engine
        .prepare_input(img_source)
        .map_err(|err| format!("Failed to prepare OCR input: {err}"))?;
    let text = engine
        .get_text(&input)
        .map_err(|err| format!("OCR text recognition failed: {err}"))?;
    Ok(text.trim().to_string())
}

/// Decode an image file to RGB8 and run `ocrs`.
pub fn ocr_image_file(engine: &OcrEngine, path: &Path) -> Result<String, String> {
    let img = image::open(path)
        .map_err(|err| format!("Failed to decode image {}: {err}", path.display()))?
        .into_rgb8();
    ocr_image_bytes(engine, img.as_raw(), img.dimensions())
}

fn format_page_sections(sections: Vec<(usize, String)>) -> String {
    if sections.len() == 1 {
        return sections.into_iter().next().map(|(_, text)| text).unwrap_or_default();
    }
    sections
        .into_iter()
        .map(|(page_num, text)| format!("## Page {page_num}\n\n{text}"))
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Convert a PDF using vector text extraction per page, falling back to `ocrs`
/// on embedded page images whenever a page has very little selectable text.
fn convert_pdf_with_ocr(source: &Path, models_dir: &Path) -> Result<String, String> {
    if !has_pdf_header(source)? {
        return Err(format!("File does not have a valid %PDF- header: {}", source.display()));
    }

    let mut doc = PdfDocument::open(source)
        .map_err(|err| format!("Failed to open PDF {}: {err}", source.display()))?;
    let page_count = doc
        .page_count()
        .map_err(|err| format!("Failed to read PDF page count: {err}"))?;
    if page_count == 0 {
        return Err("PDF contains no pages".to_string());
    }

    let options = ConversionOptions::default();
    let temp_root = TempDirGuard::create("mdconv_pdf_ocr")?;
    let mut ocr_engine: Option<OcrEngine> = None;
    let mut sections: Vec<(usize, String)> = Vec::new();
    let mut extracted_any_images = false;

    for idx in 0..page_count {
        let vector_text = doc.to_markdown(idx, &options).unwrap_or_default();
        if non_whitespace_char_count(&vector_text) >= MIN_TEXT_CHARS_PER_PAGE {
            sections.push((idx + 1, vector_text.trim().to_string()));
            continue;
        }

        let page_dir = temp_root.path().join(format!("page_{}", idx + 1));
        fs::create_dir_all(&page_dir)
            .map_err(|err| format!("Failed to create temp page dir: {err}"))?;
        let page_dir_str = page_dir.to_string_lossy();
        let mut image_refs = doc
            .extract_images_to_files(idx, &*page_dir_str, None, None)
            .map_err(|err| format!("Failed to extract images from page {}: {err}", idx + 1))?;
        image_refs.sort_by(|a, b| a.filename.cmp(&b.filename));

        if image_refs.is_empty() {
            if !vector_text.trim().is_empty() {
                sections.push((idx + 1, vector_text.trim().to_string()));
            }
            continue;
        }
        extracted_any_images = true;

        if ocr_engine.is_none() {
            ocr_engine = Some(load_ocr_engine(models_dir)?);
        }
        let engine = ocr_engine.as_ref().expect("initialized above");

        let mut page_chunks = Vec::new();
        for img_ref in &image_refs {
            let img_path = page_dir.join(&img_ref.filename);
            let recognized = ocr_image_file(engine, &img_path)?;
            if !recognized.is_empty() {
                page_chunks.push(recognized);
            }
        }
        let combined = page_chunks.join("\n\n");
        if !combined.is_empty() {
            sections.push((idx + 1, combined));
        } else if !vector_text.trim().is_empty() {
            sections.push((idx + 1, vector_text.trim().to_string()));
        }
    }

    if sections.is_empty() {
        if extracted_any_images {
            return Err("No readable text was recognized from the PDF's embedded images.".to_string());
        }
        return Err(
            "PDF contains no selectable text and no extractable embedded images.".to_string(),
        );
    }

    Ok(format_page_sections(sections))
}

/// Execute conversion for supported native engines (`rapidocr-rs` via `ocrs` + `rten`).
pub fn run_conversion(engine: &str, source: &Path, models_dir: &Path) -> Result<String, String> {
    if engine == "docling-rs" {
        return Err(DOCLING_UNAVAILABLE_MSG.to_string());
    }
    if engine != "rapidocr-rs" {
        return Err(format!("Unsupported engine: {engine}"));
    }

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

    match ext.as_str() {
        "pdf" => convert_pdf_with_ocr(source, models_dir),
        "png" | "jpg" | "jpeg" | "bmp" | "webp" => {
            let ocr_engine = load_ocr_engine(models_dir)?;
            let text = ocr_image_file(&ocr_engine, source)?;
            if text.is_empty() {
                return Err("No readable text was recognized in the image.".to_string());
            }
            Ok(text)
        }
        other => Err(format!(
            "Unsupported input extension '.{other}' for native engine '{engine}'. Expected .pdf, .png, .jpg, .jpeg, .bmp, or .webp."
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_whitespace_counter_ignores_layout_spaces() {
        assert_eq!(non_whitespace_char_count("   \n\t  "), 0);
        assert_eq!(non_whitespace_char_count("a b\nc"), 3);
    }

    #[test]
    fn format_page_sections_adds_headings_for_multipage_docs() {
        assert_eq!(
            format_page_sections(vec![(1, "Single page".into())]),
            "Single page"
        );
        assert_eq!(
            format_page_sections(vec![(1, "First".into()), (2, "Second".into())]),
            "## Page 1\n\nFirst\n\n## Page 2\n\nSecond"
        );
    }

    #[test]
    fn temp_dir_guard_removes_directory_on_drop() {
        let dir_path;
        {
            let guard = TempDirGuard::create("mdconv_guard_test").expect("create temp dir");
            dir_path = guard.path().to_path_buf();
            assert!(dir_path.is_dir());
            fs::write(dir_path.join("sample.png"), b"png").expect("write temp file");
        }
        assert!(!dir_path.exists());
    }

    #[test]
    fn has_pdf_header_rejects_non_pdf_bytes() {
        let guard = TempDirGuard::create("mdconv_header_test").expect("create temp dir");
        let fake = guard.path().join("fake.pdf");
        fs::write(&fake, b"not a pdf").expect("write fake pdf");
        assert!(!has_pdf_header(&fake).expect("check fake pdf"));

        let real = guard.path().join("real.pdf");
        fs::write(&real, b"%PDF-1.7\n").expect("write real pdf");
        assert!(has_pdf_header(&real).expect("check real pdf"));
    }
}
