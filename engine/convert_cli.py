#!/usr/bin/env python3
"""Zero-dependency CLI wrapper for optional Markdown conversion engines.

Uses only the Python standard library and lazily imports ``markitdown`` or
``docling`` only when invoked for a specific engine.

CLI contract:
  python convert_cli.py --check --engine <markitdown|docling>
      Prints {"engine", "available", "version", "error"} and exits 0.

  python convert_cli.py --engine <markitdown|docling> --input <src> --output <dst>
      Never overwrites an existing <dst>. Prints
      {"status", "engine", "source", "destination", "details"}.
      Exits 0 on converted/skipped, 1 on failed, 2 on invalid args or
      unavailable engine.

  python convert_cli.py --batch --engine <markitdown|docling>
      Reads JSON lines ({"source", "destination"}) from stdin and emits one
      result JSON line per input line to stdout.
"""

from __future__ import annotations

import argparse
import importlib
import importlib.metadata
import json
import sys
from pathlib import Path
from typing import Any

SUPPORTED_ENGINES = ("markitdown", "docling")

_ENGINE_DIST_NAMES = {
    "markitdown": "markitdown",
    "docling": "docling",
}


def _emit_json(payload: dict[str, Any]) -> None:
    if hasattr(sys.stdout, "reconfigure"):
        try:
            sys.stdout.reconfigure(encoding="utf-8", errors="replace")
        except Exception:  # noqa: BLE001 - best-effort stream reconfiguration
            pass
    sys.stdout.write(json.dumps(payload, ensure_ascii=False) + "\n")
    sys.stdout.flush()


def _get_package_version(engine: str, module: Any) -> str | None:
    dist_name = _ENGINE_DIST_NAMES[engine]
    try:
        return importlib.metadata.version(dist_name)
    except importlib.metadata.PackageNotFoundError:
        raw = getattr(module, "__version__", None)
        return str(raw) if raw is not None else None


def check_engine(engine: str) -> dict[str, Any]:
    """Check whether the requested optional engine can be imported."""
    try:
        if engine == "markitdown":
            module = importlib.import_module("markitdown")
            if not hasattr(module, "MarkItDown"):
                raise ImportError("markitdown module does not expose MarkItDown")
        elif engine == "docling":
            module = importlib.import_module("docling.document_converter")
            if not hasattr(module, "DocumentConverter"):
                raise ImportError(
                    "docling.document_converter does not expose DocumentConverter"
                )
            try:
                base_module = importlib.import_module("docling")
                module = base_module
            except Exception:  # noqa: BLE001 - version fallback only
                pass
        else:
            return {
                "engine": engine,
                "available": False,
                "version": None,
                "error": f"Unsupported engine: {engine}",
            }

        return {
            "engine": engine,
            "available": True,
            "version": _get_package_version(engine, module),
            "error": None,
        }
    except Exception as exc:  # noqa: BLE001 - report missing/broken optional deps cleanly
        return {
            "engine": engine,
            "available": False,
            "version": None,
            "error": f"{type(exc).__name__}: {exc}",
        }


def _load_converter(engine: str) -> tuple[Any | None, str | None]:
    """Lazily instantiate the converter for ``engine``."""
    try:
        if engine == "markitdown":
            mod = importlib.import_module("markitdown")
            return mod.MarkItDown(enable_plugins=False), None
        if engine == "docling":
            mod = importlib.import_module("docling.document_converter")
            return mod.DocumentConverter(), None
        return None, f"Unsupported engine: {engine}"
    except Exception as exc:  # noqa: BLE001 - surface optional import/init errors
        return None, f"Engine '{engine}' is not available: {type(exc).__name__}: {exc}"


def _convert_with_instance(engine: str, converter: Any, source: Path) -> str:
    if engine == "markitdown":
        converted = converter.convert(str(source))
        text = getattr(converted, "markdown", None)
        if text is None:
            text = getattr(converted, "text_content", "")
        return "" if text is None else str(text)
    if engine == "docling":
        converted = converter.convert(str(source))
        document = getattr(converted, "document", None)
        if document is None or not hasattr(document, "export_to_markdown"):
            raise RuntimeError("Docling result did not expose document.export_to_markdown()")
        text = document.export_to_markdown()
        return "" if text is None else str(text)
    raise ValueError(f"Unsupported engine: {engine}")


def _result(
    status: str,
    engine: str,
    source: str,
    destination: str,
    details: str,
) -> dict[str, Any]:
    return {
        "status": status,
        "engine": engine,
        "source": source,
        "destination": destination,
        "details": details,
    }


def convert_file(
    engine: str,
    converter: Any,
    source_str: str,
    destination_str: str,
) -> dict[str, Any]:
    """Convert one file without ever overwriting an existing destination."""
    source = Path(source_str)
    destination = Path(destination_str)

    if destination.exists():
        return _result(
            "skipped",
            engine,
            source_str,
            destination_str,
            "Markdown file already exists",
        )

    if not source.exists() or not source.is_file():
        return _result(
            "failed",
            engine,
            source_str,
            destination_str,
            f"Source file does not exist: {source_str}",
        )

    try:
        markdown = _convert_with_instance(engine, converter, source)
        destination.parent.mkdir(parents=True, exist_ok=True)
        # Exclusive creation prevents overwriting a file created mid-conversion.
        with destination.open("x", encoding="utf-8", newline="\n") as out:
            out.write(markdown)
            if markdown and not markdown.endswith("\n"):
                out.write("\n")
        return _result("converted", engine, source_str, destination_str, destination_str)
    except FileExistsError:
        return _result(
            "skipped",
            engine,
            source_str,
            destination_str,
            "Markdown file already exists",
        )
    except Exception as exc:  # noqa: BLE001 - isolate per-file failures in batch mode
        return _result(
            "failed",
            engine,
            source_str,
            destination_str,
            f"{type(exc).__name__}: {exc}",
        )


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        description="Modular CLI wrapper for optional Markdown conversion engines."
    )
    parser.add_argument(
        "--engine",
        required=True,
        choices=SUPPORTED_ENGINES,
        help="Optional conversion engine to inspect or run.",
    )
    parser.add_argument(
        "--check",
        action="store_true",
        help="Check whether the engine is installed and print JSON status.",
    )
    parser.add_argument(
        "--batch",
        action="store_true",
        help="Read JSON lines ({source, destination}) from stdin and emit result JSON lines.",
    )
    parser.add_argument(
        "--input",
        dest="input_path",
        help="Source document path (single-file mode).",
    )
    parser.add_argument(
        "--output",
        dest="output_path",
        help="Destination Markdown path (single-file mode; never overwritten).",
    )
    return parser


def _run_single(engine: str, source_str: str, destination_str: str) -> int:
    converter, err = _load_converter(engine)
    if err is not None or converter is None:
        _emit_json(
            _result(
                "failed",
                engine,
                source_str,
                destination_str,
                err or f"Engine '{engine}' could not be initialized",
            )
        )
        return 2

    res = convert_file(engine, converter, source_str, destination_str)
    _emit_json(res)
    return 1 if res["status"] == "failed" else 0


def _run_batch(engine: str) -> int:
    converter, err = _load_converter(engine)
    if err is not None or converter is None:
        sys.stderr.write((err or f"Engine '{engine}' could not be initialized") + "\n")
        sys.stderr.flush()
        return 2

    any_failed = False
    for raw_line in sys.stdin:
        line = raw_line.strip()
        if not line:
            continue
        try:
            item = json.loads(line)
        except json.JSONDecodeError as exc:
            any_failed = True
            _emit_json(
                _result("failed", engine, "", "", f"Invalid JSON input line: {exc}")
            )
            continue

        if not isinstance(item, dict):
            any_failed = True
            _emit_json(
                _result(
                    "failed",
                    engine,
                    "",
                    "",
                    "Batch input line must be a JSON object with 'source' and 'destination'",
                )
            )
            continue

        source_str = item.get("source")
        destination_str = item.get("destination")
        if not isinstance(source_str, str) or not source_str or not isinstance(destination_str, str) or not destination_str:
            any_failed = True
            _emit_json(
                _result(
                    "failed",
                    engine,
                    source_str if isinstance(source_str, str) else "",
                    destination_str if isinstance(destination_str, str) else "",
                    "Batch item must include non-empty string 'source' and 'destination' fields",
                )
            )
            continue

        res = convert_file(engine, converter, source_str, destination_str)
        if res["status"] == "failed":
            any_failed = True
        _emit_json(res)

    return 1 if any_failed else 0


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)

    has_io = args.input_path is not None or args.output_path is not None
    if args.check:
        if args.batch or has_io:
            parser.error("--check cannot be combined with --batch, --input, or --output")
        _emit_json(check_engine(args.engine))
        return 0

    if args.batch:
        if has_io:
            parser.error("--batch cannot be combined with --input or --output")
        return _run_batch(args.engine)

    if not args.input_path or not args.output_path:
        parser.error("single-file mode requires both --input and --output (or use --check / --batch)")

    return _run_single(args.engine, args.input_path, args.output_path)


if __name__ == "__main__":
    raise SystemExit(main())
