from __future__ import annotations

import importlib
import io
import json
import subprocess
import sys
import tempfile
import types
import unittest
import zipfile
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path
from unittest import mock

ENGINE_DIR = Path(__file__).resolve().parent
if str(ENGINE_DIR) not in sys.path:
    sys.path.insert(0, str(ENGINE_DIR))

build_engine = importlib.import_module("build_engine")
convert_cli = importlib.import_module("convert_cli")


def _make_mock_markitdown_module(convert_fn, version: str = "0.1.9") -> types.ModuleType:
    mod = types.ModuleType("markitdown")
    mod.__version__ = version

    class FakeMarkItDown:
        def __init__(self, enable_plugins: bool = False):
            self.enable_plugins = enable_plugins

        def convert(self, path: str):
            return types.SimpleNamespace(markdown=convert_fn(path))

    mod.MarkItDown = FakeMarkItDown
    return mod


def _make_mock_docling_modules(convert_fn, version: str = "2.5.0") -> tuple[types.ModuleType, types.ModuleType]:
    base = types.ModuleType("docling")
    base.__version__ = version
    conv_mod = types.ModuleType("docling.document_converter")

    class FakeDocumentConverter:
        def convert(self, path: str):
            text = convert_fn(path)
            doc = types.SimpleNamespace(export_to_markdown=lambda: text)
            return types.SimpleNamespace(document=doc)

    conv_mod.DocumentConverter = FakeDocumentConverter
    return base, conv_mod


def _run_cli(args: list[str], stdin_text: str = "") -> tuple[int, str, str]:
    stdout_buf = io.StringIO()
    stderr_buf = io.StringIO()
    with (
        mock.patch.object(sys, "stdin", io.StringIO(stdin_text)),
        redirect_stdout(stdout_buf),
        redirect_stderr(stderr_buf),
    ):
        try:
            code = convert_cli.main(args)
        except SystemExit as exc:
            code = int(exc.code) if isinstance(exc.code, int) else 1
    return code, stdout_buf.getvalue(), stderr_buf.getvalue()


class TestConvertCli(unittest.TestCase):
    def test_check_missing_engine_returns_unavailable_json_and_exit_0(self) -> None:
        with mock.patch.dict(sys.modules, {"markitdown": None}):
            code, out, err = _run_cli(["--check", "--engine", "markitdown"])
        self.assertEqual(code, 0)
        self.assertEqual(err, "")
        payload = json.loads(out.strip())
        self.assertEqual(payload["engine"], "markitdown")
        self.assertFalse(payload["available"])
        self.assertIsNone(payload["version"])
        self.assertIsInstance(payload["error"], str)
        self.assertTrue(payload["error"])

    def test_check_mocked_markitdown_available(self) -> None:
        fake_mod = _make_mock_markitdown_module(lambda p: "ok", version="0.1.9")
        with (
            mock.patch.dict(sys.modules, {"markitdown": fake_mod}),
            mock.patch("importlib.metadata.version", return_value="0.1.9"),
        ):
            code, out, _ = _run_cli(["--check", "--engine", "markitdown"])
        self.assertEqual(code, 0)
        payload = json.loads(out.strip())
        self.assertEqual(
            payload,
            {
                "engine": "markitdown",
                "available": True,
                "version": "0.1.9",
                "error": None,
            },
        )

    def test_check_mocked_docling_available(self) -> None:
        base, conv_mod = _make_mock_docling_modules(lambda p: "ok", version="2.4.1")
        with (
            mock.patch.dict(
                sys.modules,
                {"docling": base, "docling.document_converter": conv_mod},
            ),
            mock.patch("importlib.metadata.version", return_value="2.4.1"),
        ):
            code, out, _ = _run_cli(["--check", "--engine", "docling"])
        self.assertEqual(code, 0)
        payload = json.loads(out.strip())
        self.assertEqual(
            payload,
            {
                "engine": "docling",
                "available": True,
                "version": "2.4.1",
                "error": None,
            },
        )

    def test_single_file_markitdown_conversion_success(self) -> None:
        fake_mod = _make_mock_markitdown_module(lambda p: f"# Converted\n\nFrom {Path(p).name}")
        with tempfile.TemporaryDirectory() as tmp:
            src = Path(tmp) / "sample.docx"
            dst = Path(tmp) / "out" / "sample.md"
            src.write_bytes(b"fake docx content")

            with mock.patch.dict(sys.modules, {"markitdown": fake_mod}):
                code, out, _ = _run_cli(
                    ["--engine", "markitdown", "--input", str(src), "--output", str(dst)]
                )

            self.assertEqual(code, 0)
            payload = json.loads(out.strip())
            self.assertEqual(payload["status"], "converted")
            self.assertEqual(payload["engine"], "markitdown")
            self.assertEqual(payload["source"], str(src))
            self.assertEqual(payload["destination"], str(dst))
            self.assertEqual(payload["details"], str(dst))
            self.assertEqual(dst.read_text(encoding="utf-8"), "# Converted\n\nFrom sample.docx\n")

    def test_single_file_docling_conversion_success(self) -> None:
        base, conv_mod = _make_mock_docling_modules(lambda p: "## Docling Output\n")
        with tempfile.TemporaryDirectory() as tmp:
            src = Path(tmp) / "report.pdf"
            dst = Path(tmp) / "report.md"
            src.write_bytes(b"%PDF-1.4")

            with mock.patch.dict(
                sys.modules,
                {"docling": base, "docling.document_converter": conv_mod},
            ):
                code, out, _ = _run_cli(
                    ["--engine", "docling", "--input", str(src), "--output", str(dst)]
                )

            self.assertEqual(code, 0)
            payload = json.loads(out.strip())
            self.assertEqual(payload["status"], "converted")
            self.assertEqual(payload["engine"], "docling")
            self.assertEqual(dst.read_text(encoding="utf-8"), "## Docling Output\n")

    def test_skip_existing_never_overwrites(self) -> None:
        called = False

        def convert_fn(_path: str) -> str:
            nonlocal called
            called = True
            return "SHOULD NOT BE WRITTEN"

        fake_mod = _make_mock_markitdown_module(convert_fn)
        with tempfile.TemporaryDirectory() as tmp:
            src = Path(tmp) / "doc.txt"
            dst = Path(tmp) / "doc.md"
            src.write_text("source text", encoding="utf-8")
            dst.write_text("original content\n", encoding="utf-8")

            with mock.patch.dict(sys.modules, {"markitdown": fake_mod}):
                code, out, _ = _run_cli(
                    ["--engine", "markitdown", "--input", str(src), "--output", str(dst)]
                )

            self.assertEqual(code, 0)
            self.assertFalse(called)
            payload = json.loads(out.strip())
            self.assertEqual(payload["status"], "skipped")
            self.assertEqual(dst.read_text(encoding="utf-8"), "original content\n")

    def test_exclusive_open_handles_file_exists_race(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            src = Path(tmp) / "doc.txt"
            dst = Path(tmp) / "doc.md"
            src.write_text("hello", encoding="utf-8")

            def convert_and_create_dst(_path: str) -> str:
                dst.write_text("winner", encoding="utf-8")
                return "loser"

            fake_mod = _make_mock_markitdown_module(convert_and_create_dst)
            with mock.patch.dict(sys.modules, {"markitdown": fake_mod}):
                code, out, _ = _run_cli(
                    ["--engine", "markitdown", "--input", str(src), "--output", str(dst)]
                )

            self.assertEqual(code, 0)
            payload = json.loads(out.strip())
            self.assertEqual(payload["status"], "skipped")
            self.assertEqual(dst.read_text(encoding="utf-8"), "winner")

    def test_missing_engine_single_file_exits_2(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            src = Path(tmp) / "a.pdf"
            dst = Path(tmp) / "a.md"
            src.write_bytes(b"data")
            with mock.patch.dict(sys.modules, {"docling.document_converter": None}):
                code, out, _ = _run_cli(
                    ["--engine", "docling", "--input", str(src), "--output", str(dst)]
                )
        self.assertEqual(code, 2)
        payload = json.loads(out.strip())
        self.assertEqual(payload["status"], "failed")
        self.assertEqual(payload["engine"], "docling")
        self.assertIn("not available", payload["details"].lower())

    def test_missing_engine_batch_exits_2(self) -> None:
        with mock.patch.dict(sys.modules, {"markitdown": None}):
            code, out, err = _run_cli(
                ["--batch", "--engine", "markitdown"],
                stdin_text='{"source":"a.txt","destination":"a.md"}\n',
            )
        self.assertEqual(code, 2)
        self.assertEqual(out, "")
        self.assertIn("not available", err.lower())

    def test_missing_source_fails_with_exit_1(self) -> None:
        fake_mod = _make_mock_markitdown_module(lambda p: "nope")
        with tempfile.TemporaryDirectory() as tmp:
            src = Path(tmp) / "does-not-exist.pdf"
            dst = Path(tmp) / "nested" / "out.md"
            with mock.patch.dict(sys.modules, {"markitdown": fake_mod}):
                code, out, _ = _run_cli(
                    ["--engine", "markitdown", "--input", str(src), "--output", str(dst)]
                )
            self.assertEqual(code, 1)
            payload = json.loads(out.strip())
            self.assertEqual(payload["status"], "failed")
            self.assertFalse(dst.parent.exists())

    def test_batch_mode_json_lines_mixed_results(self) -> None:
        def convert_fn(path: str) -> str:
            if path.endswith("bad.pdf"):
                raise RuntimeError("corrupt file")
            return f"ok:{Path(path).name}"

        fake_mod = _make_mock_markitdown_module(convert_fn)
        with tempfile.TemporaryDirectory() as tmp:
            good_src = Path(tmp) / "good.docx"
            good_dst = Path(tmp) / "good.md"
            skip_src = Path(tmp) / "skip.docx"
            skip_dst = Path(tmp) / "skip.md"
            bad_src = Path(tmp) / "bad.pdf"
            bad_dst = Path(tmp) / "bad.md"

            good_src.write_bytes(b"1")
            skip_src.write_bytes(b"2")
            skip_dst.write_text("keep me", encoding="utf-8")
            bad_src.write_bytes(b"3")

            lines = [
                json.dumps({"source": str(good_src), "destination": str(good_dst)}),
                "",
                json.dumps({"source": str(skip_src), "destination": str(skip_dst)}),
                json.dumps({"source": str(bad_src), "destination": str(bad_dst)}),
                "{not valid json",
            ]
            with mock.patch.dict(sys.modules, {"markitdown": fake_mod}):
                code, out, _ = _run_cli(
                    ["--batch", "--engine", "markitdown"],
                    stdin_text="\n".join(lines) + "\n",
                )

            self.assertEqual(code, 1)
            results = [json.loads(line) for line in out.strip().splitlines()]
            self.assertEqual(len(results), 4)
            self.assertEqual([r["status"] for r in results], ["converted", "skipped", "failed", "failed"])
            self.assertEqual(good_dst.read_text(encoding="utf-8"), "ok:good.docx\n")
            self.assertEqual(skip_dst.read_text(encoding="utf-8"), "keep me")
            self.assertIn("corrupt file", results[2]["details"])

    def test_batch_mode_all_ok_exits_0(self) -> None:
        fake_mod = _make_mock_markitdown_module(lambda p: "clean")
        with tempfile.TemporaryDirectory() as tmp:
            src = Path(tmp) / "a.txt"
            dst = Path(tmp) / "a.md"
            src.write_text("hi", encoding="utf-8")
            stdin_text = json.dumps({"source": str(src), "destination": str(dst)}) + "\n"
            with mock.patch.dict(sys.modules, {"markitdown": fake_mod}):
                code, out, _ = _run_cli(["--batch", "--engine", "markitdown"], stdin_text=stdin_text)
        self.assertEqual(code, 0)
        self.assertEqual(json.loads(out.strip())["status"], "converted")

    def test_invalid_arguments_exit_2(self) -> None:
        for bad_args in (
            ["--engine", "unknown", "--check"],
            ["--engine", "markitdown"],
            ["--engine", "markitdown", "--input", "only-input.pdf"],
            ["--engine", "markitdown", "--check", "--batch"],
            ["--engine", "markitdown", "--batch", "--input", "a.pdf", "--output", "a.md"],
        ):
            code, _, _ = _run_cli(bad_args)
            self.assertEqual(code, 2, f"Expected exit 2 for {bad_args}")

    def test_subprocess_check_contract(self) -> None:
        proc = subprocess.run(
            [sys.executable, str(ENGINE_DIR / "convert_cli.py"), "--check", "--engine", "markitdown"],
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(proc.returncode, 0)
        payload = json.loads(proc.stdout.strip())
        self.assertEqual(set(payload.keys()), {"engine", "available", "version", "error"})
        self.assertEqual(payload["engine"], "markitdown")
        self.assertIsInstance(payload["available"], bool)

    def test_build_engine_creates_zip_and_manifest(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            archive_path, manifest_path, manifest = build_engine.build_bundle(
                engine_id="markitdown",
                version="1.2.3",
                output_dir=Path(tmp),
                download_url="https://example.invalid/markitdown-1.2.3.zip",
            )
            self.assertTrue(archive_path.is_file())
            self.assertTrue(manifest_path.is_file())
            self.assertEqual(manifest["engine"], "markitdown")
            self.assertEqual(manifest["version"], "1.2.3")
            self.assertEqual(manifest["entrypoint"], "convert_cli.py")
            self.assertEqual(len(manifest["sha256"]), 64)
            self.assertEqual(manifest["sha256"], build_engine.sha256_file(archive_path))
            self.assertFalse(manifest["bundleIncludesWheels"])

            with zipfile.ZipFile(archive_path, "r") as zf:
                names = set(zf.namelist())
                self.assertIn("convert_cli.py", names)
                self.assertIn("requirements-markitdown.txt", names)
                self.assertIn("engine_manifest.json", names)


if __name__ == "__main__":
    unittest.main()
