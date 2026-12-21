use calamine::{open_workbook_auto, Data, Reader as CalamineReader};
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;
use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use zip::ZipArchive;

use super::render_markdown_table;

pub fn convert_docx(path: &Path) -> Result<String, String> {
    let file =
        File::open(path).map_err(|e| format!("Failed to open DOCX {}: {e}", path.display()))?;
    let mut archive = ZipArchive::new(file)
        .map_err(|e| format!("Invalid DOCX archive {}: {e}", path.display()))?;

    let rels = read_zip_text_optional(&mut archive, "word/_rels/document.xml.rels")
        .map(|xml| parse_relationships(&xml))
        .unwrap_or_default();

    let mut xml = String::new();
    archive
        .by_name("word/document.xml")
        .map_err(|e| format!("Missing word/document.xml in DOCX: {e}"))?
        .read_to_string(&mut xml)
        .map_err(|e| format!("Failed to read word/document.xml: {e}"))?;

    let mut markdown = parse_docx_document_xml(&xml, &rels)?;

    if let Some(footnotes_xml) = read_zip_text_optional(&mut archive, "word/footnotes.xml") {
        let footnotes = parse_docx_footnotes_xml(&footnotes_xml)?;
        if !footnotes.is_empty() {
            if !markdown.is_empty() && !markdown.ends_with("\n\n") {
                markdown.push('\n');
            }
            markdown.push_str("## Footnotes\n\n");
            markdown.push_str(&footnotes.join("\n\n"));
            markdown.push('\n');
        }
    }

    Ok(markdown)
}

fn read_zip_text_optional(archive: &mut ZipArchive<File>, name: &str) -> Option<String> {
    let mut entry = archive.by_name(name).ok()?;
    let mut text = String::new();
    entry.read_to_string(&mut text).ok()?;
    Some(text)
}

pub(crate) fn parse_relationships(xml: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Empty(e)) | Ok(Event::Start(e))
                if e.local_name().as_ref() == b"Relationship" =>
            {
                let mut id = None;
                let mut target = None;
                let mut mode = None;
                for attr in e.attributes().flatten() {
                    let key = attr.key.local_name();
                    if let Ok(val) = attr.unescape_value() {
                        match key.as_ref() {
                            b"Id" => id = Some(val.into_owned()),
                            b"Target" => target = Some(val.into_owned()),
                            b"TargetMode" => mode = Some(val.into_owned()),
                            _ => {}
                        }
                    }
                }
                if let (Some(k), Some(t)) = (id, target) {
                    let is_external = mode
                        .as_deref()
                        .map(|m| m.eq_ignore_ascii_case("external"))
                        .unwrap_or(false);
                    if is_external || t.starts_with("http://") || t.starts_with("https://") || t.starts_with("mailto:") {
                        map.insert(k, t);
                    }
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    map
}

struct DocxTable {
    rows: Vec<Vec<String>>,
    current_row: Vec<String>,
    current_cell_blocks: Vec<String>,
    in_cell: bool,
}

impl DocxTable {
    fn new() -> Self {
        Self {
            rows: Vec::new(),
            current_row: Vec::new(),
            current_cell_blocks: Vec::new(),
            in_cell: false,
        }
    }
}

enum MathFrame {
    Root { out: String },
    Fraction { num: String, den: String, active: u8 },
    Sup { base: String, sup: String, active: u8 },
    Sub { base: String, sub: String, active: u8 },
    SubSup { base: String, sub: String, sup: String, active: u8 },
    Rad { deg: String, body: String, active: u8 },
}

impl MathFrame {
    fn push_text(&mut self, s: &str) {
        match self {
            MathFrame::Root { out } => out.push_str(s),
            MathFrame::Fraction { num, den, active } => {
                if *active == 1 {
                    num.push_str(s);
                } else if *active == 2 {
                    den.push_str(s);
                }
            }
            MathFrame::Sup { base, sup, active } => {
                if *active == 1 {
                    base.push_str(s);
                } else if *active == 2 {
                    sup.push_str(s);
                }
            }
            MathFrame::Sub { base, sub, active } => {
                if *active == 1 {
                    base.push_str(s);
                } else if *active == 2 {
                    sub.push_str(s);
                }
            }
            MathFrame::SubSup { base, sub, sup, active } => match *active {
                1 => base.push_str(s),
                2 => sub.push_str(s),
                3 => sup.push_str(s),
                _ => {}
            },
            MathFrame::Rad { deg, body, active } => {
                if *active == 1 {
                    deg.push_str(s);
                } else if *active == 2 {
                    body.push_str(s);
                }
            }
        }
    }

    fn render(self) -> String {
        match self {
            MathFrame::Root { out } => out,
            MathFrame::Fraction { num, den, .. } => format!(r"\frac{{{num}}}{{{den}}}"),
            MathFrame::Sup { base, sup, .. } => format!("{base}^{{{sup}}}"),
            MathFrame::Sub { base, sub, .. } => format!("{base}_{{{sub}}}"),
            MathFrame::SubSup { base, sub, sup, .. } => format!("{base}_{{{sub}}}^{{{sup}}}"),
            MathFrame::Rad { deg, body, .. } => {
                let d = deg.trim();
                if d.is_empty() {
                    format!(r"\sqrt{{{body}}}")
                } else {
                    format!(r"\sqrt[{d}]{{{body}}}")
                }
            }
        }
    }
}

pub(crate) fn parse_docx_document_xml(
    xml: &str,
    rels: &HashMap<String, String>,
) -> Result<String, String> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();

    let mut blocks: Vec<String> = Vec::new();
    let mut table_stack: Vec<DocxTable> = Vec::new();

    let mut in_p = false;
    let mut in_p_pr = false;
    let mut in_num_pr = false;
    let mut in_run = false;
    let mut in_r_pr = false;
    let mut in_text = false;

    let mut run_bold = false;
    let mut run_italic = false;
    let mut run_code = false;

    let mut p_text = String::new();
    let mut p_heading: Option<usize> = None;
    let mut p_list_level: Option<usize> = None;

    // Hyperlinks
    let mut link_target: Option<String> = None;
    let mut link_text = String::new();

    // OMML math
    let mut math_stack: Vec<MathFrame> = Vec::new();
    let mut in_math_para = false;
    let mut in_math_text = false;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let local = e.local_name();
                match local.as_ref() {
                    b"tbl" => table_stack.push(DocxTable::new()),
                    b"tr" => {
                        if let Some(tbl) = table_stack.last_mut() {
                            tbl.current_row.clear();
                        }
                    }
                    b"tc" => {
                        if let Some(tbl) = table_stack.last_mut() {
                            tbl.in_cell = true;
                            tbl.current_cell_blocks.clear();
                        }
                    }
                    b"p" => {
                        in_p = true;
                        p_text.clear();
                        p_heading = None;
                        p_list_level = None;
                    }
                    b"pPr" if in_p => in_p_pr = true,
                    b"pStyle" if in_p_pr => {
                        if let Some(val) = attr_val(&e, b"val") {
                            p_heading = parse_docx_heading_level(&val);
                        }
                    }
                    b"numPr" if in_p_pr => {
                        in_num_pr = true;
                        if p_list_level.is_none() {
                            p_list_level = Some(0);
                        }
                    }
                    b"ilvl" if in_num_pr => {
                        if let Some(val) = attr_val(&e, b"val") {
                            if let Ok(lvl) = val.parse::<usize>() {
                                p_list_level = Some(lvl.min(6));
                            }
                        }
                    }
                    b"hyperlink" if in_p => {
                        if let Some(rid) = attr_val(&e, b"id") {
                            link_target = rels.get(&rid).cloned();
                            link_text.clear();
                        }
                    }
                    b"oMathPara" => {
                        in_math_para = true;
                    }
                    b"oMath" => {
                        math_stack.clear();
                        math_stack.push(MathFrame::Root { out: String::new() });
                    }
                    b"f" if !math_stack.is_empty() => math_stack.push(MathFrame::Fraction {
                        num: String::new(),
                        den: String::new(),
                        active: 0,
                    }),
                    b"sSup" if !math_stack.is_empty() => math_stack.push(MathFrame::Sup {
                        base: String::new(),
                        sup: String::new(),
                        active: 0,
                    }),
                    b"sSub" if !math_stack.is_empty() => math_stack.push(MathFrame::Sub {
                        base: String::new(),
                        sub: String::new(),
                        active: 0,
                    }),
                    b"sSubSup" if !math_stack.is_empty() => math_stack.push(MathFrame::SubSup {
                        base: String::new(),
                        sub: String::new(),
                        sup: String::new(),
                        active: 0,
                    }),
                    b"rad" if !math_stack.is_empty() => math_stack.push(MathFrame::Rad {
                        deg: String::new(),
                        body: String::new(),
                        active: 0,
                    }),
                    b"num" => {
                        if let Some(MathFrame::Fraction { active, .. }) = math_stack.last_mut() {
                            *active = 1;
                        }
                    }
                    b"den" => {
                        if let Some(MathFrame::Fraction { active, .. }) = math_stack.last_mut() {
                            *active = 2;
                        }
                    }
                    b"deg" => {
                        if let Some(MathFrame::Rad { active, .. }) = math_stack.last_mut() {
                            *active = 1;
                        }
                    }
                    b"e" => match math_stack.last_mut() {
                        Some(MathFrame::Sup { active, .. })
                        | Some(MathFrame::Sub { active, .. })
                        | Some(MathFrame::SubSup { active, .. }) => *active = 1,
                        Some(MathFrame::Rad { active, .. }) => *active = 2,
                        _ => {}
                    },
                    b"sub" => match math_stack.last_mut() {
                        Some(MathFrame::Sub { active, .. })
                        | Some(MathFrame::SubSup { active, .. }) => *active = 2,
                        _ => {}
                    },
                    b"sup" => match math_stack.last_mut() {
                        Some(MathFrame::Sup { active, .. }) => *active = 2,
                        Some(MathFrame::SubSup { active, .. }) => *active = 3,
                        _ => {}
                    },
                    b"t" if !math_stack.is_empty() => in_math_text = true,
                    b"r" if in_p => {
                        in_run = true;
                        run_bold = false;
                        run_italic = false;
                        run_code = false;
                    }
                    b"rPr" if in_run => in_r_pr = true,
                    b"b" if in_r_pr => run_bold = attr_is_enabled(&e),
                    b"i" if in_r_pr => run_italic = attr_is_enabled(&e),
                    b"rFonts" if in_r_pr => {
                        if is_monospace_font(&e) {
                            run_code = true;
                        }
                    }
                    b"rStyle" if in_r_pr => {
                        if let Some(val) = attr_val(&e, b"val") {
                            if val.to_ascii_lowercase().contains("code") {
                                run_code = true;
                            }
                        }
                    }
                    b"t" if in_p => in_text = true,
                    _ => {}
                }
            }
            Ok(Event::Empty(e)) => match e.local_name().as_ref() {
                b"pStyle" if in_p_pr => {
                    if let Some(val) = attr_val(&e, b"val") {
                        p_heading = parse_docx_heading_level(&val);
                    }
                }
                b"numPr" if in_p_pr => {
                    if p_list_level.is_none() {
                        p_list_level = Some(0);
                    }
                }
                b"ilvl" if in_num_pr => {
                    if let Some(val) = attr_val(&e, b"val") {
                        if let Ok(lvl) = val.parse::<usize>() {
                            p_list_level = Some(lvl.min(6));
                        }
                    }
                }
                b"b" if in_r_pr => run_bold = attr_is_enabled(&e),
                b"i" if in_r_pr => run_italic = attr_is_enabled(&e),
                b"rFonts" if in_r_pr => {
                    if is_monospace_font(&e) {
                        run_code = true;
                    }
                }
                b"rStyle" if in_r_pr => {
                    if let Some(val) = attr_val(&e, b"val") {
                        if val.to_ascii_lowercase().contains("code") {
                            run_code = true;
                        }
                    }
                }
                b"tab" if in_p => append_docx_text(&mut p_text, &mut link_text, link_target.is_some(), "\t"),
                b"br" | b"cr" if in_p => {
                    append_docx_text(&mut p_text, &mut link_text, link_target.is_some(), "\n")
                }
                _ => {}
            },
            Ok(Event::Text(e)) => {
                if in_math_text {
                    let raw = e
                        .unescape()
                        .map_err(|err| format!("DOCX math decode error: {err}"))?;
                    if let Some(frame) = math_stack.last_mut() {
                        frame.push_text(&raw);
                    }
                } else if in_text {
                    let raw = e
                        .unescape()
                        .map_err(|err| format!("DOCX XML text decode error: {err}"))?;
                    if !raw.is_empty() {
                        let styled = if run_code {
                            format!("`{raw}`")
                        } else if run_bold && run_italic {
                            format!("***{raw}***")
                        } else if run_bold {
                            format!("**{raw}**")
                        } else if run_italic {
                            format!("*{raw}*")
                        } else {
                            raw.into_owned()
                        };
                        append_docx_text(&mut p_text, &mut link_text, link_target.is_some(), &styled);
                    }
                }
            }
            Ok(Event::End(e)) => match e.local_name().as_ref() {
                b"t" if in_math_text => in_math_text = false,
                b"t" => in_text = false,
                b"f" | b"sSup" | b"sSub" | b"sSubSup" | b"rad" if math_stack.len() > 1 => {
                    if let Some(frame) = math_stack.pop() {
                        let latex = frame.render();
                        if let Some(parent) = math_stack.last_mut() {
                            parent.push_text(&latex);
                        }
                    }
                }
                b"oMath" if !math_stack.is_empty() => {
                    let latex = math_stack
                        .drain(..)
                        .map(|f| f.render())
                        .collect::<String>()
                        .trim()
                        .to_string();
                    if !latex.is_empty() {
                        let wrapped = if in_math_para {
                            format!("$${latex}$$")
                        } else {
                            format!("${latex}$")
                        };
                        append_docx_text(&mut p_text, &mut link_text, link_target.is_some(), &wrapped);
                    }
                }
                b"oMathPara" => in_math_para = false,
                b"rPr" => in_r_pr = false,
                b"r" => {
                    in_run = false;
                    run_bold = false;
                    run_italic = false;
                    run_code = false;
                }
                b"hyperlink" => {
                    if let Some(target) = link_target.take() {
                        let label = link_text.trim();
                        if label.is_empty() {
                            p_text.push_str(&target);
                        } else {
                            p_text.push_str(&format!("[{label}]({target})"));
                        }
                        link_text.clear();
                    }
                }
                b"numPr" => in_num_pr = false,
                b"pPr" => in_p_pr = false,
                b"p" if in_p => {
                    in_p = false;
                    let trimmed = p_text.trim();
                    if !trimmed.is_empty() {
                        let formatted = if let Some(level) = p_heading {
                            format!("{} {trimmed}", "#".repeat(level))
                        } else if let Some(lvl) = p_list_level {
                            format!("{}- {trimmed}", "  ".repeat(lvl))
                        } else {
                            trimmed.to_string()
                        };

                        if let Some(tbl) = table_stack.last_mut() {
                            if tbl.in_cell {
                                tbl.current_cell_blocks.push(formatted);
                            }
                        } else {
                            blocks.push(formatted);
                        }
                    }
                    p_text.clear();
                }
                b"tc" => {
                    if let Some(tbl) = table_stack.last_mut() {
                        if tbl.in_cell {
                            tbl.in_cell = false;
                            tbl.current_row.push(tbl.current_cell_blocks.join("\n"));
                            tbl.current_cell_blocks.clear();
                        }
                    }
                }
                b"tr" => {
                    if let Some(tbl) = table_stack.last_mut() {
                        if !tbl.current_row.is_empty() {
                            tbl.rows.push(tbl.current_row.clone());
                            tbl.current_row.clear();
                        }
                    }
                }
                b"tbl" => {
                    if let Some(tbl) = table_stack.pop() {
                        if !tbl.rows.is_empty() {
                            let rendered = render_markdown_table(&tbl.rows).trim_end().to_string();
                            if let Some(outer) = table_stack.last_mut() {
                                if outer.in_cell {
                                    outer.current_cell_blocks.push(rendered);
                                }
                            } else {
                                blocks.push(rendered);
                            }
                        }
                    }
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

fn append_docx_text(p_text: &mut String, link_text: &mut String, in_link: bool, text: &str) {
    if in_link {
        link_text.push_str(text);
    } else {
        p_text.push_str(text);
    }
}

pub(crate) fn parse_docx_footnotes_xml(xml: &str) -> Result<Vec<String>, String> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();

    let mut notes = Vec::new();
    let mut current_id: Option<String> = None;
    let mut current_text = String::new();
    let mut in_text = false;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => match e.local_name().as_ref() {
                b"footnote" => {
                    let kind = attr_val(&e, b"type").unwrap_or_default().to_ascii_lowercase();
                    let id = attr_val(&e, b"id").unwrap_or_default();
                    if kind == "separator"
                        || kind == "continuationseparator"
                        || id == "-1"
                        || id == "0"
                        || id.is_empty()
                    {
                        current_id = None;
                    } else {
                        current_id = Some(id);
                        current_text.clear();
                    }
                }
                b"t" if current_id.is_some() => in_text = true,
                _ => {}
            },
            Ok(Event::Text(e)) if in_text => {
                let raw = e
                    .unescape()
                    .map_err(|err| format!("DOCX footnote decode error: {err}"))?;
                current_text.push_str(&raw);
            }
            Ok(Event::End(e)) => match e.local_name().as_ref() {
                b"t" => in_text = false,
                b"footnote" => {
                    if let Some(id) = current_id.take() {
                        let trimmed = current_text.trim();
                        if !trimmed.is_empty() {
                            notes.push(format!("[^{id}]: {trimmed}"));
                        }
                    }
                    current_text.clear();
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(err) => return Err(format!("Failed to parse DOCX footnotes XML: {err}")),
            _ => {}
        }
        buf.clear();
    }

    Ok(notes)
}

fn attr_val(e: &BytesStart<'_>, target: &[u8]) -> Option<String> {
    for attr in e.attributes().flatten() {
        if attr.key.local_name().as_ref() == target {
            if let Ok(val) = attr.unescape_value() {
                return Some(val.into_owned());
            }
        }
    }
    None
}

fn attr_is_enabled(e: &BytesStart<'_>) -> bool {
    if let Some(val) = attr_val(e, b"val") {
        let low = val.to_ascii_lowercase();
        return low != "0" && low != "false" && low != "off" && low != "none";
    }
    true
}

fn is_monospace_font(e: &BytesStart<'_>) -> bool {
    for name in [b"ascii".as_ref(), b"hAnsi".as_ref(), b"cs".as_ref()] {
        if let Some(font) = attr_val(e, name) {
            let low = font.to_ascii_lowercase();
            if low.contains("consolas")
                || low.contains("courier")
                || low.contains("menlo")
                || low.contains("monaco")
                || low.contains("mono")
                || low.contains("fira code")
            {
                return true;
            }
        }
    }
    false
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

pub fn convert_spreadsheet(path: &Path) -> Result<String, String> {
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

pub fn convert_pptx(path: &Path) -> Result<String, String> {
    let file =
        File::open(path).map_err(|e| format!("Failed to open PPTX {}: {e}", path.display()))?;
    let mut archive = ZipArchive::new(file)
        .map_err(|e| format!("Invalid PPTX archive {}: {e}", path.display()))?;

    let mut slides: Vec<(usize, String)> = archive
        .file_names()
        .filter_map(|name_res| {
            let name = name_res.ok()?;
            let num = parse_slide_number(name.as_ref())?;
            Some((num, name.into_owned()))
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

        let rels_path = format!("ppt/slides/_rels/slide{num}.xml.rels");
        let rels = read_zip_text_optional(&mut archive, &rels_path)
            .map(|r| parse_relationships(&r))
            .unwrap_or_default();

        let (title, body) = parse_pptx_slide_xml(&xml, &rels)?;
        let header = match title {
            Some(t) => format!("## Slide {num}: {t}"),
            None => format!("## Slide {num}"),
        };

        let mut section = if body.is_empty() {
            format!("{header}\n\n*(No text content)*")
        } else {
            format!("{header}\n\n{body}")
        };

        let notes_path = format!("ppt/notesSlides/notesSlide{num}.xml");
        if let Some(notes_xml) = read_zip_text_optional(&mut archive, &notes_path) {
            let notes = parse_pptx_notes_xml(&notes_xml)?;
            if !notes.is_empty() {
                section.push_str("\n\n### Notes\n\n");
                section.push_str(&notes);
            }
        }

        sections.push(section);
    }

    Ok(format!("{}\n", sections.join("\n\n")))
}

fn parse_slide_number(entry_name: &str) -> Option<usize> {
    let normalized = entry_name.replace('\\', "/");
    let rest = normalized.strip_prefix("ppt/slides/slide")?;
    let digits = rest.strip_suffix(".xml")?;
    digits.parse::<usize>().ok()
}

struct SlideShape {
    x: i64,
    y: i64,
    order: usize,
    is_title: bool,
    blocks: Vec<String>,
}

/// Bucketed Y row tolerance (250,000 EMUs ≈ 0.27 in) for visual top-to-bottom, left-to-right ordering.
const PPTX_ROW_BUCKET_EMU: i64 = 250_000;

pub(crate) fn parse_pptx_slide_xml(
    xml: &str,
    rels: &HashMap<String, String>,
) -> Result<(Option<String>, String), String> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();

    let mut shapes: Vec<SlideShape> = Vec::new();
    let mut in_shape = false;
    let mut shape_x = 0i64;
    let mut shape_y = 0i64;
    let mut shape_is_title = false;
    let mut shape_blocks: Vec<String> = Vec::new();
    let mut shape_order = 0usize;

    let mut in_table = false;
    let mut table_rows: Vec<Vec<String>> = Vec::new();
    let mut current_row: Vec<String> = Vec::new();
    let mut current_cell_parts: Vec<String> = Vec::new();
    let mut in_cell = false;

    let mut in_p = false;
    let mut in_text = false;
    let mut p_text = String::new();
    let mut p_lvl: Option<usize> = None;

    let mut in_run = false;
    let mut run_link: Option<String> = None;
    let mut run_text = String::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => match e.local_name().as_ref() {
                b"sp" | b"graphicFrame" if !in_shape => {
                    in_shape = true;
                    shape_x = 0;
                    shape_y = 0;
                    shape_is_title = false;
                    shape_blocks.clear();
                }
                b"ph" if in_shape => {
                    if let Some(t) = attr_val(&e, b"type") {
                        let low = t.to_ascii_lowercase();
                        if low == "title" || low == "ctrtitle" {
                            shape_is_title = true;
                        }
                    }
                }
                b"off" if in_shape => {
                    if let Some(x) = attr_val(&e, b"x").and_then(|v| v.parse::<i64>().ok()) {
                        shape_x = x;
                    }
                    if let Some(y) = attr_val(&e, b"y").and_then(|v| v.parse::<i64>().ok()) {
                        shape_y = y;
                    }
                }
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
                    p_lvl = None;
                }
                b"pPr" if in_p => {
                    if let Some(lvl) = attr_val(&e, b"lvl").and_then(|v| v.parse::<usize>().ok()) {
                        p_lvl = Some(lvl.min(6));
                    }
                }
                b"r" if in_p => {
                    in_run = true;
                    run_link = None;
                    run_text.clear();
                }
                b"hlinkClick" if in_run => {
                    if let Some(rid) = attr_val(&e, b"id") {
                        run_link = rels.get(&rid).cloned();
                    }
                }
                b"t" if in_p => in_text = true,
                _ => {}
            },
            Ok(Event::Empty(e)) => match e.local_name().as_ref() {
                b"ph" if in_shape => {
                    if let Some(t) = attr_val(&e, b"type") {
                        let low = t.to_ascii_lowercase();
                        if low == "title" || low == "ctrtitle" {
                            shape_is_title = true;
                        }
                    }
                }
                b"off" if in_shape => {
                    if let Some(x) = attr_val(&e, b"x").and_then(|v| v.parse::<i64>().ok()) {
                        shape_x = x;
                    }
                    if let Some(y) = attr_val(&e, b"y").and_then(|v| v.parse::<i64>().ok()) {
                        shape_y = y;
                    }
                }
                b"pPr" if in_p => {
                    if let Some(lvl) = attr_val(&e, b"lvl").and_then(|v| v.parse::<usize>().ok()) {
                        p_lvl = Some(lvl.min(6));
                    }
                }
                b"buChar" | b"buAutoNum" if in_p && p_lvl.is_none() => {
                    p_lvl = Some(0);
                }
                b"hlinkClick" if in_run => {
                    if let Some(rid) = attr_val(&e, b"id") {
                        run_link = rels.get(&rid).cloned();
                    }
                }
                b"br" if in_p => {
                    if in_run {
                        run_text.push('\n');
                    } else {
                        p_text.push('\n');
                    }
                }
                _ => {}
            },
            Ok(Event::Text(e)) if in_text => {
                let raw = e
                    .unescape()
                    .map_err(|err| format!("PPTX XML text decode error: {err}"))?;
                if in_run {
                    run_text.push_str(&raw);
                } else {
                    p_text.push_str(&raw);
                }
            }
            Ok(Event::End(e)) => match e.local_name().as_ref() {
                b"t" => in_text = false,
                b"r" if in_run => {
                    in_run = false;
                    if let Some(url) = run_link.take() {
                        let label = run_text.trim();
                        if label.is_empty() {
                            p_text.push_str(&url);
                        } else {
                            p_text.push_str(&format!("[{label}]({url})"));
                        }
                    } else {
                        p_text.push_str(&run_text);
                    }
                    run_text.clear();
                }
                b"p" if in_p => {
                    in_p = false;
                    let trimmed = p_text.trim();
                    if !trimmed.is_empty() {
                        let line = match p_lvl {
                            Some(lvl) if !shape_is_title && !in_cell => {
                                format!("{}- {trimmed}", "  ".repeat(lvl))
                            }
                            _ => trimmed.to_string(),
                        };
                        if in_cell {
                            current_cell_parts.push(line);
                        } else {
                            shape_blocks.push(line);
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
                        shape_blocks.push(render_markdown_table(&table_rows).trim_end().to_string());
                    }
                    table_rows.clear();
                }
                b"sp" | b"graphicFrame" if in_shape => {
                    in_shape = false;
                    if !shape_blocks.is_empty() {
                        shapes.push(SlideShape {
                            x: shape_x,
                            y: shape_y,
                            order: shape_order,
                            is_title: shape_is_title,
                            blocks: shape_blocks.clone(),
                        });
                        shape_order += 1;
                        shape_blocks.clear();
                    }
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(err) => return Err(format!("Failed to parse PPTX XML: {err}")),
            _ => {}
        }
        buf.clear();
    }

    shapes.sort_by_key(|s| (s.y / PPTX_ROW_BUCKET_EMU, s.x, s.order));

    let mut title: Option<String> = None;
    let mut body_blocks: Vec<String> = Vec::new();
    for shape in shapes {
        if shape.is_title && title.is_none() {
            title = Some(shape.blocks.join(" ").trim().to_string());
        } else {
            body_blocks.extend(shape.blocks);
        }
    }

    Ok((title, body_blocks.join("\n\n")))
}

pub(crate) fn parse_pptx_notes_xml(xml: &str) -> Result<String, String> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();

    let mut blocks = Vec::new();
    let mut skip_shape = false;
    let mut in_p = false;
    let mut in_text = false;
    let mut p_text = String::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => match e.local_name().as_ref() {
                b"sp" => skip_shape = false,
                b"ph" => {
                    if let Some(t) = attr_val(&e, b"type") {
                        if t.eq_ignore_ascii_case("sldNum") {
                            skip_shape = true;
                        }
                    }
                }
                b"p" if !skip_shape => {
                    in_p = true;
                    p_text.clear();
                }
                b"t" if in_p => in_text = true,
                _ => {}
            },
            Ok(Event::Empty(e)) => {
                if e.local_name().as_ref() == b"ph" {
                    if let Some(t) = attr_val(&e, b"type") {
                        if t.eq_ignore_ascii_case("sldNum") {
                            skip_shape = true;
                        }
                    }
                }
            }
            Ok(Event::Text(e)) if in_text => {
                let raw = e
                    .unescape()
                    .map_err(|err| format!("PPTX notes decode error: {err}"))?;
                p_text.push_str(&raw);
            }
            Ok(Event::End(e)) => match e.local_name().as_ref() {
                b"t" => in_text = false,
                b"p" if in_p => {
                    in_p = false;
                    let trimmed = p_text.trim();
                    if !trimmed.is_empty() {
                        blocks.push(trimmed.to_string());
                    }
                    p_text.clear();
                }
                b"sp" => skip_shape = false,
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(err) => return Err(format!("Failed to parse PPTX notes XML: {err}")),
            _ => {}
        }
        buf.clear();
    }

    Ok(blocks.join("\n\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn docx_parses_hyperlinks_nested_lists_nested_tables_and_omml() {
        let mut rels = HashMap::new();
        rels.insert("rId5".to_string(), "https://example.org".to_string());

        let xml = r#"
        <w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"
                    xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"
                    xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math">
          <w:body>
            <w:p>
              <w:pPr><w:pStyle w:val="Heading1"/></w:pPr>
              <w:r><w:t>Spec</w:t></w:r>
            </w:p>
            <w:p>
              <w:r><w:t>See </w:t></w:r>
              <w:hyperlink r:id="rId5"><w:r><w:t>Guide</w:t></w:r></w:hyperlink>
            </w:p>
            <w:p>
              <w:pPr><w:numPr><w:ilvl w:val="1"/></w:numPr></w:pPr>
              <w:r><w:t>Sub bullet</w:t></w:r>
            </w:p>
            <w:p>
              <m:oMath>
                <m:f><m:num><m:t>a</m:t></m:num><m:den><m:t>b</m:t></m:den></m:f>
                <m:sSup><m:e><m:t>x</m:t></m:e><m:sup><m:t>2</m:t></m:sup></m:sSup>
              </m:oMath>
            </w:p>
            <w:tbl>
              <w:tr>
                <w:tc><w:p><w:r><w:t>Outer</w:t></w:r></w:p></w:tc>
                <w:tc>
                  <w:tbl>
                    <w:tr><w:tc><w:p><w:r><w:t>Inner</w:t></w:r></w:p></w:tc></w:tr>
                  </w:tbl>
                </w:tc>
              </w:tr>
            </w:tbl>
          </w:body>
        </w:document>"#;

        let md = parse_docx_document_xml(xml, &rels).unwrap();
        assert!(md.contains("# Spec"));
        assert!(md.contains("[Guide](https://example.org)"));
        assert!(md.contains("  - Sub bullet"));
        assert!(md.contains(r"$\frac{a}{b}x^{2}$"));
        assert!(md.contains("Outer"));
        assert!(md.contains("Inner"));
    }

    #[test]
    fn docx_footnotes_skip_separators() {
        let xml = r#"
        <w:footnotes xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
          <w:footnote w:type="separator" w:id="-1"><w:p><w:r><w:t>---</w:t></w:r></w:p></w:footnote>
          <w:footnote w:id="1"><w:p><w:r><w:t>Source note</w:t></w:r></w:p></w:footnote>
        </w:footnotes>"#;

        let notes = parse_docx_footnotes_xml(xml).unwrap();
        assert_eq!(notes, vec!["[^1]: Source note"]);
    }

    #[test]
    fn pptx_sorts_spatially_detects_title_and_parses_notes() {
        let xml = r#"
        <p:sld xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"
               xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
          <p:cSld><p:spTree>
            <p:sp>
              <p:spPr><a:xfrm><a:off x="500000" y="900000"/></a:xfrm></p:spPr>
              <p:txBody><a:p><a:pPr lvl="1"/><a:r><a:t>Second item</a:t></a:r></a:p></p:txBody>
            </p:sp>
            <p:sp>
              <p:nvSpPr><p:nvPr><p:ph type="title"/></p:nvPr></p:nvSpPr>
              <p:spPr><a:xfrm><a:off x="100000" y="100000"/></a:xfrm></p:spPr>
              <p:txBody><a:p><a:r><a:t>Architecture</a:t></a:r></a:p></p:txBody>
            </p:sp>
            <p:sp>
              <p:spPr><a:xfrm><a:off x="100000" y="920000"/></a:xfrm></p:spPr>
              <p:txBody><a:p><a:pPr lvl="0"/><a:r><a:t>First item</a:t></a:r></a:p></p:txBody>
            </p:sp>
          </p:spTree></p:cSld>
        </p:sld>"#;

        let (title, body) = parse_pptx_slide_xml(xml, &HashMap::new()).unwrap();
        assert_eq!(title.as_deref(), Some("Architecture"));
        let first_pos = body.find("- First item").unwrap();
        let second_pos = body.find("  - Second item").unwrap();
        assert!(first_pos < second_pos, "expected left-to-right ordering on same band");

        let notes_xml = r#"
        <p:notes xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"
                 xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
          <p:cSld><p:spTree>
            <p:sp>
              <p:nvSpPr><p:nvPr><p:ph type="sldNum"/></p:nvPr></p:nvSpPr>
              <p:txBody><a:p><a:r><a:t>3</a:t></a:r></a:p></p:txBody>
            </p:sp>
            <p:sp>
              <p:txBody><a:p><a:r><a:t>Speaker cue</a:t></a:r></a:p></p:txBody>
            </p:sp>
          </p:spTree></p:cSld>
        </p:notes>"#;
        assert_eq!(parse_pptx_notes_xml(notes_xml).unwrap(), "Speaker cue");
    }
}
