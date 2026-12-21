use pdf_oxide::converters::ConversionOptions;
use pdf_oxide::PdfDocument;
use std::collections::HashMap;
use std::fs;
use std::path::Path;

use super::{collapse_blank_lines, ConversionPayload};

const MIN_PAGE_TEXT_CHARS: usize = 15;
const MAX_HEADER_FOOTER_LEN: usize = 100;
const HEADER_FOOTER_MIN_RATIO_PCT: usize = 60;

/// Extract layout-aware Markdown from a PDF using pure-Rust `pdf_oxide`,
/// then apply de-hyphenation, repeating header/footer suppression, and scanned-page detection.
pub fn convert_pdf(path: &Path) -> Result<ConversionPayload, String> {
    let raw = fs::read(path).map_err(|e| format!("Failed to read PDF {}: {e}", path.display()))?;
    validate_pdf_bytes(&raw)?;

    let mut doc = PdfDocument::open(path).map_err(|e| {
        let msg = e.to_string();
        let low = msg.to_ascii_lowercase();
        if low.contains("encrypt") || low.contains("password") {
            "Encrypted PDF detected. Decrypt the file or use an optional engine with decryption support.".to_string()
        } else {
            format!("Failed to open PDF {}: {msg}", path.display())
        }
    })?;

    let page_count = doc
        .page_count()
        .map_err(|e| format!("Failed to read PDF page count: {e}"))?;
    if page_count == 0 {
        return Err("PDF contains no pages.".to_string());
    }

    let options = ConversionOptions::default();
    let mut raw_pages = Vec::with_capacity(page_count);
    let mut extra_warnings = Vec::new();
    let mut failed_pages = 0usize;

    for idx in 0..page_count {
        match doc.to_markdown(idx, &options) {
            Ok(md) => raw_pages.push(md),
            Err(e) => {
                let msg = e.to_string();
                let low = msg.to_ascii_lowercase();
                if low.contains("encrypt") || low.contains("password") {
                    return Err(
                        "Encrypted PDF detected. Decrypt the file or use an optional engine with decryption support."
                            .to_string(),
                    );
                }
                failed_pages += 1;
                extra_warnings.push(format!("Page {} failed to parse: {msg}", idx + 1));
                raw_pages.push(String::new());
            }
        }
    }

    if failed_pages == page_count {
        return Err(
            "All PDF pages failed to parse. Try Native Docling-ONNX (docling-rs) or an optional legacy Python engine."
                .to_string(),
        );
    }

    build_pdf_payload_from_pages(raw_pages, extra_warnings)
}

pub(crate) fn validate_pdf_bytes(data: &[u8]) -> Result<(), String> {
    if !data.starts_with(b"%PDF-") {
        return Err("File does not have a valid PDF header (%PDF-).".to_string());
    }
    if find_subslice(data, b"/Encrypt").is_some() {
        return Err(
            "Encrypted PDF detected. Decrypt the file or switch to an optional engine."
                .to_string(),
        );
    }
    Ok(())
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

pub(crate) fn build_pdf_payload_from_pages(
    raw_pages: Vec<String>,
    mut warnings: Vec<String>,
) -> Result<ConversionPayload, String> {
    let page_count = raw_pages.len();
    let mut pages: Vec<String> = raw_pages
        .into_iter()
        .map(|p| dehyphenate_text(&p.replace("\r\n", "\n").replace('\r', "\n")))
        .collect();

    strip_repeating_headers_footers(&mut pages);

    let mut needs_ocr_pages = Vec::new();
    let mut non_empty_pages = Vec::new();

    for (idx, page) in pages.iter().enumerate() {
        let trimmed = page.trim();
        let text_chars = trimmed.chars().filter(|c| !c.is_whitespace()).count();
        if text_chars < MIN_PAGE_TEXT_CHARS {
            needs_ocr_pages.push(idx + 1);
        }
        if !trimmed.is_empty() {
            non_empty_pages.push(trimmed);
        }
    }

    if needs_ocr_pages.len() == page_count || non_empty_pages.is_empty() {
        return Err(
            "No extractable text found in PDF (it appears scanned or image-only). Install Native OCR (rapidocr-rs) or Docling-ONNX (docling-rs) for full text."
                .to_string(),
        );
    }

    if !needs_ocr_pages.is_empty() {
        warnings.push(format_scanned_warning(&needs_ocr_pages));
    }

    let markdown = collapse_blank_lines(&non_empty_pages.join("\n\n"));
    if markdown.trim().is_empty() {
        return Err(
            "No extractable text found in PDF (it appears scanned or image-only). Install Native OCR (rapidocr-rs) or Docling-ONNX (docling-rs) for full text."
                .to_string(),
        );
    }

    Ok(ConversionPayload {
        markdown,
        page_count: Some(page_count),
        warnings,
        needs_ocr_pages,
    })
}

pub(crate) fn format_scanned_warning(pages: &[usize]) -> String {
    let listed = if pages.len() <= 8 {
        pages
            .iter()
            .map(|p| p.to_string())
            .collect::<Vec<_>>()
            .join(", ")
    } else {
        let head = pages[..6]
            .iter()
            .map(|p| p.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        format!("{head}, ...")
    };
    format!(
        "{} page(s) appear scanned or image-only (pages {listed}). Install Native OCR (rapidocr-rs) or Docling-ONNX (docling-rs) for full text.",
        pages.len()
    )
}

/// Join soft-wrapped English words split across newlines with a trailing hyphen
/// (e.g. `"trans-\nmission"` -> `"transmission"`), leaving Markdown syntax intact.
pub(crate) fn dehyphenate_text(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    if lines.is_empty() {
        return String::new();
    }

    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    let mut i = 0usize;

    while i < lines.len() {
        let mut current = lines[i].trim_end().to_string();

        while i + 1 < lines.len() && ends_with_word_hyphen(&current) {
            let next_raw = lines[i + 1];
            let next_trimmed = next_raw.trim_start();
            if next_trimmed.is_empty() || is_markdown_block_start(next_trimmed) {
                break;
            }
            let Some(first_ch) = next_trimmed.chars().next() else {
                break;
            };
            if !first_ch.is_ascii_lowercase() {
                break;
            }

            // Move the continuation token up to complete the hyphenated word.
            let split_at = next_trimmed
                .find(char::is_whitespace)
                .unwrap_or(next_trimmed.len());
            let (word_tail, rest) = next_trimmed.split_at(split_at);
            current.pop(); // remove trailing '-'
            current.push_str(word_tail);

            let remainder = rest.trim_start();
            if remainder.is_empty() {
                i += 1;
            } else {
                // Keep remaining text on the current line so wrapping remains readable.
                current.push(' ');
                current.push_str(remainder);
                i += 1;
            }
        }

        out.push(current);
        i += 1;
    }

    out.join("\n")
}

fn ends_with_word_hyphen(line: &str) -> bool {
    if !line.ends_with('-') || line.ends_with("--") {
        return false;
    }
    let trimmed = line.trim_start();
    if is_markdown_block_start(trimmed) && trimmed.starts_with(['#', '|']) {
        return false;
    }
    let mut chars = line.chars().rev();
    let _ = chars.next(); // '-'
    chars.next().map(|c| c.is_ascii_lowercase()).unwrap_or(false)
}

fn is_markdown_block_start(trimmed: &str) -> bool {
    trimmed.starts_with('#')
        || trimmed.starts_with('|')
        || trimmed.starts_with("- ")
        || trimmed.starts_with("* ")
        || trimmed.starts_with("> ")
        || trimmed.starts_with("```")
        || trimmed.starts_with("---")
}

fn normalize_edge_line(line: &str) -> String {
    line.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Across documents with >= 3 pages, remove exact normalized first/last short lines
/// appearing on >= 60% of pages without ever emptying a page.
pub(crate) fn strip_repeating_headers_footers(pages: &mut [String]) {
    if pages.len() < 3 {
        return;
    }
    let threshold = (pages.len() * HEADER_FOOTER_MIN_RATIO_PCT).div_ceil(100);

    let mut header_counts: HashMap<String, usize> = HashMap::new();
    let mut footer_counts: HashMap<String, usize> = HashMap::new();

    for page in pages.iter() {
        let non_empty: Vec<&str> = page
            .lines()
            .filter(|l| !l.trim().is_empty())
            .collect();
        if let Some(first) = non_empty.first() {
            let norm = normalize_edge_line(first);
            if !norm.is_empty() && norm.len() <= MAX_HEADER_FOOTER_LEN {
                *header_counts.entry(norm).or_insert(0) += 1;
            }
        }
        if non_empty.len() > 1 {
            if let Some(last) = non_empty.last() {
                let norm = normalize_edge_line(last);
                if !norm.is_empty() && norm.len() <= MAX_HEADER_FOOTER_LEN {
                    *footer_counts.entry(norm).or_insert(0) += 1;
                }
            }
        }
    }

    for page in pages.iter_mut() {
        let mut lines: Vec<&str> = page.lines().collect();
        let non_empty_count = lines.iter().filter(|l| !l.trim().is_empty()).count();
        if non_empty_count <= 1 {
            continue;
        }

        let mut remaining_non_empty = non_empty_count;

        // Strip repeating header (first non-empty line)
        if let Some(first_idx) = lines.iter().position(|l| !l.trim().is_empty()) {
            let norm = normalize_edge_line(lines[first_idx]);
            if remaining_non_empty > 1
                && header_counts.get(&norm).copied().unwrap_or(0) >= threshold
            {
                lines.remove(first_idx);
                remaining_non_empty -= 1;
            }
        }

        // Strip repeating footer (last non-empty line)
        if let Some(last_idx) = lines.iter().rposition(|l| !l.trim().is_empty()) {
            let norm = normalize_edge_line(lines[last_idx]);
            if remaining_non_empty > 1
                && footer_counts.get(&norm).copied().unwrap_or(0) >= threshold
            {
                lines.remove(last_idx);
            }
        }

        *page = lines.join("\n");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_pdf_header_and_encryption() {
        assert!(validate_pdf_bytes(b"%PDF-1.7\n1 0 obj\n<<>>\nendobj").is_ok());
        assert!(validate_pdf_bytes(b"not a pdf").is_err());
        let enc_err = validate_pdf_bytes(b"%PDF-1.7\n<< /Encrypt 1 0 R >>").unwrap_err();
        assert!(enc_err.to_lowercase().contains("encrypted"));
    }

    #[test]
    fn dehyphenates_wrapped_lowercase_words_only() {
        let input = "Data trans-\nmission completed.\nKeep self-\nDriving intact.\n| a- |\n| b |";
        let out = dehyphenate_text(input);
        assert!(out.contains("Data transmission completed."));
        assert!(out.contains("Keep self-\nDriving intact."));
        assert!(out.contains("| a- |"));
    }

    #[test]
    fn strips_repeating_headers_and_footers_without_emptying_pages() {
        let mut pages = vec![
            "Acme Annual Report\nPage body one with plenty of text.\nConfidential".to_string(),
            "Acme Annual Report\nPage body two with plenty of text.\nConfidential".to_string(),
            "Acme Annual Report\nPage body three with plenty of text.\nConfidential".to_string(),
            "Acme Annual Report".to_string(),
        ];
        strip_repeating_headers_footers(&mut pages);
        assert!(!pages[0].contains("Acme Annual Report"));
        assert!(!pages[0].contains("Confidential"));
        assert!(pages[0].contains("Page body one"));
        assert!(pages[2].contains("Page body three"));
        // Single-line page must never be emptied
        assert_eq!(pages[3], "Acme Annual Report");
    }

    #[test]
    fn scanned_page_warning_and_all_scanned_error() {
        let payload = build_pdf_payload_from_pages(
            vec![
                "This page has plenty of extracted readable text.".to_string(),
                "  ".to_string(),
                "Another page with sufficient readable content here.".to_string(),
            ],
            vec![],
        )
        .unwrap();
        assert_eq!(payload.page_count, Some(3));
        assert_eq!(payload.needs_ocr_pages, vec![2]);
        assert_eq!(payload.warnings.len(), 1);
        assert!(payload.warnings[0].contains("rapidocr-rs"));
        assert!(payload.warnings[0].contains("docling-rs"));

        let err = build_pdf_payload_from_pages(vec!["".to_string(), "   ".to_string()], vec![])
            .unwrap_err();
        assert!(err.contains("scanned"));
        assert!(err.contains("rapidocr-rs"));
    }
}
