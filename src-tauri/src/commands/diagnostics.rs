//! 全局热键状态、脱敏诊断报告导出与 GitHub 一键检查更新命令

use crate::models::TaskStatus;
use crate::AppState;
use chrono::Local;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;
#[tauri::command]
pub fn get_hotkey_status(state: State<'_, AppState>) -> serde_json::Value {
    let configured = state
        .config
        .read()
        .map(|c| c.ui.hotkey.clone())
        .unwrap_or_else(|_| "Alt+Shift+Space".to_string());
    let active = state.active_hotkey.lock().ok().and_then(|g| g.clone());
    let warning = state.hotkey_warning.read().ok().and_then(|g| g.clone());
    serde_json::json!({
        "configured": configured,
        "active": active,
        "warning": warning,
    })
}

fn collect_diagnostics_payload(app: &AppHandle, state: &AppState) -> serde_json::Value {
    let cfg = state
        .config
        .read()
        .map(|c| c.clone())
        .unwrap_or_default();
    let root = crate::current_storage_root(state);
    let tasks = state.store.list_tasks().unwrap_or_default();
    let active_count = tasks
        .iter()
        .filter(|t| t.enabled && t.status == TaskStatus::Active)
        .count();
    let pending_count = tasks
        .iter()
        .filter(|t| t.status == TaskStatus::PendingConfirm)
        .count();
    let ocr_status = crate::sensors::ocr::get_ocr_status();
    let last_ext_ms = state
        .last_browser_ext_seen_ms
        .load(std::sync::atomic::Ordering::Relaxed);
    let ext_status = crate::companion_ext::get_companion_extension_status(
        &state.data_dir,
        &cfg,
        last_ext_ms,
    )
    .ok();
    let active_hotkey = state.active_hotkey.lock().ok().and_then(|g| g.clone());
    let hotkey_warning = state.hotkey_warning.read().ok().and_then(|g| g.clone());
    let _ = app;

    serde_json::json!({
        "version": env!("CARGO_PKG_VERSION"),
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "data_dir": state.data_dir.to_string_lossy().to_string(),
        "storage_root": root.to_string_lossy().to_string(),
        "task_total": tasks.len(),
        "task_active": active_count,
        "task_pending": pending_count,
        "ocr": ocr_status,
        "companion_extension": ext_status,
        "hotkey": {
            "configured": cfg.ui.hotkey,
            "active": active_hotkey,
            "warning": hotkey_warning,
        },
        "ingest": {
            "enabled": cfg.ingest.enabled,
            "host": cfg.ingest.host,
            "port": cfg.ingest.port,
            "auth_token_configured": !cfg.ingest.auth_token.trim().is_empty(),
        },
        "sensors": {
            "screen_enabled": cfg.sensors.screen_enabled,
            "clipboard_enabled": cfg.sensors.clipboard_enabled,
            "autostart": cfg.system.autostart,
        }
    })
}

fn check_notifications(app: &AppHandle) -> Result<bool, String> {
    #[cfg(windows)]
    {
        use windows::UI::Notifications::{NotificationSetting, ToastNotificationManager};
        let id = windows::core::HSTRING::from(&app.config().identifier);
        let setting = ToastNotificationManager::CreateToastNotifierWithId(&id)
            .and_then(|notifier| notifier.Setting())
            .map_err(|e| format!("读取 Windows 通知权限失败：{e}"))?;
        Ok(setting == NotificationSetting::Enabled)
    }
    #[cfg(not(windows))]
    { Err("当前系统无法查询 Windows 通知".into()) }
}

fn task_file_check(path: &std::path::Path) -> Result<String, String> {
    let raw = std::fs::read_to_string(path).map_err(|e| format!("无法读取：{e}"))?;
    let tasks: Vec<crate::models::Task> = serde_json::from_str(raw.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("解析失败：{e}"))?;
    // 不截断原文件，另测同目录新建、写入和删除临时文件的权限。
    std::fs::OpenOptions::new().write(true).open(path).map_err(|e| format!("不可写：{e}"))?;
    let probe = path.with_file_name(format!(".check-{}.json", uuid::Uuid::new_v4()));
    crate::storage::atomic_write_json(&probe, &[] as &[u8])?;
    std::fs::remove_file(probe).map_err(|e| format!("临时文件清理失败：{e}"))?;
    Ok(format!("{} 条，解析与写入检查通过", tasks.len()))
}

fn latest_backup(dir: &std::path::Path) -> Result<String, String> {
    let names = crate::backup::daily_names(dir)?;
    let name = names.first().ok_or("尚无每日快照")?;
    let time = dir.join(name).metadata().and_then(|m| m.modified()).map_err(|e| e.to_string())?;
    Ok(chrono::DateTime::<Local>::from(time).format("%Y-%m-%d %H:%M:%S").to_string())
}

#[tauri::command]
pub async fn run_reminder_checks(app: AppHandle) -> Result<Vec<serde_json::Value>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let path = state.store.tasks_path()?;
        let beat = state.scheduler_heartbeat.load(std::sync::atomic::Ordering::Acquire);
        let lag = (Local::now().timestamp_millis() as u64).saturating_sub(beat);
        let poll = state.config.read().map_err(|_| "读取轮询间隔失败")?.system.poll_interval_secs;
        let row = |name: &str, status: &str, detail: String| serde_json::json!({
            "name":name,"status":status,"detail":detail
        });
        let check = |name: &str, result: Result<String, String>| match result {
            Ok(msg) => row(name, "正常", msg),
            Err(e) => row(name, "异常", e),
        };
        let switch = |name: &str, result: Result<bool, String>| match result {
            Ok(true) => row(name, "正常", "已启用".into()),
            Ok(false) => row(name, "关闭", "未启用".into()),
            Err(e) => row(name, "无法确认", e),
        };
        Ok(vec![
            check("调度器心跳", if beat == 0 { Err("尚无心跳".into()) }
                else if lag > (poll + 5) * 1000 { Err(format!("已延迟 {lag} 毫秒")) }
                else { Ok(format!("距上次心跳 {lag} 毫秒")) }),
            check("tasks.json", task_file_check(&path)),
            switch("系统通知", check_notifications(&app)),
            switch("开机自启计划任务", crate::autostart::scheduled_autostart_enabled()),
            check("最近自动备份", latest_backup(&path.with_file_name("backups"))),
        ])
    }).await.map_err(|e| format!("提醒自检未完成：{e}"))?
}

#[tauri::command]
pub fn get_app_diagnostics(app: AppHandle, state: State<'_, AppState>) -> serde_json::Value {
    collect_diagnostics_payload(&app, &state)
}

#[tauri::command]
pub async fn export_diagnostic_report(
    app: AppHandle,
    state: State<'_, AppState>,
    path: Option<String>,
) -> Result<Option<String>, String> {
    let default_name = format!(
        "capsule-reminder-diagnostics-{}.json",
        Local::now().format("%Y%m%d")
    );
    let target_path = if let Some(explicit) = path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        std::path::PathBuf::from(explicit)
    } else {
        let app_clone = app.clone();
        let picked = tauri::async_runtime::spawn_blocking(move || {
            let mut builder = app_clone
                .dialog()
                .file()
                .set_title("导出脱敏诊断报告 (.json)")
                .set_file_name(&default_name)
                .add_filter("诊断报告 JSON", &["json"]);
            if let Some(win) = app_clone.get_webview_window("settings") {
                builder = builder.set_parent(&win);
            }
            builder.blocking_save_file()
        })
        .await
        .map_err(|e| format!("打开诊断保存窗口失败: {e}"))?;

        let Some(fp) = picked else {
            return Ok(None);
        };
        fp.into_path()
            .map_err(|e| format!("解析诊断报告路径失败: {e}"))?
    };

    let mut redacted_cfg = state
        .config
        .read()
        .map_err(|_| "读取配置锁失败".to_string())?
        .clone();
    if !redacted_cfg.llm.api_key.is_empty() {
        redacted_cfg.llm.api_key = "[REDACTED]".to_string();
    }
    for p in &mut redacted_cfg.llm.custom_providers {
        if !p.api_key.is_empty() {
            p.api_key = "[REDACTED]".to_string();
        }
    }
    if !redacted_cfg.notify.webhook_secret.is_empty() {
        redacted_cfg.notify.webhook_secret = "[REDACTED]".to_string();
    }
    if !redacted_cfg.ingest.auth_token.is_empty() {
        redacted_cfg.ingest.auth_token = "[REDACTED]".to_string();
    }

    let root = crate::current_storage_root(&state);
    let recent_history = state.history.list(&root, 50).unwrap_or_default();
    let diagnostics = collect_diagnostics_payload(&app, &state);
    let report = serde_json::json!({
        "schema": "capsule-reminder-diagnostics-v1",
        "exported_at": Local::now().fixed_offset().to_rfc3339(),
        "diagnostics": diagnostics,
        "redacted_config": redacted_cfg,
        "recent_history": recent_history,
    });
    crate::storage::atomic_write_json(&target_path, &report)?;

    let out_path = target_path.to_string_lossy().to_string();
    let _ = state.history.append(
        &root,
        "diagnostic_exported",
        "导出脱敏诊断报告",
        &format!("已生成诊断报告（全部密钥已自动脱敏）-> {out_path}"),
        true,
    );
    let _ = app.emit("capsule://history-updated", ());
    Ok(Some(out_path))
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct UpdateCheckResult {
    pub current_version: String,
    pub latest_version: String,
    pub has_update: bool,
    pub release_name: String,
    pub published_at: String,
    pub notes: String,
    pub html_url: String,
    pub installer_url: Option<String>,
    pub portable_url: Option<String>,
}

/// 语义化版本号比较（自动忽略前缀 v/V 及预发布后缀）：返回 candidate 是否严格高于 current
pub(crate) fn is_version_newer(candidate: &str, current: &str) -> bool {
    fn parse_tuple(s: &str) -> (u64, u64, u64) {
        let core = s
            .trim()
            .trim_start_matches(['v', 'V'])
            .split(['-', '+'])
            .next()
            .unwrap_or("");
        let mut it = core.split('.').map(|p| p.parse::<u64>().unwrap_or(0));
        (
            it.next().unwrap_or(0),
            it.next().unwrap_or(0),
            it.next().unwrap_or(0),
        )
    }
    parse_tuple(candidate) > parse_tuple(current)
}

#[tauri::command]
pub async fn check_github_update() -> Result<UpdateCheckResult, String> {
    let current = env!("CARGO_PKG_VERSION").to_string();
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .user_agent(concat!("Capsule-Reminder/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| format!("初始化更新检测客户端失败: {e}"))?;

    let resp = client
        .get("https://api.github.com/repos/ghists/capsule-reminder/releases/latest")
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("连接 GitHub 检查更新失败（可稍后重试或检查网络代理）: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("GitHub API 返回异常状态码：HTTP {}", resp.status()));
    }

    let json: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("解析 GitHub Release 响应失败: {e}"))?;

    let tag = json
        .get("tag_name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if tag.is_empty() {
        return Err("未能从 GitHub Release 读取到最新版本号".to_string());
    }

    let latest_clean = tag.trim_start_matches(['v', 'V']).to_string();
    let release_name = json
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or(&tag)
        .trim()
        .to_string();
    let published_at = json
        .get("published_at")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let html_url = json
        .get("html_url")
        .and_then(|v| v.as_str())
        .unwrap_or("https://github.com/ghists/capsule-reminder/releases/latest")
        .trim()
        .to_string();
    let raw_body = json
        .get("body")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    let notes = if raw_body.chars().count() > 1600 {
        format!("{}…", raw_body.chars().take(1600).collect::<String>())
    } else {
        raw_body.to_string()
    };

    let mut installer_url = None;
    let mut portable_url = None;
    if let Some(assets) = json.get("assets").and_then(|v| v.as_array()) {
        for a in assets {
            let name = a
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let dl = a
                .get("browser_download_url")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| s.starts_with("https://"));
            let Some(url) = dl else {
                continue;
            };
            if installer_url.is_none() && name.ends_with(".exe") {
                installer_url = Some(url.to_string());
            } else if portable_url.is_none() && name.ends_with(".zip") {
                portable_url = Some(url.to_string());
            }
        }
    }

    Ok(UpdateCheckResult {
        has_update: is_version_newer(&latest_clean, &current),
        current_version: current,
        latest_version: latest_clean,
        release_name,
        published_at,
        notes,
        html_url,
        installer_url,
        portable_url,
    })
}
