# MarkdownConverter

An open-source Windows desktop app for batch document-to-Markdown conversion, powered by Microsoft MarkItDown. MarkdownConverter is an independent project and is not an official Microsoft application.

## For users

Download and run `MarkdownConverter-Setup.exe` from a release. The installer bundles the application, Python runtime, MarkItDown and the selected local document converters; users do not need to install Python or use a terminal.

Choose files or folders, including nested folders, then click **Convert**. The app preserves the original files. Folder inputs create a sibling `<folder>_Markdown` output tree. Loose files go to `Markdown_Output` next to the source. Existing Markdown outputs are skipped.

Conversions use local processing for supported formats. Some formats may have converter-specific limitations; errors appear in the results table. The app does not need an API key or account.

## Build from source

For development, install Python 3.10 or newer and run `run.bat`. To package the standalone app and installer, install Inno Setup 6, then run `build_exe.bat`. PyInstaller creates `dist\MarkdownConverter`; Inno Setup creates `dist\MarkdownConverter-Setup.exe`.

The selected MarkItDown extras cover PDF, Word, PowerPoint and Excel formats. The app does not bundle optional Azure services, audio transcription or YouTube integrations.

## License

MarkdownConverter is MIT licensed. Third-party notices are in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
