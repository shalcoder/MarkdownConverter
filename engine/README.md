# Optional Python Conversion Engines

`convert_cli.py` is a zero-external-dependency Python stdlib wrapper that lets the
Tauri/Rust desktop app invoke optional Python conversion engines without bundling
a Python runtime inside the main installer.

Supported engines:

- `markitdown` — Microsoft MarkItDown (`requirements-markitdown.txt`: PDF, DOCX, PPTX, XLSX, XLS extras)
- `docling` — Docling (`requirements-docling.txt`: optional heavy ML/OCR layout engine)

## CLI Contract

Check engine availability (always exits `0`):

```bash
python engine/convert_cli.py --check --engine markitdown
```

Output:

```json
{"engine": "markitdown", "available": false, "version": null, "error": "ModuleNotFoundError: No module named 'markitdown'"}
```

Convert a single file (never overwrites existing output; exits `0` on `converted`/`skipped`, `1` on `failed`, `2` on invalid args or unavailable engine):

```bash
python engine/convert_cli.py --engine markitdown --input input.docx --output output.md
```

Batch mode (JSON lines on stdin → one JSON line per file on stdout):

```bash
python engine/convert_cli.py --batch --engine markitdown
```

Input line: `{"source": "C:/docs/a.pdf", "destination": "C:/docs_Markdown/a.md"}`

Output line: `{"status": "converted", "engine": "markitdown", "source": "...", "destination": "...", "details": "..."}`

## Installing an Optional Engine (Strategy A / B)

Use an isolated virtual environment so optional dependencies stay separate from
the core desktop installer:

```powershell
python -m venv .engine-markitdown
.\.engine-markitdown\Scripts\pip install -r engine\requirements-markitdown.txt
```

For Docling (significantly larger due to PyTorch/OCR dependencies and model caches):

```powershell
python -m venv .engine-docling
.\.engine-docling\Scripts\pip install -r engine\requirements-docling.txt
```

Point the desktop app to the chosen Python environment or wrapper script via the
Engine Manager panel (Strategy B), or host release manifests built with `build_engine.py`
for on-demand download (Strategy A).

## Building Wrapper Descriptors & Manifests

Generate a lightweight zip archive and `engine_manifest.json` (SHA-256 checksum,
entrypoint, version, and estimated post-install download MB — no wheels downloaded):

```powershell
python engine\build_engine.py --engine markitdown --version 0.1.0 --output-dir engine\dist
python engine\build_engine.py --engine docling --version 0.1.0 --output-dir engine\dist
```

## Running Tests

```powershell
python -m unittest discover -s engine -p "test_*.py" -v
```
