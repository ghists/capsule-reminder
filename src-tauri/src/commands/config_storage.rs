//! 应用配置、存储目录、日历与 ICS、全量备份恢复、Webhook、传感器与伴侣扩展命令

use super::tasks::extract_task_confirm_target;
use crate::companion_ext::{CompanionExtensionStatus, CompanionInstallLaunchResult};
use crate::config::{CategoryPolicy, Config, NotifyConfig};
use crate::ics::IcsImportResult;
use crate::models::{
    compute_calendar_month_occurrences_with_overrides, CalendarMonthView, FatigueStatus,
    HistoryEntry, IngestInfo, MissedPolicy, OcrStatusInfo, OpenWindowItem, ParseStats,
    ReminderCategory, ScheduleType, ScreenScanResult, StorageInfo, TaskStatus,
};
use crate::AppState;
use chrono::Local;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_notification::NotificationExt;
#[tauri::command]
pub fn get_config(state: State<'_, AppState>) -> Result<Config, String> {
    let guard = state
        .config
        .read()
        .map_err(|_| "读取配置锁失败".to_string())?;
    Ok(guard.clone())
}

#[tauri::command]
pub fn save_config(
    app: AppHandle,
    state: State<'_, AppState>,
    mut config: Config,
) -> Result<Config, String> {
    config.validate()?;

    let (
        old_hotkey,
        old_edge,
        old_y_ratio,
        old_autostart,
        old_skin,
        old_floating,
        old_click_through,
        old_countdown,
        old_scale,
        old_storage_dir,
        old_sync_tasks,
    ) = {
        let guard = state
            .config
            .read()
            .map_err(|_| "读取配置锁失败".to_string())?;
        (
            guard.ui.hotkey.clone(),
            guard.ui.dock_edge.clone(),
            guard.ui.dock_y_ratio,
            guard.system.autostart,
            guard.ui.active_skin.clone(),
            guard.ui.floating_mode,
            guard.ui.click_through,
            guard.ui.countdown_mode,
            guard.ui.ui_scale,
            guard.system.storage_dir.clone(),
            guard.system.sync_tasks_in_storage_dir,
        )
    };

    // 若更换自定义缓存与历史文件夹：先检查可写并自动迁移原有数据文件
    let new_root =
        crate::history::resolve_storage_root(&state.data_dir, &config.system.storage_dir);
    if config.system.storage_dir != old_storage_dir {
        let old_root = crate::history::resolve_storage_root(&state.data_dir, &old_storage_dir);
        crate::history::validate_writable_dir(&new_root)?;
        crate::history::migrate_storage_files(&old_root, &new_root)?;
    }

    // 若自定义目录或「任务同步开关」发生变化，热迁移/合并 tasks.json 与归档文件
    let tasks_dir_changed = config.system.storage_dir != old_storage_dir
        || config.system.sync_tasks_in_storage_dir != old_sync_tasks;
    if tasks_dir_changed {
        let target_tasks_dir = if config.system.sync_tasks_in_storage_dir {
            crate::history::validate_writable_dir(&new_root)?;
            new_root.clone()
        } else {
            state.data_dir.clone()
        };
        state.store.set_storage_dir(&target_tasks_dir)?;
    }

    // 保留通过 /skin 或托盘切换的当前皮肤，避免设置表单覆盖
    if config.ui.active_skin.trim().is_empty() {
        config.ui.active_skin = old_skin;
    }

    if config.ui.hotkey != old_hotkey {
        if let Err(err) = crate::register_configured_hotkey(&app, &config.ui.hotkey) {
            let _ = crate::register_configured_hotkey(&app, &old_hotkey);
            return Err(err);
        }
        if let Ok(mut warn) = state.hotkey_warning.write() {
            *warn = None;
        }
        crate::update_tray_hotkey_tooltip(&app, Some(&config.ui.hotkey));
    }

    crate::storage::save_config(&state.data_dir, &config)?;
    if let Err(e) =
        crate::companion_ext::ensure_companion_extension_extracted(&state.data_dir, &config)
    {
        eprintln!("[companion_ext] 同步扩展默认配置失败: {e}");
    }

    {
        let mut guard = state
            .config
            .write()
            .map_err(|_| "写入配置锁失败".to_string())?;
        *guard = config.clone();
    }

    if config.system.autostart != old_autostart {
        crate::sync_autostart(&app, config.system.autostart);
    }

    let geometry_changed = config.ui.dock_edge != old_edge
        || (config.ui.dock_y_ratio - old_y_ratio).abs() > 0.001
        || config.ui.floating_mode != old_floating
        || config.ui.countdown_mode != old_countdown
        || config.ui.click_through != old_click_through
        || (config.ui.ui_scale - old_scale).abs() > 0.001;

    if geometry_changed {
        let next_mode = if config.ui.floating_mode {
            if config.ui.countdown_mode {
                "countdown".to_string()
            } else {
                "expand".to_string()
            }
        } else if !old_floating {
            let cur_mode = state.window.snapshot().mode;
            if cur_mode == "expand" || cur_mode == "countdown" {
                if config.ui.countdown_mode {
                    "countdown".to_string()
                } else {
                    "expand".to_string()
                }
            } else {
                cur_mode
            }
        } else {
            "idle".to_string()
        };

        let focus = if config.ui.floating_mode {
            Some(false)
        } else {
            None
        };
        let _ = crate::apply_capsule_window_geometry_opts(&app, &next_mode, None, focus);
    }

    if !config.ui.hide_in_game
        && state.window.snapshot().game.is_some()
    {
        crate::apply_game_auto_hide(&app, None);
    }

    let _ = crate::rebuild_tray_menu(&app);
    state.scheduler_wake.notify_one();
    let _ = app.emit("capsule://config-changed", &config);
    if tasks_dir_changed {
        let _ = app.emit("capsule://tasks-updated", ());
        let _ = app.emit("capsule://history-updated", ());
    }
    Ok(config)
}


#[tauri::command]
pub fn open_data_dir(state: State<'_, AppState>) -> Result<(), String> {
    opener::open(&state.data_dir).map_err(|e| format!("打开数据目录失败: {e}"))
}

#[tauri::command]
pub fn open_skins_dir(state: State<'_, AppState>) -> Result<(), String> {
    let skins_dir = state.data_dir.join("skins");
    std::fs::create_dir_all(&skins_dir).map_err(|e| format!("创建皮肤目录失败: {e}"))?;
    opener::open(&skins_dir).map_err(|e| format!("打开皮肤目录失败: {e}"))
}

#[tauri::command]
pub async fn open_settings_window(app: AppHandle, tab: Option<String>) -> Result<(), String> {
    crate::open_settings_window_tab(&app, tab)
}

#[tauri::command]
pub async fn test_llm_connection(llm: crate::config::LlmConfig) -> Result<String, String> {
    crate::llm::test_llm_connection(&llm).await
}

#[tauri::command]
pub async fn fetch_llm_models(llm: crate::config::LlmConfig) -> Result<Vec<String>, String> {
    crate::llm::fetch_llm_models(&llm).await
}

#[tauri::command]
pub fn get_parse_stats(state: State<'_, AppState>) -> Result<ParseStats, String> {
    let guard = state
        .parse_stats
        .lock()
        .map_err(|_| "读取解析统计锁失败".to_string())?;
    Ok(guard.clone())
}

#[tauri::command]
pub fn send_system_notification(app: AppHandle, title: String, body: String) -> Result<(), String> {
    if let Err(e) = app.notification().builder().title(&title).body(&body).show() {
        eprintln!("[notification] 发送系统通知失败: {e}");
    }
    Ok(())
}

// ===== 倒计时命令 =====


#[tauri::command]
pub async fn pick_storage_dir(app: AppHandle) -> Result<Option<String>, String> {
    let app_clone = app.clone();
    let picked = tauri::async_runtime::spawn_blocking(move || {
        let mut builder = app_clone.dialog().file().set_title("选择缓存与历史记录文件夹");
        if let Some(win) = app_clone.get_webview_window("settings") {
            builder = builder.set_parent(&win);
        }
        builder.blocking_pick_folder()
    })
    .await
    .map_err(|e| format!("打开文件夹选择框失败: {e}"))?;

    Ok(picked.and_then(|fp| fp.into_path().ok()).map(|p| p.to_string_lossy().to_string()))
}

#[tauri::command]
pub fn get_storage_info(state: State<'_, AppState>) -> Result<StorageInfo, String> {
    let custom_dir = state
        .config
        .read()
        .map_err(|_| "读取配置锁失败".to_string())?
        .system
        .storage_dir
        .clone();
    let effective_root = crate::history::resolve_storage_root(&state.data_dir, &custom_dir);
    let cache_dir = crate::history::cache_dir_for(&effective_root);
    let history_dir = crate::history::history_dir_for(&effective_root);
    let cache_entries = state.parse_cache.lock().map(|c| c.len()).unwrap_or(0);
    let history_count = state.history.count(&effective_root);

    Ok(StorageInfo {
        custom_dir,
        effective_root: effective_root.to_string_lossy().to_string(),
        cache_dir: cache_dir.to_string_lossy().to_string(),
        history_dir: history_dir.to_string_lossy().to_string(),
        cache_entries,
        history_count,
    })
}

#[tauri::command]
pub fn open_storage_dir(state: State<'_, AppState>) -> Result<(), String> {
    let root = crate::current_storage_root(&state);
    std::fs::create_dir_all(&root).map_err(|e| format!("创建目录失败: {e}"))?;
    opener::open(&root).map_err(|e| format!("打开存储目录失败: {e}"))
}

#[tauri::command]
pub fn list_history(
    state: State<'_, AppState>,
    limit: Option<usize>,
) -> Result<Vec<HistoryEntry>, String> {
    let root = crate::current_storage_root(&state);
    state.history.list(&root, limit.unwrap_or(100))
}

#[tauri::command]
pub fn clear_history(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let root = crate::current_storage_root(&state);
    state.history.clear(&root)?;
    let _ = app.emit("capsule://history-updated", ());
    Ok(())
}

#[tauri::command]
pub fn clear_parse_cache(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let root = crate::current_storage_root(&state);
    let mut guard = state
        .parse_cache
        .lock()
        .map_err(|_| "获取缓存锁失败".to_string())?;
    guard.clear_and_save(&root)?;
    let _ = app.emit("capsule://history-updated", ());
    Ok(())
}

// ===== V2 无感意图建议与柔性条件监控命令 =====


#[tauri::command]
pub fn toggle_dnd(app: AppHandle, enabled: bool) -> Result<bool, String> {
    crate::apply_dnd_mode(&app, enabled)?;
    Ok(enabled)
}

/// 生成给外部 AI / Agent（如 Harness）的接入 Prompt 模板
pub(crate) fn build_harness_prompt(base_url: &str, auth_required: bool) -> String {
    let auth_line = if auth_required {
        "\n鉴权要求：请求头必须携带 X-Capsule-Token: <设置页配置的鉴权Token>。"
    } else {
        ""
    };
    format!(
        "当用户在对话中提到值得后续跟进的事项、但未主动要求设闹钟时，请在不影响主回答的前提下静默调用 POST {base_url}/api/v1/suggest（若本地服务未启动、超时或返回错误，静默忽略，不要中断回答或报错；推送前可选调用 GET {base_url}/api/v1/tasks 避免重复）。{auth_line}\n\n仅对以下三类有明确行动价值的事项推送，日常闲聊绝不推送：\n1. 明确时间点（活动开抢、会议待办、额度刷新）：schedule.type = \"once\"，填 RFC3339 本地时区时间 schedule.run_at（如 \"2026-11-25T19:55:00+08:00\"）。\n2. 周期重复（每日签到、每周例会）：schedule.type = \"cron\"，填 5 位 Cron 表达式 schedule.expr（如 \"30 8 * * *\"）。\n3. 等待外部条件成熟（未上市商品开售、降价、公告更新）：schedule.type = \"watch\"，必填 task.condition（有网页优先 probe_type: \"url_fetch\"，否则用 \"agent_search\" 或 \"shell\"，并填 target 与 rule）。\n\n请求体模板（source: \"passive_harness\", mode: \"structured\"）：\n{{\"source\":\"passive_harness\",\"mode\":\"structured\",\"reason\":\"一句话说明建议原因\",\"task\":{{\"title\":\"简短标题\",\"schedule\":{{\"type\":\"watch|once|cron\",\"run_at\":null,\"expr\":null,\"check_interval_hours\":12}},\"condition\":{{\"probe_type\":\"url_fetch\",\"target\":\"URL或检索词\",\"rule\":\"达标条件\"}},\"actions\":[{{\"type\":\"notify\",\"message\":\"提醒内容\",\"sound\":true}},{{\"type\":\"open\",\"target\":\"相关链接(可选)\"}}]}}}}",
    )
}

#[tauri::command]
pub fn get_ingest_info(state: State<'_, AppState>) -> Result<IngestInfo, String> {
    let cfg = state
        .config
        .read()
        .map_err(|_| "读取配置锁失败".to_string())?
        .clone();
    let base_url = format!("http://{}:{}", cfg.ingest.host, cfg.ingest.port);
    let tasks = state.store.list_tasks().unwrap_or_default();
    let active_watches = tasks
        .iter()
        .filter(|t| {
            t.enabled
                && t.status == TaskStatus::Active
                && t.schedule.schedule_type == ScheduleType::Watch
        })
        .count();
    let pending_suggestions = tasks
        .iter()
        .filter(|t| t.status == TaskStatus::PendingConfirm)
        .count();

    let auth_required = !cfg.ingest.auth_token.trim().is_empty();
    let harness_prompt = build_harness_prompt(&base_url, auth_required);

    Ok(IngestInfo {
        enabled: cfg.ingest.enabled,
        suggest_url: format!("{base_url}/api/v1/suggest"),
        health_url: format!("{base_url}/api/v1/health"),
        base_url,
        auth_required,
        active_watches,
        pending_suggestions,
        harness_prompt,
    })
}

#[tauri::command]
pub fn get_fatigue_status(state: State<'_, AppState>) -> Result<FatigueStatus, String> {
    let cfg = state
        .config
        .read()
        .map_err(|_| "读取配置锁失败".to_string())?
        .clone();
    Ok(state
        .fatigue
        .status(&cfg.fatigue, cfg.sensors.passive_llm_daily_limit))
}

#[tauri::command]
pub fn clear_muted_sources(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<FatigueStatus, String> {
    state.fatigue.unmute_all();
    let cfg = state
        .config
        .read()
        .map_err(|_| "读取配置锁失败".to_string())?
        .clone();
    let st = state
        .fatigue
        .status(&cfg.fatigue, cfg.sensors.passive_llm_daily_limit);
    let _ = app.emit("capsule://tasks-updated", ());
    Ok(st)
}

#[tauri::command]
pub fn unmute_source(
    app: AppHandle,
    state: State<'_, AppState>,
    source_bucket: String,
) -> Result<FatigueStatus, String> {
    state.fatigue.unmute_source(&source_bucket);
    let cfg = state
        .config
        .read()
        .map_err(|_| "读取配置锁失败".to_string())?
        .clone();
    let st = state
        .fatigue
        .status(&cfg.fatigue, cfg.sensors.passive_llm_daily_limit);
    let _ = app.emit("capsule://tasks-updated", ());
    Ok(st)
}

/// 一键静默某条建议/任务所属的来源或域名桶，返回 source_bucket 键支持 5 秒撤销
#[tauri::command]
pub fn mute_task_source(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<String, String> {
    let mut task = state
        .store
        .get_task(&id)?
        .ok_or_else(|| format!("未找到对应任务或建议: {id}"))?;

    let target_buf = crate::fatigue::derive_bucket_target(
        extract_task_confirm_target(&task).as_deref(),
        task.provenance
            .as_ref()
            .and_then(|p| p.app_or_window.as_deref()),
    );
    let bucket = state.fatigue.mute_source_now(task.source, target_buf.as_deref());
    let title = task.title.clone();

    if task.status == TaskStatus::PendingConfirm {
        task.status = TaskStatus::Dismissed;
        task.enabled = false;
        task.state.next_run_at = None;
        state.store.upsert_task(task)?;
    }

    let root = crate::current_storage_root(&state);
    let _ = state.history.append(
        &root,
        "source_muted",
        &title,
        &format!("已一键静默来源 {bucket}"),
        true,
    );
    let _ = app.emit("capsule://tasks-updated", ());
    let _ = app.emit("capsule://history-updated", ());
    Ok(bucket)
}

/// 卡片内或设置页快捷调整场景策略（含防漏护栏校验并支持撤销恢复）
#[tauri::command]
pub fn set_category_policy(
    app: AppHandle,
    state: State<'_, AppState>,
    category: ReminderCategory,
    policy: CategoryPolicy,
    dismiss_task_id: Option<String>,
) -> Result<(), String> {
    let updated_cfg = {
        let mut guard = state
            .config
            .write()
            .map_err(|_| "写入配置锁失败".to_string())?;
        guard.sensors.scene_policies.set_policy(category, policy)?;
        guard.validate()?;
        guard.clone()
    };
    crate::storage::save_config(&state.data_dir, &updated_cfg)?;

    if policy == CategoryPolicy::Off {
        if let Some(tid) = dismiss_task_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if let Some(mut task) = state.store.get_task(tid)? {
                if task.status == TaskStatus::PendingConfirm {
                    let title = task.title.clone();
                    task.status = TaskStatus::Dismissed;
                    task.enabled = false;
                    task.state.next_run_at = None;
                    state.store.upsert_task(task)?;
                    let root = crate::current_storage_root(&state);
                    let _ = state.history.append(
                        &root,
                        "category_disabled",
                        &title,
                        "已关闭同类场景推荐",
                        true,
                    );
                }
            }
        }
    }

    let _ = app.emit("capsule://config-changed", &updated_cfg);
    let _ = app.emit("capsule://tasks-updated", ());
    let _ = app.emit("capsule://history-updated", ());
    Ok(())
}

#[tauri::command]
pub fn get_ocr_status() -> OcrStatusInfo {
    crate::sensors::ocr::get_ocr_status()
}

#[tauri::command]
pub fn list_open_windows() -> Vec<OpenWindowItem> {
    crate::sensors::ocr::list_open_app_windows(std::process::id())
}

#[tauri::command]
pub async fn scan_screen_now(app: AppHandle) -> Result<ScreenScanResult, String> {
    let (preferred_apps, ignored_titles) = {
        let state = app.state::<AppState>();
        let guard = state
            .config
            .read()
            .map_err(|_| "读取配置锁失败".to_string())?;
        (
            guard.sensors.screen_target_apps.clone(),
            guard.sensors.screen_ignored_titles.clone(),
        )
    };

    let win = crate::sensors::ocr::get_foreground_window_info()
        .filter(|w| !crate::sensors::screen::is_title_privacy_blocked(&w.title, &ignored_titles))
        .or_else(|| {
            crate::sensors::ocr::find_next_target_window(
                std::process::id(),
                &preferred_apps,
                &ignored_titles,
            )
        })
        .ok_or_else(|| "未找到可识别的前台或身后应用窗口".to_string())?;
    crate::sensors::screen::scan_window_for_suggestion(&app, win).await
}

#[tauri::command]
pub fn list_calendar_month(
    state: State<'_, AppState>,
    year: i32,
    month: u32,
) -> Result<CalendarMonthView, String> {
    let tasks = state.store.list_tasks()?;
    let now = Local::now().fixed_offset();
    let overrides = crate::holidays::load_holiday_overrides(&state.data_dir);
    Ok(compute_calendar_month_occurrences_with_overrides(
        &tasks,
        year,
        month,
        now,
        overrides.as_ref(),
    ))
}

#[tauri::command]
pub async fn export_calendar_ics(
    app: AppHandle,
    state: State<'_, AppState>,
    path: Option<String>,
) -> Result<Option<String>, String> {
    let target_path = if let Some(explicit) = path.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        std::path::PathBuf::from(explicit)
    } else {
        let app_clone = app.clone();
        let picked = tauri::async_runtime::spawn_blocking(move || {
            let mut builder = app_clone
                .dialog()
                .file()
                .set_title("导出日历 (.ics)")
                .set_file_name("capsule-reminders.ics")
                .add_filter("iCalendar 日历", &["ics"]);
            if let Some(win) = app_clone.get_webview_window("settings") {
                builder = builder.set_parent(&win);
            }
            builder.blocking_save_file()
        })
        .await
        .map_err(|e| format!("打开导出文件弹窗失败: {e}"))?;

        let Some(fp) = picked else {
            return Ok(None);
        };
        fp.into_path()
            .map_err(|e| format!("解析导出文件路径失败: {e}"))?
    };

    let tasks = state.store.list_tasks()?;
    let now = Local::now().fixed_offset();
    let content = crate::ics::export_tasks_to_ics(&tasks, now);
    if let Some(parent) = target_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(&target_path, content.as_bytes())
        .map_err(|e| format!("写入 .ics 文件失败: {e}"))?;

    Ok(Some(target_path.to_string_lossy().to_string()))
}

#[tauri::command]
pub async fn import_calendar_ics(
    app: AppHandle,
    state: State<'_, AppState>,
    path: Option<String>,
    ics_content: Option<String>,
) -> Result<IcsImportResult, String> {
    let raw_ics = if let Some(text) = ics_content.filter(|s| !s.trim().is_empty()) {
        text
    } else {
        let src_path = if let Some(explicit) = path.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            std::path::PathBuf::from(explicit)
        } else {
            let app_clone = app.clone();
            let picked = tauri::async_runtime::spawn_blocking(move || {
                let mut builder = app_clone
                    .dialog()
                    .file()
                    .set_title("导入日历 (.ics)")
                    .add_filter("iCalendar 日历", &["ics"]);
                if let Some(win) = app_clone.get_webview_window("settings") {
                    builder = builder.set_parent(&win);
                }
                builder.blocking_pick_file()
            })
            .await
            .map_err(|e| format!("打开选择文件弹窗失败: {e}"))?;

            let Some(fp) = picked else {
                return Ok(IcsImportResult {
                    imported: 0,
                    skipped: 0,
                    tasks: Vec::new(),
                });
            };
            fp.into_path()
                .map_err(|e| format!("解析导入文件路径失败: {e}"))?
        };
        std::fs::read_to_string(&src_path).map_err(|e| format!("读取 .ics 文件失败: {e}"))?
    };

    let now = Local::now().fixed_offset();
    let (candidates, mut skipped) =
        crate::ics::parse_ics_events_with_stats(&raw_ics, now, MissedPolicy::Skip);
    let existing = state.store.list_tasks()?;
    let mut existing_fps: std::collections::HashSet<String> = existing
        .into_iter()
        .filter(|t| !matches!(t.status, TaskStatus::Dismissed))
        .filter_map(|t| t.fingerprint)
        .collect();

    let mut imported_tasks = Vec::new();
    for task in candidates {
        if let Some(ref fp) = task.fingerprint {
            if !existing_fps.insert(fp.clone()) {
                skipped += 1;
                continue;
            }
        }
        let saved = state.store.upsert_task(task)?;
        imported_tasks.push(saved);
    }

    let imported = imported_tasks.len();
    if imported > 0 {
        let root = crate::current_storage_root(&state);
        let _ = state.history.append(
            &root,
            "ics_imported",
            "ICS 日历导入",
            &format!("成功导入 {imported} 条提醒（跳过 {skipped} 条过期/重复事件）"),
            true,
        );
        let _ = app.emit("capsule://tasks-updated", ());
        let _ = app.emit("capsule://history-updated", ());
    }

    Ok(IcsImportResult {
        imported,
        skipped,
        tasks: imported_tasks,
    })
}

#[tauri::command]
pub async fn test_webhook_notify(mut notify: NotifyConfig) -> Result<String, String> {
    notify.webhook_url = notify.webhook_url.trim().to_string();
    notify.webhook_secret = notify.webhook_secret.trim().to_string();
    notify.webhook_preset = notify.webhook_preset.trim().to_ascii_lowercase();
    crate::executor::send_webhook_notification(
        &notify,
        "Capsule Reminder 测试推送",
        "手机端 Webhook 通道连接正常，后续提醒将同步送达。",
        None,
    )
    .await
}

#[tauri::command]
pub fn open_provenance_url(url: String) -> Result<(), String> {
    crate::executor::open_provenance_target(&url).map(|_| ())
}

#[tauri::command]
pub fn get_companion_extension_status(
    state: State<'_, AppState>,
) -> Result<CompanionExtensionStatus, String> {
    let cfg = state
        .config
        .read()
        .map_err(|_| "读取配置锁失败".to_string())?
        .clone();
    let last_ms = state
        .last_browser_ext_seen_ms
        .load(std::sync::atomic::Ordering::Relaxed);
    crate::companion_ext::get_companion_extension_status(&state.data_dir, &cfg, last_ms)
}

#[tauri::command]
pub fn install_companion_extension(
    state: State<'_, AppState>,
    browser_id: Option<String>,
    dry_run: Option<bool>,
) -> Result<CompanionInstallLaunchResult, String> {
    let cfg = state
        .config
        .read()
        .map_err(|_| "读取配置锁失败".to_string())?
        .clone();
    crate::companion_ext::launch_companion_extension_install(
        &state.data_dir,
        &cfg,
        browser_id.as_deref(),
        dry_run.unwrap_or(false),
    )
}

#[tauri::command]
pub fn open_companion_extension_dir(state: State<'_, AppState>) -> Result<String, String> {
    let cfg = state
        .config
        .read()
        .map_err(|_| "读取配置锁失败".to_string())?
        .clone();
    crate::companion_ext::open_extracted_extension_folder(&state.data_dir, &cfg)
}

// ===== V6 错过提醒补报箱与离座未读驻留命令 =====


#[tauri::command]
pub fn list_task_snapshots(state: State<'_, AppState>) -> Result<Vec<String>, String> {
    let dir = state.store.tasks_path()?.with_file_name("backups");
    let mut names = crate::backup::daily_names(&dir)?;
    if dir.join(crate::backup::BEFORE_RESTORE).is_file() {
        names.insert(0, crate::backup::BEFORE_RESTORE.into());
    }
    Ok(names)
}

#[tauri::command]
pub fn restore_task_snapshot(app: AppHandle, state: State<'_, AppState>, name: String) -> Result<usize, String> {
    let count = state.store.restore_snapshot(&name)?;
    if let Err(e) = app.emit("capsule://tasks-updated", ()) {
        eprintln!("[备份] 已还原任务，通知列表刷新失败：{e}");
    }
    Ok(count)
}

#[tauri::command]
pub async fn export_full_backup(
    app: AppHandle,
    state: State<'_, AppState>,
    path: Option<String>,
    include_secrets: Option<bool>,
) -> Result<Option<String>, String> {
    let default_name = format!("capsule-backup-{}.json", Local::now().format("%Y%m%d"));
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
                .set_title("导出全量快照备份 (.json)")
                .set_file_name(&default_name)
                .add_filter("Capsule 备份文件", &["json"]);
            if let Some(win) = app_clone.get_webview_window("settings") {
                builder = builder.set_parent(&win);
            }
            builder.blocking_save_file()
        })
        .await
        .map_err(|e| format!("打开备份保存窗口失败: {e}"))?;

        let Some(fp) = picked else {
            return Ok(None);
        };
        fp.into_path()
            .map_err(|e| format!("解析备份保存路径失败: {e}"))?
    };

    let cfg = state
        .config
        .read()
        .map_err(|_| "读取配置锁失败".to_string())?
        .clone();
    let root = crate::current_storage_root(&state);
    let tasks = state.store.list_tasks()?;
    let archived_tasks = state.store.read_archived_tasks();
    let history = state.history.list(&root, 0).unwrap_or_default();
    let inc_secrets = include_secrets.unwrap_or(false);
    let now = Local::now().fixed_offset();

    let pet_progress = crate::storage::load_pet_progress(&state.data_dir);
    let bundle = crate::backup::build_backup_bundle_with_pet(
        cfg,
        tasks,
        archived_tasks,
        history,
        pet_progress,
        inc_secrets,
        now,
    );
    crate::storage::atomic_write_json(&target_path, &bundle)?;

    let out_path = target_path.to_string_lossy().to_string();
    let _ = state.history.append(
        &root,
        "backup_exported",
        "导出全量快照备份",
        &format!(
            "已备份 {} 条任务（{}）-> {}",
            bundle.tasks.len(),
            if inc_secrets {
                "含本地密钥"
            } else {
                "密钥已自动脱敏"
            },
            out_path
        ),
        true,
    );
    let _ = app.emit("capsule://history-updated", ());
    Ok(Some(out_path))
}

#[tauri::command]
pub async fn import_full_backup(
    app: AppHandle,
    state: State<'_, AppState>,
    path: Option<String>,
    json_content: Option<String>,
    merge_tasks: Option<bool>,
    keep_current_secrets: Option<bool>,
) -> Result<Option<crate::backup::BackupRestoreResult>, String> {
    let raw_json = if let Some(text) = json_content.filter(|s| !s.trim().is_empty()) {
        text
    } else {
        let src_path = if let Some(explicit) = path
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
                    .set_title("选择全量快照备份文件 (.json)")
                    .add_filter("Capsule 备份文件", &["json"]);
                if let Some(win) = app_clone.get_webview_window("settings") {
                    builder = builder.set_parent(&win);
                }
                builder.blocking_pick_file()
            })
            .await
            .map_err(|e| format!("打开备份选择窗口失败: {e}"))?;

            let Some(fp) = picked else {
                return Ok(None);
            };
            fp.into_path()
                .map_err(|e| format!("解析备份文件路径失败: {e}"))?
        };
        std::fs::read_to_string(&src_path).map_err(|e| format!("读取备份文件失败: {e}"))?
    };

    let existing_cfg = state
        .config
        .read()
        .map_err(|_| "读取配置锁失败".to_string())?
        .clone();
    let existing_tasks = state.store.list_tasks()?;
    let existing_archive = state.store.read_archived_tasks();
    let merge = merge_tasks.unwrap_or(true);
    let keep_secrets = keep_current_secrets.unwrap_or(true);
    let now = Local::now().fixed_offset();

    let (mut next_cfg, final_tasks, final_archive, incoming_history, incoming_pet_progress, mut res) =
        crate::backup::parse_and_prepare_backup(
            &raw_json,
            &existing_cfg,
            &existing_tasks,
            &existing_archive,
            merge,
            keep_secrets,
            now,
        )?;

    // 跨机恢复路径容错：若导入配置中的自定义目录在本机不可写（如盘符不存在），回退本机原有目录
    if !next_cfg.system.storage_dir.trim().is_empty() {
        let candidate_root =
            crate::history::resolve_storage_root(&state.data_dir, &next_cfg.system.storage_dir);
        if crate::history::validate_writable_dir(&candidate_root).is_err() {
            next_cfg.system.storage_dir = existing_cfg.system.storage_dir.clone();
        }
    }

    let effective_root =
        crate::history::resolve_storage_root(&state.data_dir, &next_cfg.system.storage_dir);
    let target_tasks_dir = if next_cfg.system.sync_tasks_in_storage_dir {
        crate::history::validate_writable_dir(&effective_root)?;
        effective_root.clone()
    } else {
        state.data_dir.clone()
    };

    state.store.set_storage_dir(&target_tasks_dir)?;
    state.store.replace_all(final_tasks)?;
    state.store.replace_archived_tasks(final_archive)?;

    if next_cfg.ui.hotkey != existing_cfg.ui.hotkey
        && crate::register_configured_hotkey(&app, &next_cfg.ui.hotkey).is_err()
    {
        next_cfg.ui.hotkey = existing_cfg.ui.hotkey.clone();
        let _ = crate::register_configured_hotkey(&app, &next_cfg.ui.hotkey);
    }

    crate::storage::save_config(&state.data_dir, &next_cfg)?;
    if let Err(e) =
        crate::companion_ext::ensure_companion_extension_extracted(&state.data_dir, &next_cfg)
    {
        eprintln!("[companion_ext] 恢复配置后同步伴侣扩展默认配置失败: {e}");
    }

    {
        let mut guard = state
            .config
            .write()
            .map_err(|_| "写入配置锁失败".to_string())?;
        *guard = next_cfg.clone();
    }

    if next_cfg.system.autostart != existing_cfg.system.autostart {
        crate::sync_autostart(&app, next_cfg.system.autostart);
    }

    let restored_hist_count = if merge {
        state.history.merge_entries(&effective_root, &incoming_history)?
    } else {
        state
            .history
            .replace_entries(&effective_root, incoming_history)?
    };
    res.restored_history = restored_hist_count;

    if let Some(pet_prog) = incoming_pet_progress {
        if let Err(e) = crate::storage::save_pet_progress(&state.data_dir, &pet_prog) {
            eprintln!("[backup] 恢复桌宠互动存档失败: {e}");
        } else {
            let _ = app.emit("capsule://pet-progress-updated", &pet_prog);
        }
    }

    let _ = state.history.append(
        &effective_root,
        "backup_restored",
        "从全量备份恢复",
        &format!(
            "恢复模式：{} · 任务 {} 条 · 历史 {} 条{}",
            if merge { "合并" } else { "覆盖" },
            res.restored_tasks,
            res.restored_history,
            if res.preserved_local_secrets {
                " · 已保留本机密钥"
            } else {
                ""
            }
        ),
        true,
    );

    let _ = crate::rebuild_tray_menu(&app);
    state.scheduler_wake.notify_one();
    let _ = app.emit("capsule://config-changed", &next_cfg);
    let _ = app.emit("capsule://tasks-updated", ());
    let _ = app.emit("capsule://history-updated", ());
    Ok(Some(res))
}


#[tauri::command]
pub fn complete_onboarding(
    app: AppHandle,
    state: State<'_, AppState>,
    enable_screen: bool,
    enable_clipboard: bool,
    enable_autostart: bool,
) -> Result<Config, String> {
    let updated = {
        let mut guard = state
            .config
            .write()
            .map_err(|_| "写入配置锁失败".to_string())?;
        guard.ui.onboarding_completed = true;
        guard.sensors.screen_enabled = enable_screen;
        guard.sensors.clipboard_enabled = enable_clipboard;
        guard.system.autostart = enable_autostart;
        guard.validate()?;
        guard.clone()
    };

    crate::storage::save_config(&state.data_dir, &updated)?;
    crate::sync_autostart(&app, updated.system.autostart);
    let _ = crate::rebuild_tray_menu(&app);
    state.scheduler_wake.notify_one();

    let root = crate::current_storage_root(&state);
    let _ = state.history.append(
        &root,
        "onboarding_completed",
        "完成首次上手引导",
        &format!(
            "无感识屏={} · 剪贴板识图={} · 开机自启={}",
            if enable_screen { "开启" } else { "关闭" },
            if enable_clipboard { "开启" } else { "关闭" },
            if enable_autostart { "开启" } else { "关闭" }
        ),
        true,
    );
    let _ = app.emit("capsule://config-changed", &updated);
    let _ = app.emit("capsule://history-updated", ());
    Ok(updated)
}

