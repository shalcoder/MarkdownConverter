use calamine::{open_workbook_auto, Data, Reader as CalamineReader};
use flate2::read::ZlibDecoder;
use quick_xml::events::Event;
use quick_xml::Reader;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;
use zip::ZipArchive;

/// Outcome of writing a converted Markdown file exclusively (never overwrites).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteOutcome {
    Created,
    SkippedExists,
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

/// Convert a supported file into Markdown text using the built-in lightweight Rust core.
pub fn convert_to_markdown(source: &Path) -> Result<String, String> {
    let ext = source
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();

    match ext.as_str() {
        "docx" => convert_docx(source),
        "xlsx" | "xls" | "xlsm" | "ods" => convert_spreadsheet(source),
        "pptx" => convert_pptx(source),
        "pdf" => convert_pdf(source),
        "csv" => convert_delimited(source, ','),
        "tsv" => convert_delimited(source, '\t'),
        "html" | "htm" => convert_html(source),
        "json" => convert_json(source),
        "xml" | "svg" => convert_code_block(source, "xml"),
        "yaml" | "yml" => convert_code_block(source, "yaml"),
        "toml" => convert_code_block(source, "toml"),
        "sql" => convert_code_block(source, "sql"),
        "py" => convert_code_block(source, "python"),
        "rs" => convert_code_block(source, "rust"),
        "js" | "jsx" => convert_code_block(source, "javascript"),
        "ts" | "tsx" => convert_code_block(source, "typescript"),
        "css" => convert_code_block(source, "css"),
        "sh" => convert_code_block(source, "bash"),
        "bat" => convert_code_block(source, "bat"),
        "ps1" => convert_code_block(source, "powershell"),
        "txt" | "log" | "rst" | "adoc" | "ini" | "cfg" | "conf" | "env" | "" => {
            read_utf8_text(source)
        }
        other => Err(format!(
            "Unsupported format '.{other}' for built-in Rust core. Select the optional markitdown or docling engine."
        )),
    }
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

fn read_utf8_text(path: &Path) -> Result<String, String> {
    let bytes =
        fs::read(path).map_err(|e| format!("Failed to read {}: {e}", path.display()))?;
    match String::from_utf8(bytes) {
        Ok(text) => Ok(text),
        Err(err) => Ok(String::from_utf8_lossy(err.as_bytes()).into_owned()),
    }
}

fn convert_code_block(path: &Path, lang: &str) -> Result<String, String> {
    let text = read_utf8_text(path)?;
    let fence = if text.contains("```") { "````" } else { "```" };
    Ok(format!("{fence}{lang}\n{}\n{fence}\n", text.trim_end()))
}

fn convert_json(path: &Path) -> Result<String, String> {
    let raw = read_utf8_text(path)?;
    let formatted = match serde_json::from_str::<serde_json::Value>(&raw) {
        Ok(val) => serde_json::to_string_pretty(&val).unwrap_or(raw),
        Err(_) => raw,
    };
    let fence = if formatted.contains("```") {
        "````"
    } else {
        "```"
    };
    Ok(format!("{fence}json\n{}\n{fence}\n", formatted.trim_end()))
}

fn convert_delimited(path: &Path, delimiter: char) -> Result<String, String> {
    let raw = read_utf8_text(path)?;
    let mut rows: Vec<Vec<String>> = Vec::new();
    for line in raw.lines() {
        if line.trim().is_empty() {
            continue;
        }
        rows.push(parse_delimited_line(line, delimiter));
    }
    if rows.is_empty() {
        return Ok(String::new());
    }
    Ok(render_markdown_table(&rows))
}

fn parse_delimited_line(line: &str, delimiter: char) -> Vec<String> {
    let mut fields = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();

    while let Some(ch) = chars.next() {
        if ch == '"' {
            if in_quotes && chars.peek() == Some(&'"') {
                current.push('"');
                chars.next();
            } else {
                in_quotes = !in_quotes;
            }
        } else if ch == delimiter && !in_quotes {
            fields.push(current.trim().to_string());
            current.clear();
        } else {
            current.push(ch);
        }
    }
    fields.push(current.trim().to_string());
    fields
}

fn escape_table_cell(text: &str) -> String {
    text.replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\n', "<br>")
        .replace('|', "\\|")
        .trim()
        .to_string()
}

fn render_markdown_table(rows: &[Vec<String>]) -> String {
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
            let cell = row.get(col).map(|s| escape_table_cell(s)).unwrap_or_default();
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

fn convert_html(path: &Path) -> Result<String, String> {
    let raw = read_utf8_text(path)?;
    Ok(html_to_markdown(&raw))
}

fn html_to_markdown(html: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    let mut in_ignored = false;
    let mut ignored_tag = String::new();
    let mut tag_buf = String::new();
    let mut text_buf = String::new();
    let mut in_pre = false;

    let flush_text = |out: &mut String, buf: &mut String, pre: bool| {
        if buf.is_empty() {
            return;
        }
        let decoded = decode_html_entities(buf);
        if pre {
            out.push_str(&decoded);
        } else {
            let collapsed = decoded.split_whitespace().collect::<Vec<_>>().join(" ");
            if !collapsed.is_empty() {
                if !out.is_empty()
                    && !out.ends_with('\n')
                    && !out.ends_with(' ')
                    && !out.ends_with('#')
                {
                    out.push(' ');
                }
                out.push_str(&collapsed);
            }
        }
        buf.clear();
    };

    for ch in html.chars() {
        if ch == '<' {
            if !in_ignored {
                flush_text(&mut out, &mut text_buf, in_pre);
            } else {
                text_buf.clear();
            }
            in_tag = true;
            tag_buf.clear();
        } else if ch == '>' && in_tag {
            in_tag = false;
            let raw_tag = tag_buf.trim();
            let is_closing = raw_tag.starts_with('/');
            let tag_name = raw_tag
                .trim_start_matches('/')
                .split(|c: char| c.is_whitespace() || c == '/')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();

            if in_ignored {
                if is_closing && tag_name == ignored_tag {
                    in_ignored = false;
                    ignored_tag.clear();
                }
                continue;
            }

            match tag_name.as_str() {
                "script" | "style" | "head" | "noscript" if !is_closing => {
                    in_ignored = true;
                    ignored_tag = tag_name;
                }
                "h1" if !is_closing => ensure_blank_line(&mut out, "# "),
                "h2" if !is_closing => ensure_blank_line(&mut out, "## "),
                "h3" if !is_closing => ensure_blank_line(&mut out, "### "),
                "h4" if !is_closing => ensure_blank_line(&mut out, "#### "),
                "h5" if !is_closing => ensure_blank_line(&mut out, "##### "),
                "h6" if !is_closing => ensure_blank_line(&mut out, "###### "),
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "p" | "div" | "section" | "article"
                | "tr"
                    if is_closing =>
                {
                    if !out.ends_with("\n\n") {
                        out.push_str("\n\n");
                    }
                }
                "br" => out.push('\n'),
                "hr" => ensure_blank_line(&mut out, "---\n\n"),
                "li" if !is_closing => {
                    if !out.is_empty() && !out.ends_with('\n') {
                        out.push('\n');
                    }
                    out.push_str("- ");
                }
                "pre" if !is_closing => {
                    in_pre = true;
                    ensure_blank_line(&mut out, "```\n");
                }
                "pre" if is_closing => {
                    in_pre = false;
                    if !out.ends_with('\n') {
                        out.push('\n');
                    }
                    out.push_str("```\n\n");
                }
                "td" | "th" if is_closing => out.push_str(" | "),
                _ => {}
            }
        } else if in_tag {
            tag_buf.push(ch);
        } else if !in_ignored {
            text_buf.push(ch);
        }
    }
    if !in_ignored {
        flush_text(&mut out, &mut text_buf, in_pre);
    }

    collapse_blank_lines(&out)
}

fn ensure_blank_line(out: &mut String, prefix: &str) {
    if !out.is_empty() && !out.ends_with("\n\n") {
        if !out.ends_with('\n') {
            out.push_str("\n\n");
        } else {
            out.push('\n');
        }
    }
    out.push_str(prefix);
}

fn decode_html_entities(input: &str) -> String {
    input
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&nbsp;", " ")
}

fn collapse_blank_lines(text: &str) -> String {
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

fn convert_docx(path: &Path) -> Result<String, String> {
    let file = File::open(path).map_err(|e| format!("Failed to open DOCX {}: {e}", path.display()))?;
    let mut archive =
        ZipArchive::new(file).map_err(|e| format!("Invalid DOCX archive {}: {e}", path.display()))?;

    let mut xml = String::new();
    archive
        .by_name("word/document.xml")
        .map_err(|e| format!("Missing word/document.xml in DOCX: {e}"))?
        .read_to_string(&mut xml)
        .map_err(|e| format!("Failed to read word/document.xml: {e}"))?;

    parse_docx_document_xml(&xml)
}

fn parse_docx_document_xml(xml: &str) -> Result<String, String> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();

    let mut blocks: Vec<String> = Vec::new();
    let mut in_table = false;
    let mut table_rows: Vec<Vec<String>> = Vec::new();
    let mut current_row: Vec<String> = Vec::new();
    let mut current_cell_parts: Vec<String> = Vec::new();
    let mut in_cell = false;

    let mut in_p = false;
    let mut in_text = false;
    let mut in_run = false;
    let mut run_bold = false;
    let mut run_italic = false;
    let mut p_text = String::new();
    let mut p_heading: Option<usize> = None;
    let mut p_is_list = false;
    let mut in_p_pr = false;
    let mut in_r_pr = false;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => match e.local_name().as_ref() {
                b"tbl" => {
                    in_table = true;
                    table_rows.clear();
                }
                b"tr" if in_table => current_row.clear(),
                b"tc" if in_table => {
                    in_cell = true;
                    current_cell_parts.clear();
                }
                b"p" => {
                    in_p = true;
                    p_text.clear();
                    p_heading = None;
                    p_is_list = false;
                }
                b"pPr" if in_p => in_p_pr = true,
                b"pStyle" if in_p_pr => {
                    for attr in e.attributes().flatten() {
                        if attr.key.local_name().as_ref() == b"val" {
                            if let Ok(val) = attr.unescape_value() {
                                p_heading = parse_docx_heading_level(&val);
                            }
                        }
                    }
                }
                b"numPr" if in_p_pr => p_is_list = true,
                b"r" if in_p => {
                    in_run = true;
                    run_bold = false;
                    run_italic = false;
                }
                b"rPr" if in_run => in_r_pr = true,
                b"b" if in_r_pr => run_bold = attr_is_enabled(&e),
                b"i" if in_r_pr => run_italic = attr_is_enabled(&e),
                b"t" if in_p => in_text = true,
                _ => {}
            },
            Ok(Event::Empty(e)) => match e.local_name().as_ref() {
                b"pStyle" if in_p_pr => {
                    for attr in e.attributes().flatten() {
                        if attr.key.local_name().as_ref() == b"val" {
                            if let Ok(val) = attr.unescape_value() {
                                p_heading = parse_docx_heading_level(&val);
                            }
                        }
                    }
                }
                b"numPr" if in_p_pr => p_is_list = true,
                b"b" if in_r_pr => run_bold = attr_is_enabled(&e),
                b"i" if in_r_pr => run_italic = attr_is_enabled(&e),
                b"tab" if in_p => p_text.push('\t'),
                b"br" | b"cr" if in_p => p_text.push('\n'),
                _ => {}
            },
            Ok(Event::Text(e)) if in_text => {
                let raw = e
                    .unescape()
                    .map_err(|err| format!("DOCX XML text decode error: {err}"))?;
                if !raw.is_empty() {
                    if run_bold && run_italic {
                        p_text.push_str(&format!("***{raw}***"));
                    } else if run_bold {
                        p_text.push_str(&format!("**{raw}**"));
                    } else if run_italic {
                        p_text.push_str(&format!("*{raw}*"));
                    } else {
                        p_text.push_str(&raw);
                    }
                }
            }
            Ok(Event::End(e)) => match e.local_name().as_ref() {
                b"t" => in_text = false,
                b"rPr" => in_r_pr = false,
                b"r" => {
                    in_run = false;
                    run_bold = false;
                    run_italic = false;
                }
                b"pPr" => in_p_pr = false,
                b"p" if in_p => {
                    in_p = false;
                    let trimmed = p_text.trim();
                    if in_cell {
                        if !trimmed.is_empty() {
                            current_cell_parts.push(trimmed.to_string());
                        }
                    } else if !trimmed.is_empty() {
                        if let Some(level) = p_heading {
                            let hashes = "#".repeat(level);
                            blocks.push(format!("{hashes} {trimmed}"));
                        } else if p_is_list {
                            blocks.push(format!("- {trimmed}"));
                        } else {
                            blocks.push(trimmed.to_string());
                        }
                    }
                    p_text.clear();
                }
                b"tc" if in_cell => {
                    in_cell = false;
                    current_row.push(current_cell_parts.join("\n"));
                }
                b"tr" if in_table => {
                    if !current_row.is_empty() {
                        table_rows.push(current_row.clone());
                    }
                    current_row.clear();
                }
                b"tbl" if in_table => {
                    in_table = false;
                    if !table_rows.is_empty() {
                        blocks.push(render_markdown_table(&table_rows).trim_end().to_string());
                    }
                    table_rows.clear();
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(err) => return Err(format!("Failed to parse DOCX XML: {err}")),
            _ => {}
        }
        buf.clear();
    }

    if blocks.is_empty() {
        return Ok(String::new());
    }
    Ok(format!("{}\n", blocks.join("\n\n")))
}

fn attr_is_enabled(e: &quick_xml::events::BytesStart<'_>) -> bool {
    for attr in e.attributes().flatten() {
        if attr.key.local_name().as_ref() == b"val" {
            if let Ok(val) = attr.unescape_value() {
                let low = val.to_ascii_lowercase();
                return low != "0" && low != "false" && low != "off" && low != "none";
            }
        }
    }
    true
}

fn parse_docx_heading_level(style: &str) -> Option<usize> {
    let low = style.to_ascii_lowercase();
    if low == "title" {
        return Some(1);
    }
    if low == "subtitle" {
        return Some(2);
    }
    if let Some(rest) = low.strip_prefix("heading") {
        let num = rest.trim().parse::<usize>().ok()?;
        if (1..=6).contains(&num) {
            return Some(num);
        }
    }
    None
}

fn convert_spreadsheet(path: &Path) -> Result<String, String> {
    let mut workbook = open_workbook_auto(path)
        .map_err(|e| format!("Failed to open spreadsheet {}: {e}", path.display()))?;
    let sheet_names = workbook.sheet_names();
    if sheet_names.is_empty() {
        return Ok(String::new());
    }

    let mut sections = Vec::new();
    for name in sheet_names {
        let range = workbook
            .worksheet_range(&name)
            .map_err(|e| format!("Failed to read sheet '{name}': {e}"))?;

        let mut rows: Vec<Vec<String>> = Vec::new();
        for row in range.rows() {
            let formatted: Vec<String> = row.iter().map(format_excel_cell).collect();
            if formatted.iter().any(|c| !c.trim().is_empty()) {
                rows.push(formatted);
            }
        }

        if rows.is_empty() {
            sections.push(format!("## {name}\n\n*(Empty sheet)*"));
        } else {
            let table = render_markdown_table(&rows);
            sections.push(format!("## {name}\n\n{}", table.trim_end()));
        }
    }

    Ok(format!("{}\n", sections.join("\n\n")))
}

fn format_excel_cell(cell: &Data) -> String {
    match cell {
        Data::Empty => String::new(),
        Data::String(s) => s.clone(),
        Data::Int(i) => i.to_string(),
        Data::Float(f) => {
            if f.fract() == 0.0 && f.abs() < 1e15 {
                format!("{f:.0}")
            } else {
                f.to_string()
            }
        }
        Data::Bool(b) => b.to_string(),
        other => other.to_string(),
    }
}

fn convert_pptx(path: &Path) -> Result<String, String> {
    let file = File::open(path).map_err(|e| format!("Failed to open PPTX {}: {e}", path.display()))?;
    let mut archive =
        ZipArchive::new(file).map_err(|e| format!("Invalid PPTX archive {}: {e}", path.display()))?;

    let mut slides: Vec<(usize, String)> = archive
        .file_names()
        .filter_map(|name| {
            let num = parse_slide_number(name)?;
            Some((num, name.to_string()))
        })
        .collect();
    slides.sort_by_key(|(num, _)| *num);

    if slides.is_empty() {
        return Err("No slide XML entries found in PPTX archive".to_string());
    }

    let mut sections = Vec::new();
    for (num, name) in slides {
        let mut xml = String::new();
        archive
            .by_name(&name)
            .map_err(|e| format!("Failed to open {name}: {e}"))?
            .read_to_string(&mut xml)
            .map_err(|e| format!("Failed to read {name}: {e}"))?;

        let body = parse_pptx_slide_xml(&xml)?;
        if body.is_empty() {
            sections.push(format!("## Slide {num}\n\n*(No text content)*"));
        } else {
            sections.push(format!("## Slide {num}\n\n{body}"));
        }
    }

    Ok(format!("{}\n", sections.join("\n\n")))
}

fn parse_slide_number(entry_name: &str) -> Option<usize> {
    let normalized = entry_name.replace('\\', "/");
    let rest = normalized.strip_prefix("ppt/slides/slide")?;
    let digits = rest.strip_suffix(".xml")?;
    digits.parse::<usize>().ok()
}

fn parse_pptx_slide_xml(xml: &str) -> Result<String, String> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();

    let mut blocks: Vec<String> = Vec::new();
    let mut in_table = false;
    let mut table_rows: Vec<Vec<String>> = Vec::new();
    let mut current_row: Vec<String> = Vec::new();
    let mut current_cell_parts: Vec<String> = Vec::new();
    let mut in_cell = false;

    let mut in_p = false;
    let mut in_text = false;
    let mut p_text = String::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => match e.local_name().as_ref() {
                b"tbl" => {
                    in_table = true;
                    table_rows.clear();
                }
                b"tr" if in_table => current_row.clear(),
                b"tc" if in_table => {
                    in_cell = true;
                    current_cell_parts.clear();
                }
                b"p" => {
                    in_p = true;
                    p_text.clear();
                }
                b"t" if in_p => in_text = true,
                _ => {}
            },
            Ok(Event::Empty(e)) => {
                if e.local_name().as_ref() == b"br" && in_p {
                    p_text.push('\n');
                }
            }
            Ok(Event::Text(e)) if in_text => {
                let raw = e
                    .unescape()
                    .map_err(|err| format!("PPTX XML text decode error: {err}"))?;
                p_text.push_str(&raw);
            }
            Ok(Event::End(e)) => match e.local_name().as_ref() {
                b"t" => in_text = false,
                b"p" if in_p => {
                    in_p = false;
                    let trimmed = p_text.trim();
                    if in_cell {
                        if !trimmed.is_empty() {
                            current_cell_parts.push(trimmed.to_string());
                        }
                    } else if !trimmed.is_empty() {
                        blocks.push(trimmed.to_string());
                    }
                    p_text.clear();
                }
                b"tc" if in_cell => {
                    in_cell = false;
                    current_row.push(current_cell_parts.join("\n"));
                }
                b"tr" if in_table => {
                    if !current_row.is_empty() {
                        table_rows.push(current_row.clone());
                    }
                    current_row.clear();
                }
                b"tbl" if in_table => {
                    in_table = false;
                    if !table_rows.is_empty() {
                        blocks.push(render_markdown_table(&table_rows).trim_end().to_string());
                    }
                    table_rows.clear();
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(err) => return Err(format!("Failed to parse PPTX XML: {err}")),
            _ => {}
        }
        buf.clear();
    }

    Ok(blocks.join("\n\n"))
}

/// Lightweight pure-Rust PDF text extractor.
/// Handles uncompressed and FlateDecode content streams with literal/hex text strings.
/// Returns a clear error for encrypted, scanned/image-only, or unsupported-encoding PDFs.
fn convert_pdf(path: &Path) -> Result<String, String> {
    let data = fs::read(path).map_err(|e| format!("Failed to read PDF {}: {e}", path.display()))?;
    extract_pdf_text(&data)
}

fn extract_pdf_text(data: &[u8]) -> Result<String, String> {
    if !data.starts_with(b"%PDF-") {
        return Err("File does not have a valid PDF header (%PDF-).".to_string());
    }
    if find_subslice(data, b"/Encrypt").is_some() {
        return Err(
            "Encrypted PDF detected. Decrypt the file or switch to the optional markitdown/docling engine."
                .to_string(),
        );
    }

    let mut extracted_chunks: Vec<String> = Vec::new();
    let mut cursor = 0usize;

    while let Some(stream_pos) = find_subslice(&data[cursor..], b"stream") {
        let abs_stream_kw = cursor + stream_pos;
        let dict_start = abs_stream_kw.saturating_sub(512);
        let dict_slice = &data[dict_start..abs_stream_kw];
        let is_flate = find_subslice(dict_slice, b"/FlateDecode").is_some();

        let mut content_start = abs_stream_kw + b"stream".len();
        if data.get(content_start) == Some(&b'\r') && data.get(content_start + 1) == Some(&b'\n') {
            content_start += 2;
        } else if data.get(content_start) == Some(&b'\n')
            || data.get(content_start) == Some(&b'\r')
        {
            content_start += 1;
        } else {
            // False positive match of "stream" inside binary data/text.
            cursor = abs_stream_kw + b"stream".len();
            continue;
        }

        let Some(end_rel) = find_subslice(&data[content_start..], b"endstream") else {
            break;
        };
        let mut content_end = content_start + end_rel;
        while content_end > content_start
            && matches!(data[content_end - 1], b'\n' | b'\r')
        {
            content_end -= 1;
        }

        let raw_stream = &data[content_start..content_end];
        let decoded_buf: Vec<u8>;
        let content_bytes: &[u8] = if is_flate {
            match decompress_zlib(raw_stream) {
                Ok(buf) => {
                    decoded_buf = buf;
                    &decoded_buf
                }
                Err(_) => {
                    cursor = content_start + end_rel + b"endstream".len();
                    continue;
                }
            }
        } else {
            raw_stream
        };

        let text = extract_text_from_pdf_stream(content_bytes);
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            extracted_chunks.push(trimmed.to_string());
        }

        cursor = content_start + end_rel + b"endstream".len();
    }

    let combined = collapse_blank_lines(&extracted_chunks.join("\n\n"));
    if combined.trim().is_empty() {
        return Err(
            "No extractable text found in PDF (it may be scanned/image-only or use custom font encodings). Switch to the optional markitdown or docling engine."
                .to_string(),
        );
    }
    Ok(combined)
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn decompress_zlib(data: &[u8]) -> Result<Vec<u8>, std::io::Error> {
    let mut decoder = ZlibDecoder::new(data);
    let mut out = Vec::new();
    decoder.read_to_end(&mut out)?;
    Ok(out)
}

fn extract_text_from_pdf_stream(stream: &[u8]) -> String {
    let mut out = String::new();
    let mut i = 0usize;
    let mut in_text_object = false;
    let mut pending_strings: Vec<String> = Vec::new();
    let mut in_array = false;

    while i < stream.len() {
        let b = stream[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        // Comment
        if b == b'%' {
            while i < stream.len() && stream[i] != b'\n' && stream[i] != b'\r' {
                i += 1;
            }
            continue;
        }
        if !in_text_object {
            if stream[i..].starts_with(b"BT")
                && is_pdf_delim_after(stream, i + 2)
                && is_pdf_delim_before(stream, i)
            {
                in_text_object = true;
                pending_strings.clear();
                in_array = false;
                i += 2;
                continue;
            }
            i += 1;
            continue;
        }

        // Inside BT..ET
        if b == b'(' {
            let (s, next) = parse_pdf_literal_string(stream, i);
            pending_strings.push(s);
            i = next;
        } else if b == b'<' && stream.get(i + 1) != Some(&b'<') {
            let (s, next) = parse_pdf_hex_string(stream, i);
            pending_strings.push(s);
            i = next;
        } else if b == b'[' {
            in_array = true;
            pending_strings.clear();
            i += 1;
        } else if b == b']' {
            in_array = false;
            i += 1;
        } else if b == b'-' || b == b'+' || b.is_ascii_digit() || b == b'.' {
            // Track large negative kerning inside TJ arrays as a word space.
            let start = i;
            while i < stream.len()
                && (stream[i].is_ascii_digit()
                    || matches!(stream[i], b'-' | b'+' | b'.'))
            {
                i += 1;
            }
            if in_array {
                if let Ok(num_str) = std::str::from_utf8(&stream[start..i]) {
                    if let Ok(val) = num_str.parse::<f64>() {
                        if val < -120.0 {
                            pending_strings.push(" ".to_string());
                        }
                    }
                }
            }
        } else if b == b'\'' || b == b'"' {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            for s in pending_strings.drain(..) {
                out.push_str(&s);
            }
            i += 1;
        } else {
            let start = i;
            while i < stream.len()
                && !stream[i].is_ascii_whitespace()
                && !matches!(stream[i], b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'/' | b'%')
            {
                i += 1;
            }
            if i == start {
                i += 1;
                continue;
            }
            let op = &stream[start..i];
            match op {
                b"ET" => {
                    if !out.is_empty() && !out.ends_with('\n') {
                        out.push('\n');
                    }
                    in_text_object = false;
                    pending_strings.clear();
                }
                b"Tj" | b"TJ" => {
                    for s in pending_strings.drain(..) {
                        out.push_str(&s);
                    }
                }
                b"T*" | b"Td" | b"TD" | b"Tm" => {
                    if !out.is_empty() && !out.ends_with('\n') {
                        out.push('\n');
                    }
                    pending_strings.clear();
                }
                _ => {
                    if !in_array {
                        pending_strings.clear();
                    }
                }
            }
        }
    }

    out
}

fn is_pdf_delim_before(stream: &[u8], idx: usize) -> bool {
    idx == 0 || stream[idx - 1].is_ascii_whitespace() || matches!(stream[idx - 1], b'/' | b']' | b'>')
}

fn is_pdf_delim_after(stream: &[u8], idx: usize) -> bool {
    idx >= stream.len() || stream[idx].is_ascii_whitespace() || matches!(stream[idx], b'(' | b'<' | b'[' | b'/')
}

fn parse_pdf_literal_string(stream: &[u8], start: usize) -> (String, usize) {
    let mut i = start + 1;
    let mut depth = 1usize;
    let mut bytes = Vec::new();

    while i < stream.len() && depth > 0 {
        let b = stream[i];
        if b == b'\\' && i + 1 < stream.len() {
            i += 1;
            match stream[i] {
                b'n' => bytes.push(b'\n'),
                b'r' => bytes.push(b'\r'),
                b't' => bytes.push(b'\t'),
                b'b' => bytes.push(0x08),
                b'f' => bytes.push(0x0C),
                b'(' => bytes.push(b'('),
                b')' => bytes.push(b')'),
                b'\\' => bytes.push(b'\\'),
                b'\r' => {
                    if stream.get(i + 1) == Some(&b'\n') {
                        i += 1;
                    }
                }
                b'\n' => {}
                d if (b'0'..=b'7').contains(&d) => {
                    let mut val = (d - b'0') as u16;
                    for _ in 0..2 {
                        if let Some(&next) = stream.get(i + 1) {
                            if (b'0'..=b'7').contains(&next) {
                                val = val * 8 + (next - b'0') as u16;
                                i += 1;
                            } else {
                                break;
                            }
                        }
                    }
                    bytes.push((val & 0xFF) as u8);
                }
                other => bytes.push(other),
            }
            i += 1;
        } else if b == b'(' {
            depth += 1;
            bytes.push(b);
            i += 1;
        } else if b == b')' {
            depth -= 1;
            if depth > 0 {
                bytes.push(b);
            }
            i += 1;
        } else {
            bytes.push(b);
            i += 1;
        }
    }

    (pdf_bytes_to_string(&bytes), i)
}

fn parse_pdf_hex_string(stream: &[u8], start: usize) -> (String, usize) {
    let mut i = start + 1;
    let mut hex = Vec::new();
    while i < stream.len() && stream[i] != b'>' {
        if !stream[i].is_ascii_whitespace() {
            hex.push(stream[i]);
        }
        i += 1;
    }
    if i < stream.len() && stream[i] == b'>' {
        i += 1;
    }
    if hex.len() % 2 == 1 {
        hex.push(b'0');
    }

    let mut bytes = Vec::with_capacity(hex.len() / 2);
    for pair in hex.chunks_exact(2) {
        if let (Some(hi), Some(lo)) = (hex_val(pair[0]), hex_val(pair[1])) {
            bytes.push((hi << 4) | lo);
        }
    }

    (pdf_bytes_to_string(&bytes), i)
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(10 + b - b'a'),
        b'A'..=b'F' => Some(10 + b - b'A'),
        _ => None,
    }
}

fn pdf_bytes_to_string(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let utf16: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&utf16);
    }
    // PDFDocEncoding / Latin-1 fallback for ASCII + common printable bytes.
    bytes.iter().map(|&b| b as char).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_file(name: &str, content: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("mdconv_conv_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        fs::write(&path, content).unwrap();
        path
    }

    #[test]
    fn exclusive_write_never_overwrites() {
        let dest = make_temp_file("existing.md", "original\n");
        let outcome = write_markdown_exclusive(&dest, "new content").unwrap();
        assert_eq!(outcome, WriteOutcome::SkippedExists);
        assert_eq!(fs::read_to_string(&dest).unwrap(), "original\n");
        let _ = fs::remove_dir_all(dest.parent().unwrap());
    }

    #[test]
    fn csv_and_html_conversion() {
        let csv_path = make_temp_file("data.csv", "Name,Role\nAda,Engineer\nBob,\"PM, Lead\"\n");
        let md = convert_to_markdown(&csv_path).unwrap();
        assert!(md.contains("| Name | Role |"));
        assert!(md.contains("| Ada | Engineer |"));
        assert!(md.contains("| Bob | PM, Lead |"));
        let _ = fs::remove_dir_all(csv_path.parent().unwrap());

        let html = "<html><head><title>x</title></head><body><h1>Title</h1><p>Hello &amp; welcome.</p><ul><li>One</li><li>Two</li></ul></body></html>";
        let html_md = html_to_markdown(html);
        assert!(html_md.contains("# Title"));
        assert!(html_md.contains("Hello & welcome."));
        assert!(html_md.contains("- One"));
        assert!(html_md.contains("- Two"));
    }

    #[test]
    fn docx_xml_parses_headings_lists_and_tables() {
        let xml = r#"
        <w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
          <w:body>
            <w:p>
              <w:pPr><w:pStyle w:val="Heading1"/></w:pPr>
              <w:r><w:t>Report</w:t></w:r>
            </w:p>
            <w:p>
              <w:pPr><w:numPr><w:ilvl w:val="0"/></w:numPr></w:pPr>
              <w:r><w:t>Bullet item</w:t></w:r>
            </w:p>
            <w:tbl>
              <w:tr>
                <w:tc><w:p><w:r><w:t>Col A</w:t></w:r></w:p></w:tc>
                <w:tc><w:p><w:r><w:t>Col B</w:t></w:r></w:p></w:tc>
              </w:tr>
              <w:tr>
                <w:tc><w:p><w:r><w:t>1</w:t></w:r></w:p></w:tc>
                <w:tc><w:p><w:r><w:t>2</w:t></w:r></w:p></w:tc>
              </w:tr>
            </w:tbl>
          </w:body>
        </w:document>"#;

        let md = parse_docx_document_xml(xml).unwrap();
        assert!(md.contains("# Report"));
        assert!(md.contains("- Bullet item"));
        assert!(md.contains("| Col A | Col B |"));
        assert!(md.contains("| 1 | 2 |"));
    }

    #[test]
    fn pptx_slide_ordering_and_parsing() {
        assert_eq!(parse_slide_number("ppt/slides/slide1.xml"), Some(1));
        assert_eq!(parse_slide_number("ppt/slides/slide12.xml"), Some(12));
        assert_eq!(parse_slide_number("ppt/slides/_rels/slide1.xml.rels"), None);

        let xml = r#"
        <p:sld xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"
               xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
          <p:cSld><p:spTree><p:sp><p:txBody>
            <a:p><a:r><a:t>Hello Slide</a:t></a:r></a:p>
          </p:txBody></p:sp></p:spTree></p:cSld>
        </p:sld>"#;
        let text = parse_pptx_slide_xml(xml).unwrap();
        assert_eq!(text, "Hello Slide");
    }

    #[test]
    fn pdf_extracts_basic_text_and_rejects_encrypted() {
        let simple_pdf = b"%PDF-1.4\n1 0 obj\n<< /Length 44 >>\nstream\nBT /F1 12 Tf (Hello PDF) Tj ET\nendstream\nendobj\n%%EOF";
        let md = extract_pdf_text(simple_pdf).unwrap();
        assert!(md.contains("Hello PDF"));

        let encrypted_pdf = b"%PDF-1.4\n1 0 obj\n<< /Encrypt 2 0 R >>\nendobj\n%%EOF";
        let err = extract_pdf_text(encrypted_pdf).unwrap_err();
        assert!(err.to_lowercase().contains("encrypted"));
    }
}
