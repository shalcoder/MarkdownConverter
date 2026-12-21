# Migration & Distribution Guide

This guide compares the legacy PySide6 + PyInstaller desktop build with the new
modular Tauri v2 + Rust desktop architecture, documents distribution trade-offs,
and lists exact Windows build prerequisites and commands.

## Legacy vs. New Architecture

| Area | Legacy (`markitdown_desktop.py`) | New (`app/` + `engine/`) |
| --- | --- | --- |
| UI Shell | PySide6 (Qt6 widgets) | Tauri v2 + React + TypeScript + Vite (uses OS WebView2) |
| Core Backend | Python 3.x + `QThread` | Rust (`scanner`, `converters`, `engine_manager`) |
| Built-in Conversion | None (requires bundled MarkItDown) | Lightweight Rust core (text, CSV, JSON, XML, HTML, DOCX, XLSX, PPTX, basic PDF text) |
| Advanced Engines | MarkItDown bundled unconditionally | Optional `markitdown` & `docling` via `engine/convert_cli.py` |
| Python Runtime in Installer | Bundled via PyInstaller | Not bundled in the core installer |
| Existing `.md` Safety | Skipped via exclusive `"x"` open | Preserved: exclusive creation in both Rust (`create_new(true)`) and Python (`"x"`) |
| Legacy Measured Artifacts | `dist\MarkdownConverter-Setup.exe`: **86.3 MB** (86,272,595 bytes)<br>Unpacked `dist\MarkdownConverter\`: **284.7 MB** (284,672,356 bytes) | Target: **5–10 MB** installer *(unverified until compiled with Rust + MSVC)* |

## Distribution Strategies

### Strategy A — Small Core Installer + On-Demand Engine Download (Recommended Default)
- Ship the lightweight Tauri installer with the built-in Rust core only.
- When a user needs MarkItDown or Docling, the app downloads the optional engine
  bundle descriptor (`engine/build_engine.py` → zip + `engine_manifest.json` with
  SHA-256 checksum) into the app's local engine cache (`engines/<id>/`).
- **Pros:** Minimal initial download for users who only need fast basic conversions.
- **Cons:** Requires hosting versioned release artifacts and an internet connection
  the first time an optional engine is installed.

### Strategy B — Separate Engine Download / Bring-Your-Own Environment
- Ship the lightweight Tauri installer separately from optional engine installs.
- Users install `engine/requirements-markitdown.txt` or `engine/requirements-docling.txt`
  into their own Python venv (or download a separate engine package) and point
  the app to the executable/script path in the Engine Manager.
- **Pros:** Works well for offline/enterprise environments and users who already
  maintain Python environments.
- **Cons:** Extra setup step compared to built-in conversion.

### Strategy C — Fully Bundled Installer
- Bundle the desktop shell, Python runtime, MarkItDown (and optionally Docling +
  models) into a single installer — similar to the legacy PyInstaller + Inno Setup
  approach (`build_exe.bat`).
- **Pros:** Single offline file with zero post-install downloads.
- **Cons:** Large installer (legacy MarkItDown-only setup is already ~86.3 MB
  compressed / ~284.7 MB unpacked; bundling Docling adds hundreds of MB to >1 GB).

## Installer Size vs. Total Disk Usage

A **5–10 MB installer target is NOT the same as total post-install disk usage**:

- **Core installer size** covers only the compiled Tauri binary, frontend assets,
  and icons (relying on the system Microsoft Edge WebView2 runtime on Windows 10/11).
- **WebView2 runtime** is already present on most modern Windows systems; if missing,
  Windows/the bootstrapper installs it separately.
- **Optional Python engine caches** are counted separately in the Engine Manager:
  - `markitdown` (`pdf,docx,pptx,xlsx,xls` extras) + Python dependencies typically
    occupies roughly **150–250 MB** on disk (estimate, varies by platform and wheels).
  - `docling` + ML/OCR libraries and downloaded layout model weights can occupy
    **~900 MB to multiple GB** on disk (estimate).
- The app reports installer target and engine cache bytes separately via `get_storage_info`.

## Windows Build Prerequisites

Building the Tauri v2 desktop executable and Windows installer requires:

1. **Node.js** (LTS / v20+ recommended) and `npm`
2. **Rust toolchain** via [`rustup`](https://rustup.rs/) (`stable-x86_64-pc-windows-msvc`)
3. **Visual Studio Build Tools** (or Visual Studio) with the **"Desktop development with C++"**
   workload (MSVC compiler, Windows SDK, C++ linker)
4. **Microsoft Edge WebView2 Runtime** (preinstalled on Windows 11 and most updated
   Windows 10 machines; needed to run and test the compiled app)
5. **Python 3.10+** *(optional at runtime — only required to test or run `engine/convert_cli.py`
   and optional Python engines)*

## Build Commands

```powershell
# 1. Verify optional engine CLI wrapper (stdlib only)
python -m unittest discover -s engine -p "test_*.py" -v
python engine\convert_cli.py --check --engine markitdown
python engine\convert_cli.py --check --engine docling

# 2. Build frontend & Tauri desktop app + Windows installer
cd app
npm install
npx tauri build
```

Release installer artifacts are written under `app\src-tauri\target\release\bundle\`.

## Verification Status & Honest Caveat

The current build environment has Node.js, npm, and Python installed, **not**
`rustc`/`cargo` or MSVC Build Tools. Therefore:

- The exact final **installer size in MB** (whether it lands within the 5–10 MB
  target) **cannot be confirmed until compiled on a Windows machine with Rust +
  MSVC Build Tools installed**.
- Rust compiler warnings/errors, crate resolution, and installer bundling behavior
  must also be verified during that first native `npx tauri build` run.
- Legacy Python files (`markitdown_desktop.py`, `requirements.txt`, `build_exe.bat`,
  `.spec` files) remain intact during migration so the existing release workflow
  continues to work unchanged.
