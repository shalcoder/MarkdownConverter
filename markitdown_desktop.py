from __future__ import annotations

import hashlib
import json
import re
import sys
import urllib.error
import urllib.request
import webbrowser
from dataclasses import dataclass
from pathlib import Path

from PySide6.QtCore import QSettings, Qt, QThread, QTimer, Signal
from PySide6.QtGui import QFont
from PySide6.QtWidgets import (
    QApplication,
    QCheckBox,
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

APP_VERSION = "0.2.0"
RELEASES_API_URL = "https://api.github.com/repos/shalcoder/MarkdownConverter/releases/latest"
RELEASES_PAGE_URL = "https://github.com/shalcoder/MarkdownConverter/releases/latest"
_SEMVER_RE = re.compile(r"^[vV]?(\d+(?:\.\d+)*)")


def _parse_semver(version: str) -> tuple[int, ...] | None:
    match = _SEMVER_RE.match(version.strip())
    if not match:
        return None
    return tuple(int(part) for part in match.group(1).split("."))


def is_newer_version(latest: str, current: str) -> bool:
    latest_parts = _parse_semver(latest)
    current_parts = _parse_semver(current)
    if latest_parts is None or current_parts is None:
        return False
    width = max(len(latest_parts), len(current_parts))
    padded_latest = latest_parts + (0,) * (width - len(latest_parts))
    padded_current = current_parts + (0,) * (width - len(current_parts))
    return padded_latest > padded_current


def _select_windows_asset(assets: list[dict]) -> dict | None:
    best: dict | None = None
    best_rank = 99
    for asset in assets:
        if not isinstance(asset, dict):
            continue
        name = str(asset.get("name") or "").lower()
        url = str(asset.get("browser_download_url") or "")
        if not url.startswith("https://"):
            continue
        if name.endswith("-setup.exe"):
            rank = 0
        elif name.endswith(".exe"):
            rank = 1
        elif name.endswith(".msi"):
            rank = 2
        else:
            continue
        if rank < best_rank:
            best = asset
            best_rank = rank
    return best


def fetch_latest_release(timeout: float = 8.0) -> dict[str, object]:
    request = urllib.request.Request(
        RELEASES_API_URL,
        headers={
            "Accept": "application/vnd.github+json",
            "User-Agent": f"MarkdownConverter/{APP_VERSION}",
        },
    )
    with urllib.request.urlopen(request, timeout=timeout) as response:
        payload = json.loads(response.read().decode("utf-8"))

    tag_name = str(payload.get("tag_name") or "").strip()
    latest_version = tag_name.lstrip("vV") or APP_VERSION
    release_url = str(payload.get("html_url") or RELEASES_PAGE_URL)
    if not release_url.startswith("https://"):
        release_url = RELEASES_PAGE_URL
    assets = payload.get("assets") if isinstance(payload.get("assets"), list) else []
    asset = _select_windows_asset(assets)
    asset_name = str(asset.get("name") or "") if asset else ""
    asset_url = str(asset.get("browser_download_url") or "") if asset else ""
    asset_size = int(asset.get("size") or 0) if asset else 0

    return {
        "current_version": APP_VERSION,
        "latest_version": latest_version,
        "update_available": is_newer_version(latest_version, APP_VERSION),
        "release_url": release_url,
        "release_name": str(payload.get("name") or f"v{latest_version}"),
        "asset_name": asset_name,
        "asset_url": asset_url,
        "asset_size_bytes": asset_size,
    }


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


class UpdateCheckThread(QThread):
    update_checked = Signal(object, bool)
    check_failed = Signal(str, bool)

    def __init__(self, manual: bool):
        super().__init__()
        self.manual = manual

    def run(self) -> None:
        try:
            info = fetch_latest_release(timeout=8.0)
            self.update_checked.emit(info, self.manual)
        except urllib.error.HTTPError as exc:
            detail = f"HTTP {exc.code}"
            if exc.code == 403:
                detail = "GitHub rate limit reached"
            self.check_failed.emit(detail, self.manual)
        except Exception as exc:  # noqa: BLE001 - network errors must not crash the desktop UI
            self.check_failed.emit(str(exc), self.manual)


class MainWindow(QMainWindow):
    def __init__(self):
        super().__init__()
        self.setWindowTitle(f"MarkdownConverter v{APP_VERSION}")
        self.setMinimumSize(780, 560)
        self.resize(940, 680)
        self.inputs: list[Path] = []
        self.worker: ConverterThread | None = None
        self.update_worker: UpdateCheckThread | None = None
        self.settings = QSettings("MarkdownConverter", "Desktop")
        self._build_ui()
        asset_root = Path(getattr(sys, "_MEIPASS", Path(__file__).parent))
        icon_path = asset_root / "app_icon.png"
        if icon_path.exists():
            from PySide6.QtGui import QIcon

            self.setWindowIcon(QIcon(str(icon_path)))
        if self.auto_check_checkbox.isChecked():
            QTimer.singleShot(300, lambda: self.check_for_updates(manual=False))

    def _build_ui(self) -> None:
        self.setStyleSheet("""
            QMainWindow { background: #f5f6f4; }
            QWidget { color: #202522; font-family: 'Segoe UI'; font-size: 10pt; }
            QFrame#panel { background: #ffffff; border: 1px solid #dfe4df; border-radius: 8px; }
            QLabel#title { font-size: 23pt; font-weight: 650; color: #183c32; }
            QLabel#versionBadge { background: #e5efe9; color: #176b4a; border: 1px solid #c5d9cd; border-radius: 10px; padding: 2px 9px; font-size: 9pt; font-weight: 600; }
            QLabel#subtitle, QLabel#muted { color: #68746d; }
            QCheckBox { color: #536057; spacing: 6px; }
            QPushButton { min-height: 34px; padding: 0 14px; border-radius: 5px; border: 1px solid #cbd4cc; background: #fff; }
            QPushButton:hover { background: #eef3ef; }
            QPushButton:disabled { color: #9ba49d; }
            QPushButton#primary { color: white; background: #176b4a; border-color: #176b4a; font-weight: 600; }
            QPushButton#primary:hover { background: #12573c; }
            QPushButton#updateButton { min-height: 30px; padding: 0 12px; font-size: 9.5pt; }
            QTableWidget { background: white; border: 0; gridline-color: #edf0ed; selection-background-color: #e8f2ec; }
            QTableWidget::item { padding: 4px 10px; }
            QHeaderView::section { background: #f5f7f5; padding: 8px 10px; border: 0; border-bottom: 1px solid #dfe4df; color: #536057; font-weight: 600; }
            QProgressBar { min-height: 10px; max-height: 10px; border: 0; border-radius: 5px; background: #e7ebe8; }
            QProgressBar::chunk { border-radius: 5px; background: #23815a; }
        """)

        root = QWidget()
        layout = QVBoxLayout(root)
        layout.setContentsMargins(28, 24, 28, 22)
        layout.setSpacing(16)

        header = QHBoxLayout()
        title_col = QVBoxLayout()
        title_col.setSpacing(2)
        title_row = QHBoxLayout()
        title_row.setSpacing(10)
        title = QLabel("MarkdownConverter")
        title.setObjectName("title")
        version_badge = QLabel(f"v{APP_VERSION}")
        version_badge.setObjectName("versionBadge")
        title_row.addWidget(title)
        title_row.addWidget(version_badge, 0, Qt.AlignmentFlag.AlignVCenter)
        title_row.addStretch(1)
        subtitle = QLabel("Turn documents into Markdown, in batches.")
        subtitle.setObjectName("subtitle")
        title_col.addLayout(title_row)
        title_col.addWidget(subtitle)
        header.addLayout(title_col, 1)

        update_col = QVBoxLayout()
        update_col.setSpacing(6)
        update_col.setAlignment(Qt.AlignmentFlag.AlignRight | Qt.AlignmentFlag.AlignVCenter)
        self.check_updates_button = QPushButton("Check for updates")
        self.check_updates_button.setObjectName("updateButton")
        self.auto_check_checkbox = QCheckBox("Auto-check updates")
        auto_check_default = self.settings.value("auto_check_updates", True, type=bool)
        self.auto_check_checkbox.setChecked(bool(auto_check_default))
        update_col.addWidget(self.check_updates_button, 0, Qt.AlignmentFlag.AlignRight)
        update_col.addWidget(self.auto_check_checkbox, 0, Qt.AlignmentFlag.AlignRight)
        header.addLayout(update_col)
        layout.addLayout(header)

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
        self.progress.setTextVisible(False)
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
        header_view = self.table.horizontalHeader()
        header_view.setMinimumSectionSize(108)
        header_view.setStretchLastSection(True)
        header_view.setSectionResizeMode(0, header_view.ResizeMode.Stretch)
        header_view.setSectionResizeMode(1, header_view.ResizeMode.ResizeToContents)
        self.table.setColumnWidth(1, 112)
        self.table.verticalHeader().setVisible(False)
        self.table.setAlternatingRowColors(True)
        layout.addWidget(self.table, 1)

        foot = QLabel(
            f"MarkdownConverter v{APP_VERSION} · Powered by Microsoft MarkItDown · "
            "folder inputs create *_Markdown; loose files go to Markdown_Output."
        )
        foot.setObjectName("muted")
        foot.setWordWrap(True)
        layout.addWidget(foot)
        self.setCentralWidget(root)

        self.add_files_button.clicked.connect(self.add_files)
        self.add_folder_button.clicked.connect(self.add_folder)
        self.clear_button.clicked.connect(self.clear_inputs)
        self.convert_button.clicked.connect(self.convert)
        self.check_updates_button.clicked.connect(lambda: self.check_for_updates(manual=True))
        self.auto_check_checkbox.toggled.connect(self._on_auto_check_toggled)
        self.setAcceptDrops(True)

    def _on_auto_check_toggled(self, checked: bool) -> None:
        self.settings.setValue("auto_check_updates", checked)

    def check_for_updates(self, manual: bool = True) -> None:
        if self.update_worker is not None and self.update_worker.isRunning():
            return
        if manual:
            self.check_updates_button.setEnabled(False)
            self.check_updates_button.setText("Checking…")
            self.status_label.setText("Checking GitHub Releases for updates…")
        self.update_worker = UpdateCheckThread(manual=manual)
        self.update_worker.update_checked.connect(self._on_update_checked)
        self.update_worker.check_failed.connect(self._on_update_check_failed)
        self.update_worker.start()

    def _reset_update_button(self) -> None:
        self.check_updates_button.setEnabled(True)
        self.check_updates_button.setText("Check for updates")

    def _on_update_checked(self, info: dict[str, object], manual: bool) -> None:
        self._reset_update_button()
        latest_version = str(info.get("latest_version") or APP_VERSION)
        if bool(info.get("update_available")):
            self.status_label.setText(f"Update available: v{APP_VERSION} → v{latest_version}")
            self._show_update_dialog(info)
        elif manual:
            self.status_label.setText(f"You're up to date (v{APP_VERSION}).")

    def _on_update_check_failed(self, error: str, manual: bool) -> None:
        self._reset_update_button()
        if manual:
            self.status_label.setText(f"Update check failed: {error}")

    def _show_update_dialog(self, info: dict[str, object]) -> None:
        latest_version = str(info.get("latest_version") or APP_VERSION)
        release_url = str(info.get("release_url") or RELEASES_PAGE_URL)
        asset_name = str(info.get("asset_name") or "")
        asset_url = str(info.get("asset_url") or "")
        asset_size = int(info.get("asset_size_bytes") or 0)

        details = [f"MarkdownConverter v{latest_version} is available (you have v{APP_VERSION})."]
        if asset_name:
            size_note = f" ({asset_size / (1024 * 1024):.1f} MB)" if asset_size > 0 else ""
            details.append(f"Installer: {asset_name}{size_note}")

        box = QMessageBox(self)
        box.setWindowTitle("Update available")
        box.setIcon(QMessageBox.Icon.Information)
        box.setText("\n".join(details))
        download_button = box.addButton("Download update", QMessageBox.ButtonRole.AcceptRole)
        release_button = None
        if asset_url and asset_url != release_url:
            release_button = box.addButton("View release", QMessageBox.ButtonRole.ActionRole)
        box.addButton("Later", QMessageBox.ButtonRole.RejectRole)
        box.exec()

        clicked = box.clickedButton()
        target_url = ""
        if clicked == download_button:
            target_url = asset_url or release_url
        elif release_button is not None and clicked == release_button:
            target_url = release_url
        if target_url.startswith("https://"):
            webbrowser.open(target_url)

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
