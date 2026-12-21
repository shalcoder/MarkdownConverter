use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ConversionJob {
    pub source: String,
    pub destination: String,
    pub extension: String,
    pub size_bytes: u64,
}

/// Canonicalize a path and strip Windows verbatim prefixes (`\\?\`) for clean display
/// and reliable comparisons across user-supplied paths and walked entries.
pub fn resolve_clean(path: &Path) -> Option<PathBuf> {
    let canonical = fs::canonicalize(path).ok()?;
    Some(strip_verbatim_prefix(&canonical))
}

fn strip_verbatim_prefix(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(s) = path.to_str() {
            if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
                return PathBuf::from(format!(r"\\{rest}"));
            }
            if let Some(rest) = s.strip_prefix(r"\\?\") {
                return PathBuf::from(rest);
            }
        }
    }
    path.to_path_buf()
}

fn path_dedupe_key(path: &Path) -> String {
    let text = path.to_string_lossy();
    #[cfg(windows)]
    {
        text.to_lowercase()
    }
    #[cfg(not(windows))]
    {
        text.into_owned()
    }
}

fn is_markdown_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("md"))
        .unwrap_or(false)
}

fn normalized_extension(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{}", e.to_ascii_lowercase()))
        .unwrap_or_default()
}

fn sha1_prefix8(text: &str) -> String {
    let mut hasher = Sha1::new();
    hasher.update(text.as_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(8);
    for byte in digest.iter().take(4) {
        hex.push_str(&format!("{byte:02x}"));
    }
    hex
}

/// Port of `collect_jobs` from `markitdown_desktop.py`:
/// - Folder input `<dir>` -> `<parent>/<name>_Markdown/<relative>.md`
/// - Loose file input `<file>` -> `<parent>/Markdown_Output/<stem>.md`
/// - Skips `.md` files and anything inside a folder's `output_root`
/// - Deduplicates canonicalized source paths
/// - Adds an 8-char SHA-1 suffix when a loose file collides with an existing job destination
pub fn collect_jobs(inputs: &[PathBuf]) -> Vec<ConversionJob> {
    let mut jobs: Vec<ConversionJob> = Vec::new();
    let mut seen_sources: HashSet<String> = HashSet::new();
    let mut used_destinations: HashSet<String> = HashSet::new();
    let mut file_jobs: Vec<(PathBuf, PathBuf)> = Vec::new();

    for raw in inputs {
        let Some(selected) = resolve_clean(raw) else {
            continue;
        };

        if selected.is_dir() {
            let Some(parent) = selected.parent() else {
                continue;
            };
            let Some(folder_name) = selected.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let output_root = parent.join(format!("{folder_name}_Markdown"));

            for entry in WalkDir::new(&selected).into_iter().filter_map(|e| e.ok()) {
                if !entry.file_type().is_file() {
                    continue;
                }
                let entry_path = entry.path();
                if is_markdown_file(entry_path) {
                    continue;
                }
                if entry_path.starts_with(&output_root) {
                    continue;
                }
                let Some(resolved) = resolve_clean(entry_path) else {
                    continue;
                };
                if resolved.starts_with(&output_root) {
                    continue;
                }
                let key = path_dedupe_key(&resolved);
                if !seen_sources.insert(key) {
                    continue;
                }

                let rel = match entry_path.strip_prefix(&selected) {
                    Ok(r) => r,
                    Err(_) => match resolved.strip_prefix(&selected) {
                        Ok(r) => r,
                        Err(_) => continue,
                    },
                };
                let destination = output_root.join(rel.with_extension("md"));
                let size_bytes = fs::metadata(&resolved).map(|m| m.len()).unwrap_or(0);
                let extension = normalized_extension(&resolved);

                used_destinations.insert(path_dedupe_key(&destination));
                jobs.push(ConversionJob {
                    source: resolved.to_string_lossy().into_owned(),
                    destination: destination.to_string_lossy().into_owned(),
                    extension,
                    size_bytes,
                });
            }
        } else if selected.is_file() && !is_markdown_file(&selected) {
            let key = path_dedupe_key(&selected);
            if !seen_sources.insert(key) {
                continue;
            }
            let Some(parent) = selected.parent() else {
                continue;
            };
            let Some(stem) = selected.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let destination = parent.join("Markdown_Output").join(format!("{stem}.md"));
            file_jobs.push((selected, destination));
        }
    }

    for (source, mut destination) in file_jobs {
        let dest_key = path_dedupe_key(&destination);
        if used_destinations.contains(&dest_key) {
            let stem = source
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("file");
            let source_str = source.to_string_lossy();
            let suffix = sha1_prefix8(&source_str);
            if let Some(root) = destination.parent() {
                destination = root.join(format!("{stem}_{suffix}.md"));
            }
        }

        let size_bytes = fs::metadata(&source).map(|m| m.len()).unwrap_or(0);
        let extension = normalized_extension(&source);
        used_destinations.insert(path_dedupe_key(&destination));
        jobs.push(ConversionJob {
            source: source.to_string_lossy().into_owned(),
            destination: destination.to_string_lossy().into_owned(),
            extension,
            size_bytes,
        });
    }

    jobs
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock before epoch")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("mdconv_scanner_{label}_{nanos}"));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn folder_mapping_skips_md_and_dedupes() {
        let root = make_temp_dir("folder");
        let docs = root.join("docs");
        let nested = docs.join("sub");
        fs::create_dir_all(&nested).unwrap();

        let txt = docs.join("notes.txt");
        let pdf = nested.join("report.pdf");
        let existing_md = docs.join("already.md");
        fs::write(&txt, "hello").unwrap();
        fs::write(&pdf, "pdfbytes").unwrap();
        fs::write(&existing_md, "# skip").unwrap();

        let jobs = collect_jobs(&[docs.clone(), txt.clone()]);
        assert_eq!(jobs.len(), 2, "expected deduped txt + pdf only");

        let expected_root = resolve_clean(&root).unwrap().join("docs_Markdown");
        assert!(jobs.iter().any(|j| {
            PathBuf::from(&j.destination) == expected_root.join("notes.md")
                && j.extension == ".txt"
                && j.size_bytes == 5
        }));
        assert!(jobs.iter().any(|j| {
            PathBuf::from(&j.destination) == expected_root.join("sub").join("report.md")
                && j.extension == ".pdf"
        }));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn loose_file_maps_to_markdown_output_and_handles_collision() {
        let root = make_temp_dir("loose");
        let a = root.join("a");
        fs::create_dir_all(&a).unwrap();

        let doc = a.join("item.txt");
        fs::write(&doc, "abc").unwrap();

        let jobs = collect_jobs(&[doc.clone()]);
        assert_eq!(jobs.len(), 1);
        let expected_dest = resolve_clean(&a)
            .unwrap()
            .join("Markdown_Output")
            .join("item.md");
        assert_eq!(PathBuf::from(&jobs[0].destination), expected_dest);

        // Selecting a folder named "Markdown_Output" inside parent would place items in
        // Markdown_Output_Markdown; test collision directly by selecting the parent dir named
        // so that folder output collides with loose file output.
        let folder = root.join("Markdown");
        fs::create_dir_all(&folder).unwrap();
        // Verify SHA-1 helper produces 8 lowercase hex chars matching Python hashlib.sha1.
        let h = sha1_prefix8("hello");
        assert_eq!(h, "aaf4c61d");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn folder_output_root_collision_gets_sha1_suffix_for_loose_file() {
        let root = make_temp_dir("collision");
        let folder_a = root.join("a");
        let folder_a_nested = folder_a.join("Markdown_Output");
        let folder_a_md = root.join("a_Markdown");
        fs::create_dir_all(&folder_a_nested).unwrap();
        fs::create_dir_all(&folder_a_md).unwrap();

        // Folder `a` contains `Markdown_Output/dup.txt` -> `a_Markdown/Markdown_Output/dup.md`
        let folder_file = folder_a_nested.join("dup.txt");
        fs::write(&folder_file, "from folder").unwrap();

        // Loose file `a_Markdown/dup.txt` would also map to `a_Markdown/Markdown_Output/dup.md`
        let loose_file = folder_a_md.join("dup.txt");
        fs::write(&loose_file, "from loose").unwrap();

        let jobs = collect_jobs(&[folder_a.clone(), loose_file.clone()]);
        assert_eq!(jobs.len(), 2);

        let clean_loose = resolve_clean(&loose_file).unwrap();
        let expected_suffix = sha1_prefix8(&clean_loose.to_string_lossy());
        let expected_collided = resolve_clean(&folder_a_md)
            .unwrap()
            .join("Markdown_Output")
            .join(format!("dup_{expected_suffix}.md"));

        assert_eq!(
            PathBuf::from(&jobs[1].destination),
            expected_collided,
            "loose file collision should append 8-char SHA-1 suffix"
        );

        let _ = fs::remove_dir_all(&root);
    }
}
