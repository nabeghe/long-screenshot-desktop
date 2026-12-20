use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppConfig {
    pub hotkey: String,
    pub save_dir: PathBuf,
    pub auto_save: bool,
    pub copy_clipboard: bool,
    pub dim_outside: bool,
    pub keep_static_sides: bool,
    pub tolerance: i32,
    pub auto_check_updates: bool,
    pub run_in_background: bool,
    pub start_on_login: bool,
    pub open_folder_after_done: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            hotkey: "Ctrl+Alt+E".to_string(),
            save_dir: default_save_dir(),
            auto_save: true,
            copy_clipboard: true,
            dim_outside: true,
            keep_static_sides: false,
            tolerance: 20,
            auto_check_updates: true,
            run_in_background: true,
            start_on_login: !is_portable_mode(),
            open_folder_after_done: false,
        }
    }
}

/// Returns `true` when `exe_dir` contains a portable marker (`portable`, `portable.txt`)
/// or a side-by-side configuration file (`config.ini` / `config.conf`).
pub fn is_portable_dir(exe_dir: &Path) -> bool {
    exe_dir.join("portable").exists()
        || exe_dir.join("portable.txt").exists()
        || exe_dir.join("config.ini").exists()
        || exe_dir.join("config.conf").exists()
}

/// Returns the executable's directory when running in portable mode.
pub fn portable_root_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    if is_portable_dir(dir) {
        Some(dir.to_path_buf())
    } else {
        None
    }
}

/// Returns `true` when LongScreenshot is running in self-contained portable mode.
pub fn is_portable_mode() -> bool {
    portable_root_dir().is_some()
}

pub fn default_save_dir() -> PathBuf {
    if let Some(dir) = portable_root_dir() {
        return dir.join("Screenshots");
    }
    #[cfg(windows)]
    {
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            return PathBuf::from(profile).join("Pictures").join("LongScreenshot");
        }
    }
    #[cfg(not(windows))]
    {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join("Pictures").join("LongScreenshot");
        }
    }
    PathBuf::from("LongScreenshot")
}

pub fn config_dir() -> Option<PathBuf> {
    if let Some(dir) = portable_root_dir() {
        return Some(dir);
    }
    #[cfg(windows)]
    {
        std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("LongScreenshot"))
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config").join("longscreenshot"))
    }
}

pub fn config_file_path() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        config_dir().map(|d| d.join("config.ini"))
    }
    #[cfg(not(windows))]
    {
        config_dir().map(|d| d.join("config.conf"))
    }
}

impl AppConfig {
    pub fn load() -> Self {
        let Some(path) = config_file_path() else {
            return Self::default();
        };
        Self::load_from(&path)
    }

    pub fn load_from(path: &Path) -> Self {
        let mut cfg = Self::default();
        let Ok(content) = fs::read_to_string(path) else {
            return cfg;
        };
        for line in content.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let key = k.trim();
            let val = v.trim();
            match key {
                "hotkey" if !val.is_empty() => cfg.hotkey = val.to_string(),
                "save_dir" if !val.is_empty() => cfg.save_dir = PathBuf::from(val),
                "auto_save" => cfg.auto_save = parse_bool(val, cfg.auto_save),
                "copy_clipboard" => cfg.copy_clipboard = parse_bool(val, cfg.copy_clipboard),
                "dim_outside" => cfg.dim_outside = parse_bool(val, cfg.dim_outside),
                "keep_static_sides" => {
                    cfg.keep_static_sides = parse_bool(val, cfg.keep_static_sides)
                }
                "tolerance" => {
                    if let Ok(t) = val.parse::<i32>() {
                        cfg.tolerance = t.clamp(5, 50);
                    }
                }
                "auto_check_updates" => {
                    cfg.auto_check_updates = parse_bool(val, cfg.auto_check_updates)
                }
                "run_in_background" => {
                    cfg.run_in_background = parse_bool(val, cfg.run_in_background)
                }
                "start_on_login" => cfg.start_on_login = parse_bool(val, cfg.start_on_login),
                "open_folder_after_done" => {
                    cfg.open_folder_after_done = parse_bool(val, cfg.open_folder_after_done)
                }
                _ => {}
            }
        }
        cfg
    }

    pub fn save(&self) -> Result<(), String> {
        let Some(path) = config_file_path() else {
            return Err("Could not determine configuration directory".to_string());
        };
        self.save_to(&path)
    }

    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create config dir: {e}"))?;
        }
        let body = format!(
            "hotkey={}\nsave_dir={}\nauto_save={}\ncopy_clipboard={}\ndim_outside={}\nkeep_static_sides={}\ntolerance={}\nauto_check_updates={}\nrun_in_background={}\nstart_on_login={}\nopen_folder_after_done={}\n",
            self.hotkey,
            self.save_dir.display(),
            self.auto_save,
            self.copy_clipboard,
            self.dim_outside,
            self.keep_static_sides,
            self.tolerance.clamp(5, 50),
            self.auto_check_updates,
            self.run_in_background,
            self.start_on_login,
            self.open_folder_after_done,
        );
        fs::write(path, body).map_err(|e| format!("Failed to write config: {e}"))
    }
}

fn parse_bool(s: &str, fallback: bool) -> bool {
    match s.to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" => true,
        "false" | "0" | "no" => false,
        _ => fallback,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_roundtrip_preserves_all_fields() {
        let tmp = std::env::temp_dir().join(format!(
            "longscreenshot_cfg_test_{}.ini",
            std::process::id()
        ));
        let orig = AppConfig {
            hotkey: "Ctrl+Shift+S".to_string(),
            save_dir: PathBuf::from("/tmp/screens"),
            auto_save: true,
            copy_clipboard: false,
            dim_outside: false,
            keep_static_sides: true,
            tolerance: 32,
            auto_check_updates: false,
            run_in_background: false,
            start_on_login: false,
            open_folder_after_done: true,
        };
        orig.save_to(&tmp).unwrap();
        let loaded = AppConfig::load_from(&tmp);
        let _ = fs::remove_file(&tmp);
        assert_eq!(orig, loaded);
    }

    #[test]
    fn portable_dir_detection_checks_marker_and_config_files() {
        let dir = std::env::temp_dir().join(format!(
            "longscreenshot_portable_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        assert!(!is_portable_dir(&dir));

        let marker = dir.join("portable");
        fs::write(&marker, b"").unwrap();
        assert!(is_portable_dir(&dir));
        let _ = fs::remove_file(&marker);
        assert!(!is_portable_dir(&dir));

        let cfg = dir.join("config.ini");
        fs::write(&cfg, b"hotkey=Ctrl+Alt+E\n").unwrap();
        assert!(is_portable_dir(&dir));

        let _ = fs::remove_dir_all(&dir);
    }
}
