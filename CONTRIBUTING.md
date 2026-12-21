# Contributing

Thanks for helping improve MarkdownConverter.

## Development setup

- Use Python 3.10 or newer on Windows.
- Run `run.bat` to install the development dependencies and start the desktop app.
- Run `python -m compileall -q markitdown_desktop.py make_icon.py` to check syntax.
- Run `ruff check .` for lint checks.
- For a Windows package, install Inno Setup 6 and run `build_exe.bat`.

## Pull requests

Create a focused branch from `main`, describe the user impact, and include the checks you ran. Pull requests should pass CI, dependency review, and CodeQL before merging. Keep changes to third-party libraries and generated installer files out of source commits.
