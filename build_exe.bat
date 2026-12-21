@echo off
setlocal
cd /d "%~dp0"
where py >nul 2>nul
if errorlevel 1 (
  set "PYTHON=python"
) else (
  set "PYTHON=py -3"
)
%PYTHON% -m pip install -r requirements.txt
if errorlevel 1 exit /b 1
%PYTHON% make_icon.py
if errorlevel 1 exit /b 1
%PYTHON% -m PyInstaller --noconfirm --clean --windowed --name MarkdownConverter --icon app_icon.ico --add-data "app_icon.png;." --collect-all markitdown markitdown_desktop.py
if errorlevel 1 exit /b 1
where ISCC.exe >nul 2>nul
if errorlevel 1 (
  echo PyInstaller app is ready in dist\MarkdownConverter\MarkdownConverter.exe
  echo Install Inno Setup 6, then run: ISCC.exe installer\windows.iss
  exit /b 0
)
ISCC.exe installer\windows.iss
