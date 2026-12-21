from __future__ import annotations

import hashlib
import sys
from dataclasses import dataclass
from pathlib import Path

from PySide6.QtCore import QThread, Signal
from PySide6.QtGui import QFont
from PySide6.QtWidgets import (
    QApplication,
    QFileDialog,
    QFrame,
    QHBoxLayout,
    QLabel,
    QMainWindow,
    QMessageBox,
    QProgressBar,
    QPushButton,
    QTableWidget,
    QTableWidgetItem,
    QVBoxLayout,
    QWidget,
)


@dataclass(frozen=True)
class ConversionJob:
    source: Path
    destination: Path


def collect_jobs(inputs: list[Path]) -> list[ConversionJob]:
    """Create one output tree for each chosen folder, plus one for loose files."""
    jobs: list[ConversionJob] = []
    seen: set[Path] = set()
    file_jobs: list[tuple[Path, Path]] = []

    for selected in inputs:
        selected = selected.resolve()
        if selected.is_dir():
            output_root = selected.parent / f"{selected.name}_Markdown"
            for source in selected.rglob("*"):
                if not source.is_file() or source.suffix.lower() == ".md":
                    continue
                if output_root in source.parents:
                    continue
                resolved = source.resolve()
                if resolved in seen:
                    continue
                seen.add(resolved)
                destination = output_root / source.relative_to(selected).with_suffix(".md")
                jobs.append(ConversionJob(resolved, destination))
        elif selected.is_file() and selected.suffix.lower() != ".md" and selected not in seen:
            seen.add(selected)
            file_jobs.append((selected, selected.parent / "Markdown_Output" / f"{selected.stem}.md"))

    for source, destination in file_jobs:
        # Keep duplicate basenames from separate directories distinct.
        root = destination.parent
        if any(job.destination == destination for job in jobs):
            suffix = hashlib.sha1(str(source).encode("utf-8")).hexdigest()[:8]
            destination = root / f"{source.stem}_{suffix}.md"
        jobs.append(ConversionJob(source, destination))
    return jobs


class ConverterThread(QThread):
    progress = Signal(int, int, str)
    result = Signal(str, str, str)
    finished_summary = Signal(int, int, int)

    def __init__(self, jobs: list[ConversionJob]):
        super().__init__()
        self.jobs = jobs

    def run(self) -> None:
        try:
            from markitdown import MarkItDown

            converter = MarkItDown(enable_plugins=False)
        except Exception as exc:  # noqa: BLE001 - surface converter startup failures in the UI
            self.result.emit("", "Failed", f"Could not load MarkItDown: {exc}")
            self.finished_summary.emit(0, 0, len(self.jobs))
            return

        success = skipped = failed = 0
        for index, job in enumerate(self.jobs, start=1):
            self.progress.emit(index - 1, len(self.jobs), job.source.name)
            if job.destination.exists():
                skipped += 1
                self.result.emit(str(job.source), "Skipped", "Markdown file already exists")
                continue
            try:
                converted = converter.convert(str(job.source))
                job.destination.parent.mkdir(parents=True, exist_ok=True)
                # Exclusive creation prevents overwriting a file created during conversion.
                with job.destination.open("x", encoding="utf-8", newline="\n") as output:
                    output.write(converted.markdown or "")
                    if converted.markdown and not converted.markdown.endswith("\n"):
                        output.write("\n")
                success += 1
                self.result.emit(str(job.source), "Converted", str(job.destination))
            except FileExistsError:
                skipped += 1
                self.result.emit(str(job.source), "Skipped", "Markdown file already exists")
            except Exception as exc:  # noqa: BLE001 - one broken document must not stop the batch
                failed += 1
                self.result.emit(str(job.source), "Failed", str(exc))
            self.progress.emit(index, len(self.jobs), job.source.name)
        self.finished_summary.emit(success, skipped, failed)


class MainWindow(QMainWindow):
    def __init__(self):
        super().__init__()
        self.setWindowTitle("MarkdownConverter")
        self.setMinimumSize(780, 560)
        self.resize(940, 680)
        self.inputs: list[Path] = []
        self.worker: ConverterThread | None = None
        self._build_ui()
        asset_root = Path(getattr(sys, "_MEIPASS", Path(__file__).parent))
        icon_path = asset_root / "app_icon.png"
        if icon_path.exists():
            from PySide6.QtGui import QIcon

            self.setWindowIcon(QIcon(str(icon_path)))

    def _build_ui(self) -> None:
        self.setStyleSheet("""
            QMainWindow { background: #f5f6f4; }
            QWidget { color: #202522; font-family: 'Segoe UI'; font-size: 10pt; }
            QFrame#panel { background: #ffffff; border: 1px solid #dfe4df; border-radius: 8px; }
            QLabel#title { font-size: 23pt; font-weight: 650; color: #183c32; }
            QLabel#subtitle, QLabel#muted { color: #68746d; }
            QPushButton { min-height: 34px; padding: 0 14px; border-radius: 5px; border: 1px solid #cbd4cc; background: #fff; }
            QPushButton:hover { background: #eef3ef; }
            QPushButton:disabled { color: #9ba49d; }
            QPushButton#primary { color: white; background: #176b4a; border-color: #176b4a; font-weight: 600; }
            QPushButton#primary:hover { background: #12573c; }
            QTableWidget { background: white; border: 0; gridline-color: #edf0ed; selection-background-color: #e8f2ec; }
            QHeaderView::section { background: #f5f7f5; padding: 8px; border: 0; border-bottom: 1px solid #dfe4df; color: #536057; font-weight: 600; }
            QProgressBar { min-height: 10px; max-height: 10px; border: 0; border-radius: 5px; background: #e7ebe8; text-align: center; }
            QProgressBar::chunk { border-radius: 5px; background: #23815a; }
        """)

        root = QWidget()
        layout = QVBoxLayout(root)
        layout.setContentsMargins(28, 24, 28, 22)
        layout.setSpacing(16)

        title = QLabel("MarkdownConverter")
        title.setObjectName("title")
        subtitle = QLabel("Turn documents into Markdown, in batches.")
        subtitle.setObjectName("subtitle")
        layout.addWidget(title)
        layout.addWidget(subtitle)

        panel = QFrame()
        panel.setObjectName("panel")
        panel_layout = QVBoxLayout(panel)
        panel_layout.setContentsMargins(18, 16, 18, 16)
        panel_layout.setSpacing(12)
        actions = QHBoxLayout()
        self.add_files_button = QPushButton("Add files")
        self.add_folder_button = QPushButton("Add folder")
        self.clear_button = QPushButton("Clear")
        self.convert_button = QPushButton("Convert")
        self.convert_button.setObjectName("primary")
        actions.addWidget(self.add_files_button)
        actions.addWidget(self.add_folder_button)
        actions.addWidget(self.clear_button)
        actions.addStretch(1)
        actions.addWidget(self.convert_button)
        panel_layout.addLayout(actions)
        self.input_label = QLabel("No files or folders selected")
        self.input_label.setObjectName("muted")
        panel_layout.addWidget(self.input_label)
        self.progress = QProgressBar()
        self.progress.setRange(0, 1)
        self.progress.setValue(0)
        panel_layout.addWidget(self.progress)
        self.status_label = QLabel("Choose files or folders to get started.")
        self.status_label.setObjectName("muted")
        panel_layout.addWidget(self.status_label)
        layout.addWidget(panel)

        results_label = QLabel("Conversion results")
        results_label.setFont(QFont("Segoe UI", 12, QFont.Weight.DemiBold))
        layout.addWidget(results_label)
        self.table = QTableWidget(0, 3)
        self.table.setHorizontalHeaderLabels(["Source", "Status", "Details"])
        self.table.horizontalHeader().setStretchLastSection(True)
        self.table.horizontalHeader().setSectionResizeMode(0, self.table.horizontalHeader().ResizeMode.Stretch)
        self.table.horizontalHeader().setSectionResizeMode(1, self.table.horizontalHeader().ResizeMode.ResizeToContents)
        self.table.verticalHeader().setVisible(False)
        self.table.setAlternatingRowColors(True)
        layout.addWidget(self.table, 1)

        foot = QLabel("Powered by Microsoft MarkItDown · folder inputs create *_Markdown; loose files go to Markdown_Output.")
        foot.setObjectName("muted")
        foot.setWordWrap(True)
        layout.addWidget(foot)
        self.setCentralWidget(root)

        self.add_files_button.clicked.connect(self.add_files)
        self.add_folder_button.clicked.connect(self.add_folder)
        self.clear_button.clicked.connect(self.clear_inputs)
        self.convert_button.clicked.connect(self.convert)
        self.setAcceptDrops(True)

    def add_files(self) -> None:
        names, _ = QFileDialog.getOpenFileNames(self, "Choose documents")
        self.add_paths([Path(name) for name in names])

    def add_folder(self) -> None:
        name = QFileDialog.getExistingDirectory(self, "Choose a folder")
        if name:
            self.add_paths([Path(name)])

    def add_paths(self, paths: list[Path]) -> None:
        known = {path.resolve() for path in self.inputs}
        self.inputs.extend(path for path in paths if path.exists() and path.resolve() not in known)
        self.input_label.setText(f"{len(self.inputs)} input location(s) selected") if self.inputs else self.input_label.setText("No files or folders selected")
        self.status_label.setText("Ready to convert. Existing Markdown files will be skipped.")

    def clear_inputs(self) -> None:
        self.inputs.clear()
        self.input_label.setText("No files or folders selected")
        self.status_label.setText("Choose files or folders to get started.")
        self.table.setRowCount(0)
        self.progress.setRange(0, 1)
        self.progress.setValue(0)

    def convert(self) -> None:
        jobs = collect_jobs(self.inputs)
        if not jobs:
            QMessageBox.information(self, "Nothing to convert", "Choose a folder containing files or select one or more files.")
            return
        self.table.setRowCount(0)
        self.progress.setRange(0, len(jobs))
        self.progress.setValue(0)
        self._set_busy(True)
        self.status_label.setText(f"Preparing {len(jobs)} file(s)…")
        self.worker = ConverterThread(jobs)
        self.worker.progress.connect(self.on_progress)
        self.worker.result.connect(self.add_result)
        self.worker.finished_summary.connect(self.on_finished)
        self.worker.start()

    def _set_busy(self, busy: bool) -> None:
        self.add_files_button.setEnabled(not busy)
        self.add_folder_button.setEnabled(not busy)
        self.clear_button.setEnabled(not busy)
        self.convert_button.setEnabled(not busy)

    def on_progress(self, done: int, total: int, name: str) -> None:
        self.progress.setValue(done)
        self.status_label.setText(f"Converting {done + 1} of {total}: {name}")

    def add_result(self, source: str, status: str, details: str) -> None:
        row = self.table.rowCount()
        self.table.insertRow(row)
        self.table.setItem(row, 0, QTableWidgetItem(Path(source).name if source else "MarkItDown"))
        self.table.setItem(row, 1, QTableWidgetItem(status))
        self.table.setItem(row, 2, QTableWidgetItem(details))
        self.table.scrollToBottom()

    def on_finished(self, success: int, skipped: int, failed: int) -> None:
        self._set_busy(False)
        self.progress.setValue(self.progress.maximum())
        self.status_label.setText(f"Finished · {success} converted · {skipped} skipped · {failed} failed")
        if failed:
            self.status_label.setToolTip("Open the results table to see conversion errors.")

    def dragEnterEvent(self, event) -> None:
        if event.mimeData().hasUrls():
            event.acceptProposedAction()

    def dropEvent(self, event) -> None:
        self.add_paths([Path(url.toLocalFile()) for url in event.mimeData().urls() if url.isLocalFile()])
        event.acceptProposedAction()


def main() -> int:
    app = QApplication(sys.argv)
    app.setApplicationName("MarkdownConverter")
    window = MainWindow()
    window.show()
    return app.exec()


if __name__ == "__main__":
    raise SystemExit(main())
