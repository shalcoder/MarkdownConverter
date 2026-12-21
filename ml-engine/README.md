# Native Rust ML/OCR Sidecar (`markdownconverter-ml`)

Optional, standalone **zero-Python** sidecar binary for MarkdownConverter providing
ONNX Runtime (`ort` 2.0) session scaffolding for scanned-PDF OCR (`rapidocr-rs`)
and Docling-class layout/table extraction (`docling-rs`).

Keeping this crate separate from `app/src-tauri/` keeps the core Tauri installer
minimal (~1.5–2.1 MB on `v0.2.0`) with zero bundled Python or ONNX weights.

## Runtime & Model Requirements

Because `ort` is compiled with `load-dynamic`, `onnxruntime.dll` (Windows) must be
placed alongside `markdownconverter-ml.exe`, on `PATH`, or pointed to via `ORT_DYLIB_PATH`.

Model directory resolution order:
1. `--models-dir <path>`
2. `$MDCONV_MODELS_DIR`
3. `<exe_dir>/models/`

### `rapidocr-rs` (~30 MB total models)
- `ocr_det.onnx` — text detection model
- `ocr_rec_v6.onnx` — text recognition model
- `ppocr_keys.txt` — character dictionary

### `docling-rs` (~720 MB total models)
- `layout_heron_int8.onnx` — Heron document layout detector
- `tableformer/encoder.onnx` — TableFormer encoder
- `tableformer/decoder.onnx` — TableFormer decoder
- Plus all 3 `rapidocr-rs` files above

## CLI Contract

Matches `engine/convert_cli.py` verbatim:

```powershell
# Check availability (always exits 0)
markdownconverter-ml.exe --check --engine rapidocr-rs
markdownconverter-ml.exe --check --engine docling-rs

# Single file (never overwrites existing output; exit 0 converted/skipped, 1 failed, 2 unavailable/invalid)
markdownconverter-ml.exe --engine rapidocr-rs --input scan.png --output scan.md

# Batch JSON-lines mode
markdownconverter-ml.exe --batch --engine docling-rs
```

## Build Commands

CPU build:

```powershell
cargo build --manifest-path ml-engine/Cargo.toml --release
```

Windows DirectML (DX12 GPU acceleration, no CUDA toolkit required; automatically falls back to CPU if unavailable):

```powershell
cargo build --manifest-path ml-engine/Cargo.toml --release --features directml
```

Run unit tests:

```powershell
cargo test --manifest-path ml-engine/Cargo.toml
```

## Status

Current `v0.3.0` sidecar implements CLI protocol parity, exclusive output creation,
ONNX model presence checks, `ort` DirectML/CPU session initialization, and NCHW
image preprocessing. Full PDF rasterization and CTC/TableFormer post-processing
decoders are not yet attached; the sidecar reports honest errors rather than
fabricating output so the desktop app can fall back cleanly.
