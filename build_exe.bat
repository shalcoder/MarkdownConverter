@echo off
setlocal
cd /d "%~dp0"
if not exist ".venv\Scripts\python.exe" python -m venv .venv
if errorlevel 1 exit /b 1
set "PYTHON=%~dp0.venv\Scripts\python.exe"
%PYTHON% -m pip install -r requirements.txt
if errorlevel 1 exit /b 1
%PYTHON% make_icon.py
if errorlevel 1 exit /b 1
%PYTHON% -m PyInstaller --noconfirm --clean --windowed --name MarkdownConverter --icon app_icon.ico --add-data "app_icon.png;." --collect-all markitdown --collect-all magika markitdown_desktop.py
if errorlevel 1 exit /b 1
where ISCC.exe >nul 2>nul
if errorlevel 1 (
  if exist "%LOCALAPPDATA%\Programs\Inno Setup 6\ISCC.exe" (
    "%LOCALAPPDATA%\Programs\Inno Setup 6\ISCC.exe" installer\windows.iss
    if errorlevel 1 exit /b 1
    exit /b 0
  )
  if exist "%ProgramFiles(x86)%\Inno Setup 6\ISCC.exe" (
    "%ProgramFiles(x86)%\Inno Setup 6\ISCC.exe" installer\windows.iss
    if errorlevel 1 exit /b 1
    exit /b 0
  )
  echo PyInstaller app is ready in dist\MarkdownConverter\MarkdownConverter.exe
  echo Install Inno Setup 6 to create dist\MarkdownConverter-Setup.exe
  exit /b 1
)
ISCC.exe installer\windows.iss
