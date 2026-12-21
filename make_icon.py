"""Render the app's SVG mark to PNG and a Windows ICO using Qt and stdlib."""
from __future__ import annotations

from pathlib import Path

from PIL import Image
from PySide6.QtCore import QByteArray, QRectF, Qt
from PySide6.QtGui import QImage, QPainter
from PySide6.QtSvg import QSvgRenderer

ROOT = Path(__file__).parent
renderer = QSvgRenderer(QByteArray((ROOT / "app_icon.svg").read_bytes()))
sizes = (16, 24, 32, 48, 64, 128, 256)
images: dict[int, QImage] = {}
for size in sizes:
    image = QImage(size, size, QImage.Format.Format_ARGB32)
    image.fill(Qt.GlobalColor.transparent)
    painter = QPainter(image)
    painter.setRenderHint(QPainter.RenderHint.Antialiasing)
    renderer.render(painter, QRectF(0, 0, size, size))
    painter.end()
    images[size] = image

images[256].save(str(ROOT / "app_icon.png"), "PNG")
Image.open(ROOT / "app_icon.png").save(ROOT / "app_icon.ico", sizes=[(size, size) for size in sizes])
