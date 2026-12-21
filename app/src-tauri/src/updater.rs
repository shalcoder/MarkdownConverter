use std::process::Command;

pub const ALLOWED_DOWNLOAD_PREFIX: &str =
    "https://github.com/shalcoder/MarkdownConverter/releases/download/";

pub fn get_app_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

pub fn validate_external_url(url: &str) -> Result<String, String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err("URL cannot be empty.".to_string());
    }
    if !trimmed.starts_with("https://") {
        return Err("Only https:// URLs are allowed.".to_string());
    }
    if trimmed
        .chars()
        .any(|c| c.is_whitespace() || c.is_control())
    {
        return Err("URL must not contain whitespace or control characters.".to_string());
    }
    let after_scheme = &trimmed["https://".len()..];
    let host = after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("");
    if host.is_empty() {
        return Err("URL must include a host.".to_string());
    }
    Ok(trimmed.to_string())
}

pub fn validate_update_download(
    download_url: &str,
    file_name: &str,
) -> Result<(String, String), String> {
    let url = validate_external_url(download_url)?;
    if !url.starts_with(ALLOWED_DOWNLOAD_PREFIX) {
        return Err(
            "Update download URL must come from the official MarkdownConverter GitHub releases."
                .to_string(),
        );
    }
    let rel_url = &url[ALLOWED_DOWNLOAD_PREFIX.len()..];
    if rel_url.is_empty() || rel_url.contains("..") {
        return Err("Update download URL path is invalid.".to_string());
    }

    let name = file_name.trim();
    if name.is_empty() {
        return Err("Installer file name cannot be empty.".to_string());
    }
    if name
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '/' | '\\' | ':'))
    {
        return Err("Installer file name must be a plain basename.".to_string());
    }
    if name.contains("..") {
        return Err("Installer file name must not contain '..'.".to_string());
    }
    let lower = name.to_ascii_lowercase();
    if !(lower.ends_with(".exe") || lower.ends_with(".msi")) {
        return Err("Installer file must end with .exe or .msi.".to_string());
    }

    Ok((url, name.to_string()))
}

#[cfg(target_os = "windows")]
fn configure_hidden_window(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

pub fn open_external_url(url: &str) -> Result<(), String> {
    let safe_url = validate_external_url(url)?;

    #[cfg(target_os = "windows")]
    {
        let mut cmd = Command::new("rundll32.exe");
        cmd.args(["url.dll,FileProtocolHandler", &safe_url]);
        configure_hidden_window(&mut cmd);
        cmd.spawn()
            .map_err(|e| format!("Failed to open browser: {e}"))?;
        Ok(())
    }

    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(&safe_url)
            .spawn()
            .map_err(|e| format!("Failed to open browser: {e}"))?;
        Ok(())
    }

    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        Command::new("xdg-open")
            .arg(&safe_url)
            .spawn()
            .map_err(|e| format!("Failed to open browser: {e}"))?;
        Ok(())
    }
}

pub fn download_and_run_update(download_url: &str, file_name: &str) -> Result<String, String> {
    let (safe_url, safe_name) = validate_update_download(download_url, file_name)?;

    #[cfg(target_os = "windows")]
    {
        use std::fs;

        let updates_dir = std::env::temp_dir().join("MarkdownConverterUpdates");
        fs::create_dir_all(&updates_dir)
            .map_err(|e| format!("Failed to create update directory: {e}"))?;
        let dest = updates_dir.join(&safe_name);
        let _ = fs::remove_file(&dest);

        let dest_str = dest.to_string_lossy().into_owned();
        let mut cmd = Command::new("curl.exe");
        cmd.args(["-fsSL", "-o", &dest_str, &safe_url]);
        configure_hidden_window(&mut cmd);

        let output = match cmd.output() {
            Ok(out) => out,
            Err(e) => {
                let _ = fs::remove_file(&dest);
                return Err(format!("Failed to start curl.exe for update download: {e}"));
            }
        };

        if !output.status.success() {
            let _ = fs::remove_file(&dest);
            let stderr = String::from_utf8_lossy(&output.stderr);
            let detail = stderr.trim();
            return Err(if detail.is_empty() {
                format!("Update download failed (exit status {}).", output.status)
            } else {
                format!("Update download failed: {detail}")
            });
        }

        let file_len = fs::metadata(&dest).map(|m| m.len()).unwrap_or(0);
        if file_len == 0 {
            let _ = fs::remove_file(&dest);
            return Err("Downloaded update installer is empty.".to_string());
        }

        let launch_res = if safe_name.to_ascii_lowercase().ends_with(".msi") {
            Command::new("msiexec.exe")
                .args(["/i", &dest_str])
                .spawn()
        } else {
            Command::new(&dest).spawn()
        };

        launch_res.map_err(|e| format!("Downloaded installer but failed to launch it: {e}"))?;
        Ok(dest_str)
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = (safe_url, safe_name);
        Err(
            "In-app installer launch is supported on Windows only. Open the release page to download this update."
                .to_string(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_version_matches_cargo_pkg_version() {
        assert_eq!(get_app_version(), env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn validate_external_url_allows_only_clean_https() {
        assert_eq!(
            validate_external_url("https://github.com/shalcoder/MarkdownConverter/releases")
                .unwrap(),
            "https://github.com/shalcoder/MarkdownConverter/releases"
        );
        assert!(validate_external_url("http://github.com").is_err());
        assert!(validate_external_url("file:///C:/Windows/System32/calc.exe").is_err());
        assert!(validate_external_url("javascript:alert(1)").is_err());
        assert!(validate_external_url("https://").is_err());
        assert!(validate_external_url("https://example.com/a b").is_err());
        assert!(validate_external_url("https://example.com/\nfoo").is_err());
        assert!(validate_external_url("").is_err());
    }

    #[test]
    fn validate_update_download_enforces_repo_prefix_and_basename() {
        let exe_url = "https://github.com/shalcoder/MarkdownConverter/releases/download/v0.2.1/MarkdownConverter_0.2.1_x64-setup.exe";
        assert!(validate_update_download(exe_url, "MarkdownConverter_0.2.1_x64-setup.exe").is_ok());

        let msi_url = "https://github.com/shalcoder/MarkdownConverter/releases/download/v0.2.1/MarkdownConverter_0.2.1_x64_en-US.msi";
        assert!(validate_update_download(msi_url, "MarkdownConverter_0.2.1_x64_en-US.msi").is_ok());

        // Wrong repository / scheme / traversal
        assert!(validate_update_download(
            "https://github.com/evil/MarkdownConverter/releases/download/v0.2.1/a.exe",
            "a.exe"
        )
        .is_err());
        assert!(validate_update_download(
            "http://github.com/shalcoder/MarkdownConverter/releases/download/v0.2.1/a.exe",
            "a.exe"
        )
        .is_err());
        assert!(validate_update_download(
            "https://github.com/shalcoder/MarkdownConverter/releases/download/v0.2.1/../a.exe",
            "a.exe"
        )
        .is_err());

        // Bad filenames
        assert!(validate_update_download(exe_url, "../evil.exe").is_err());
        assert!(validate_update_download(exe_url, "sub/setup.exe").is_err());
        assert!(validate_update_download(exe_url, "sub\\setup.exe").is_err());
        assert!(validate_update_download(exe_url, "C:setup.exe").is_err());
        assert!(validate_update_download(exe_url, "setup.bat").is_err());
        assert!(validate_update_download(exe_url, "setup.zip").is_err());
        assert!(validate_update_download(exe_url, "").is_err());
        assert!(validate_update_download(exe_url, "setup file.exe").is_err());
    }
}
