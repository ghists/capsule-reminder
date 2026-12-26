use crate::config::NotifyConfig;
use crate::models::{
    Action, AlertEventPayload, LaunchEventPayload, MissedReminderItem, ReminderPriority, Task,
};
use crate::scheduler::DueExecution;
use chrono::Local;
use serde_json::{json, Value};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_notification::NotificationExt;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

/// 简化目标展示名称（例如 URL 提取域名或文件名）
fn summarize_target(target: &str) -> String {
    let trimmed = target.trim();
    if trimmed.to_ascii_lowercase().starts_with("wemeet://") {
        return "腾讯会议".to_string();
    }
    if let Some(rest) = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
    {
        return rest.split('/').next().unwrap_or(trimmed).to_string();
    }
    Path::new(trimmed)
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(trimmed)
        .to_string()
}

/// 智能解析后的 open 目标类型
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolvedOpenTarget {
    Direct(String),
    NormalizedUrl(String),
    LocalShortcut { path: PathBuf, display_name: String },
    WebFallback { url: String, site_name: String },
    RawFallback(String),
}

fn strip_app_suffix(raw: &str) -> String {
    let mut s = raw
        .trim()
        .trim_matches(|c| matches!(c, '"' | '\'' | '「' | '」' | '《' | '》'))
        .trim()
        .to_string();
    for suffix in [
        "应用程序",
        "桌面应用",
        "应用",
        "客户端",
        "软件",
        "程序",
        " app",
        " App",
        " APP",
    ] {
        if let Some(core) = s.strip_suffix(suffix) {
            let trimmed = core.trim();
            if !trimmed.is_empty() {
                s = trimmed.to_string();
                break;
            }
        }
    }
    s
}

fn expand_env_and_home(raw: &str) -> PathBuf {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("~/").or_else(|| trimmed.strip_prefix("~\\")) {
        if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
            return PathBuf::from(home).join(rest);
        }
    }
    // 展开 Windows 形如 %USERPROFILE%\Desktop 的前缀环境变量
    if let Some(after_first) = trimmed.strip_prefix('%') {
        if let Some(end_pct) = after_first.find('%') {
            let var_name = &after_first[..end_pct];
            let tail = after_first[end_pct + 1..].trim_start_matches(['\\', '/']);
            if let Some(val) = std::env::var_os(var_name) {
                return PathBuf::from(val).join(tail);
            }
        }
    }
    PathBuf::from(trimmed)
}

fn is_protocol_url(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("mailto:")
        || lower.starts_with("ms-settings:")
        || lower.starts_with("file://")
    {
        return true;
    }
    if let Some(idx) = s.find("://") {
        let scheme = &s[..idx];
        return !scheme.is_empty()
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    }
    false
}

fn looks_like_bare_domain(s: &str) -> bool {
    if s.is_empty() || s.chars().any(char::is_whitespace) || s.contains('\\') {
        return false;
    }
    // 排除 Windows 盘符路径 C:/...
    let bytes = s.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return false;
    }
    let host = s.split('/').next().unwrap_or("");
    let Some((_, tld)) = host.rsplit_once('.') else {
        return false;
    };
    let tld_lower = tld.to_ascii_lowercase();
    matches!(
        tld_lower.as_str(),
        "com" | "cn" | "org" | "net" | "io" | "ai" | "dev" | "app" | "tv" | "gg" | "me" | "co" | "edu" | "gov"
    )
}

fn builtin_tool_alias(clean_query: &str) -> Option<&'static str> {
    match clean_query.trim().to_ascii_lowercase().as_str() {
        "记事本" | "notepad" => Some("notepad.exe"),
        "计算器" | "calculator" | "calc" => Some("calc.exe"),
        "画图" | "mspaint" => Some("mspaint.exe"),
        "系统设置" | "windows设置" | "windows 设置" => Some("ms-settings:"),
        "资源管理器" | "文件资源管理器" | "explorer" => Some("explorer.exe"),
        _ => None,
    }
}

fn find_web_alias(clean_query: &str) -> Option<(&'static str, &'static str)> {
    match clean_query.trim().to_ascii_lowercase().as_str() {
        "gemini" | "google gemini" => Some(("https://gemini.google.com", "Gemini")),
        "aistudio" | "ai studio" | "google ai studio" => {
            Some(("https://aistudio.google.com", "AI Studio"))
        }
        "chatgpt" => Some(("https://chatgpt.com", "ChatGPT")),
        "claude" => Some(("https://claude.ai", "Claude")),
        "deepseek" => Some(("https://chat.deepseek.com", "DeepSeek")),
        "kimi" => Some(("https://kimi.moonshot.cn", "Kimi")),
        "doubao" | "豆包" => Some(("https://www.doubao.com", "豆包")),
        "github" => Some(("https://github.com", "GitHub")),
        "bilibili" | "b站" | "哔哩哔哩" => Some(("https://www.bilibili.com", "Bilibili")),
        "youtube" | "油管" => Some(("https://www.youtube.com", "YouTube")),
        "zhihu" | "知乎" => Some(("https://www.zhihu.com", "知乎")),
        "baidu" | "百度" => Some(("https://www.baidu.com", "百度")),
        "google" | "谷歌" => Some(("https://www.google.com", "Google")),
        "notion" => Some(("https://www.notion.so", "Notion")),
        "figma" => Some(("https://www.figma.com", "Figma")),
        "gmail" => Some(("https://mail.google.com", "Gmail")),
        "x" | "twitter" => Some(("https://x.com", "X")),
        _ => None,
    }
}

fn expand_app_search_aliases(clean_query: &str) -> Vec<String> {
    let mut aliases = vec![clean_query.to_string()];
    let lower = clean_query.to_ascii_lowercase();
    let extra: &[&str] = match lower.as_str() {
        "谷歌浏览器" | "chrome" => &["Google Chrome", "Chrome"],
        "微软浏览器" | "edge" => &["Microsoft Edge", "Edge"],
        "微信" | "wechat" => &["微信", "WeChat"],
        "企业微信" => &["企业微信", "WeCom"],
        "网易云音乐" => &["网易云音乐", "CloudMusic"],
        "vscode" | "vs code" => &["Visual Studio Code"],
        "钉钉" => &["钉钉", "DingTalk"],
        "飞书" => &["飞书", "Feishu", "Lark"],
        "qq" => &["QQ", "Tencent QQ"],
        _ => &[],
    };
    for &a in extra {
        if !aliases.iter().any(|x| x.eq_ignore_ascii_case(a)) {
            aliases.push(a.to_string());
        }
    }
    aliases
}

fn normalize_compact(s: &str) -> String {
    s.chars()
        .filter(|c| !matches!(c, ' ' | '-' | '_'))
        .flat_map(|c| c.to_lowercase())
        .collect()
}

fn has_ascii_word_boundary(haystack: &str, needle: &str) -> bool {
    let mut start = 0usize;
    while let Some(rel) = haystack[start..].find(needle) {
        let idx = start + rel;
        let end = idx + needle.len();
        let left_ok = idx == 0
            || !haystack[..idx]
                .chars()
                .last()
                .map(|c| c.is_ascii_alphanumeric())
                .unwrap_or(false);
        let right_ok = end == haystack.len()
            || !haystack[end..]
                .chars()
                .next()
                .map(|c| c.is_ascii_alphanumeric())
                .unwrap_or(false);
        if left_ok && right_ok {
            return true;
        }
        start = idx + 1;
        if start >= haystack.len() {
            break;
        }
    }
    false
}

fn score_shortcut_stem(stem: &str, aliases: &[String]) -> u8 {
    let stem_lower = stem.to_lowercase();
    let stem_compact = normalize_compact(stem);
    let mut best = 0u8;

    for alias in aliases {
        let alias_lower = alias.trim().to_lowercase();
        if alias_lower.is_empty() {
            continue;
        }
        if stem_lower == alias_lower {
            return 3;
        }
        let alias_compact = normalize_compact(alias);
        if !alias_compact.is_empty() && stem_compact == alias_compact {
            best = best.max(2);
            continue;
        }
        if alias_lower.chars().count() >= 2 {
            if stem_lower.starts_with(&alias_lower) {
                best = best.max(1);
            } else if alias_lower.is_ascii() {
                if has_ascii_word_boundary(&stem_lower, &alias_lower) {
                    best = best.max(1);
                }
            } else if stem_lower.contains(&alias_lower) {
                best = best.max(1);
            }
        }
    }
    best
}

fn collect_shortcut_candidates(
    dir: &Path,
    depth: usize,
    max_depth: usize,
    aliases: &[String],
    out: &mut Vec<(u8, usize, usize, PathBuf)>,
) {
    if depth > max_depth || !dir.is_dir() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_shortcut_candidates(&path, depth + 1, max_depth, aliases, out);
            continue;
        }
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        if !matches!(
            ext.to_ascii_lowercase().as_str(),
            "lnk" | "url" | "appref-ms"
        ) {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let score = score_shortcut_stem(stem, aliases);
        if score > 0 {
            out.push((score, stem.chars().count(), depth, path));
        }
    }
}

/// 在给定目录列表内按名称匹配本地快捷方式（.lnk / .url / .appref-ms）
pub fn find_shortcut_in_dirs(query: &str, dirs: &[(PathBuf, usize)]) -> Option<PathBuf> {
    let clean = strip_app_suffix(query);
    if clean.is_empty() {
        return None;
    }
    let aliases = expand_app_search_aliases(&clean);
    let mut candidates: Vec<(u8, usize, usize, PathBuf)> = Vec::new();
    for (dir, max_depth) in dirs {
        collect_shortcut_candidates(dir, 0, *max_depth, &aliases, &mut candidates);
    }
    // 得分高优先；同分下文件名越短、目录越浅越优先
    candidates.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| a.2.cmp(&b.2))
            .then_with(|| a.3.cmp(&b.3))
    });
    candidates.into_iter().next().map(|c| c.3)
}

#[cfg(windows)]
fn default_windows_shortcut_dirs() -> Vec<(PathBuf, usize)> {
    let mut dirs = Vec::new();
    if let Some(appdata) = std::env::var_os("APPDATA") {
        dirs.push((
            PathBuf::from(appdata).join(r"Microsoft\Windows\Start Menu\Programs"),
            3,
        ));
    }
    if let Some(progdata) = std::env::var_os("PROGRAMDATA") {
        dirs.push((
            PathBuf::from(progdata).join(r"Microsoft\Windows\Start Menu\Programs"),
            3,
        ));
    }
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        dirs.push((PathBuf::from(profile).join("Desktop"), 2));
    }
    if let Some(public) = std::env::var_os("PUBLIC") {
        dirs.push((PathBuf::from(public).join("Desktop"), 2));
    }
    dirs
}

#[cfg(not(windows))]
fn default_windows_shortcut_dirs() -> Vec<(PathBuf, usize)> {
    Vec::new()
}

/// 使用指定快捷方式目录集解析 open 目标（便于单测隔离系统目录）
pub fn resolve_open_target_with_dirs(
    raw_target: &str,
    shortcut_dirs: &[(PathBuf, usize)],
) -> ResolvedOpenTarget {
    let trimmed = raw_target
        .trim()
        .trim_matches(|c| matches!(c, '"' | '\''))
        .trim();

    if is_protocol_url(trimmed) {
        return ResolvedOpenTarget::Direct(trimmed.to_string());
    }

    let expanded = expand_env_and_home(trimmed);
    if expanded.exists() {
        return ResolvedOpenTarget::Direct(expanded.to_string_lossy().to_string());
    }

    if looks_like_bare_domain(trimmed) {
        return ResolvedOpenTarget::NormalizedUrl(format!("https://{trimmed}"));
    }

    let clean_query = strip_app_suffix(trimmed);

    #[cfg(windows)]
    if let Some(sys_cmd) = builtin_tool_alias(&clean_query) {
        return ResolvedOpenTarget::Direct(sys_cmd.to_string());
    }

    // 检查是否在 Windows/显式传入的目录中存在本地快捷方式（如 Gemini.lnk）
    if !shortcut_dirs.is_empty() {
        if let Some(path) = find_shortcut_in_dirs(&clean_query, shortcut_dirs) {
            let display_name = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(&clean_query)
                .to_string();
            return ResolvedOpenTarget::LocalShortcut { path, display_name };
        }
    }

    if let Some((url, site_name)) = find_web_alias(&clean_query) {
        return ResolvedOpenTarget::WebFallback {
            url: url.to_string(),
            site_name: site_name.to_string(),
        };
    }

    ResolvedOpenTarget::RawFallback(trimmed.to_string())
}

pub fn resolve_open_target(raw_target: &str) -> ResolvedOpenTarget {
    let dirs = default_windows_shortcut_dirs();
    resolve_open_target_with_dirs(raw_target, &dirs)
}

pub fn format_open_error(raw_target: &str) -> String {
    let label = strip_app_suffix(raw_target);
    let show = if label.is_empty() {
        raw_target.trim()
    } else {
        label.as_str()
    };
    format!(
        "未找到本地应用或有效路径「{show}」，请确认已安装该应用，或改填完整网址（如 https://...）或本地程序路径"
    )
}

#[cfg(windows)]
fn try_focus_running_exe_window(exe_path: &str) -> bool {
    use windows_sys::Win32::Foundation::{BOOL, CloseHandle, HANDLE, HWND, LPARAM};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowLongW, GetWindowTextLengthW, GetWindowThreadProcessId, IsIconic,
        IsWindowVisible, SetForegroundWindow, ShowWindow, GWL_EXSTYLE, SW_RESTORE,
        WS_EX_TOOLWINDOW,
    };

    let target_norm = exe_path.trim().to_ascii_lowercase();
    if target_norm.is_empty() {
        return false;
    }

    struct SearchState {
        target_norm: String,
        own_pid: u32,
        found_hwnd: HWND,
    }

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let state = unsafe { &mut *(lparam as *mut SearchState) };
        unsafe {
            if IsWindowVisible(hwnd) == 0 {
                return 1;
            }
            if (GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW) != 0 {
                return 1;
            }
            if GetWindowTextLengthW(hwnd) <= 0 {
                return 1;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == 0 || pid == state.own_pid {
                return 1;
            }
            let handle: HANDLE = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return 1;
            }
            let mut buf = vec![0u16; 520];
            let mut size = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut size);
            CloseHandle(handle);
            if ok != 0 && size > 0 {
                let full = String::from_utf16_lossy(&buf[..size as usize])
                    .trim()
                    .to_ascii_lowercase();
                if full == state.target_norm {
                    state.found_hwnd = hwnd;
                    return 0;
                }
            }
        }
        1
    }

    let mut search = SearchState {
        target_norm,
        own_pid: std::process::id(),
        found_hwnd: std::ptr::null_mut(),
    };
    unsafe {
        EnumWindows(Some(enum_proc), (&mut search as *mut SearchState) as LPARAM);
        if !search.found_hwnd.is_null() {
            if IsIconic(search.found_hwnd) != 0 {
                ShowWindow(search.found_hwnd, SW_RESTORE);
            }
            SetForegroundWindow(search.found_hwnd);
            return true;
        }
    }
    false
}

pub(crate) fn is_safe_wemeet_protocol(raw: &str) -> bool {
    let trimmed = raw.trim();
    let Some(code) = trimmed.strip_prefix("wemeet://page/inmeeting?meeting_code=") else {
        return false;
    };
    (9..=11).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_digit())
}

pub(crate) fn open_provenance_target(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return opener::open(trimmed)
            .map(|()| format!("已自动打开：{}", summarize_target(trimmed)))
            .map_err(|e| format!("打开来源网页失败: {e}"));
    }
    if is_safe_wemeet_protocol(trimmed) {
        return opener::open(trimmed)
            .map(|()| "已拉起腾讯会议入会".to_string())
            .map_err(|e| format!("拉起腾讯会议失败: {e}"));
    }
    if trimmed.to_ascii_lowercase().ends_with(".exe") && Path::new(trimmed).is_file() {
        #[cfg(windows)]
        if try_focus_running_exe_window(trimmed) {
            return Ok(format!("已唤醒应用窗口：{}", summarize_target(trimmed)));
        }
        return opener::open(trimmed)
            .map(|()| format!("已打开应用：{}", summarize_target(trimmed)))
            .map_err(|_| format_open_error(trimmed));
    }
    Err("仅支持打开 http/https 链接、安全腾讯会议协议或已存在的本地 .exe 应用程序".to_string())
}

pub(crate) fn execute_open_sync(raw_target: &str) -> Result<String, String> {
    if raw_target.trim().is_empty() {
        return Err("open 动作缺少目标地址".to_string());
    }
    match resolve_open_target(raw_target) {
        ResolvedOpenTarget::Direct(target) => {
            #[cfg(windows)]
            if target.to_ascii_lowercase().ends_with(".exe") && try_focus_running_exe_window(&target)
            {
                return Ok(format!("已唤醒应用窗口：{}", summarize_target(&target)));
            }
            opener::open(&target)
                .map(|()| format!("已自动打开：{}", summarize_target(&target)))
                .map_err(|_| format_open_error(raw_target))
        }
        ResolvedOpenTarget::NormalizedUrl(url) => opener::open(&url)
            .map(|()| format!("已自动打开网页：{}", summarize_target(&url)))
            .map_err(|e| format!("打开网页 {} 失败: {e}", summarize_target(&url))),
        ResolvedOpenTarget::LocalShortcut { path, display_name } => opener::open(&path)
            .map(|()| format!("已打开应用：{display_name}"))
            .map_err(|_| format_open_error(raw_target)),
        ResolvedOpenTarget::WebFallback { url, site_name } => opener::open(&url)
            .map(|()| format!("未找到本地应用，已打开网页：{site_name}"))
            .map_err(|e| format!("打开网页 {site_name} 失败: {e}")),
        ResolvedOpenTarget::RawFallback(target) => opener::open(&target)
            .map(|()| format!("已自动打开：{}", summarize_target(&target)))
            .map_err(|_| format_open_error(raw_target)),
    }
}

#[cfg(windows)]
fn resolve_windows_batch_script(target: &str) -> Option<PathBuf> {
    let p = Path::new(target);
    if p.extension().is_some() {
        return None;
    }

    if p.components().count() > 1 {
        for ext in ["cmd", "bat"] {
            let candidate = PathBuf::from(format!("{target}.{ext}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        return None;
    }

    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        for ext in ["cmd", "bat"] {
            let candidate = dir.join(format!("{target}.{ext}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn configure_command(cmd: &mut Command, cwd: Option<&str>, detached: bool) {
    if let Some(dir) = cwd.map(str::trim).filter(|s| !s.is_empty()) {
        cmd.current_dir(dir);
    }

    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    if detached {
        cmd.stdin(Stdio::null());
        cmd.stdout(Stdio::null());
        cmd.stderr(Stdio::null());
    }
}

/// 异步/无黑框拉起外部可执行程序或命令行工具（detached=true 时拉起即撒手）
pub fn spawn_external_process(
    target: &str,
    args: &[String],
    cwd: Option<&str>,
    detached: bool,
) -> Result<String, String> {
    let target_trimmed = target.trim();
    if target_trimmed.is_empty() {
        return Err("launch 动作缺少可执行目标".to_string());
    }

    let mut cmd = Command::new(target_trimmed);
    cmd.args(args);
    configure_command(&mut cmd, cwd, detached);

    let spawn_result = if detached {
        cmd.spawn().map(|_child| format!("已拉起：{}", summarize_target(target_trimmed)))
    } else {
        cmd.output().and_then(|out| {
            if out.status.success() {
                Ok(format!("已执行完成：{}", summarize_target(target_trimmed)))
            } else {
                let code = out.status.code().unwrap_or(-1);
                let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
                let detail = if stderr.is_empty() {
                    format!("退出码 {code}")
                } else {
                    stderr
                };
                Err(std::io::Error::new(ErrorKind::Other, detail))
            }
        })
    };

    match spawn_result {
        Ok(msg) => Ok(msg),
        Err(err) if err.kind() == ErrorKind::NotFound => {
            #[cfg(windows)]
            if let Some(batch_path) = resolve_windows_batch_script(target_trimmed) {
                let mut bat_cmd = Command::new("cmd.exe");
                bat_cmd.arg("/D").arg("/C").arg(&batch_path).args(args);
                configure_command(&mut bat_cmd, cwd, detached);

                if detached {
                    return bat_cmd
                        .spawn()
                        .map(|_child| format!("已拉起：{}", summarize_target(target_trimmed)))
                        .map_err(|e| format!("拉起 {} 失败: {e}", target_trimmed));
                } else {
                    let out = bat_cmd
                        .output()
                        .map_err(|e| format!("执行 {} 失败: {e}", target_trimmed))?;
                    if out.status.success() {
                        return Ok(format!("已执行完成：{}", summarize_target(target_trimmed)));
                    }
                    let code = out.status.code().unwrap_or(-1);
                    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
                    return Err(format!("{} 执行失败（退出码 {code}）: {stderr}", target_trimmed));
                }
            }

            Err(format!("找不到外部命令 {target_trimmed}: {err}"))
        }
        Err(err) => Err(format!("启动 {target_trimmed} 失败: {err}")),
    }
}

/// 构造不同手机端 Webhook 预设的请求 URL、JSON 负载与可选鉴权请求头
pub fn build_webhook_request(
    cfg: &NotifyConfig,
    title: &str,
    message: &str,
    source_url: Option<&str>,
) -> Result<(String, Value, Option<(String, String)>), String> {
    let url = cfg.webhook_url.trim();
    if url.is_empty() {
        return Err("Webhook URL 不能为空".to_string());
    }
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err("Webhook URL 必须以 http:// 或 https:// 开头".to_string());
    }

    let clean_url = source_url
        .map(str::trim)
        .filter(|s| s.starts_with("http://") || s.starts_with("https://"));
    let url_line = clean_url
        .map(|u| format!("\n来源链接: {u}"))
        .unwrap_or_default();
    let plain_text = format!("【{title}】\n{message}{url_line}");
    let preset = cfg.webhook_preset.trim().to_ascii_lowercase();

    let payload = match preset.as_str() {
        "bark" => {
            let mut obj = serde_json::Map::new();
            obj.insert("title".to_string(), json!(title));
            obj.insert("body".to_string(), json!(message));
            obj.insert("group".to_string(), json!("Capsule Reminder"));
            if let Some(u) = clean_url {
                obj.insert("url".to_string(), json!(u));
            }
            Value::Object(obj)
        }
        "feishu" => json!({
            "msg_type": "text",
            "content": { "text": plain_text }
        }),
        "dingtalk" | "wecom" => json!({
            "msgtype": "text",
            "text": { "content": plain_text }
        }),
        _ => json!({
            "event": "capsule_alert",
            "title": title,
            "message": message,
            "source_url": clean_url,
            "triggered_at": Local::now().fixed_offset().to_rfc3339()
        }),
    };

    let secret = cfg.webhook_secret.trim();
    let auth_header = if secret.is_empty() {
        None
    } else if preset == "bark" {
        Some(("Authorization".to_string(), format!("Bearer {secret}")))
    } else {
        Some(("X-Capsule-Secret".to_string(), secret.to_string()))
    };

    Ok((url.to_string(), payload, auth_header))
}

/// 异步投递单次 Webhook 推送（5 秒超时，校验 2xx 状态码）
pub async fn send_webhook_notification(
    cfg: &NotifyConfig,
    title: &str,
    message: &str,
    source_url: Option<&str>,
) -> Result<String, String> {
    let (url, body, auth_header) = build_webhook_request(cfg, title, message, source_url)?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
        .map_err(|e| format!("初始化 HTTP 客户端失败: {e}"))?;

    let mut req = client.post(&url).json(&body);
    if let Some((k, v)) = auth_header {
        req = req.header(k, v);
    }

    let resp = req
        .send()
        .await
        .map_err(|e| format!("Webhook 请求发送失败: {e}"))?;
    let status = resp.status();
    if !status.is_success() {
        let err_body = resp.text().await.unwrap_or_default();
        let brief: String = err_body.trim().chars().take(120).collect();
        return Err(if brief.is_empty() {
            format!("Webhook 返回异常状态码 HTTP {}", status.as_u16())
        } else {
            format!("Webhook 返回 HTTP {}: {brief}", status.as_u16())
        });
    }
    Ok(format!("推送成功 (HTTP {})", status.as_u16()))
}

/// 若配置已开启 Webhook 同步推送，则在后台异步发送（不阻塞桌面弹窗，支持仅离座推送、免打扰与 2 秒退避重试 1 次）
pub fn dispatch_webhook_if_enabled(
    app: &AppHandle,
    title: String,
    message: String,
    source_url: Option<String>,
    priority: ReminderPriority,
) {
    let notify_cfg = {
        let state = app.state::<crate::AppState>();
        state
            .config
            .read()
            .map(|c| c.notify.clone())
            .unwrap_or_default()
    };
    if !notify_cfg.webhook_enabled || notify_cfg.webhook_url.trim().is_empty() {
        return;
    }

    let now = Local::now().fixed_offset();
    if priority != crate::models::ReminderPriority::Urgent && notify_cfg.is_in_quiet_hours(now) {
        return;
    }
    if notify_cfg.webhook_only_when_afk && crate::sensors::ocr::get_input_idle_ms() < 60_000 {
        return;
    }

    let app_handle = app.clone();
    tauri::async_runtime::spawn(async move {
        if send_webhook_notification(&notify_cfg, &title, &message, source_url.as_deref())
            .await
            .is_ok()
        {
            return;
        }

        tokio::time::sleep(Duration::from_secs(2)).await;
        if let Err(retry_err) =
            send_webhook_notification(&notify_cfg, &title, &message, source_url.as_deref()).await
        {
            eprintln!("[webhook] 手机端推送失败（重试后仍失败）: {retry_err}");
            let state = app_handle.state::<crate::AppState>();
            let root = crate::current_storage_root(&state);
            let _ = state
                .history
                .append(&root, "webhook_error", &title, &retry_err, false);
            let _ = app_handle.emit("capsule://history-updated", ());
        }
    });
}

fn is_foreground_fullscreen_now() -> bool {
    crate::sensors::ocr::get_foreground_window_info()
        .is_some_and(|info| crate::sensors::ocr::is_window_fullscreen(info.hwnd))
}

fn infer_open_action_label(target: &str) -> String {
    let low = target.trim().to_ascii_lowercase();
    const MEETING_MARKERS: &[&str] = &[
        "meeting.tencent.com",
        "wemeet",
        "zoom.us",
        "teams.microsoft.com",
        "feishu.cn/vc",
        "vc.feishu.cn",
        "meet.google.com",
        "webex.com",
        "dingtalk.com",
    ];
    if MEETING_MARKERS.iter().any(|m| low.contains(m)) {
        return "一键入会".to_string();
    }
    const AI_MARKERS: &[&str] = &[
        "aistudio.google.com",
        "gemini.google.com",
        "chatgpt.com",
        "claude.ai",
        "chat.deepseek.com",
        "kimi.moonshot.cn",
        "grok.com",
        "perplexity.ai",
        "v0.dev",
        "poe.com",
    ];
    if AI_MARKERS.iter().any(|m| low.contains(m)) {
        return "打开平台".to_string();
    }
    if low.starts_with("http://") || low.starts_with("https://") {
        "打开链接".to_string()
    } else {
        "打开应用".to_string()
    }
}

fn has_pending_companion(state: &crate::AppState, task: &Task) -> bool {
    let Some(gid) = task
        .group_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return false;
    };
    state
        .store
        .list_tasks()
        .map(|list| {
            list.into_iter().any(|t| {
                t.id != task.id
                    && t.group_id.as_deref() == Some(gid)
                    && t.enabled
                    && t.status == crate::models::TaskStatus::Active
            })
        })
        .unwrap_or(false)
}

#[allow(clippy::too_many_arguments)]
fn emit_notify(
    app: &AppHandle,
    task: &Task,
    title: &str,
    message: &str,
    sound: bool,
    source_url: Option<String>,
    bypass_defer: bool,
) -> bool {
    let state = app.state::<crate::AppState>();
    let notify_cfg = match state.config.read() {
        Ok(c) => c.notify.clone(),
        Err(_) => {
            crate::scheduler::report_error(app, "读取提醒策略失败");
            return false;
        }
    };
    let now = Local::now().fixed_offset();
    let priority = crate::models::effective_priority(task);
    let user_idle = crate::sensors::ocr::get_input_idle_ms() >= 90_000;
    let effective_sound = sound && priority != crate::models::ReminderPriority::Low;
    let (nag_repeat_secs, nag_max_repeats) =
        if priority == crate::models::ReminderPriority::Urgent && notify_cfg.urgent_nag_enabled {
            (
                notify_cfg.urgent_nag_interval_secs,
                notify_cfg.urgent_nag_max_repeats,
            )
        } else {
            (0, 0)
        };
    let primary_open_target = task
        .actions
        .iter()
        .find_map(|a| match a {
            Action::Open { target } => Some(target.clone()),
            _ => None,
        })
        .or_else(|| source_url.clone());
    let primary_open_label = primary_open_target.as_deref().map(infer_open_action_label);
    let has_companion_pending =
        task.companion_run_at.is_some() && has_pending_companion(&state, task);

    let payload = AlertEventPayload {
        countdown_title: None,
        task_id: task.id.clone(),
        title: title.to_string(),
        message: message.to_string(),
        sound: effective_sound,
        triggered_at: now,
        provenance: task.provenance.clone(),
        source_url: source_url.clone(),
        user_idle,
        priority,
        nag_repeat_secs,
        nag_max_repeats,
        primary_open_target,
        primary_open_label,
        has_companion_pending,
        group_id: task.group_id.clone(),
    };
    match deliver_alert(app, payload, task.schedule.schedule_type.clone(), title, bypass_defer) {
        Ok(sent) => sent,
        Err(e) => {
            crate::scheduler::report_error(app, &e);
            false
        }
    }
}

fn check_defer_reason(
    cfg: &NotifyConfig, now: chrono::DateTime<chrono::FixedOffset>,
    game_hidden: bool, fullscreen: impl FnOnce() -> bool,
) -> Option<&'static str> {
    if cfg.is_in_quiet_hours(now) {
        Some("quiet_hours_deferred")
    } else if game_hidden {
        Some("game_deferred")
    } else if cfg.defer_normal_in_fullscreen && fullscreen() {
        Some("fullscreen_deferred")
    } else {
        None
    }
}

pub fn show_alert(app: &AppHandle, payload: &AlertEventPayload) -> Result<(), String> {
    crate::apply_capsule_window_geometry(app, "alert", None)?;
    app.emit_to("main", "capsule://alert", payload).map_err(|e| format!("提醒发送失败：{e}"))
}

pub fn deliver_alert(
    app: &AppHandle, payload: AlertEventPayload, schedule_type: crate::models::ScheduleType,
    notification_title: &str, bypass_defer: bool,
) -> Result<bool, String> {
    use std::sync::atomic::Ordering;
    let state = app.state::<crate::AppState>();
    let root = crate::current_storage_root(&state);
    let reason = if bypass_defer || payload.priority == ReminderPriority::Urgent {
        None
    } else {
        let cfg = state.config.read().map_err(|_| "无法读取免打扰配置".to_string())?.notify.clone();
        check_defer_reason(&cfg, payload.triggered_at, state.window.snapshot().game.is_some(), is_foreground_fullscreen_now)
    };
    let record = |kind: &str| -> Result<(), String> {
        state.missed_digest.record_items(&[MissedReminderItem {
            task_id: payload.task_id.clone(),
            title: payload.countdown_title.as_ref().unwrap_or(&payload.title).clone(),
            due_at: payload.triggered_at,
            detected_at: payload.triggered_at,
            schedule_type: schedule_type.clone(),
            reason_kind: kind.into(),
            source_url: payload.source_url.clone(),
        }], &root)?;
        if kind != "awaiting_ack" {
            if let Err(e) = app.emit("capsule://missed-updated", ()) {
                eprintln!("[补报箱] 界面刷新失败：{e}");
            }
        }
        Ok(())
    };
    if let Some(kind) = reason {
        record(kind)?;
        if let Err(e) = state.history.append(&root, "task_deferred", &payload.title, "免打扰，已保存至补报箱", true) {
            eprintln!("[补报箱] 写入历史失败：{e}");
        }
        return Ok(false);
    }
    // 先持久化再投递；只有异常重启后才将当前弹窗显示为补报。
    record(if payload.user_idle { "afk_unread" } else { "awaiting_ack" })?;
    {
        // 就绪判定、入队与冲刷使用同一把锁，消除检查后再入队的竞态。
        let mut pending = state.pending_alerts.lock().map_err(|_| "启动提醒缓冲锁异常".to_string())?;
        if state.ui_ready.load(Ordering::Acquire) {
            drop(pending);
            if let Err(e) = show_alert(app, &payload) {
                record("delivery_failed")?;
                return Err(e);
            }
        } else if pending.len() < 64 {
            pending.push(payload.clone());
        } else {
            drop(pending);
            record("startup_overflow")?;
            return Err("启动提醒超过 64 条，超出部分已转入补报箱".into());
        }
    }
    if let Err(e) = app.notification().builder().title(notification_title).body(&payload.message).show() {
        eprintln!("[提醒] 胶囊已接收，系统通知失败：{e}");
    }
    dispatch_webhook_if_enabled(app, payload.title, payload.message, payload.source_url, payload.priority);
    Ok(true)
}

fn emit_launch_feedback(
    app: &AppHandle,
    has_alert: bool,
    task_id: &str,
    title: &str,
    action_type: &str,
    target: &str,
    ok: bool,
    message: String,
) {
    if !has_alert {
        if let Err(e) = crate::apply_capsule_window_geometry(app, "launch", None) {
            eprintln!("[executor] 弹出胶囊执行反馈态失败: {e}");
        }
    }

    let payload = LaunchEventPayload {
        task_id: task_id.to_string(),
        title: title.to_string(),
        action_type: action_type.to_string(),
        target: target.to_string(),
        ok,
        message,
    };
    let _ = app.emit("capsule://launch", payload);
}

fn record_exec_history(app: &AppHandle, title: &str, detail: &str, ok: bool) {
    let state = app.state::<crate::AppState>();
    let root = crate::current_storage_root(&state);
    if let Err(e) = state
        .history
        .append(&root, "task_exec", title, detail, ok)
    {
        eprintln!("[executor] 写入执行历史失败: {e}");
    }
}

/// 按任务 actions 数组顺序异步执行三类动作，互不阻塞
pub async fn execute_due_task(app: AppHandle, due: DueExecution) {
    execute_due_task_with_opts(app, due, false).await;
}

/// 带防打扰绕过开关的执行入口（补报箱主动点击「补提醒」时传入 bypass_defer=true）
pub async fn execute_due_task_with_opts(app: AppHandle, due: DueExecution, bypass_defer: bool) {
    let task = due.task;
    let resolved_source_url = task
        .actions
        .iter()
        .find_map(|a| match a {
            Action::Open { target }
                if target.starts_with("http://") || target.starts_with("https://") =>
            {
                Some(target.clone())
            }
            _ => None,
        })
        .or_else(|| {
            task.provenance
                .as_ref()
                .and_then(|p| p.source_url.clone())
        });

    if due.is_snooze_only {
        let (msg, sound) = task
            .actions
            .iter()
            .find_map(|a| match a {
                Action::Notify { message, sound } => Some((message.clone(), *sound)),
                _ => None,
            })
            .unwrap_or_else(|| (task.title.clone(), true));
        if emit_notify(
            &app,
            &task,
            &task.title,
            &msg,
            sound,
            resolved_source_url,
            bypass_defer,
        ) {
            record_exec_history(&app, &task.title, &format!("延后提醒：{msg}"), true);
        }
        return;
    }

    let open_action_mode = {
        let state = app.state::<crate::AppState>();
        state
            .config
            .read()
            .map(|c| c.notify.open_action_mode.clone())
            .unwrap_or_else(|_| "auto".to_string())
    };
    let mut has_alert = false;

    for action in &task.actions {
        match action {
            Action::Notify { message, sound } => {
                if !emit_notify(
                    &app,
                    &task,
                    &task.title,
                    message,
                    *sound,
                    resolved_source_url.clone(),
                    bypass_defer,
                ) {
                    return;
                }
                has_alert = true;
                record_exec_history(&app, &task.title, &format!("弹窗提醒：{message}"), true);
            }
            Action::Open { target } => {
                if has_alert && open_action_mode == "alert_button" {
                    record_exec_history(
                        &app,
                        &task.title,
                        &format!("待用户在弹窗点击直达打开：{target}"),
                        true,
                    );
                    continue;
                }
                let t = target.clone();
                let res = tauri::async_runtime::spawn_blocking(move || execute_open_sync(&t)).await;
                let (ok, msg) = match res {
                    Ok(Ok(info)) => (true, info),
                    Ok(Err(err_msg)) => (false, err_msg),
                    Err(e) => (false, format!("打开任务线程异常: {e}")),
                };
                record_exec_history(&app, &task.title, &msg, ok);
                emit_launch_feedback(
                    &app,
                    has_alert,
                    &task.id,
                    &task.title,
                    "open",
                    target,
                    ok,
                    msg,
                );
            }
            Action::Launch {
                target,
                args,
                cwd,
                detached,
            } => {
                let t = target.clone();
                let a = args.clone();
                let c = cwd.clone();
                let d = *detached;
                let res = tauri::async_runtime::spawn_blocking(move || {
                    spawn_external_process(&t, &a, c.as_deref(), d)
                })
                .await;

                let (ok, msg) = match res {
                    Ok(Ok(info)) => (true, info),
                    Ok(Err(e)) => (false, e),
                    Err(e) => (false, format!("拉起命令线程异常: {e}")),
                };
                record_exec_history(&app, &task.title, &msg, ok);
                emit_launch_feedback(
                    &app,
                    has_alert,
                    &task.id,
                    &task.title,
                    "launch",
                    target,
                    ok,
                    msg,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    #[test]
    fn defer_policy_covers_countdowns_and_tasks() {
        let now = chrono::DateTime::parse_from_rfc3339("2026-11-25T00:10:00+08:00").unwrap();
        let mut cfg = NotifyConfig { quiet_hours_enabled: true, ..NotifyConfig::default() };
        assert_eq!(check_defer_reason(&cfg, now, false, || false), Some("quiet_hours_deferred"));
        cfg.quiet_hours_enabled = false;
        assert_eq!(check_defer_reason(&cfg, now, true, || false), Some("game_deferred"));
        assert_eq!(check_defer_reason(&cfg, now, false, || true), Some("fullscreen_deferred"));
        assert_eq!(check_defer_reason(&cfg, now, false, || false), None);
    }

    #[test]
    fn spawn_external_process_detached_writes_marker_without_console() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let temp_dir = std::env::temp_dir();
        let file_name = format!("capsule_launch_test_{nanos}.txt");
        let marker = temp_dir.join(&file_name);
        let cwd_str = temp_dir.to_string_lossy().to_string();

        #[cfg(windows)]
        let (target, args) = (
            "cmd.exe",
            vec![
                "/D".to_string(),
                "/C".to_string(),
                "echo".to_string(),
                "ok".to_string(),
                ">".to_string(),
                file_name,
            ],
        );

        #[cfg(not(windows))]
        let (target, args) = (
            "sh",
            vec![
                "-c".to_string(),
                format!("echo ok > \"{file_name}\""),
            ],
        );

        let res = spawn_external_process(target, &args, Some(&cwd_str), true);
        assert!(res.is_ok(), "外部进程拉起应成功: {res:?}");

        // 等待异步子进程写文件落盘（最多 2 秒）
        let mut found = false;
        for _ in 0..40 {
            if marker.is_file() {
                found = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }

        assert!(found, "detached 子进程应在后台写入标记文件");
        let content = std::fs::read_to_string(&marker).unwrap();
        assert!(content.contains("ok"));

        let _ = std::fs::remove_file(&marker);
    }

    #[test]
    fn resolve_open_target_finds_shortcuts_normalizes_urls_and_falls_back_cleanly() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("capsule_open_test_{nanos}"));
        let chrome_apps = root.join("Chrome 应用");
        std::fs::create_dir_all(&chrome_apps).unwrap();
        let gemini_lnk = root.join("Gemini.lnk");
        let aistudio_lnk = chrome_apps.join("Google AI Studio.lnk");
        std::fs::write(&gemini_lnk, b"").unwrap();
        std::fs::write(&aistudio_lnk, b"").unwrap();

        let dirs = vec![(root.clone(), 3usize)];

        // 1. 本地快捷方式精确命中（兼容 "Gemini" 与 "Gemini 应用"）
        assert_eq!(
            resolve_open_target_with_dirs("Gemini", &dirs),
            ResolvedOpenTarget::LocalShortcut {
                path: gemini_lnk.clone(),
                display_name: "Gemini".to_string()
            }
        );
        assert_eq!(
            resolve_open_target_with_dirs("Gemini 应用", &dirs),
            ResolvedOpenTarget::LocalShortcut {
                path: gemini_lnk,
                display_name: "Gemini".to_string()
            }
        );

        // 2. 子目录快捷方式去空格匹配
        assert_eq!(
            resolve_open_target_with_dirs("Google AI Studio", &dirs),
            ResolvedOpenTarget::LocalShortcut {
                path: aistudio_lnk,
                display_name: "Google AI Studio".to_string()
            }
        );

        // 3. 当本地不存在 Gemini.lnk 时自动兜底官方网页
        assert_eq!(
            resolve_open_target_with_dirs("Gemini", &[]),
            ResolvedOpenTarget::WebFallback {
                url: "https://gemini.google.com".to_string(),
                site_name: "Gemini".to_string()
            }
        );

        // 4. 完整 URL 与裸域名处理
        assert_eq!(
            resolve_open_target_with_dirs("https://aistudio.google.com", &dirs),
            ResolvedOpenTarget::Direct("https://aistudio.google.com".to_string())
        );
        assert_eq!(
            resolve_open_target_with_dirs("github.com", &dirs),
            ResolvedOpenTarget::NormalizedUrl("https://github.com".to_string())
        );

        // 5. 未知目标返 RawFallback 且错误文案为清晰中文提示
        assert_eq!(
            resolve_open_target_with_dirs("NonExistentSuperApp12345", &dirs),
            ResolvedOpenTarget::RawFallback("NonExistentSuperApp12345".to_string())
        );
        let msg = format_open_error("NonExistentSuperApp12345 应用");
        assert!(msg.contains("未找到本地应用或有效路径「NonExistentSuperApp12345」"));
        assert!(!msg.contains("IO error"));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn webhook_notification_sends_preset_payload_and_handles_http_errors() {
        use axum::{
            extract::State as AxumState,
            http::{HeaderMap, StatusCode},
            routing::post,
            Json, Router,
        };
        use std::sync::{Arc, Mutex};
        use tokio::net::TcpListener;

        let captured: Arc<Mutex<Vec<(String, Value)>>> = Arc::new(Mutex::new(Vec::new()));
        let app = Router::new()
            .route(
                "/hook",
                post(
                    |AxumState(log): AxumState<Arc<Mutex<Vec<(String, Value)>>>>,
                     headers: HeaderMap,
                     Json(body): Json<Value>| async move {
                        let sec = headers
                            .get("x-capsule-secret")
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("")
                            .to_string();
                        log.lock().unwrap().push((sec, body));
                        StatusCode::OK
                    },
                ),
            )
            .route("/fail", post(|| async { StatusCode::BAD_GATEWAY }))
            .with_state(captured.clone());

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let cfg = NotifyConfig {
            webhook_enabled: true,
            webhook_preset: "generic".to_string(),
            webhook_url: format!("http://{addr}/hook"),
            webhook_secret: "sec-123".to_string(),
            ..Default::default()
        };
        let res = send_webhook_notification(
            &cfg,
            "开会提醒",
            "15 分钟后评审",
            Some("https://meeting.example.com"),
        )
        .await
        .expect("Mock Webhook 应发送成功");
        assert!(res.contains("200"));

        {
            let guard = captured.lock().unwrap();
            assert_eq!(guard.len(), 1);
            assert_eq!(guard[0].0, "sec-123");
            assert_eq!(guard[0].1["title"], "开会提醒");
            assert_eq!(guard[0].1["source_url"], "https://meeting.example.com");
        }

        let feishu_cfg = NotifyConfig {
            webhook_enabled: true,
            webhook_preset: "feishu".to_string(),
            webhook_url: format!("http://{addr}/hook"),
            webhook_secret: String::new(),
            ..Default::default()
        };
        let (_, feishu_body, _) =
            build_webhook_request(&feishu_cfg, "飞书标题", "正文", None).unwrap();
        assert_eq!(feishu_body["msg_type"], "text");
        assert!(feishu_body["content"]["text"].as_str().unwrap().contains("飞书标题"));

        let fail_cfg = NotifyConfig {
            webhook_enabled: true,
            webhook_preset: "generic".to_string(),
            webhook_url: format!("http://{addr}/fail"),
            webhook_secret: String::new(),
            ..Default::default()
        };
        assert!(send_webhook_notification(&fail_cfg, "x", "y", None).await.is_err());

        srv.abort();
    }
}
