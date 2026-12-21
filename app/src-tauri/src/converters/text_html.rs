use std::path::Path;

use super::{collapse_blank_lines, read_utf8_text, render_markdown_table};

pub fn convert_code_block(path: &Path, lang: &str) -> Result<String, String> {
    let text = read_utf8_text(path)?;
    let fence = if text.contains("```") { "````" } else { "```" };
    Ok(format!("{fence}{lang}\n{}\n{fence}\n", text.trim_end()))
}

pub fn convert_json(path: &Path) -> Result<String, String> {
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

pub fn convert_delimited(path: &Path, delimiter: char) -> Result<String, String> {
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

pub fn convert_html(path: &Path) -> Result<String, String> {
    let raw = read_utf8_text(path)?;
    Ok(html_to_markdown(&raw))
}

enum ListKind {
    Unordered,
    Ordered(usize),
}

struct HtmlTable {
    rows: Vec<Vec<String>>,
    current_row: Vec<String>,
    current_cell: String,
    in_cell: bool,
}

impl HtmlTable {
    fn new() -> Self {
        Self {
            rows: Vec::new(),
            current_row: Vec::new(),
            current_cell: String::new(),
            in_cell: false,
        }
    }
}

pub fn html_to_markdown(html: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    let mut in_ignored = false;
    let mut ignored_tag = String::new();
    let mut tag_buf = String::new();
    let mut text_buf = String::new();

    let mut in_pre = false;
    let mut in_code = false;
    let mut blockquote_depth = 0usize;
    let mut list_stack: Vec<ListKind> = Vec::new();

    // Link buffering: supports `<a href="...">label</a>` -> `[label](url)`
    let mut link_href: Option<String> = None;
    let mut link_text = String::new();

    // Table buffering
    let mut table_stack: Vec<HtmlTable> = Vec::new();

    let flush_text = |out: &mut String,
                      buf: &mut String,
                      pre: bool,
                      in_link: bool,
                      link_text: &mut String,
                      table_stack: &mut [HtmlTable]| {
        if buf.is_empty() {
            return;
        }
        let decoded = decode_html_entities(buf);
        buf.clear();

        let formatted = if pre {
            decoded
        } else {
            let collapsed = decoded.split_whitespace().collect::<Vec<_>>().join(" ");
            if collapsed.is_empty() {
                return;
            }
            collapsed
        };

        if in_link {
            if !pre && !link_text.is_empty() && !link_text.ends_with(' ') {
                link_text.push(' ');
            }
            link_text.push_str(&formatted);
            return;
        }

        if let Some(tbl) = table_stack.last_mut() {
            if tbl.in_cell {
                if !pre
                    && !tbl.current_cell.is_empty()
                    && !tbl.current_cell.ends_with([' ', '\n'])
                {
                    tbl.current_cell.push(' ');
                }
                tbl.current_cell.push_str(&formatted);
            }
            return;
        }

        if pre {
            out.push_str(&formatted);
        } else {
            if !out.is_empty()
                && !out.ends_with(['\n', ' ', '#', '*', '`', '>'])
                && !out.ends_with('[')
            {
                out.push(' ');
            }
            out.push_str(&formatted);
        }
    };

    let push_inline = |token: &str,
                       out: &mut String,
                       in_link: bool,
                       link_text: &mut String,
                       table_stack: &mut [HtmlTable]| {
        if in_link {
            link_text.push_str(token);
        } else if let Some(tbl) = table_stack.last_mut() {
            if tbl.in_cell {
                tbl.current_cell.push_str(token);
            }
        } else {
            out.push_str(token);
        }
    };

    let mut chars = html.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '<' {
            if !in_ignored {
                flush_text(
                    &mut out,
                    &mut text_buf,
                    in_pre,
                    link_href.is_some(),
                    &mut link_text,
                    &mut table_stack,
                );
            } else {
                text_buf.clear();
            }
            // Skip HTML comments `<!-- ... -->`
            if chars.peek() == Some(&'!') {
                let mut look = String::new();
                for _ in 0..3 {
                    if let Some(c) = chars.next() {
                        look.push(c);
                    }
                }
                if look == "!--" {
                    let mut tail = String::new();
                    for c in chars.by_ref() {
                        tail.push(c);
                        if tail.ends_with("-->") {
                            break;
                        }
                        if tail.len() > 3 {
                            tail.remove(0);
                        }
                    }
                    continue;
                }
                in_tag = true;
                tag_buf = look;
                continue;
            }
            in_tag = true;
            tag_buf.clear();
        } else if ch == '>' && in_tag {
            in_tag = false;
            let raw_tag = tag_buf.trim();
            let is_closing = raw_tag.starts_with('/');
            let is_self_closing = raw_tag.ends_with('/');
            let clean_tag = raw_tag.trim_start_matches('/').trim_end_matches('/');
            let tag_name = clean_tag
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
                "script" | "style" | "head" | "noscript" if !is_closing && !is_self_closing => {
                    in_ignored = true;
                    ignored_tag = tag_name;
                }
                "table" if !is_closing => {
                    table_stack.push(HtmlTable::new());
                }
                "table" if is_closing => {
                    if let Some(mut tbl) = table_stack.pop() {
                        if tbl.in_cell {
                            tbl.current_row.push(tbl.current_cell.trim().to_string());
                            tbl.current_cell.clear();
                        }
                        if !tbl.current_row.is_empty() {
                            tbl.rows.push(tbl.current_row);
                        }
                        let rendered = render_markdown_table(&tbl.rows);
                        if !rendered.is_empty() {
                            if let Some(parent) = table_stack.last_mut() {
                                parent.current_cell.push_str(rendered.trim_end());
                            } else {
                                ensure_blank_line(&mut out, "");
                                out.push_str(rendered.trim_end());
                                out.push_str("\n\n");
                            }
                        }
                    }
                }
                "tr" if !is_closing => {
                    if let Some(tbl) = table_stack.last_mut() {
                        tbl.current_row.clear();
                    }
                }
                "tr" if is_closing => {
                    if let Some(tbl) = table_stack.last_mut() {
                        if tbl.in_cell {
                            tbl.current_row.push(tbl.current_cell.trim().to_string());
                            tbl.current_cell.clear();
                            tbl.in_cell = false;
                        }
                        if !tbl.current_row.is_empty() {
                            tbl.rows.push(tbl.current_row.clone());
                            tbl.current_row.clear();
                        }
                    }
                }
                "td" | "th" if !is_closing => {
                    if let Some(tbl) = table_stack.last_mut() {
                        tbl.in_cell = true;
                        tbl.current_cell.clear();
                    }
                }
                "td" | "th" if is_closing => {
                    if let Some(tbl) = table_stack.last_mut() {
                        tbl.in_cell = false;
                        tbl.current_row.push(tbl.current_cell.trim().to_string());
                        tbl.current_cell.clear();
                    }
                }
                "a" if !is_closing => {
                    if let Some(href) = extract_html_attr(clean_tag, "href") {
                        let decoded_href = decode_html_entities(&href);
                        if !decoded_href.trim().is_empty() {
                            link_href = Some(decoded_href.trim().to_string());
                            link_text.clear();
                        }
                    }
                }
                "a" if is_closing => {
                    if let Some(href) = link_href.take() {
                        let label = link_text.trim();
                        let md_link = if label.is_empty() {
                            href
                        } else {
                            format!("[{label}]({href})")
                        };
                        link_text.clear();
                        if let Some(tbl) = table_stack.last_mut() {
                            if tbl.in_cell {
                                if !tbl.current_cell.is_empty()
                                    && !tbl.current_cell.ends_with([' ', '\n'])
                                {
                                    tbl.current_cell.push(' ');
                                }
                                tbl.current_cell.push_str(&md_link);
                            }
                        } else {
                            if !out.is_empty() && !out.ends_with(['\n', ' ', '(']) {
                                out.push(' ');
                            }
                            out.push_str(&md_link);
                        }
                    }
                }
                "strong" | "b" => {
                    push_inline("**", &mut out, link_href.is_some(), &mut link_text, &mut table_stack);
                }
                "em" | "i" => {
                    push_inline("*", &mut out, link_href.is_some(), &mut link_text, &mut table_stack);
                }
                "code" if !in_pre => {
                    in_code = !is_closing;
                    push_inline("`", &mut out, link_href.is_some(), &mut link_text, &mut table_stack);
                }
                "pre" if !is_closing => {
                    in_pre = true;
                    if table_stack.is_empty() {
                        ensure_blank_line(&mut out, "```\n");
                    }
                }
                "pre" if is_closing => {
                    in_pre = false;
                    if table_stack.is_empty() {
                        if !out.ends_with('\n') {
                            out.push('\n');
                        }
                        out.push_str("```\n\n");
                    }
                }
                "blockquote" if !is_closing => {
                    blockquote_depth += 1;
                    if table_stack.is_empty() {
                        ensure_blank_line(&mut out, &"> ".repeat(blockquote_depth));
                    }
                }
                "blockquote" if is_closing => {
                    blockquote_depth = blockquote_depth.saturating_sub(1);
                    if table_stack.is_empty() && !out.ends_with("\n\n") {
                        out.push_str("\n\n");
                    }
                }
                "ul" if !is_closing => list_stack.push(ListKind::Unordered),
                "ol" if !is_closing => list_stack.push(ListKind::Ordered(1)),
                "ul" | "ol" if is_closing => {
                    list_stack.pop();
                    if list_stack.is_empty() && table_stack.is_empty() && !out.ends_with("\n\n") {
                        out.push_str("\n\n");
                    }
                }
                "li" if !is_closing => {
                    if table_stack.is_empty() {
                        if !out.is_empty() && !out.ends_with('\n') {
                            out.push('\n');
                        }
                        let indent = "  ".repeat(list_stack.len().saturating_sub(1));
                        let marker = match list_stack.last_mut() {
                            Some(ListKind::Ordered(n)) => {
                                let cur = *n;
                                *n += 1;
                                format!("{cur}. ")
                            }
                            _ => "- ".to_string(),
                        };
                        out.push_str(&indent);
                        out.push_str(&marker);
                    }
                }
                "h1" if !is_closing && table_stack.is_empty() => ensure_blank_line(&mut out, "# "),
                "h2" if !is_closing && table_stack.is_empty() => ensure_blank_line(&mut out, "## "),
                "h3" if !is_closing && table_stack.is_empty() => ensure_blank_line(&mut out, "### "),
                "h4" if !is_closing && table_stack.is_empty() => ensure_blank_line(&mut out, "#### "),
                "h5" if !is_closing && table_stack.is_empty() => ensure_blank_line(&mut out, "##### "),
                "h6" if !is_closing && table_stack.is_empty() => ensure_blank_line(&mut out, "###### "),
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "p" | "div" | "section" | "article"
                    if is_closing =>
                {
                    if let Some(tbl) = table_stack.last_mut() {
                        if tbl.in_cell && !tbl.current_cell.is_empty() && !tbl.current_cell.ends_with('\n') {
                            tbl.current_cell.push('\n');
                        }
                    } else if blockquote_depth > 0 && tag_name == "p" {
                        if !out.ends_with('\n') {
                            out.push('\n');
                        }
                    } else if !out.ends_with("\n\n") {
                        out.push_str("\n\n");
                    }
                }
                "p" if !is_closing && blockquote_depth > 0 && table_stack.is_empty() => {
                    if !out.is_empty() && !out.ends_with("> ") {
                        if !out.ends_with('\n') {
                            out.push('\n');
                        }
                        out.push_str(&"> ".repeat(blockquote_depth));
                    }
                }
                "br" => {
                    if let Some(tbl) = table_stack.last_mut() {
                        if tbl.in_cell {
                            tbl.current_cell.push('\n');
                        }
                    } else if !in_code {
                        out.push('\n');
                        if blockquote_depth > 0 {
                            out.push_str(&"> ".repeat(blockquote_depth));
                        }
                    }
                }
                "hr" if table_stack.is_empty() => ensure_blank_line(&mut out, "---\n\n"),
                _ => {}
            }
        } else if in_tag {
            tag_buf.push(ch);
        } else if !in_ignored {
            text_buf.push(ch);
        }
    }

    if !in_ignored {
        flush_text(
            &mut out,
            &mut text_buf,
            in_pre,
            link_href.is_some(),
            &mut link_text,
            &mut table_stack,
        );
    }

    collapse_blank_lines(&out)
}

fn extract_html_attr(tag_body: &str, attr_name: &str) -> Option<String> {
    let lower = tag_body.to_ascii_lowercase();
    let needle = format!("{attr_name}=");
    let mut search_from = 0usize;
    let pos = loop {
        let rel = lower[search_from..].find(&needle)?;
        let abs = search_from + rel;
        let valid_boundary = abs == 0
            || lower.as_bytes()[abs - 1].is_ascii_whitespace();
        if valid_boundary {
            break abs;
        }
        search_from = abs + needle.len();
    };
    let rest = tag_body[pos + needle.len()..].trim_start();
    if let Some(quote) = rest.chars().next().filter(|c| *c == '"' || *c == '\'') {
        let inner = &rest[1..];
        let end = inner.find(quote)?;
        return Some(inner[..end].to_string());
    }
    let end = rest
        .find(|c: char| c.is_whitespace() || c == '>')
        .unwrap_or(rest.len());
    Some(rest[..end].to_string())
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

pub fn decode_html_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    let bytes = input.as_bytes();

    while i < bytes.len() {
        if bytes[i] == b'&' {
            if let Some(semi_rel) = input[i..].find(';') {
                if semi_rel <= 12 {
                    let entity = &input[i + 1..i + semi_rel];
                    if let Some(decoded) = decode_single_entity(entity) {
                        out.push_str(&decoded);
                        i += semi_rel + 1;
                        continue;
                    }
                }
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

fn decode_single_entity(entity: &str) -> Option<String> {
    if let Some(hex) = entity
        .strip_prefix("#x")
        .or_else(|| entity.strip_prefix("#X"))
    {
        let code = u32::from_str_radix(hex, 16).ok()?;
        return char::from_u32(code).map(|c| c.to_string());
    }
    if let Some(dec) = entity.strip_prefix('#') {
        let code = dec.parse::<u32>().ok()?;
        return char::from_u32(code).map(|c| c.to_string());
    }
    match entity {
        "amp" => Some("&".to_string()),
        "lt" => Some("<".to_string()),
        "gt" => Some(">".to_string()),
        "quot" => Some("\"".to_string()),
        "apos" => Some("'".to_string()),
        "nbsp" => Some(" ".to_string()),
        "mdash" => Some("—".to_string()),
        "ndash" => Some("–".to_string()),
        "hellip" => Some("…".to_string()),
        "lsquo" => Some("‘".to_string()),
        "rsquo" => Some("’".to_string()),
        "ldquo" => Some("“".to_string()),
        "rdquo" => Some("”".to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn csv_conversion_renders_markdown_table() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("mdconv_csv_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("data.csv");
        fs::write(&path, "Name,Role\nAda,Engineer\nBob,\"PM, Lead\"\n").unwrap();

        let md = convert_delimited(&path, ',').unwrap();
        assert!(md.contains("| Name | Role |"));
        assert!(md.contains("| Ada | Engineer |"));
        assert!(md.contains("| Bob | PM, Lead |"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn html_converts_tables_links_formatting_and_entities() {
        let html = r#"
        <html><head><title>Ignored</title></head><body>
          <h1>Overview</h1>
          <p>Visit <a href="https://example.com?a=1&amp;b=2">Docs</a> for <strong>bold</strong> &amp; <em>italic</em> &#x2014; <code>ok</code>.</p>
          <blockquote><p>Quoted text &#65;.</p></blockquote>
          <ol><li>First</li><li>Second</li></ol>
          <table>
            <thead><tr><th>Col 1</th><th>Col 2</th></tr></thead>
            <tbody><tr><td>Alpha</td><td>Beta</td></tr></tbody>
          </table>
        </body></html>"#;

        let md = html_to_markdown(html);
        assert!(md.contains("# Overview"));
        assert!(md.contains("[Docs](https://example.com?a=1&b=2)"));
        assert!(md.contains("**bold**"));
        assert!(md.contains("*italic*"));
        assert!(md.contains("`ok`"));
        assert!(md.contains("—"));
        assert!(md.contains("> Quoted text A."));
        assert!(md.contains("1. First"));
        assert!(md.contains("2. Second"));
        assert!(md.contains("| Col 1 | Col 2 |"));
        assert!(md.contains("| Alpha | Beta |"));
        assert!(!md.contains("Ignored"));
    }

    #[test]
    fn decode_entities_handles_decimal_and_hex() {
        assert_eq!(decode_html_entities("A&#66;C &#x44; &mdash; &unknown;"), "ABC D — &unknown;");
    }
}
