# Native Rust OCR Sidecar (`markdownconverter-ml`)

Optional, standalone **zero-Python** pure-Rust OCR sidecar powered by
[`ocrs`](https://crates.io/crates/ocrs) + [`rten`](https://crates.io/crates/rten) +
[`pdf_oxide`](https://crates.io/crates/pdf_oxide).

No Python runtime, no `onnxruntime.dll`, and no `pdfium.dll` are required.

## Models (~15 MB total for `rapidocr-rs`)

Model directory resolution order:
1. `--models-dir <path>`
2. `$MDCONV_MODELS_DIR`
3. `<exe_dir>/models/`

Required files for `rapidocr-rs` (`ocrs` / `rten`):
- `text-detection.rten` — https://ocrs-models.s3.amazonaws.com/text-detection.rten
- `text-recognition.rten` — https://ocrs-models.s3.amazonaws.com/text-recognition.rten

`docling-rs` (~720 MB) is reserved for future ONNX layout/TableFormer packs and
currently reports unavailable honestly in `--check` so users are guided to
`rapidocr-rs` or the optional Python `docling` engine.

## Supported Inputs

- **Images**: `.png`, `.jpg`, `.jpeg`, `.bmp`, `.webp`
- **PDFs**: `.pdf` — keeps crisp selectable vector text from `pdf_oxide` for
  pages with `>= 15` non-whitespace characters, and automatically extracts &
  OCRs embedded images on scanned/image-only pages (cleaning up temporary files
  even on error).

## CLI Contract

Matches `engine/convert_cli.py` verbatim:

```powershell
# Check availability (always exits 0)
markdownconverter-ml.exe --check --engine rapidocr-rs

# Single file (never overwrites existing output; exit 0 converted/skipped, 1 failed, 2 unavailable/invalid)
markdownconverter-ml.exe --engine rapidocr-rs --input scan.pdf --output scan.md

# Batch JSON-lines mode
markdownconverter-ml.exe --batch --engine rapidocr-rs
```

## Build Commands

```powershell
cargo test --manifest-path ml-engine/Cargo.toml
cargo build --manifest-path ml-engine/Cargo.toml --release
```
