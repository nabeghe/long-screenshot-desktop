use std::path::PathBuf;

pub const REPO_URL: &str = "https://github.com/nabeghe/long-screenshot-desktop";
const RELEASES_API: &str =
    "https://api.github.com/repos/nabeghe/long-screenshot-desktop/releases/latest";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub tag_name: String,
    pub html_url: String,
    pub download_url: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateCheckOutcome {
    UpToDate,
    Available(ReleaseInfo),
}

pub fn parse_semver(tag: &str) -> Option<(u64, u64, u64)> {
    let trimmed = tag.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch))
}

pub fn is_newer(remote_tag: &str, current: &str) -> bool {
    match (parse_semver(remote_tag), parse_semver(current)) {
        (Some(r), Some(c)) => r > c,
        _ => false,
    }
}

/// Extract a JSON string field value `"key": "value"` without pulling in serde.
fn extract_json_str(json: &str, key: &str) -> Option<String> {
    let pat = format!("\"{key}\"");
    let pos = json.find(&pat)?;
    let rest = &json[pos + pat.len()..];
    let colon = rest.find(':')?;
    let after_colon = rest[colon + 1..].trim_start();
    if !after_colon.starts_with('"') {
        return None;
    }
    let bytes = after_colon.as_bytes();
    let mut out = String::new();
    let mut i = 1usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\\' && i + 1 < bytes.len() {
            out.push(bytes[i + 1] as char);
            i += 2;
            continue;
        }
        if b == b'"' {
            return Some(out);
        }
        out.push(b as char);
        i += 1;
    }
    None
}

#[allow(dead_code)]
fn extract_linux_asset_url(json: &str, is_appimage: bool) -> Option<String> {
    let suffix = if is_appimage {
        "x86_64.AppImage"
    } else {
        "linux-x86_64"
    };
    let mut search_from = 0usize;
    while let Some(rel_pos) = json[search_from..].find("\"browser_download_url\"") {
        let abs_pos = search_from + rel_pos;
        if let Some(url) = extract_json_str(&json[abs_pos..], "browser_download_url") {
            if url.ends_with(suffix) {
                return Some(url);
            }
        }
        search_from = abs_pos + 22;
    }
    None
}

#[allow(dead_code)]
fn extract_windows_asset_url(json: &str, is_msi: bool) -> Option<String> {
    let suffix = if is_msi {
        "windows-x86_64.msi"
    } else {
        "windows-x86_64.exe"
    };
    let mut search_from = 0usize;
    while let Some(rel_pos) = json[search_from..].find("\"browser_download_url\"") {
        let abs_pos = search_from + rel_pos;
        if let Some(url) = extract_json_str(&json[abs_pos..], "browser_download_url") {
            if url.ends_with(suffix) {
                return Some(url);
            }
        }
        search_from = abs_pos + 22;
    }
    None
}

/// Find the matching platform binary download URL inside GitHub release JSON.
fn extract_platform_asset_url(json: &str) -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        extract_linux_asset_url(json, crate::hotkey::is_running_in_appimage())
    }
    #[cfg(windows)]
    {
        extract_windows_asset_url(json, crate::hotkey::is_msi_install())
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = json;
        None
    }
}

#[cfg(windows)]
fn http_get_bytes(url: &str, timeout_ms: i32, max_bytes: usize) -> Result<Vec<u8>, String> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Networking::WinHttp::*;

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    let url_w = to_wide(url);
    let mut host_buf = vec![0u16; 256];
    let mut path_buf = vec![0u16; 2048];
    let mut comps: URL_COMPONENTS = unsafe { std::mem::zeroed() };
    comps.dwStructSize = std::mem::size_of::<URL_COMPONENTS>() as u32;
    comps.lpszHostName = host_buf.as_mut_ptr();
    comps.dwHostNameLength = host_buf.len() as u32;
    comps.lpszUrlPath = path_buf.as_mut_ptr();
    comps.dwUrlPathLength = path_buf.len() as u32;

    unsafe {
        if WinHttpCrackUrl(url_w.as_ptr(), 0, 0, &mut comps) == 0 {
            return Err("Invalid URL".to_string());
        }
        let agent = to_wide(concat!("LongScreenshot/", env!("CARGO_PKG_VERSION")));
        let session = WinHttpOpen(
            agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        );
        if session.is_null() {
            return Err("WinHttpOpen failed".to_string());
        }
        WinHttpSetTimeouts(session, timeout_ms, timeout_ms, timeout_ms, timeout_ms);

        let host_len = host_buf.iter().position(|&c| c == 0).unwrap_or(0);
        let mut host_w = host_buf[..host_len].to_vec();
        host_w.push(0);
        let connect = WinHttpConnect(session, host_w.as_ptr(), comps.nPort, 0);
        if connect.is_null() {
            WinHttpCloseHandle(session);
            return Err("WinHttpConnect failed".to_string());
        }

        let verb = to_wide("GET");
        let path_len = path_buf.iter().position(|&c| c == 0).unwrap_or(0);
        let mut path_w = path_buf[..path_len].to_vec();
        path_w.push(0);
        let flags = if comps.nPort == 443 {
            WINHTTP_FLAG_SECURE
        } else {
            0
        };
        let req = WinHttpOpenRequest(
            connect,
            verb.as_ptr(),
            path_w.as_ptr(),
            null(),
            null(),
            null(),
            flags,
        );
        if req.is_null() {
            WinHttpCloseHandle(connect);
            WinHttpCloseHandle(session);
            return Err("WinHttpOpenRequest failed".to_string());
        }

        let headers = to_wide("Accept: application/vnd.github+json\r\n");
        let sent = WinHttpSendRequest(req, headers.as_ptr(), headers.len() as u32 - 1, null(), 0, 0, 0);
        let ok = sent != 0 && WinHttpReceiveResponse(req, null_mut()) != 0;
        if !ok {
            WinHttpCloseHandle(req);
            WinHttpCloseHandle(connect);
            WinHttpCloseHandle(session);
            return Err("HTTP request failed".to_string());
        }

        let mut status: u32 = 0;
        let mut status_len = std::mem::size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            req,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            &mut status as *mut u32 as *mut std::ffi::c_void,
            &mut status_len,
            null_mut(),
        );
        if !(200..300).contains(&status) {
            WinHttpCloseHandle(req);
            WinHttpCloseHandle(connect);
            WinHttpCloseHandle(session);
            return Err(format!("HTTP {status}"));
        }

        let mut out = Vec::new();
        let mut chunk = [0u8; 16384];
        loop {
            let mut read: u32 = 0;
            if WinHttpReadData(
                req,
                chunk.as_mut_ptr() as *mut std::ffi::c_void,
                chunk.len() as u32,
                &mut read,
            ) == 0
                || read == 0
            {
                break;
            }
            if out.len() + read as usize > max_bytes {
                WinHttpCloseHandle(req);
                WinHttpCloseHandle(connect);
                WinHttpCloseHandle(session);
                return Err("Payload exceeds size limit".to_string());
            }
            out.extend_from_slice(&chunk[..read as usize]);
        }

        WinHttpCloseHandle(req);
        WinHttpCloseHandle(connect);
        WinHttpCloseHandle(session);
        Ok(out)
    }
}

#[cfg(not(windows))]
fn http_get_bytes(url: &str, timeout_ms: i32, max_bytes: usize) -> Result<Vec<u8>, String> {
    let secs = ((timeout_ms / 1000).max(1)).to_string();
    let out = std::process::Command::new("curl")
        .args([
            "-fsSL",
            "--max-time",
            &secs,
            "-H",
            "Accept: application/vnd.github+json",
            "-A",
            concat!("LongScreenshot/", env!("CARGO_PKG_VERSION")),
            url,
        ])
        .output()
        .map_err(|e| format!("curl failed: {e}"))?;
    if !out.status.success() {
        return Err("HTTP request failed".to_string());
    }
    if out.stdout.len() > max_bytes {
        return Err("Payload exceeds size limit".to_string());
    }
    Ok(out.stdout)
}

/// Checks GitHub Releases for a newer version.
/// Never surfaces errors on 404 (no releases yet), offline, or rate-limit conditions.
pub fn check_for_update() -> UpdateCheckOutcome {
    let Ok(bytes) = http_get_bytes(RELEASES_API, 5000, 1024 * 1024) else {
        return UpdateCheckOutcome::UpToDate;
    };
    let Ok(body) = String::from_utf8(bytes) else {
        return UpdateCheckOutcome::UpToDate;
    };

    let Some(tag_name) = extract_json_str(&body, "tag_name") else {
        return UpdateCheckOutcome::UpToDate;
    };

    if !is_newer(&tag_name, env!("CARGO_PKG_VERSION")) {
        return UpdateCheckOutcome::UpToDate;
    }

    let html_url = extract_json_str(&body, "html_url")
        .unwrap_or_else(|| format!("{REPO_URL}/releases/tag/{tag_name}"));
    let download_url = extract_platform_asset_url(&body);

    UpdateCheckOutcome::Available(ReleaseInfo {
        tag_name,
        html_url,
        download_url,
    })
}

pub fn cleanup_old_binary() {
    #[cfg(windows)]
    if let Ok(exe) = std::env::current_exe() {
        let old = PathBuf::from(format!("{}.old", exe.display()));
        if old.exists() {
            let _ = std::fs::remove_file(old);
        }
    }
}

pub fn perform_self_update(release: &ReleaseInfo) -> Result<(), String> {
    let url = release
        .download_url
        .as_deref()
        .ok_or_else(|| "No matching binary found in this release".to_string())?;

    let bytes = http_get_bytes(url, 60000, 64 * 1024 * 1024)?;

    let tmp_root = std::env::temp_dir().join(format!("longscreenshot_upd_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_root);
    std::fs::create_dir_all(&tmp_root)
        .map_err(|e| format!("Failed to create temp dir: {e}"))?;

    let exe_path = crate::hotkey::current_launch_exe()?;

    #[cfg(windows)]
    {
        if url.ends_with(".msi") {
            let msi_path = tmp_root.join("LongScreenshot-update.msi");
            std::fs::write(&msi_path, &bytes).map_err(|e| format!("Write MSI failed: {e}"))?;
            crate::tray::notify_daemon_quit();
            std::process::Command::new("msiexec")
                .arg("/i")
                .arg(&msi_path)
                .spawn()
                .map_err(|e| format!("Failed to launch Windows Installer: {e}"))?;
            std::process::exit(0);
        }

        let new_bin = tmp_root.join("longscreenshot.exe");
        std::fs::write(&new_bin, &bytes).map_err(|e| format!("Write binary failed: {e}"))?;

        let old_exe = PathBuf::from(format!("{}.old", exe_path.display()));
        let _ = std::fs::remove_file(&old_exe);
        std::fs::rename(&exe_path, &old_exe)
            .map_err(|e| format!("Could not move current binary: {e}"))?;
        if let Err(e) = std::fs::copy(&new_bin, &exe_path) {
            let _ = std::fs::rename(&old_exe, &exe_path);
            return Err(format!("Could not install new binary: {e}"));
        }

        let _ = std::fs::remove_dir_all(&tmp_root);
        let _ = std::process::Command::new(&exe_path).spawn();
        std::process::exit(0);
    }

    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;
        let staged_next = PathBuf::from(format!("{}.new", exe_path.display()));
        std::fs::write(&staged_next, &bytes)
            .map_err(|e| format!("Could not write new binary: {e}"))?;
        std::fs::set_permissions(&staged_next, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("chmod failed: {e}"))?;
        std::fs::rename(&staged_next, &exe_path)
            .map_err(|e| format!("Could not replace binary: {e}"))?;

        let _ = std::fs::remove_dir_all(&tmp_root);
        let _ = std::process::Command::new(&exe_path).spawn();
        std::process::exit(0);
    }

    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (bytes, exe_path, tmp_root);
        Err("Self-update is not supported on this OS".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison_works_with_v_prefix() {
        assert_eq!(parse_semver("v1.0.0"), Some((1, 0, 0)));
        assert_eq!(parse_semver("1.2.3-beta.1"), Some((1, 2, 3)));
        assert!(is_newer("v1.0.1", "1.0.0"));
        assert!(is_newer("v2.0.0", "1.9.9"));
        assert!(!is_newer("v1.0.0", "1.0.0"));
        assert!(!is_newer("v0.9.5", "1.0.0"));
    }

    #[test]
    fn json_helpers_extract_tag_and_asset() {
        let sample = r#"{
            "tag_name": "v1.2.0",
            "html_url": "https://github.com/nabeghe/long-screenshot-desktop/releases/tag/v1.2.0",
            "assets": [
                {"name": "LongScreenshot-v1.2.0-windows-x86_64.exe", "browser_download_url": "https://example.com/LongScreenshot-v1.2.0-windows-x86_64.exe"},
                {"name": "LongScreenshot-v1.2.0-windows-x86_64.msi", "browser_download_url": "https://example.com/LongScreenshot-v1.2.0-windows-x86_64.msi"},
                {"name": "LongScreenshot-v1.2.0-linux-x86_64", "browser_download_url": "https://example.com/LongScreenshot-v1.2.0-linux-x86_64"},
                {"name": "LongScreenshot-v1.2.0-x86_64.AppImage", "browser_download_url": "https://example.com/LongScreenshot-v1.2.0-x86_64.AppImage"}
            ]
        }"#;
        assert_eq!(extract_json_str(sample, "tag_name").as_deref(), Some("v1.2.0"));
        let asset = extract_platform_asset_url(sample);
        assert!(asset.is_some());
        assert_eq!(
            extract_windows_asset_url(sample, false).as_deref(),
            Some("https://example.com/LongScreenshot-v1.2.0-windows-x86_64.exe")
        );
        assert_eq!(
            extract_windows_asset_url(sample, true).as_deref(),
            Some("https://example.com/LongScreenshot-v1.2.0-windows-x86_64.msi")
        );
        assert_eq!(
            extract_linux_asset_url(sample, false).as_deref(),
            Some("https://example.com/LongScreenshot-v1.2.0-linux-x86_64")
        );
        assert_eq!(
            extract_linux_asset_url(sample, true).as_deref(),
            Some("https://example.com/LongScreenshot-v1.2.0-x86_64.AppImage")
        );
        let legacy = r#"{"assets":[{"browser_download_url":"https://example.com/LongScreenshot-v1.1.1-linux-x86_64.AppImage"}]}"#;
        assert_eq!(
            extract_linux_asset_url(legacy, true).as_deref(),
            Some("https://example.com/LongScreenshot-v1.1.1-linux-x86_64.AppImage")
        );
    }
}
