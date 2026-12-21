#!/usr/bin/env python3
"""Build lightweight optional engine bundle descriptors and manifests.

Creates a small zip archive containing the zero-dependency ``convert_cli.py``
wrapper, the engine's requirements file, README, and ``engine_manifest.json``
along with a standalone manifest JSON file carrying SHA-256 checksums and
estimated post-install download sizes for Strategy A (on-demand download) and
Strategy B (separate install).

This helper intentionally does NOT download or vendor multi-hundred-MB Python
wheels or ML models.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import zipfile
from dataclasses import dataclass
from datetime import datetime, timezone
from pathlib import Path
from typing import Any

ENGINE_DIR = Path(__file__).resolve().parent


@dataclass(frozen=True)
class EngineSpec:
    engine_id: str
    display_name: str
    requirements_file: str
    estimated_download_mb: int
    supported_extensions: tuple[str, ...]
    description: str


ENGINE_SPECS: dict[str, EngineSpec] = {
    "markitdown": EngineSpec(
        engine_id="markitdown",
        display_name="Microsoft MarkItDown",
        requirements_file="requirements-markitdown.txt",
        estimated_download_mb=180,
        supported_extensions=(
            ".pdf",
            ".docx",
            ".pptx",
            ".xlsx",
            ".xls",
            ".html",
            ".htm",
            ".csv",
            ".json",
            ".xml",
            ".txt",
        ),
        description=(
            "Optional Python engine for broad Office, PDF, HTML, CSV, JSON, and XML "
            "conversion without bundling Python in the main Tauri installer."
        ),
    ),
    "docling": EngineSpec(
        engine_id="docling",
        display_name="Docling",
        requirements_file="requirements-docling.txt",
        estimated_download_mb=1200,
        supported_extensions=(
            ".pdf",
            ".docx",
            ".pptx",
            ".xlsx",
            ".html",
            ".htm",
            ".png",
            ".jpg",
            ".jpeg",
            ".tiff",
        ),
        description=(
            "Optional layout-aware Python engine with heavy ML/OCR dependencies "
            "for complex PDFs and scanned documents."
        ),
    ),
}


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(65536), b""):
            digest.update(chunk)
    return digest.hexdigest()


def build_bundle(
    engine_id: str,
    version: str,
    output_dir: Path,
    download_url: str | None = None,
    source_dir: Path = ENGINE_DIR,
) -> tuple[Path, Path, dict[str, Any]]:
    """Build a wrapper bundle zip and standalone ``engine_manifest.json``."""
    if engine_id not in ENGINE_SPECS:
        raise ValueError(f"Unsupported engine '{engine_id}'. Expected one of: {', '.join(ENGINE_SPECS)}")

    spec = ENGINE_SPECS[engine_id]
    convert_cli = source_dir / "convert_cli.py"
    requirements = source_dir / spec.requirements_file
    readme = source_dir / "README.md"

    missing = [str(p) for p in (convert_cli, requirements) if not p.is_file()]
    if missing:
        raise FileNotFoundError(f"Missing required engine source file(s): {', '.join(missing)}")

    output_dir.mkdir(parents=True, exist_ok=True)
    archive_name = f"markdownconverter-engine-{engine_id}-{version}.zip"
    archive_path = output_dir / archive_name
    manifest_path = output_dir / f"engine_manifest-{engine_id}.json"

    base_manifest: dict[str, Any] = {
        "schemaVersion": 1,
        "engine": spec.engine_id,
        "name": spec.display_name,
        "description": spec.description,
        "version": version,
        "entrypoint": "convert_cli.py",
        "requirementsFile": spec.requirements_file,
        "cliProtocol": {
            "checkArgs": ["--check", "--engine", spec.engine_id],
            "singleArgs": ["--engine", spec.engine_id, "--input", "<src>", "--output", "<dst>"],
            "batchArgs": ["--batch", "--engine", spec.engine_id],
        },
        "supportedExtensions": list(spec.supported_extensions),
        "estimatedDownloadMb": spec.estimated_download_mb,
        "bundleIncludesWheels": False,
        "generatedAt": datetime.now(timezone.utc).isoformat().replace("+00:00", "Z"),
    }

    with zipfile.ZipFile(archive_path, "w", compression=zipfile.ZIP_DEFLATED) as zf:
        zf.write(convert_cli, arcname="convert_cli.py")
        zf.write(requirements, arcname=spec.requirements_file)
        if readme.is_file():
            zf.write(readme, arcname="README.md")
        zf.writestr(
            "engine_manifest.json",
            json.dumps(base_manifest, indent=2, sort_keys=True) + "\n",
        )

    checksum = sha256_file(archive_path)
    full_manifest = {
        **base_manifest,
        "archiveFile": archive_name,
        "archiveSizeBytes": archive_path.stat().st_size,
        "sha256": checksum,
        "downloadUrl": download_url,
    }
    manifest_path.write_text(
        json.dumps(full_manifest, indent=2, sort_keys=True) + "\n",
        encoding="utf-8",
    )
    return archive_path, manifest_path, full_manifest


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        description="Generate Strategy A/B optional engine wrapper zip and engine_manifest.json."
    )
    parser.add_argument(
        "--engine",
        required=True,
        choices=tuple(ENGINE_SPECS.keys()),
        help="Optional engine to package a descriptor for.",
    )
    parser.add_argument(
        "--version",
        default="0.1.0",
        help="Bundle version string (default: 0.1.0).",
    )
    parser.add_argument(
        "--output-dir",
        type=Path,
        default=ENGINE_DIR / "dist",
        help="Directory to write the zip bundle and manifest JSON into.",
    )
    parser.add_argument(
        "--download-url",
        default=None,
        help="Optional HTTPS URL where the release archive will be hosted.",
    )
    return parser


def main(argv: list[str] | None = None) -> int:
    args = build_parser().parse_args(argv)
    archive_path, manifest_path, manifest = build_bundle(
        engine_id=args.engine,
        version=args.version,
        output_dir=args.output_dir,
        download_url=args.download_url,
    )
    print(json.dumps(
        {
            "archive": str(archive_path),
            "manifest": str(manifest_path),
            "sha256": manifest["sha256"],
            "archiveSizeBytes": manifest["archiveSizeBytes"],
            "estimatedDownloadMb": manifest["estimatedDownloadMb"],
        },
        indent=2,
    ))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
