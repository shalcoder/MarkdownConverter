pub mod office;
pub mod pdf_layout;
pub mod text_html;

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

/// Outcome of writing a converted Markdown file exclusively (never overwrites).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteOutcome {
    Created,
    SkippedExists,
}

/// Structured output returned by built-in converters, including layout/OCR diagnostics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversionPayload {
    pub markdown: String,
    #[allow(dead_code)]
    pub page_count: Option<usize>,
    pub warnings: Vec<String>,
    #[allow(dead_code)]
    pub needs_ocr_pages: Vec<usize>,
}

impl ConversionPayload {
    pub fn plain(markdown: String) -> Self {
        Self {
            markdown,
            page_count: None,
            warnings: Vec::new(),
            needs_ocr_pages: Vec::new(),
        }
    }
}

/// Write Markdown content to `destination` using exclusive creation (`create_new(true)`).
/// Normalizes line endings to `\n` and appends a trailing newline for non-empty content.
pub fn write_markdown_exclusive(destination: &Path, markdown: &str) -> Result<WriteOutcome, String> {
    if destination.exists() {
        return Ok(WriteOutcome::SkippedExists);
    }
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create output directory {}: {e}", parent.display()))?;
    }

    let mut file = match OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination)
    {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            return Ok(WriteOutcome::SkippedExists);
        }
        Err(e) => {
            return Err(format!(
                "Failed to create output file {}: {e}",
                destination.display()
            ));
        }
    };

    let normalized = markdown.replace("\r\n", "\n").replace('\r', "\n");
    let write_res = (|| -> std::io::Result<()> {
        file.write_all(normalized.as_bytes())?;
        if !normalized.is_empty() && !normalized.ends_with('\n') {
            file.write_all(b"\n")?;
        }
        file.flush()
    })();

    if let Err(e) = write_res {
        drop(file);
        let _ = fs::remove_file(destination);
        return Err(format!(
            "Failed to write output file {}: {e}",
            destination.display()
        ));
    }

    Ok(WriteOutcome::Created)
}

/// Convert a supported file into a structured `ConversionPayload` using the built-in Rust core.
pub fn convert_to_payload(source: &Path) -> Result<ConversionPayload, String> {
    let ext = source
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();

    match ext.as_str() {
        "pdf" => pdf_layout::convert_pdf(source),
        "docx" => office::convert_docx(source).map(ConversionPayload::plain),
        "xlsx" | "xls" | "xlsm" | "ods" => {
            office::convert_spreadsheet(source).map(ConversionPayload::plain)
        }
        "pptx" => office::convert_pptx(source).map(ConversionPayload::plain),
        "csv" => text_html::convert_delimited(source, ',').map(ConversionPayload::plain),
        "tsv" => text_html::convert_delimited(source, '\t').map(ConversionPayload::plain),
        "html" | "htm" => text_html::convert_html(source).map(ConversionPayload::plain),
        "json" => text_html::convert_json(source).map(ConversionPayload::plain),
        "xml" | "svg" => text_html::convert_code_block(source, "xml").map(ConversionPayload::plain),
        "yaml" | "yml" => {
            text_html::convert_code_block(source, "yaml").map(ConversionPayload::plain)
        }
        "toml" => text_html::convert_code_block(source, "toml").map(ConversionPayload::plain),
        "sql" => text_html::convert_code_block(source, "sql").map(ConversionPayload::plain),
        "py" => text_html::convert_code_block(source, "python").map(ConversionPayload::plain),
        "rs" => text_html::convert_code_block(source, "rust").map(ConversionPayload::plain),
        "js" | "jsx" => {
            text_html::convert_code_block(source, "javascript").map(ConversionPayload::plain)
        }
        "ts" | "tsx" => {
            text_html::convert_code_block(source, "typescript").map(ConversionPayload::plain)
        }
        "css" => text_html::convert_code_block(source, "css").map(ConversionPayload::plain),
        "sh" => text_html::convert_code_block(source, "bash").map(ConversionPayload::plain),
        "bat" => text_html::convert_code_block(source, "bat").map(ConversionPayload::plain),
        "ps1" => text_html::convert_code_block(source, "powershell").map(ConversionPayload::plain),
        "txt" | "log" | "rst" | "adoc" | "ini" | "cfg" | "conf" | "env" | "" => {
            read_utf8_text(source).map(ConversionPayload::plain)
        }
        other => Err(format!(
            "Unsupported format '.{other}' for built-in Rust core. Try Native RapidOCR/Docling-ONNX or an optional legacy Python engine."
        )),
    }
}

#[allow(dead_code)]
pub fn convert_to_markdown(source: &Path) -> Result<String, String> {
    convert_to_payload(source).map(|p| p.markdown)
}

pub fn supported_extensions() -> Vec<String> {
    [
        ".txt", ".log", ".csv", ".tsv", ".json", ".xml", ".yaml", ".yml", ".toml", ".html",
        ".htm", ".docx", ".xlsx", ".xls", ".xlsm", ".ods", ".pptx", ".pdf", ".rst", ".adoc",
        ".ini", ".cfg", ".conf", ".py", ".rs", ".js", ".ts", ".css", ".sql", ".sh", ".bat",
        ".ps1",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

pub(crate) fn read_utf8_text(path: &Path) -> Result<String, String> {
    let bytes =
        fs::read(path).map_err(|e| format!("Failed to read {}: {e}", path.display()))?;
    match String::from_utf8(bytes) {
        Ok(text) => Ok(text),
        Err(err) => Ok(String::from_utf8_lossy(err.as_bytes()).into_owned()),
    }
}

pub(crate) fn escape_table_cell(text: &str) -> String {
    text.replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\n', "<br>")
        .replace('|', "\\|")
        .trim()
        .to_string()
}

pub(crate) fn render_markdown_table(rows: &[Vec<String>]) -> String {
    if rows.is_empty() {
        return String::new();
    }
    let width = rows.iter().map(|r| r.len()).max().unwrap_or(0);
    if width == 0 {
        return String::new();
    }

    let mut out = String::new();
    for (idx, row) in rows.iter().enumerate() {
        out.push('|');
        for col in 0..width {
            let cell = row
                .get(col)
                .map(|s| escape_table_cell(s))
                .unwrap_or_default();
            out.push(' ');
            out.push_str(&cell);
            out.push_str(" |");
        }
        out.push('\n');
        if idx == 0 {
            out.push('|');
            for _ in 0..width {
                out.push_str(" --- |");
            }
            out.push('\n');
        }
    }
    out
}

pub(crate) fn collapse_blank_lines(text: &str) -> String {
    let mut result = Vec::new();
    let mut blank_run = 0usize;
    for line in text.lines() {
        let trimmed = line.trim_end();
        if trimmed.is_empty() {
            blank_run += 1;
            if blank_run <= 1 && !result.is_empty() {
                result.push(String::new());
            }
        } else {
            blank_run = 0;
            result.push(trimmed.to_string());
        }
    }
    while result.last().map(|l| l.is_empty()).unwrap_or(false) {
        result.pop();
    }
    if result.is_empty() {
        String::new()
    } else {
        format!("{}\n", result.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn exclusive_write_never_overwrites() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("mdconv_mod_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        let dest = dir.join("existing.md");
        fs::write(&dest, "original\n").unwrap();

        let outcome = write_markdown_exclusive(&dest, "new content").unwrap();
        assert_eq!(outcome, WriteOutcome::SkippedExists);
        assert_eq!(fs::read_to_string(&dest).unwrap(), "original\n");

        let _ = fs::remove_dir_all(&dir);
    }
}
