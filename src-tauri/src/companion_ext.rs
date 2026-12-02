use crate::config::Config;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::process::Command;

const EXT_MANIFEST_JSON: &str = include_str!("../../companion-extension/manifest.json");
const EXT_BACKGROUND_JS: &str = include_str!("../../companion-extension/background.js");
const EXT_CONTENT_JS: &str = include_str!("../../companion-extension/content.js");
const EXT_POPUP_HTML: &str = include_str!("../../companion-extension/popup.html");
const EXT_POPUP_JS: &str = include_str!("../../companion-extension/popup.js");
const EXT_OPTIONS_HTML: &str = include_str!("../../companion-extension/options.html");
const EXT_OPTIONS_JS: &str = include_str!("../../companion-extension/options.js");
const EXT_README_MD: &str = include_str!("../../companion-extension/README.md");

const EXT_DISPLAY_NAME: &str = "Capsule Reminder Companion";

/// 检测到的兼容 Chromium 内核浏览器及扩展加载状态（仅只读检测）
#[derive(Debug, Clone, Serialize)]
pub struct DetectedBrowserInfo {
    pub id: String,
    pub name: String,
    pub exe_path: String,
    pub extensions_url: String,
    pub extension_loaded: bool,
}

/// 伴侣扩展整体释放、浏览器支持与在线连接状态
#[derive(Debug, Clone, Serialize)]
pub struct CompanionExtensionStatus {
    pub extracted_dir: String,
    pub connected: bool,
    pub last_seen_secs_ago: Option<u64>,
    pub browsers: Vec<DetectedBrowserInfo>,
}

/// 一键引导安装执行结果
#[derive(Debug, Clone, Serialize)]
pub struct CompanionInstallLaunchResult {
    pub extracted_dir: String,
    pub browser_id: Option<String>,
    pub browser_name: Option<String>,
    pub extensions_url: Option<String>,
    pub opened_browser: bool,
    pub opened_explorer: bool,
    pub clipboard_copied: bool,
    pub guidance: String,
}

/// 安全序列化当前端口、Token 与高优关键词为扩展 `defaults.js`
pub fn render_defaults_js(port: u16, token: &str, extra_keywords: &[String]) -> String {
    let extra_kw = extra_keywords
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    let payload = serde_json::json!({
        "port": port,
        "token": token.trim(),
        "dwellMs": 650,
        "extraKeywords": extra_kw,
    });
    format!(
        "// 由 Capsule Reminder 桌面端自动同步生成的默认连接配置\nglobalThis.__CAPSULE_DEFAULTS__ = {payload};\n"
    )
}

fn write_file_if_changed(path: &Path, content: &str) -> Result<(), String> {
    if let Ok(existing) = std::fs::read_to_string(path) {
        if existing == content {
            return Ok(());
        }
    }
    std::fs::write(path, content)
        .map_err(|e| format!("写入伴侣扩展文件失败 ({}): {e}", path.display()))
}

/// 自动将内置伴侣扩展释放至 `<DATA_DIR>/companion-extension/` 并热同步端口与鉴权配置
pub fn ensure_companion_extension_extracted(
    data_dir: &Path,
    cfg: &Config,
) -> Result<PathBuf, String> {
    let ext_dir = data_dir.join("companion-extension");
    std::fs::create_dir_all(&ext_dir)
        .map_err(|e| format!("创建伴侣扩展目录失败 ({}): {e}", ext_dir.display()))?;

    let defaults_js = render_defaults_js(
        cfg.ingest.port,
        &cfg.ingest.auth_token,
        &cfg.sensors.screen_extra_keywords,
    );

    let files = [
        ("manifest.json", EXT_MANIFEST_JSON),
        ("background.js", EXT_BACKGROUND_JS),
        ("content.js", EXT_CONTENT_JS),
        ("popup.html", EXT_POPUP_HTML),
        ("popup.js", EXT_POPUP_JS),
        ("options.html", EXT_OPTIONS_HTML),
        ("options.js", EXT_OPTIONS_JS),
        ("README.md", EXT_README_MD),
        ("defaults.js", defaults_js.as_str()),
    ];
    for (name, body) in files {
        write_file_if_changed(&ext_dir.join(name), body)?;
    }
    Ok(ext_dir)
}

/// 只读解析 Chromium `Preferences` / `Secure Preferences` JSON，判断是否已加载并启用 `Capsule Reminder Companion`
pub fn is_extension_loaded_in_preferences_json(raw: &str) -> bool {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(raw.trim_start_matches('\u{feff}'))
    else {
        return false;
    };
    let Some(settings) = val
        .get("extensions")
        .and_then(|v| v.get("settings"))
        .and_then(|v| v.as_object())
    else {
        return false;
    };

    settings.values().any(|entry| {
        let by_name = entry
            .get("manifest")
            .and_then(|m| m.get("name"))
            .and_then(|n| n.as_str())
            .is_some_and(|n| n == EXT_DISPLAY_NAME);
        let by_path = entry
            .get("path")
            .and_then(|p| p.as_str())
            .is_some_and(|p| {
                let norm = p.trim().replace('\\', "/").trim_end_matches('/').to_ascii_lowercase();
                norm == "companion-extension" || norm.ends_with("/companion-extension")
            });
        if !(by_name || by_path) {
            return false;
        }
        let enabled_state = entry.get("state").and_then(|s| s.as_i64()).unwrap_or(1) != 0;
        let no_disable = match entry.get("disable_reasons") {
            None => true,
            Some(v) if v.is_u64() => v.as_u64() == Some(0),
            Some(v) if v.is_i64() => v.as_i64() == Some(0),
            Some(v) if v.is_array() => v.as_array().is_some_and(Vec::is_empty),
            _ => false,
        };
        enabled_state && no_disable
    })
}

#[cfg(windows)]
fn is_extension_loaded_in_user_data(user_data_dir: &Path) -> bool {
    if !user_data_dir.is_dir() {
        return false;
    }
    const PROFILES: &[&str] = &[
        "Default",
        "Profile 1",
        "Profile 2",
        "Profile 3",
        "Profile 4",
        "Profile 5",
    ];
    const MAX_PREF_BYTES: u64 = 20 * 1024 * 1024;
    for profile in PROFILES {
        for pref_name in ["Secure Preferences", "Preferences"] {
            let pref_path = user_data_dir.join(profile).join(pref_name);
            let Ok(meta) = std::fs::metadata(&pref_path) else {
                continue;
            };
            if !meta.is_file() || meta.len() > MAX_PREF_BYTES {
                continue;
            }
            if let Ok(raw) = std::fs::read_to_string(&pref_path) {
                if is_extension_loaded_in_preferences_json(&raw) {
                    return true;
                }
            }
        }
    }
    false
}

#[cfg(windows)]
fn find_first_existing_exe(rel_exe: &str) -> Option<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    for env_key in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
        if let Some(val) = std::env::var_os(env_key) {
            let p = PathBuf::from(val);
            if !p.as_os_str().is_empty() && !roots.contains(&p) {
                roots.push(p);
            }
        }
    }
    roots
        .into_iter()
        .map(|root| root.join(rel_exe))
        .find(|cand| cand.is_file())
}

/// 只读探测本机已安装的 Chrome / Edge / Brave 及其扩展加载情况
#[cfg(windows)]
pub fn detect_installed_browsers() -> Vec<DetectedBrowserInfo> {
    struct Spec {
        id: &'static str,
        name: &'static str,
        rel_exe: &'static str,
        extensions_url: &'static str,
        rel_user_data: &'static str,
    }
    const SPECS: &[Spec] = &[
        Spec {
            id: "chrome",
            name: "Google Chrome",
            rel_exe: r"Google\Chrome\Application\chrome.exe",
            extensions_url: "chrome://extensions/",
            rel_user_data: r"Google\Chrome\User Data",
        },
        Spec {
            id: "edge",
            name: "Microsoft Edge",
            rel_exe: r"Microsoft\Edge\Application\msedge.exe",
            extensions_url: "edge://extensions/",
            rel_user_data: r"Microsoft\Edge\User Data",
        },
        Spec {
            id: "brave",
            name: "Brave",
            rel_exe: r"BraveSoftware\Brave-Browser\Application\brave.exe",
            extensions_url: "brave://extensions/",
            rel_user_data: r"BraveSoftware\Brave-Browser\User Data",
        },
    ];

    let local_app_data = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let mut out = Vec::new();
    for spec in SPECS {
        let Some(exe) = find_first_existing_exe(spec.rel_exe) else {
            continue;
        };
        let loaded = local_app_data
            .as_ref()
            .map(|base| is_extension_loaded_in_user_data(&base.join(spec.rel_user_data)))
            .unwrap_or(false);
        out.push(DetectedBrowserInfo {
            id: spec.id.to_string(),
            name: spec.name.to_string(),
            exe_path: exe.to_string_lossy().to_string(),
            extensions_url: spec.extensions_url.to_string(),
            extension_loaded: loaded,
        });
    }
    out
}

#[cfg(not(windows))]
pub fn detect_installed_browsers() -> Vec<DetectedBrowserInfo> {
    Vec::new()
}

#[cfg(windows)]
fn copy_text_to_clipboard(text: &str) -> bool {
    use windows_sys::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows_sys::Win32::System::Memory::{
        GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE,
    };

    const CF_UNICODETEXT: u32 = 13;

    struct ClipboardGuard;
    impl Drop for ClipboardGuard {
        fn drop(&mut self) {
            unsafe {
                CloseClipboard();
            }
        }
    }

    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let byte_len = wide.len().saturating_mul(std::mem::size_of::<u16>());
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return false;
        }
        let _guard = ClipboardGuard;
        EmptyClipboard();
        let hmem: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, byte_len);
        if hmem.is_null() {
            return false;
        }
        let locked = GlobalLock(hmem) as *mut u16;
        if locked.is_null() {
            GlobalFree(hmem);
            return false;
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), locked, wide.len());
        GlobalUnlock(hmem);

        // SetClipboardData 成功后由系统接管内存块所有权，绝不能再次调用 GlobalFree
        if SetClipboardData(CF_UNICODETEXT, hmem as HANDLE).is_null() {
            GlobalFree(hmem);
            return false;
        }
        true
    }
}

#[cfg(not(windows))]
fn copy_text_to_clipboard(_text: &str) -> bool {
    false
}

/// 采集伴侣扩展释放目录、在线心跳与浏览器加载状态
pub fn get_companion_extension_status(
    data_dir: &Path,
    cfg: &Config,
    last_seen_epoch_ms: u64,
) -> Result<CompanionExtensionStatus, String> {
    let ext_dir = ensure_companion_extension_extracted(data_dir, cfg)?;
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let last_seen_secs_ago = if last_seen_epoch_ms > 0 {
        Some(now_ms.saturating_sub(last_seen_epoch_ms) / 1000)
    } else {
        None
    };
    let connected = last_seen_epoch_ms > 0 && now_ms.saturating_sub(last_seen_epoch_ms) <= 120_000;
    let browsers = detect_installed_browsers();
    Ok(CompanionExtensionStatus {
        extracted_dir: ext_dir.to_string_lossy().to_string(),
        connected,
        last_seen_secs_ago,
        browsers,
    })
}

/// 打开并高亮释放后的 `companion-extension` 文件夹
pub fn open_extracted_extension_folder(data_dir: &Path, cfg: &Config) -> Result<String, String> {
    let ext_dir = ensure_companion_extension_extracted(data_dir, cfg)?;
    let dir_str = ext_dir.to_string_lossy().to_string();
    #[cfg(windows)]
    {
        Command::new("explorer.exe")
            .arg(format!("/select,{dir_str}"))
            .spawn()
            .map_err(|e| format!("打开资源管理器失败: {e}"))?;
    }
    #[cfg(not(windows))]
    {
        opener::open(&ext_dir).map_err(|e| format!("打开扩展目录失败: {e}"))?;
    }
    Ok(dir_str)
}

/// 一键同步配置并拉起浏览器扩展页 + 资源管理器高亮目录，辅助用户拖放完成安装
pub fn launch_companion_extension_install(
    data_dir: &Path,
    cfg: &Config,
    browser_id: Option<&str>,
    dry_run: bool,
) -> Result<CompanionInstallLaunchResult, String> {
    let ext_dir = ensure_companion_extension_extracted(data_dir, cfg)?;
    let ext_str = ext_dir.to_string_lossy().to_string();
    let browsers = detect_installed_browsers();
    let target = browser_id
        .and_then(|wanted| {
            browsers
                .iter()
                .find(|b| b.id.eq_ignore_ascii_case(wanted.trim()))
        })
        .or_else(|| browsers.first())
        .cloned();

    let mut opened_browser = false;
    let mut opened_explorer = false;
    let mut clipboard_copied = false;

    if !dry_run {
        clipboard_copied = copy_text_to_clipboard(&ext_str);
        if let Some(ref b) = target {
            opened_browser = Command::new(&b.exe_path)
                .arg(&b.extensions_url)
                .spawn()
                .is_ok();
        }
        #[cfg(windows)]
        {
            opened_explorer = Command::new("explorer.exe")
                .arg(format!("/select,{ext_str}"))
                .spawn()
                .is_ok();
        }
        #[cfg(not(windows))]
        {
            opened_explorer = opener::open(&ext_dir).is_ok();
        }
    }

    let browser_label = target
        .as_ref()
        .map(|b| b.name.as_str())
        .unwrap_or("浏览器扩展管理页");
    let guidance = format!(
        "1. 在已打开的 {browser_label} 扩展管理页右上角打开「开发者模式」；\n\
         2. 把资源管理器里已高亮选中的 companion-extension 文件夹直接拖入扩展页（或点「加载已解压的扩展程序」后按 Ctrl+V 粘贴路径）。\n\
         桌面端已自动同步当前端口({})与密钥到扩展目录，无需手动修改配置。",
        cfg.ingest.port
    );

    Ok(CompanionInstallLaunchResult {
        extracted_dir: ext_str,
        browser_id: target.as_ref().map(|b| b.id.clone()),
        browser_name: target.as_ref().map(|b| b.name.clone()),
        extensions_url: target.map(|b| b.extensions_url),
        opened_browser,
        opened_explorer,
        clipboard_copied,
        guidance,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(prefix: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("capsule_ext_{prefix}_{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn extract_companion_extension_writes_all_files_and_syncs_config_defaults() {
        let dir = temp_dir("extract");
        let mut cfg = Config::default();
        cfg.ingest.port = 18432;
        cfg.ingest.auth_token = "tok-sync-01".to_string();
        cfg.sensors.screen_extra_keywords = vec!["RTX 5090".to_string(), "体检".to_string()];

        let ext_dir = ensure_companion_extension_extracted(&dir, &cfg).unwrap();
        for name in [
            "manifest.json",
            "background.js",
            "content.js",
            "popup.html",
            "popup.js",
            "options.html",
            "options.js",
            "README.md",
            "defaults.js",
        ] {
            assert!(ext_dir.join(name).is_file(), "缺少释放文件 {name}");
        }
        let defaults_raw = std::fs::read_to_string(ext_dir.join("defaults.js")).unwrap();
        assert!(defaults_raw.contains("18432"));
        assert!(defaults_raw.contains("tok-sync-01"));
        assert!(defaults_raw.contains("RTX 5090, 体检"));

        // 更改配置后再次触发释放，应自动热更新 defaults.js
        cfg.ingest.port = 19555;
        cfg.ingest.auth_token = "tok-v2".to_string();
        ensure_companion_extension_extracted(&dir, &cfg).unwrap();
        let updated_raw = std::fs::read_to_string(ext_dir.join("defaults.js")).unwrap();
        assert!(updated_raw.contains("19555"));
        assert!(updated_raw.contains("tok-v2"));

        let dry = launch_companion_extension_install(&dir, &cfg, Some("chrome"), true).unwrap();
        assert_eq!(dry.extracted_dir, ext_dir.to_string_lossy());
        assert!(!dry.opened_browser && !dry.opened_explorer && !dry.clipboard_copied);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn preferences_json_detects_enabled_and_disabled_companion_extension() {
        let enabled_json = r#"{
            "extensions": {
                "settings": {
                    "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa": {
                        "state": 1,
                        "disable_reasons": 0,
                        "manifest": { "name": "Capsule Reminder Companion", "version": "0.2.0" }
                    }
                }
            }
        }"#;
        assert!(is_extension_loaded_in_preferences_json(enabled_json));

        let disabled_json = r#"{
            "extensions": {
                "settings": {
                    "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa": {
                        "state": 0,
                        "disable_reasons": 1,
                        "manifest": { "name": "Capsule Reminder Companion" }
                    }
                }
            }
        }"#;
        assert!(!is_extension_loaded_in_preferences_json(disabled_json));

        let missing_json = r#"{
            "extensions": {
                "settings": {
                    "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb": {
                        "state": 1,
                        "manifest": { "name": "Other Extension" }
                    }
                }
            }
        }"#;
        assert!(!is_extension_loaded_in_preferences_json(missing_json));

        let secure_enabled = r#"{
            "extensions": {
                "settings": {
                    "gnekbcfjeogdnkegjjcikdmcapijgkaf": {
                        "path": "C:\\Users\\demo\\AppData\\Roaming\\capsule-reminder\\companion-extension",
                        "disable_reasons": [],
                        "creation_flags": 38
                    }
                }
            }
        }"#;
        assert!(is_extension_loaded_in_preferences_json(secure_enabled));

        let secure_disabled = r#"{
            "extensions": {
                "settings": {
                    "gnekbcfjeogdnkegjjcikdmcapijgkaf": {
                        "path": "C:\\Users\\demo\\AppData\\Roaming\\capsule-reminder\\companion-extension",
                        "disable_reasons": [1]
                    }
                }
            }
        }"#;
        assert!(!is_extension_loaded_in_preferences_json(secure_disabled));
    }
}
