use crate::companion_ext::{CompanionExtensionStatus, CompanionInstallLaunchResult};
use crate::config::{CategoryPolicy, Config, NotifyConfig};
use crate::ics::IcsImportResult;
use crate::models::{
    clip_snippet, compute_calendar_month_occurrences_with_overrides, compute_next_runs,
    compute_task_fingerprint, sha256_hex, source_display_label, strip_lead_suffix,
    validate_and_prepare_task, Action, CalendarMonthView, CountdownState, FatigueStatus,
    FocusStatsSummary, HistoryEntry, HolidayMode, IngestInfo, MissedPolicy, MissedReminderItem,
    OcrStatusInfo, OpenWindowItem, ParseStats, ParsedTaskPreview, ProbeType, ReminderCategory,
    Schedule, ScheduleType, ScreenScanResult, SkinPayload, SkinSummary, StorageInfo, Task,
    TaskProvenance, TaskSource, TaskState, TaskStatus, WatchCheckResult,
};
use crate::AppState;
use chrono::{DateTime, Duration, FixedOffset, Local, NaiveDateTime, NaiveTime, TimeZone};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_notification::NotificationExt;

#[tauri::command]
pub async fn parse_natural_language(
    state: State<'_, AppState>,
    input: String,
) -> Result<ParsedTaskPreview, String> {
    let (llm_cfg, storage_root) = {
        let guard = state
            .config
            .read()
            .map_err(|_| "读取配置锁失败".to_string())?;
        let root = crate::history::resolve_storage_root(&state.data_dir, &guard.system.storage_dir);
        (guard.llm.clone(), root)
    };
    let now = Local::now().fixed_offset();
    crate::llm::compile_task_smart_with_storage(
        &llm_cfg,
        &input,
        now,
        &state.parse_cache,
        &state.parse_stats,
        Some(&storage_root),
    )
    .await
}

/// 零外部依赖标准 Base64 解码辅助函数（自动忽略空白符并支持有/无 '=' 填充）
pub(crate) fn decode_base64_standard(input: &str) -> Result<Vec<u8>, String> {
    let filtered: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    if filtered.is_empty() {
        return Ok(Vec::new());
    }
    if filtered.len() % 4 == 1 {
        return Err("Base64 数据长度非法".to_string());
    }

    let val_of = |b: u8| -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    };

    let mut out = Vec::with_capacity((filtered.len() / 4) * 3);
    let chunks = filtered.chunks(4);
    let total_chunks = chunks.len();
    for (idx, chunk) in chunks.enumerate() {
        let is_last = idx + 1 == total_chunks;
        let pad_count = chunk.iter().filter(|&&b| b == b'=').count();
        if pad_count > 0 && !is_last {
            return Err("Base64 填充符 '=' 只能出现在末尾".to_string());
        }
        if pad_count > 2 {
            return Err("Base64 末尾填充符过多".to_string());
        }

        let b0 = val_of(chunk[0]).ok_or_else(|| "Base64 包含非法字符".to_string())?;
        let b1 = chunk
            .get(1)
            .and_then(|&b| val_of(b))
            .ok_or_else(|| "Base64 包含非法字符".to_string())?;

        out.push((b0 << 2) | (b1 >> 4));

        if let Some(&c2) = chunk.get(2) {
            if c2 != b'=' {
                let b2 = val_of(c2).ok_or_else(|| "Base64 包含非法字符".to_string())?;
                out.push((b1 << 4) | (b2 >> 2));
                if let Some(&c3) = chunk.get(3) {
                    if c3 != b'=' {
                        let b3 = val_of(c3).ok_or_else(|| "Base64 包含非法字符".to_string())?;
                        out.push((b2 << 6) | b3);
                    }
                }
            } else if chunk.get(3).is_some_and(|&c3| c3 != b'=') {
                return Err("Base64 填充序列非法".to_string());
            }
        }
    }
    Ok(out)
}

#[tauri::command]
pub async fn parse_image_natural_language(
    state: State<'_, AppState>,
    width: Option<u32>,
    height: Option<u32>,
    rgba_base64: Option<String>,
) -> Result<ParsedTaskPreview, String> {
    let (w, h, bgra) = if let Some(raw_b64) = rgba_base64
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let w = width.ok_or_else(|| "缺少图片宽度 width".to_string())?;
        let h = height.ok_or_else(|| "缺少图片高度 height".to_string())?;
        if !(16..=4096).contains(&w) || !(16..=4096).contains(&h) {
            return Err("图片尺寸需在 16x16 到 4096x4096 像素之间".to_string());
        }
        let expected_len = (w as usize)
            .checked_mul(h as usize)
            .and_then(|p| p.checked_mul(4))
            .ok_or_else(|| "图片像素大小溢出".to_string())?;
        let mut buf = decode_base64_standard(raw_b64)?;
        if buf.len() != expected_len {
            return Err(format!(
                "RGBA 像素字节数不匹配：期望 {expected_len}，实际 {}",
                buf.len()
            ));
        }
        // RGBA -> BGRA 且 Alpha 强制 255，确保 WinRT OCR 正常识别
        for px in buf.chunks_exact_mut(4) {
            px.swap(0, 2);
            px[3] = 255;
        }
        (w, h, buf)
    } else {
        tokio::task::spawn_blocking(|| crate::sensors::clipboard::read_clipboard_dib_bgra(1920))
            .await
            .map_err(|e| format!("读取剪贴板图片任务异常: {e}"))?
            .map(|(dw, dh, buf, _hash)| (dw, dh, buf))
            .ok_or_else(|| "当前剪贴板中没有可识别的图片".to_string())?
    };

    let ocr_text = tokio::task::spawn_blocking(move || crate::sensors::ocr::ocr_bgra_buffer(w, h, &bgra))
        .await
        .map_err(|e| format!("执行图片离线 OCR 任务异常: {e}"))??;
    let clean_ocr = ocr_text.trim().to_string();
    if clean_ocr.is_empty() {
        return Err("未从粘贴的图片中识别出有效文字".to_string());
    }

    let (llm_cfg, sensors_cfg, default_interval_h, storage_root) = {
        let guard = state
            .config
            .read()
            .map_err(|_| "读取配置锁失败".to_string())?;
        let root = crate::history::resolve_storage_root(&state.data_dir, &guard.system.storage_dir);
        (
            guard.llm.clone(),
            guard.sensors.clone(),
            guard.watcher.default_check_interval_hours,
            root,
        )
    };
    let now = Local::now().fixed_offset();

    // 优先尝试智能被动分流识别（覆盖活动海报、会议截图、AI 用量重置图、电商降价截图等）
    if let Ok(outcome) = crate::llm::evaluate_passive_intent_guarded(
        &llm_cfg,
        &sensors_cfg,
        &state.fatigue,
        TaskSource::Manual,
        &clean_ocr,
        None,
        Some("截图粘贴识别"),
        default_interval_h,
        sensors_cfg.screen_lead_minutes,
        now,
        true,
    )
    .await
    {
        if outcome.worth_watching {
            if let Some(mut task) = outcome.task {
                let prepare_img_task = |t: &mut Task, custom_reason: Option<&str>| -> Result<Vec<DateTime<FixedOffset>>, String> {
                    t.source = TaskSource::Manual;
                    if t.needs_time_clarification {
                        t.status = TaskStatus::PendingConfirm;
                    } else {
                        t.status = TaskStatus::Active;
                        t.enabled = true;
                    }
                    let nr = validate_and_prepare_task(t, now)?;
                    if !t.needs_time_clarification {
                        t.status = TaskStatus::Active;
                    }
                    let existing_url = t.provenance.as_ref().and_then(|p| p.source_url.clone());
                    let rule_reason = custom_reason
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .or_else(|| t.suggest_reason.as_deref().map(str::trim).filter(|s| !s.is_empty()))
                        .unwrap_or("从粘贴图片离线 OCR 提取提醒意图")
                        .to_string();
                    t.provenance = Some(TaskProvenance {
                        captured_at: Some(now),
                        source_label: "截图粘贴识别".to_string(),
                        app_or_window: Some("胶囊粘贴图片".to_string()),
                        source_url: existing_url,
                        matched_snippet: clip_snippet(&clean_ocr, 140),
                        rule_reason: Some(rule_reason),
                    });
                    Ok(nr)
                };

                let next_runs = prepare_img_task(&mut task, Some(&outcome.reason))?;
                let mut prepared_extras = Vec::new();
                for mut ex in outcome.extra_tasks {
                    if prepare_img_task(&mut ex, None).is_ok() {
                        prepared_extras.push(ex);
                    }
                }
                let summary = if !prepared_extras.is_empty() {
                    format!("图片识别：共提取 {} 条提醒事项", prepared_extras.len() + 1)
                } else {
                    format!("图片识别：{}", task.title)
                };
                return Ok(ParsedTaskPreview {
                    needs_time_clarification: task.needs_time_clarification,
                    task,
                    next_runs,
                    summary,
                    source: "image_ocr".to_string(),
                    extra_tasks: prepared_extras,
                });
            }
        }
    }

    // 回退：精简合并多行文字后交给常规自然语言/本地规则解析器
    let compact: String = clean_ocr
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(360)
        .collect();
    let mut preview = crate::llm::compile_task_smart_with_storage(
        &llm_cfg,
        &compact,
        now,
        &state.parse_cache,
        &state.parse_stats,
        Some(&storage_root),
    )
    .await
    .map_err(|_| {
        let preview_head: String = clean_ocr.chars().take(48).collect();
        format!("已识别图片文字「{preview_head}」，但未检测到明确的提醒时间或待办事件")
    })?;

    preview.task.provenance = Some(TaskProvenance {
        captured_at: Some(now),
        source_label: "截图粘贴识别".to_string(),
        app_or_window: Some("胶囊粘贴图片".to_string()),
        source_url: None,
        matched_snippet: clip_snippet(&clean_ocr, 140),
        rule_reason: Some("从粘贴图片离线 OCR 识别并解析为提醒".to_string()),
    });
    if preview.source == "local" {
        preview.source = "image_ocr".to_string();
    }
    Ok(preview)
}

#[tauri::command]
pub fn save_task(
    app: AppHandle,
    state: State<'_, AppState>,
    mut task: Task,
) -> Result<Task, String> {
    let now = Local::now().fixed_offset();
    let existing = if !task.id.trim().is_empty() {
        state.store.get_task(task.id.trim())?
    } else {
        None
    };

    let is_existing = existing.is_some();
    if let Some(old) = existing {
        if task.state.created_at.is_none() {
            task.state.created_at = old.state.created_at;
        }
        if task.state.last_run_at.is_none() {
            task.state.last_run_at = old.state.last_run_at;
        }
        if task.group_id.is_none() {
            task.group_id = old.group_id;
        }
        if task.quota_brand_key.is_none() {
            task.quota_brand_key = old.quota_brand_key;
        }
        if task.provenance.is_none() {
            task.provenance = old.provenance;
        }
        if task.suggest_reason.is_none() {
            task.suggest_reason = old.suggest_reason;
        }
        if task.companion_run_at.is_none() {
            task.companion_run_at = old.companion_run_at;
        }
    }

    if task.enabled {
        task.state.paused = false;
    }
    if task.schedule.run_at.is_some() {
        task.needs_time_clarification = false;
    }
    if task.provenance.is_none() {
        let rule_txt = if task
            .suggest_reason
            .as_deref()
            .unwrap_or("")
            .trim()
            .is_empty()
        {
            match task.source {
                TaskSource::Manual => "用户在胶囊或工作台中手动创建".to_string(),
                _ => "系统创建提醒".to_string(),
            }
        } else {
            task.suggest_reason.clone().unwrap_or_default()
        };
        task.provenance = Some(TaskProvenance {
            captured_at: Some(now),
            source_label: source_display_label(task.source).to_string(),
            app_or_window: None,
            source_url: task.condition.as_ref().map(|c| c.target.clone()),
            matched_snippet: None,
            rule_reason: clip_snippet(&rule_txt, 180),
        });
    }

    let _ = validate_and_prepare_task(&mut task, now)?;
    let saved = state.store.upsert_task(task)?;

    let root = crate::current_storage_root(&state);
    let _ = state.history.append(
        &root,
        if is_existing {
            "task_updated"
        } else {
            "task_created"
        },
        &saved.title,
        if is_existing {
            "已更新任务配置"
        } else {
            "已创建新任务"
        },
        true,
    );

    let _ = app.emit("capsule://tasks-updated", ());
    let _ = app.emit("capsule://history-updated", ());
    Ok(saved)
}

#[tauri::command]
pub fn save_tasks_batch(
    app: AppHandle,
    state: State<'_, AppState>,
    tasks: Vec<Task>,
) -> Result<Vec<Task>, String> {
    if tasks.is_empty() {
        return Err("没有可保存的任务".to_string());
    }
    let now = Local::now().fixed_offset();
    let root = crate::current_storage_root(&state);
    let mut saved_list = Vec::with_capacity(tasks.len());

    for mut task in tasks {
        if task.enabled {
            task.state.paused = false;
        }
        if task.schedule.run_at.is_some() {
            task.needs_time_clarification = false;
        }
        if task.provenance.is_none() {
            task.provenance = Some(TaskProvenance {
                captured_at: Some(now),
                source_label: source_display_label(task.source).to_string(),
                app_or_window: None,
                source_url: task.condition.as_ref().map(|c| c.target.clone()),
                matched_snippet: None,
                rule_reason: clip_snippet(
                    task.suggest_reason
                        .as_deref()
                        .unwrap_or("批量创建提醒任务"),
                    180,
                ),
            });
        }
        let _ = validate_and_prepare_task(&mut task, now)?;
        let saved = state.store.upsert_task(task)?;
        let _ = state.history.append(
            &root,
            "task_created",
            &saved.title,
            "已批量创建提醒任务",
            true,
        );
        saved_list.push(saved);
    }

    state.scheduler_wake.notify_one();
    let _ = app.emit("capsule://tasks-updated", ());
    let _ = app.emit("capsule://history-updated", ());
    Ok(saved_list)
}

#[tauri::command]
pub fn list_tasks(state: State<'_, AppState>) -> Result<Vec<Task>, String> {
    state.store.list_tasks()
}

fn extract_task_confirm_target(task: &Task) -> Option<String> {
    task.condition
        .as_ref()
        .map(|c| c.target.clone())
        .or_else(|| {
            task.actions.iter().find_map(|a| {
                if let Action::Open { target } = a {
                    Some(target.clone())
                } else {
                    None
                }
            })
        })
}

#[tauri::command]
pub fn toggle_task(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    enabled: bool,
) -> Result<(), String> {
    let mut task = state
        .store
        .get_task(&id)?
        .ok_or_else(|| format!("未找到任务: {id}"))?;

    let now = Local::now().fixed_offset();
    let mut confirmed_target: Option<(crate::models::TaskSource, Option<String>)> = None;
    task.enabled = enabled;
    task.state.paused = !enabled;

    if enabled {
        if task.status == TaskStatus::PendingConfirm {
            task.status = TaskStatus::Active;
            let bucket_tgt = crate::fatigue::derive_bucket_target(
                extract_task_confirm_target(&task).as_deref(),
                task.provenance
                    .as_ref()
                    .and_then(|p| p.app_or_window.as_deref()),
            );
            confirmed_target = Some((task.source, bucket_tgt));
        }
        match task.schedule.schedule_type {
            ScheduleType::Once => {
                let Some(run_at) = task.schedule.run_at else {
                    return Err("单次任务缺少触发时间".to_string());
                };
                if run_at <= now {
                    return Err("该单次任务时间已过期，请点击「修改」调整时间后再恢复".to_string());
                }
                task.state.next_run_at = Some(run_at);
            }
            ScheduleType::Cron | ScheduleType::Interval | ScheduleType::Watch => {
                let runs = compute_next_runs(&task.schedule, now, 1)?;
                task.state.next_run_at = runs.into_iter().next();
            }
        }
    } else {
        task.state.snooze_until = None;
    }

    let title = task.title.clone();
    let group_id_opt = task.group_id.clone();
    state.store.upsert_task(task)?;
    if let Some((src, target_buf)) = confirmed_target {
        state.fatigue.record_confirmed(src, target_buf.as_deref());
    }

    // 同一双提醒组内的伴生任务协同暂停/恢复
    if let Some(gid) = group_id_opt {
        if let Ok(all_tasks) = state.store.list_tasks() {
            for mut sib in all_tasks
                .into_iter()
                .filter(|t| t.id != id && t.group_id.as_deref() == Some(gid.as_str()) && t.status == TaskStatus::Active)
            {
                if enabled {
                    let can_resume = match sib.schedule.schedule_type {
                        ScheduleType::Once => sib.schedule.run_at.is_some_and(|dt| dt > now),
                        ScheduleType::Cron | ScheduleType::Interval | ScheduleType::Watch => true,
                    };
                    if can_resume {
                        sib.enabled = true;
                        sib.state.paused = false;
                        if sib.schedule.schedule_type == ScheduleType::Once {
                            sib.state.next_run_at = sib.schedule.run_at;
                        } else if let Ok(runs) = compute_next_runs(&sib.schedule, now, 1) {
                            sib.state.next_run_at = runs.into_iter().next();
                        }
                        let _ = state.store.upsert_task(sib);
                    }
                } else {
                    sib.enabled = false;
                    sib.state.paused = true;
                    sib.state.snooze_until = None;
                    let _ = state.store.upsert_task(sib);
                }
            }
        }
    }

    let root = crate::current_storage_root(&state);
    let _ = state.history.append(
        &root,
        if enabled {
            "task_resumed"
        } else {
            "task_paused"
        },
        &title,
        if enabled { "已恢复任务调度" } else { "已暂停任务" },
        true,
    );

    let _ = app.emit("capsule://tasks-updated", ());
    let _ = app.emit("capsule://history-updated", ());
    Ok(())
}

#[tauri::command]
pub fn delete_task(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    let existing_opt = state.store.get_task(&id)?;
    let existing_title = existing_opt
        .as_ref()
        .map(|t| t.title.clone())
        .unwrap_or_else(|| id.clone());
    let group_id_opt = existing_opt.as_ref().and_then(|t| t.group_id.clone());
    let removed = state.store.delete_task(&id)?;
    if !removed {
        return Err(format!("未找到任务: {id}"));
    }

    if let Some(ref existing) = existing_opt {
        let now = Local::now().fixed_offset();
        let is_quick_passive_delete = existing.source != TaskSource::Manual
            && existing.quota_brand_key.is_none()
            && existing
                .state
                .created_at
                .is_some_and(|c| (now - c) <= chrono::Duration::minutes(10));
        if is_quick_passive_delete {
            let fatigue_cfg = state
                .config
                .read()
                .map(|c| c.fatigue.clone())
                .unwrap_or_default();
            let target_str = extract_task_confirm_target(existing);
            let bucket_tgt = crate::fatigue::derive_bucket_target(
                target_str.as_deref(),
                existing
                    .provenance
                    .as_ref()
                    .and_then(|p| p.app_or_window.as_deref()),
            );
            let _ =
                state
                    .fatigue
                    .record_ignored(&fatigue_cfg, existing.source, bucket_tgt.as_deref());
            let mut fps = vec![compute_task_fingerprint(&existing.title, target_str.as_deref())];
            if let Some(fp) = existing
                .fingerprint
                .as_ref()
                .filter(|s| !s.trim().is_empty())
            {
                fps.push(fp.clone());
            }
            state
                .fatigue
                .record_undone_negative(&fatigue_cfg, &fps, &[], now);
        }
    }

    // 若属于双提醒组，删除时协同清理伴生任务
    if let Some(gid) = group_id_opt {
        if let Ok(all_tasks) = state.store.list_tasks() {
            for sib in all_tasks
                .into_iter()
                .filter(|t| t.id != id && t.group_id.as_deref() == Some(gid.as_str()) && t.status != TaskStatus::Dismissed)
            {
                let _ = state.store.delete_task(&sib.id);
            }
        }
    }

    let root = crate::current_storage_root(&state);
    let _ = state
        .history
        .append(&root, "task_deleted", &existing_title, "已删除任务", true);

    let _ = app.emit("capsule://tasks-updated", ());
    let _ = app.emit("capsule://history-updated", ());
    Ok(())
}

#[tauri::command]
pub fn snooze_task(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    minutes: u32,
) -> Result<(), String> {
    let mut task = state
        .store
        .get_task(&id)?
        .ok_or_else(|| format!("未找到任务: {id}"))?;

    let title = task.title.clone();
    let mins = i64::from(minutes.max(1));
    task.state.snooze_until = Some(Local::now().fixed_offset() + Duration::minutes(mins));
    state.store.upsert_task(task)?;
    let root = crate::current_storage_root(&state);
    let _ = state.history.append(
        &root,
        "task_snoozed",
        &title,
        &format!("已延后 {mins} 分钟"),
        true,
    );
    state.scheduler_wake.notify_one();
    let _ = app.emit("capsule://tasks-updated", ());
    let _ = app.emit("capsule://history-updated", ());
    Ok(())
}

#[tauri::command]
pub fn snooze_task_preset(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    preset: String,
) -> Result<String, String> {
    let mut task = state
        .store
        .get_task(&id)?
        .ok_or_else(|| format!("未找到任务: {id}"))?;

    let now = Local::now().fixed_offset();
    let p = preset.trim().to_ascii_lowercase();
    let (target_dt, label) = match p.as_str() {
        "5m" => (now + Duration::minutes(5), "已延后 5 分钟".to_string()),
        "10m" => (now + Duration::minutes(10), "已延后 10 分钟".to_string()),
        "15m" => (now + Duration::minutes(15), "已延后 15 分钟".to_string()),
        "30m" => (now + Duration::minutes(30), "已延后 30 分钟".to_string()),
        "60m" | "1h" => (now + Duration::hours(1), "已延后 1 小时".to_string()),
        "tomorrow_9am" => {
            let tomorrow = now.date_naive() + Duration::days(1);
            let t9 = NaiveTime::from_hms_opt(9, 0, 0).expect("09:00 合法");
            let ndt = tomorrow.and_time(t9);
            let dt = now
                .offset()
                .from_local_datetime(&ndt)
                .earliest()
                .ok_or_else(|| "构造明早 09:00 时间失败".to_string())?;
            (dt, "已延后至明早 09:00".to_string())
        }
        other if other.starts_with("at:") => {
            let hhmm_raw = other.trim_start_matches("at:").trim();
            let Some((h_s, m_s)) = hhmm_raw.split_once(':') else {
                return Err(format!("时刻格式无效: {preset}"));
            };
            let h: u32 = h_s.parse().map_err(|_| format!("小时无效: {preset}"))?;
            let m: u32 = m_s.parse().map_err(|_| format!("分钟无效: {preset}"))?;
            let nt = NaiveTime::from_hms_opt(h, m, 0)
                .ok_or_else(|| format!("时刻超出范围: {preset}"))?;
            let today_dt = now
                .offset()
                .from_local_datetime(&now.date_naive().and_time(nt))
                .earliest()
                .ok_or_else(|| "构造今日延后时刻失败".to_string())?;
            if today_dt > now + Duration::seconds(30) {
                (today_dt, format!("已延后至今天 {h:02}:{m:02}"))
            } else {
                let tomorrow_dt = now
                    .offset()
                    .from_local_datetime(&(now.date_naive() + Duration::days(1)).and_time(nt))
                    .earliest()
                    .ok_or_else(|| "构造明日延后时刻失败".to_string())?;
                (tomorrow_dt, format!("已延后至明天 {h:02}:{m:02}"))
            }
        }
        _ => return Err(format!("不支持的延后预设: {preset}")),
    };

    let title = task.title.clone();
    task.state.snooze_until = Some(target_dt);
    state.store.upsert_task(task)?;

    let root = crate::current_storage_root(&state);
    let _ = state.history.append(&root, "task_snoozed", &title, &label, true);
    state.scheduler_wake.notify_one();
    let _ = app.emit("capsule://tasks-updated", ());
    let _ = app.emit("capsule://history-updated", ());
    Ok(label)
}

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
            let cur_mode = state
                .window_mode
                .read()
                .map(|m| m.clone())
                .unwrap_or_else(|_| "idle".to_string());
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
        && state
            .game_hidden
            .load(std::sync::atomic::Ordering::Acquire)
    {
        crate::apply_game_auto_hide(&app, false, None);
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
pub fn list_skins(state: State<'_, AppState>) -> Result<Vec<SkinSummary>, String> {
    Ok(crate::skin::list_skins(&state.data_dir))
}

#[tauri::command]
pub fn get_active_skin(state: State<'_, AppState>) -> Result<SkinPayload, String> {
    let active_id = state
        .config
        .read()
        .map_err(|_| "读取配置锁失败".to_string())?
        .ui
        .active_skin
        .clone();
    Ok(crate::skin::load_skin(&state.data_dir, &active_id))
}

#[tauri::command]
pub fn set_active_skin(app: AppHandle, skin_id: String) -> Result<SkinPayload, String> {
    crate::apply_skin_by_id(&app, &skin_id)
}

/// 规范化外部皮肤下载链接（仅允许 https://，兼容将 GitHub /blob/ 链接自动转为 raw 直链）
fn normalize_skin_download_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("请输入皮肤压缩包下载链接（https://...zip）".to_string());
    }
    if trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("皮肤下载链接包含非法空白或控制字符".to_string());
    }
    if !trimmed.to_ascii_lowercase().starts_with("https://") {
        return Err("出于安全考虑，仅支持 https:// 开头的皮肤下载链接".to_string());
    }
    let after_scheme = &trimmed[8..];
    let host_part = after_scheme.split('/').next().unwrap_or("");
    if host_part.is_empty() || !host_part.contains('.') {
        return Err("皮肤下载链接缺少合法域名".to_string());
    }

    // 便捷兼容：若用户复制了 GitHub 仓库的 /blob/<branch>/... 链接，自动转成 raw 直链
    if let Some(rest) = trimmed.strip_prefix("https://github.com/") {
        if let Some((repo_part, file_part)) = rest.split_once("/blob/") {
            if !repo_part.is_empty() && !file_part.is_empty() {
                return Ok(format!(
                    "https://raw.githubusercontent.com/{repo_part}/{file_part}"
                ));
            }
        }
    }

    Ok(trimmed.to_string())
}

#[tauri::command]
pub async fn import_skin_zip(
    app: AppHandle,
    state: State<'_, AppState>,
    path: Option<String>,
    activate: Option<bool>,
) -> Result<Option<SkinSummary>, String> {
    let zip_path = if let Some(explicit) = path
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
                .set_title("选择外部皮肤压缩包 (.zip)")
                .add_filter("Capsule 皮肤包", &["zip"]);
            if let Some(win) = app_clone.get_webview_window("settings") {
                builder = builder.set_parent(&win);
            }
            builder.blocking_pick_file()
        })
        .await
        .map_err(|e| format!("打开皮肤包选择框失败: {e}"))?;

        let Some(fp) = picked else {
            return Ok(None);
        };
        fp.into_path()
            .map_err(|e| format!("解析皮肤包路径失败: {e}"))?
    };

    let data_dir = state.data_dir.clone();
    let summary = tauri::async_runtime::spawn_blocking(move || {
        crate::skin::import_skin_zip_from_path(&data_dir, &zip_path)
    })
    .await
    .map_err(|e| format!("导入皮肤包任务异常: {e}"))??;

    if activate.unwrap_or(true) {
        let _ = crate::apply_skin_by_id(&app, &summary.id);
    } else {
        let _ = crate::rebuild_tray_menu(&app);
    }
    let _ = app.emit("capsule://skins-updated", ());
    Ok(Some(summary))
}

#[tauri::command]
pub async fn install_skin_from_url(
    app: AppHandle,
    state: State<'_, AppState>,
    url: String,
    activate: Option<bool>,
) -> Result<SkinSummary, String> {
    const MAX_DOWNLOAD_BYTES: usize = 30 * 1024 * 1024;
    let download_url = normalize_skin_download_url(&url)?;

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(45))
        .user_agent("Capsule-Reminder/1.2.3")
        .build()
        .map_err(|e| format!("初始化网络客户端失败: {e}"))?;

    let mut resp = client
        .get(&download_url)
        .send()
        .await
        .map_err(|e| format!("下载皮肤包失败，请检查网络或代理设置: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("下载皮肤包失败（HTTP {}）", resp.status().as_u16()));
    }

    if let Some(len) = resp.content_length() {
        if len > MAX_DOWNLOAD_BYTES as u64 {
            return Err("远程皮肤包体积超过 30 MB 上限，拒绝下载".to_string());
        }
    }

    let tmp_path = std::env::temp_dir().join(format!(
        "capsule_skin_dl_{}.zip",
        uuid::Uuid::new_v4()
    ));

    let download_res: Result<(), String> = async {
        let mut buf: Vec<u8> = Vec::new();
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| format!("读取皮肤包数据流失败: {e}"))?
        {
            if buf.len().saturating_add(chunk.len()) > MAX_DOWNLOAD_BYTES {
                return Err("远程皮肤包体积超过 30 MB 上限，已中止下载".to_string());
            }
            buf.extend_from_slice(&chunk);
        }
        if buf.is_empty() {
            return Err("下载到的皮肤包内容为空".to_string());
        }
        std::fs::write(&tmp_path, &buf).map_err(|e| format!("写入临时皮肤包失败: {e}"))
    }
    .await;

    if let Err(err) = download_res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err);
    }

    let data_dir = state.data_dir.clone();
    let tmp_for_import = tmp_path.clone();
    let import_res = tauri::async_runtime::spawn_blocking(move || {
        crate::skin::import_skin_zip_from_path(&data_dir, &tmp_for_import)
    })
    .await
    .map_err(|e| format!("导入皮肤包任务异常: {e}"))?;

    let _ = std::fs::remove_file(&tmp_path);
    let summary = import_res?;

    if activate.unwrap_or(true) {
        let _ = crate::apply_skin_by_id(&app, &summary.id);
    } else {
        let _ = crate::rebuild_tray_menu(&app);
    }
    let _ = app.emit("capsule://skins-updated", ());
    Ok(summary)
}

#[tauri::command]
pub fn delete_skin(
    app: AppHandle,
    state: State<'_, AppState>,
    skin_id: String,
) -> Result<SkinPayload, String> {
    let target_id = skin_id.trim().to_string();
    crate::skin::delete_skin(&state.data_dir, &target_id)?;

    let active_id = state
        .config
        .read()
        .map_err(|_| "读取配置锁失败".to_string())?
        .ui
        .active_skin
        .clone();

    let payload = if active_id == target_id {
        crate::apply_skin_by_id(&app, "default")?
    } else {
        let _ = crate::rebuild_tray_menu(&app);
        crate::skin::load_skin(&state.data_dir, &active_id)
    };
    let _ = app.emit("capsule://skins-updated", ());
    Ok(payload)
}

#[tauri::command]
pub async fn show_pet_context_menu(app: AppHandle) -> Result<(), String> {
    crate::show_pet_context_menu(&app)
}

#[tauri::command]
pub fn hide_pet_context_menu(app: AppHandle) {
    crate::hide_pet_context_menu(&app);
}

#[tauri::command]
pub fn get_pet_menu_state(app: AppHandle) -> crate::PetMenuState {
    crate::build_pet_menu_state(&app)
}

#[tauri::command]
pub async fn pet_menu_action(
    app: AppHandle,
    action: String,
    value: Option<serde_json::Value>,
) -> Result<crate::PetMenuState, String> {
    crate::handle_pet_menu_action(&app, &action, value)
}

#[tauri::command]
pub async fn set_capsule_window_state(
    app: AppHandle,
    mode: String,
    height: Option<f64>,
    focus: Option<bool>,
) -> Result<(), String> {
    crate::apply_capsule_window_geometry_opts(&app, &mode, height, focus)
}

#[tauri::command]
pub fn set_floating_mode(app: AppHandle, enabled: bool) -> Result<Config, String> {
    crate::apply_floating_mode(&app, enabled)
}

#[tauri::command]
pub fn set_click_through(app: AppHandle, enabled: bool) -> Result<Config, String> {
    crate::apply_click_through(&app, enabled)
}

#[tauri::command]
pub fn set_countdown_mode(app: AppHandle, enabled: bool) -> Result<Config, String> {
    crate::apply_countdown_mode(&app, enabled)
}

#[tauri::command]
pub fn begin_capsule_drag(app: AppHandle) -> Result<(), String> {
    crate::begin_capsule_drag(&app)
}

#[tauri::command]
pub fn update_capsule_drag(app: AppHandle) -> Result<(), String> {
    crate::update_capsule_drag(&app)
}

#[tauri::command]
pub async fn end_capsule_drag(app: AppHandle) -> Result<Config, String> {
    crate::end_capsule_drag(&app).await
}

#[tauri::command]
pub fn set_pet_auto_peek(app: AppHandle, active: bool) -> Result<String, String> {
    crate::set_pet_auto_peek(&app, active)
}

#[tauri::command]
pub fn set_pet_passthrough(app: AppHandle, enabled: bool) -> Result<bool, String> {
    crate::set_pet_passthrough(&app, enabled)
}

#[tauri::command]
pub fn set_hide_in_game(app: AppHandle, enabled: bool) -> Result<Config, String> {
    crate::apply_hide_in_game(&app, enabled)
}

#[tauri::command]
pub fn get_game_hide_status(app: AppHandle) -> crate::game_detect::GameHideStatusPayload {
    let state = app.state::<AppState>();
    let hidden = state
        .game_hidden
        .load(std::sync::atomic::Ordering::Acquire);
    let game_name = state
        .active_game_name
        .read()
        .ok()
        .and_then(|g| g.clone());
    crate::game_detect::GameHideStatusPayload { hidden, game_name }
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
pub fn get_countdown(state: State<'_, AppState>) -> Result<CountdownState, String> {
    let now = Local::now().fixed_offset();
    state.countdown.snapshot(now)
}

#[tauri::command]
pub fn start_countdown(
    app: AppHandle,
    state: State<'_, AppState>,
    title: Option<String>,
    duration_secs: u64,
) -> Result<CountdownState, String> {
    let now = Local::now().fixed_offset();
    let root = crate::current_storage_root(&state);
    let snap = state.countdown.start(title, duration_secs, now, &root)?;
    state.scheduler_wake.notify_one();
    let _ = app.emit("capsule://countdown-updated", &snap);
    Ok(snap)
}

#[tauri::command]
pub fn pause_countdown(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<CountdownState, String> {
    let now = Local::now().fixed_offset();
    let root = crate::current_storage_root(&state);
    let snap = state.countdown.pause(now, &root)?;
    let _ = app.emit("capsule://countdown-updated", &snap);
    Ok(snap)
}

#[tauri::command]
pub fn resume_countdown(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<CountdownState, String> {
    let now = Local::now().fixed_offset();
    let root = crate::current_storage_root(&state);
    let snap = state.countdown.resume(now, &root)?;
    state.scheduler_wake.notify_one();
    let _ = app.emit("capsule://countdown-updated", &snap);
    Ok(snap)
}

#[tauri::command]
pub fn reset_countdown(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<CountdownState, String> {
    let now = Local::now().fixed_offset();
    let root = crate::current_storage_root(&state);
    let snap = state.countdown.reset(now, &root)?;
    let _ = app.emit("capsule://countdown-updated", &snap);
    Ok(snap)
}

#[tauri::command]
pub fn add_countdown_seconds(
    app: AppHandle,
    state: State<'_, AppState>,
    delta_secs: i64,
) -> Result<CountdownState, String> {
    let now = Local::now().fixed_offset();
    let root = crate::current_storage_root(&state);
    let snap = state.countdown.add_seconds(delta_secs, now, &root)?;
    state.scheduler_wake.notify_one();
    let _ = app.emit("capsule://countdown-updated", &snap);
    Ok(snap)
}

#[tauri::command]
pub fn set_countdown_time(
    app: AppHandle,
    state: State<'_, AppState>,
    title: Option<String>,
    duration_secs: u64,
) -> Result<CountdownState, String> {
    let now = Local::now().fixed_offset();
    let root = crate::current_storage_root(&state);
    let snap = state
        .countdown
        .set_duration(title, duration_secs, now, &root)?;
    state.scheduler_wake.notify_one();
    let _ = app.emit("capsule://countdown-updated", &snap);
    Ok(snap)
}

#[tauri::command]
pub fn set_countdown_title(
    app: AppHandle,
    state: State<'_, AppState>,
    title: String,
) -> Result<CountdownState, String> {
    let now = Local::now().fixed_offset();
    let root = crate::current_storage_root(&state);
    let snap = state.countdown.set_title(title, now, &root)?;
    let _ = app.emit("capsule://countdown-updated", &snap);
    Ok(snap)
}

// ===== 自定义存储目录、缓存与历史记录命令 =====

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
pub fn list_suggestions(state: State<'_, AppState>) -> Result<Vec<Task>, String> {
    let tasks = state.store.list_tasks()?;
    Ok(tasks
        .into_iter()
        .filter(|t| t.status == TaskStatus::PendingConfirm)
        .collect())
}

#[tauri::command]
pub fn confirm_suggestion(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    patched: Option<Task>,
) -> Result<Task, String> {
    let existing = state
        .store
        .get_task(&id)?
        .ok_or_else(|| format!("未找到待确认建议: {id}"))?;

    let now = Local::now().fixed_offset();
    let mut task = patched.unwrap_or_else(|| existing.clone());
    task.id = existing.id.clone();
    task.source = existing.source;
    task.status = TaskStatus::Active;
    task.enabled = true;
    task.state.paused = false;
    if task.companion_run_at.is_none() {
        task.companion_run_at = existing.companion_run_at;
    }
    if task.quota_brand_key.is_none() {
        task.quota_brand_key = existing.quota_brand_key;
    }
    if task.group_id.is_none() {
        task.group_id = existing.group_id;
    }
    if task.provenance.is_none() {
        task.provenance = existing.provenance;
    }
    if task.suggest_reason.is_none() {
        task.suggest_reason = existing.suggest_reason;
    }
    if task.schedule.run_at.is_some() {
        task.needs_time_clarification = false;
    } else if task.needs_time_clarification {
        return Err("当前提醒时间为模糊表述，请先选择倒计时或具体提醒时刻".to_string());
    }
    if task.state.created_at.is_none() {
        task.state.created_at = existing.state.created_at.or(Some(now));
    }

    if task.schedule.schedule_type == ScheduleType::Watch
        && task
            .condition
            .as_ref()
            .is_some_and(|c| c.probe_type == ProbeType::AgentSearch)
    {
        let cfg = state
            .config
            .read()
            .map_err(|_| "读取配置锁失败".to_string())?
            .clone();
        let active_agent_watches = state
            .store
            .list_tasks()?
            .into_iter()
            .filter(|t| {
                t.id != existing.id
                    && t.enabled
                    && t.status == TaskStatus::Active
                    && t.schedule.schedule_type == ScheduleType::Watch
                    && t.condition
                        .as_ref()
                        .is_some_and(|c| c.probe_type == ProbeType::AgentSearch)
            })
            .count();
        if active_agent_watches >= cfg.watcher.max_active_agent_watches {
            return Err(format!(
                "已达全网语义搜索监控上限（最多 {} 条），建议改用定向网页监测或先暂停旧任务",
                cfg.watcher.max_active_agent_watches
            ));
        }
    }

    let has_companion = task.companion_run_at.is_some_and(|dt| dt > now);
    if has_companion && task.group_id.is_none() {
        task.group_id = Some(format!("grp-{}", existing.id));
    }

    let _ = validate_and_prepare_task(&mut task, now)?;
    let saved = state.store.upsert_task(task)?;

    let target_buf = crate::fatigue::derive_bucket_target(
        extract_task_confirm_target(&saved).as_deref(),
        saved
            .provenance
            .as_ref()
            .and_then(|p| p.app_or_window.as_deref()),
    );
    state
        .fatigue
        .record_confirmed(saved.source, target_buf.as_deref());

    let (history_kind, history_detail) = match saved.schedule.schedule_type {
        ScheduleType::Once => ("task_created", "已确认创建定点提醒"),
        ScheduleType::Cron | ScheduleType::Interval => ("task_created", "已确认创建循环提醒"),
        ScheduleType::Watch => ("watch_confirmed", "已确认激活条件监听"),
    };
    let root = crate::current_storage_root(&state);
    let _ = state
        .history
        .append(&root, history_kind, &saved.title, history_detail, true);

    // 若携带伴生准点触发时间（如会议/活动双提醒），一次确认同时激活第 2 条准点开始提醒
    if let Some(on_time_dt) = saved.companion_run_at.filter(|dt| *dt > now) {
        if let Ok(ontime) = crate::models::build_companion_ontime_task(&saved, on_time_dt, now) {
            let all_tasks = state.store.list_tasks().unwrap_or_default();
            let dup = ontime.fingerprint.as_deref().is_some_and(|ofp| {
                all_tasks.iter().any(|t| {
                    matches!(t.status, TaskStatus::Active | TaskStatus::PendingConfirm)
                        && t.fingerprint.as_deref() == Some(ofp)
                })
            });
            if !dup {
                if let Ok(saved_extra) = state.store.upsert_task(ontime) {
                    let _ = state.history.append(
                        &root,
                        "task_created",
                        &saved_extra.title,
                        "已同步创建准点开始第 2 条提醒",
                        true,
                    );
                }
            }
        }
    }

    let _ = app.emit("capsule://tasks-updated", ());
    let _ = app.emit("capsule://history-updated", ());
    Ok(saved)
}

#[tauri::command]
pub fn dismiss_suggestion(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    let mut task = state
        .store
        .get_task(&id)?
        .ok_or_else(|| format!("未找到待确认建议: {id}"))?;

    let fatigue_cfg = state
        .config
        .read()
        .map(|c| c.fatigue.clone())
        .unwrap_or_default();

    let target_buf = crate::fatigue::derive_bucket_target(
        extract_task_confirm_target(&task).as_deref(),
        task.provenance
            .as_ref()
            .and_then(|p| p.app_or_window.as_deref()),
    );
    let newly_muted =
        state
            .fatigue
            .record_ignored(&fatigue_cfg, task.source, target_buf.as_deref());

    task.status = TaskStatus::Dismissed;
    task.enabled = false;
    task.state.next_run_at = None;
    let title = task.title.clone();
    state.store.upsert_task(task)?;

    let root = crate::current_storage_root(&state);
    let detail = if newly_muted {
        "已忽略建议，连续忽略达上限已自动静默同类来源"
    } else {
        "已忽略建议"
    };
    let _ = state
        .history
        .append(&root, "suggest_dismissed", &title, detail, true);

    let _ = app.emit("capsule://tasks-updated", ());
    let _ = app.emit("capsule://history-updated", ());
    Ok(())
}

#[tauri::command]
pub async fn run_watch_now(app: AppHandle, id: String) -> Result<WatchCheckResult, String> {
    crate::watcher::run_watch_probe(app, id, false).await
}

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

fn parse_clarified_run_at(raw: &str, now: DateTime<FixedOffset>) -> Result<DateTime<FixedOffset>, String> {
    let s = raw.trim();
    if s.is_empty() {
        return Err("请填写具体的提醒时间".to_string());
    }
    if s.len() <= 5 && s.contains(':') {
        let time = NaiveTime::parse_from_str(s, "%H:%M")
            .map_err(|_| format!("时间格式无效，应为 HH:MM（当前：{s}）"))?;
        let mut date = now.date_naive();
        let mut ndt = date.and_time(time);
        let mut dt = Local
            .from_local_datetime(&ndt)
            .earliest()
            .ok_or_else(|| "无法解析本地时间".to_string())?
            .fixed_offset();
        if dt <= now {
            date += Duration::days(1);
            ndt = date.and_time(time);
            dt = Local
                .from_local_datetime(&ndt)
                .earliest()
                .ok_or_else(|| "无法解析本地时间".to_string())?
                .fixed_offset();
        }
        return Ok(dt);
    }

    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        if dt <= now {
            return Err("请选择晚于当前时间的具体提醒时刻".to_string());
        }
        return Ok(dt);
    }

    for fmt in ["%Y-%m-%dT%H:%M", "%Y-%m-%dT%H:%M:%S", "%Y-%m-%d %H:%M", "%Y-%m-%d %H:%M:%S"] {
        if let Ok(ndt) = NaiveDateTime::parse_from_str(s, fmt) {
            let dt = Local
                .from_local_datetime(&ndt)
                .earliest()
                .ok_or_else(|| "无法解析本地日期时间".to_string())?
                .fixed_offset();
            if dt <= now {
                return Err("请选择晚于当前时间的具体提醒时刻".to_string());
            }
            return Ok(dt);
        }
    }

    Err(format!("无法识别的时间格式：{s}"))
}

#[tauri::command]
pub fn undo_auto_reminder(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<usize, String> {
    let Some(task) = state.store.get_task(&id)? else {
        return Ok(0);
    };

    let mut targets = vec![task.clone()];
    if let Some(ref gid) = task.group_id {
        if let Ok(all) = state.store.list_tasks() {
            for t in all {
                if t.id != task.id && t.group_id.as_deref() == Some(gid.as_str()) {
                    targets.push(t);
                }
            }
        }
    }

    let mut fingerprints: Vec<String> = Vec::new();
    let mut removed_count = 0usize;
    for rem in &targets {
        let tgt = extract_task_confirm_target(rem);
        if let Some(fp) = rem.fingerprint.as_ref().filter(|s| !s.trim().is_empty()) {
            fingerprints.push(fp.clone());
        }
        fingerprints.push(compute_task_fingerprint(&rem.title, tgt.as_deref()));
        let base_t = strip_lead_suffix(&rem.title);
        if base_t != rem.title {
            fingerprints.push(compute_task_fingerprint(&base_t, tgt.as_deref()));
        }
        if state.store.delete_task(&rem.id)? {
            removed_count += 1;
        }
    }

    let mut neg_keys: Vec<String> = Vec::new();
    let prov_url = task
        .provenance
        .as_ref()
        .and_then(|p| p.source_url.as_deref())
        .or_else(|| task.condition.as_ref().map(|c| c.target.as_str()))
        .unwrap_or("")
        .trim();
    let prov_win = task
        .provenance
        .as_ref()
        .and_then(|p| p.app_or_window.as_deref())
        .unwrap_or("")
        .trim();
    if !prov_win.is_empty() {
        fingerprints.push(compute_task_fingerprint(
            prov_win,
            if prov_url.is_empty() { None } else { Some(prov_url) },
        ));
    }
    if let Some(snippet) = task
        .provenance
        .as_ref()
        .and_then(|p| p.matched_snippet.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        neg_keys.push(sha256_hex(&format!(
            "{}|{}|{}|{}",
            task.source.as_str(),
            prov_url,
            prov_win,
            snippet
        )));
        if let Some(clipped180) = clip_snippet(snippet, 180) {
            if clipped180 != snippet {
                neg_keys.push(sha256_hex(&format!(
                    "{}|{}|{}|{}",
                    task.source.as_str(),
                    prov_url,
                    prov_win,
                    clipped180
                )));
            }
        }
    }

    let fatigue_cfg = state
        .config
        .read()
        .map(|c| c.fatigue.clone())
        .unwrap_or_default();
    let now = Local::now().fixed_offset();
    state
        .fatigue
        .record_undone_negative(&fatigue_cfg, &fingerprints, &neg_keys, now);
    if task.source != TaskSource::Manual && task.quota_brand_key.is_none() {
        let bucket_tgt = crate::fatigue::derive_bucket_target(
            extract_task_confirm_target(&task).as_deref(),
            task.provenance
                .as_ref()
                .and_then(|p| p.app_or_window.as_deref()),
        );
        let _ =
            state
                .fatigue
                .record_ignored(&fatigue_cfg, task.source, bucket_tgt.as_deref());
    }

    let root = crate::current_storage_root(&state);
    let _ = state.history.append(
        &root,
        "suggest_undone",
        &task.title,
        "已撤销自动设提醒并加入同类静默防误触保护",
        true,
    );

    let _ = app.emit("capsule://tasks-updated", ());
    let _ = app.emit("capsule://history-updated", ());
    Ok(removed_count)
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub fn resolve_fuzzy_reminder(
    app: AppHandle,
    state: State<'_, AppState>,
    id: Option<String>,
    title: String,
    mode: String,
    minutes: Option<u32>,
    run_at: Option<String>,
    start_countdown: bool,
    source: Option<TaskSource>,
    provenance: Option<TaskProvenance>,
) -> Result<Task, String> {
    let now = Local::now().fixed_offset();
    let clean_title = title.trim().to_string();
    if clean_title.is_empty() {
        return Err("提醒标题不能为空".to_string());
    }

    let resolved_run_at = if mode.eq_ignore_ascii_case("countdown") {
        let mins = minutes.unwrap_or(15).clamp(1, 1440);
        now + Duration::minutes(i64::from(mins))
    } else {
        let raw = run_at
            .as_deref()
            .ok_or_else(|| "缺少具体的目标提醒时间".to_string())?;
        parse_clarified_run_at(raw, now)?
    };

    let mut confirmed_target: Option<(TaskSource, Option<String>)> = None;
    let mut task = if let Some(existing_id) = id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let mut existing = state
            .store
            .get_task(existing_id)?
            .ok_or_else(|| format!("未找到待确认提醒: {existing_id}"))?;
        existing.title = clean_title.clone();
        existing.status = TaskStatus::Active;
        existing.enabled = true;
        existing.state.paused = false;
        existing.needs_time_clarification = false;
        existing.schedule = Schedule {
            schedule_type: ScheduleType::Once,
            expr: None,
            run_at: Some(resolved_run_at),
            timezone: "local".to_string(),
            missed_policy: MissedPolicy::Skip,
            check_interval_hours: None,
            expires_at: None,
            cooldown_hours: None,
            holiday_mode: HolidayMode::None,
            ..Default::default()
        };
        if existing.actions.is_empty() {
            existing.actions.push(Action::Notify {
                message: format!("提醒：{clean_title}"),
                sound: true,
            });
        }
        if let Some(p) = provenance {
            existing.provenance = Some(p);
        } else if let Some(prov) = existing.provenance.as_mut() {
            let base_r = prov.rule_reason.as_deref().unwrap_or("").trim();
            prov.rule_reason = Some(if base_r.is_empty() {
                format!("已确认于 {}", resolved_run_at.format("%m/%d %H:%M"))
            } else {
                format!("{base_r}（已确认于 {}）", resolved_run_at.format("%m/%d %H:%M"))
            });
        }
        let bucket_tgt = crate::fatigue::derive_bucket_target(
            extract_task_confirm_target(&existing).as_deref(),
            existing
                .provenance
                .as_ref()
                .and_then(|p| p.app_or_window.as_deref()),
        );
        confirmed_target = Some((existing.source, bucket_tgt));
        existing
    } else {
        let src = source.unwrap_or(TaskSource::Manual);
        let default_prov = provenance.unwrap_or(TaskProvenance {
            captured_at: Some(now),
            source_label: source_display_label(src).to_string(),
            app_or_window: None,
            source_url: None,
            matched_snippet: None,
            rule_reason: Some(format!(
                "模糊时间已由用户明确为 {}",
                resolved_run_at.format("%m/%d %H:%M")
            )),
        });
        Task {
            id: String::new(),
            title: clean_title.clone(),
            enabled: true,
            source: src,
            status: TaskStatus::Active,
            fingerprint: None,
            schedule: Schedule {
                schedule_type: ScheduleType::Once,
                expr: None,
                run_at: Some(resolved_run_at),
                timezone: "local".to_string(),
                missed_policy: MissedPolicy::Skip,
                check_interval_hours: None,
                expires_at: None,
                cooldown_hours: None,
                holiday_mode: HolidayMode::None,
                ..Default::default()
            },
            condition: None,
            actions: vec![Action::Notify {
                message: format!("提醒：{clean_title}"),
                sound: true,
            }],
            state: TaskState::default(),
            suggest_reason: Some("模糊时间经倒计时/定点选择器确认".to_string()),
            category: None,
            companion_run_at: None,
            group_id: None,
            quota_brand_key: None,
            needs_time_clarification: false,
            priority: None,
            provenance: Some(default_prov),
        }
    };

    if task.state.created_at.is_none() {
        task.state.created_at = Some(now);
    }
    let _ = validate_and_prepare_task(&mut task, now)?;
    let saved = state.store.upsert_task(task)?;
    if let Some((src, tgt)) = confirmed_target {
        state.fatigue.record_confirmed(src, tgt.as_deref());
    }

    let root = crate::current_storage_root(&state);
    if start_countdown {
        let secs = (resolved_run_at - now).num_seconds().clamp(60, 86_400) as u64;
        if let Ok(snap) = state
            .countdown
            .start(Some(saved.title.clone()), secs, now, &root)
        {
            state.scheduler_wake.notify_one();
            let _ = app.emit("capsule://countdown-updated", &snap);
        }
    }

    let _ = state.history.append(
        &root,
        "task_created",
        &saved.title,
        &format!("已通过时间澄清设置为 {} 提醒", resolved_run_at.format("%m/%d %H:%M")),
        true,
    );
    let _ = app.emit("capsule://tasks-updated", ());
    let _ = app.emit("capsule://history-updated", ());
    Ok(saved)
}

#[tauri::command]
pub fn adjust_task_lead_minutes(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    lead_minutes: u32,
) -> Result<Task, String> {
    let now = Local::now().fixed_offset();
    let mut task = state
        .store
        .get_task(&id)?
        .ok_or_else(|| format!("未找到任务: {id}"))?;
    let anchor = task
        .companion_run_at
        .ok_or_else(|| "该提醒不包含准点锚点，无法快速调整提前分钟数".to_string())?;
    let clamped = lead_minutes.clamp(0, 180);
    let new_run_at = anchor - Duration::minutes(i64::from(clamped));
    if new_run_at <= now {
        return Err("提前时间点已经过期，请选择更小的提前分钟数".to_string());
    }

    let base_title = strip_lead_suffix(&task.title);
    task.title = if clamped > 0 {
        format!("{base_title}（提前{clamped}分钟）")
    } else {
        base_title.clone()
    };
    task.schedule.schedule_type = ScheduleType::Once;
    task.schedule.run_at = Some(new_run_at);
    for act in &mut task.actions {
        if let Action::Notify { message, .. } = act {
            *message = if clamped > 0 {
                format!("「{base_title}」将在 {clamped} 分钟后开始")
            } else {
                format!("「{base_title}」准备开始了")
            };
        }
    }
    let _ = validate_and_prepare_task(&mut task, now)?;
    let saved = state.store.upsert_task(task)?;
    let _ = app.emit("capsule://tasks-updated", ());
    Ok(saved)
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
pub fn list_missed_digest(state: State<'_, AppState>) -> Result<Vec<MissedReminderItem>, String> {
    Ok(state.missed_digest.list())
}

#[tauri::command]
pub fn dismiss_missed_digest(
    app: AppHandle,
    state: State<'_, AppState>,
    task_id: Option<String>,
) -> Result<usize, String> {
    let root = crate::current_storage_root(&state);
    let removed = state.missed_digest.dismiss(task_id.as_deref(), &root)?;
    if removed > 0 {
        let _ = app.emit("capsule://missed-updated", ());
    }
    Ok(removed)
}

#[tauri::command]
pub fn snooze_missed_digest(
    app: AppHandle,
    state: State<'_, AppState>,
    task_id: String,
    minutes: u32,
) -> Result<(), String> {
    let now = Local::now().fixed_offset();
    let root = crate::current_storage_root(&state);
    let mins = i64::from(minutes.clamp(1, 1440));
    let digest_item = state
        .missed_digest
        .list()
        .into_iter()
        .find(|m| m.task_id == task_id);

    if let Some(mut task) = state.store.get_task(&task_id)? {
        let title = task.title.clone();
        task.state.snooze_until = Some(now + Duration::minutes(mins));
        state.store.upsert_task(task)?;
        let _ = state.history.append(
            &root,
            "task_snoozed",
            &title,
            &format!("错过补报已延后 {mins} 分钟"),
            true,
        );
        let _ = app.emit("capsule://tasks-updated", ());
    } else {
        let cd_title = digest_item
            .map(|m| m.title)
            .unwrap_or_else(|| "补报提醒".to_string());
        let snap = state
            .countdown
            .start(Some(cd_title), (mins * 60) as u64, now, &root)?;
        let _ = app.emit("capsule://countdown-updated", &snap);
    }

    let _ = state.missed_digest.dismiss(Some(&task_id), &root)?;
    let _ = app.emit("capsule://missed-updated", ());
    let _ = app.emit("capsule://history-updated", ());
    Ok(())
}

#[tauri::command]
pub async fn run_missed_digest_now(
    app: AppHandle,
    state: State<'_, AppState>,
    task_id: String,
) -> Result<(), String> {
    let now = Local::now().fixed_offset();
    let root = crate::current_storage_root(&state);
    let digest_item = state
        .missed_digest
        .list()
        .into_iter()
        .find(|m| m.task_id == task_id);

    let exec_task = if let Some(task) = state.store.get_task(&task_id)? {
        task
    } else if let Some(item) = digest_item {
        let mut actions = vec![Action::Notify {
            message: format!("补报提醒：{}", item.title),
            sound: true,
        }];
        if let Some(u) = item.source_url {
            actions.push(Action::Open { target: u });
        }
        Task {
            id: item.task_id,
            title: item.title,
            enabled: false,
            source: TaskSource::Manual,
            status: TaskStatus::Active,
            fingerprint: None,
            schedule: Schedule {
                schedule_type: ScheduleType::Once,
                expr: None,
                run_at: Some(now),
                timezone: "local".to_string(),
                missed_policy: MissedPolicy::Skip,
                check_interval_hours: None,
                expires_at: None,
                cooldown_hours: None,
                holiday_mode: HolidayMode::None,
                ..Default::default()
            },
            condition: None,
            actions,
            state: TaskState::default(),
            suggest_reason: None,
            category: None,
            companion_run_at: None,
            group_id: None,
            quota_brand_key: None,
            needs_time_clarification: false,
            priority: None,
            provenance: None,
        }
    } else {
        return Err(format!("未找到对应补报提醒: {task_id}"));
    };

    let _ = state.missed_digest.dismiss(Some(&task_id), &root)?;
    let _ = app.emit("capsule://missed-updated", ());
    let app_clone = app.clone();
    tauri::async_runtime::spawn(async move {
        crate::executor::execute_due_task_with_opts(
            app_clone,
            crate::scheduler::DueExecution {
                task: exec_task,
                is_snooze_only: false,
            },
            true,
        )
        .await;
    });
    Ok(())
}

// ===== V6 胶囊内联快速调时、任务联动番茄钟与专注统计 =====

pub(crate) fn compute_focus_stats_from_history(
    entries: &[HistoryEntry],
    today: chrono::NaiveDate,
) -> FocusStatsSummary {
    let mut today_pomodoros = 0u32;
    let mut today_secs = 0u64;
    let mut total_focus_sessions = 0u32;

    for e in entries {
        if e.kind != "focus_completed" {
            continue;
        }
        total_focus_sessions += 1;
        let secs = e
            .detail
            .split("[secs=")
            .nth(1)
            .and_then(|s| s.split(']').next())
            .and_then(|num| num.trim().parse::<u64>().ok())
            .unwrap_or(1500);
        if e.timestamp.date_naive() == today {
            today_pomodoros += 1;
            today_secs += secs;
        }
    }

    let today_focus_minutes = if today_secs == 0 {
        0
    } else {
        ((today_secs + 59) / 60).max(1) as u32
    };
    FocusStatsSummary {
        today_pomodoros,
        today_focus_minutes,
        total_focus_sessions,
    }
}

#[tauri::command]
pub fn shift_task_time(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    delta_minutes: i64,
) -> Result<Task, String> {
    if delta_minutes == 0 {
        return state
            .store
            .get_task(&id)?
            .ok_or_else(|| format!("未找到任务: {id}"));
    }

    let mut task = state
        .store
        .get_task(&id)?
        .ok_or_else(|| format!("未找到任务: {id}"))?;
    let now = Local::now().fixed_offset();
    let min_dt = now + Duration::seconds(30);
    let clamped_delta = delta_minutes.clamp(-10_080, 10_080);

    match task.schedule.schedule_type {
        ScheduleType::Once => {
            let base = task
                .state
                .snooze_until
                .or(task.schedule.run_at)
                .or(task.state.next_run_at)
                .unwrap_or(now);
            let shifted = (base + Duration::minutes(clamped_delta)).max(min_dt);
            task.schedule.run_at = Some(shifted);
            task.state.snooze_until = None;
            task.enabled = true;
            task.state.paused = false;
            task.status = TaskStatus::Active;
            task.needs_time_clarification = false;
            validate_and_prepare_task(&mut task, now)?;
        }
        ScheduleType::Cron | ScheduleType::Interval | ScheduleType::Watch => {
            let base = task
                .state
                .snooze_until
                .or(task.state.next_run_at)
                .unwrap_or(now);
            let shifted = (base + Duration::minutes(clamped_delta)).max(min_dt);
            task.state.snooze_until = Some(shifted);
            task.enabled = true;
            task.state.paused = false;
            task.status = TaskStatus::Active;
        }
    }

    let group_id_opt = task.group_id.clone();
    let saved = state.store.upsert_task(task)?;

    // 若为双提醒组的单次定时，同步平移同组活跃/暂停伴生提醒
    if saved.schedule.schedule_type == ScheduleType::Once {
        if let Some(ref gid) = group_id_opt {
            if let Ok(all) = state.store.list_tasks() {
                for mut sib in all.into_iter().filter(|t| {
                    t.id != saved.id
                        && t.group_id.as_deref() == Some(gid.as_str())
                        && t.status == TaskStatus::Active
                        && t.schedule.schedule_type == ScheduleType::Once
                }) {
                    let s_base = sib.state.snooze_until.or(sib.schedule.run_at).unwrap_or(now);
                    let s_next = (s_base + Duration::minutes(clamped_delta)).max(min_dt);
                    sib.schedule.run_at = Some(s_next);
                    sib.state.snooze_until = None;
                    sib.enabled = true;
                    sib.state.paused = false;
                    if validate_and_prepare_task(&mut sib, now).is_ok() {
                        let _ = state.store.upsert_task(sib);
                    }
                }
            }
        }
    }

    let root = crate::current_storage_root(&state);
    let sign = if clamped_delta > 0 { "+" } else { "" };
    let _ = state.history.append(
        &root,
        "task_updated",
        &saved.title,
        &format!("内联快速调整提醒时间 ({sign}{clamped_delta} 分钟)"),
        true,
    );
    let _ = app.emit("capsule://tasks-updated", ());
    let _ = app.emit("capsule://history-updated", ());
    Ok(saved)
}

#[tauri::command]
pub fn start_task_pomodoro(
    app: AppHandle,
    state: State<'_, AppState>,
    task_id: Option<String>,
    title: Option<String>,
    focus_secs: Option<u64>,
    break_secs: Option<u64>,
) -> Result<CountdownState, String> {
    let now = Local::now().fixed_offset();
    let root = crate::current_storage_root(&state);
    let resolved_title = match title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(t) => Some(t.to_string()),
        None => {
            if let Some(ref tid) = task_id {
                state
                    .store
                    .get_task(tid)?
                    .map(|t| strip_lead_suffix(&t.title))
            } else {
                None
            }
        }
    };

    let snap = state.countdown.start_pomodoro(
        task_id,
        resolved_title,
        focus_secs.unwrap_or(1500),
        break_secs.unwrap_or(300),
        now,
        &root,
    )?;
    state.scheduler_wake.notify_one();
    let _ = app.emit("capsule://countdown-updated", &snap);
    Ok(snap)
}

#[tauri::command]
pub fn set_pomodoro_cycle(
    app: AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<CountdownState, String> {
    let now = Local::now().fixed_offset();
    let root = crate::current_storage_root(&state);
    let snap = state.countdown.set_pomodoro_cycle(enabled, now, &root)?;
    let _ = app.emit("capsule://countdown-updated", &snap);
    Ok(snap)
}

#[tauri::command]
pub fn get_focus_stats(state: State<'_, AppState>) -> Result<FocusStatsSummary, String> {
    let root = crate::current_storage_root(&state);
    let entries = state.history.list(&root, 200)?;
    let today = Local::now().fixed_offset().date_naive();
    Ok(compute_focus_stats_from_history(&entries, today))
}

// ===== V6 模块五：全量配置与任务快照备份与恢复 =====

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

    let bundle = crate::backup::build_backup_bundle(
        cfg,
        tasks,
        archived_tasks,
        history,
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

    let (mut next_cfg, final_tasks, final_archive, incoming_history, mut res) =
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
pub async fn execute_open_target(
    app: AppHandle,
    state: State<'_, AppState>,
    target: String,
    title: Option<String>,
) -> Result<String, String> {
    let trimmed = target.trim().to_string();
    if trimmed.is_empty() {
        return Err("打开目标不能为空".to_string());
    }
    let display_title = title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("弹窗直达打开")
        .to_string();
    let target_clone = trimmed.clone();
    let info = tauri::async_runtime::spawn_blocking(move || {
        crate::executor::execute_open_sync(&target_clone)
    })
    .await
    .map_err(|e| format!("打开目标线程异常: {e}"))??;

    let root = crate::current_storage_root(&state);
    let _ = state
        .history
        .append(&root, "task_open", &display_title, &info, true);
    let _ = app.emit("capsule://history-updated", ());
    Ok(info)
}

#[tauri::command]
pub fn cancel_companion_reminder(
    app: AppHandle,
    state: State<'_, AppState>,
    task_id: String,
) -> Result<usize, String> {
    let Some(task) = state.store.get_task(&task_id)? else {
        return Ok(0);
    };
    let Some(gid) = task
        .group_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
    else {
        return Ok(0);
    };

    let mut tasks = state.store.list_tasks()?;
    let mut cancelled = 0usize;
    for t in &mut tasks {
        if t.id != task_id
            && t.group_id.as_deref() == Some(gid.as_str())
            && (t.enabled || t.status == TaskStatus::Active)
        {
            t.enabled = false;
            t.status = TaskStatus::Dismissed;
            t.state.next_run_at = None;
            t.state.snooze_until = None;
            t.state.paused = false;
            cancelled += 1;
        }
    }

    if cancelled > 0 {
        state.store.replace_all(tasks)?;
        let root = crate::current_storage_root(&state);
        let _ = state.history.append(
            &root,
            "companion_cancelled",
            &task.title,
            &format!("已随「提前准备」一并取消同组 {cancelled} 条准点伴生提醒"),
            true,
        );
        let _ = app.emit("capsule://tasks-updated", ());
        let _ = app.emit("capsule://history-updated", ());
    }
    Ok(cancelled)
}

/// 计算跳过周期任务本轮后的 (new_snooze_until, new_next_run_at)；若已延后则仅清 snooze 不连跳两轮
pub(crate) fn compute_skipped_occurrence(
    task: &Task,
    now: DateTime<FixedOffset>,
) -> Result<(Option<DateTime<FixedOffset>>, DateTime<FixedOffset>), String> {
    if !task.enabled || task.status != TaskStatus::Active {
        return Err("仅启用中的活跃周期任务支持跳过本次".to_string());
    }
    if !matches!(
        task.schedule.schedule_type,
        ScheduleType::Cron | ScheduleType::Interval
    ) {
        return Err("仅 Cron 或间隔循环任务支持跳过本次".to_string());
    }
    if task.state.snooze_until.is_some() {
        if let Some(existing_next) = task.state.next_run_at.filter(|n| *n > now) {
            return Ok((None, existing_next));
        }
    }
    let anchor = task.state.next_run_at.unwrap_or(now).max(now);
    let next_list = compute_next_runs(&task.schedule, anchor, 1)?;
    let next_run = next_list
        .into_iter()
        .next()
        .ok_or_else(|| "未能计算出下一周期的触发时间".to_string())?;
    Ok((None, next_run))
}

#[tauri::command]
pub fn skip_task_occurrence(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<Task, String> {
    let mut task = state
        .store
        .get_task(&id)?
        .ok_or_else(|| format!("未找到任务: {id}"))?;
    let now = Local::now().fixed_offset();
    let (new_snooze, new_next) = compute_skipped_occurrence(&task, now)?;
    task.state.snooze_until = new_snooze;
    task.state.next_run_at = Some(new_next);

    let saved = state.store.upsert_task(task)?;
    let root = crate::current_storage_root(&state);
    let _ = state.history.append(
        &root,
        "task_skipped",
        &saved.title,
        &format!(
            "已跳过本次（今日已完成），下次触发：{}",
            new_next.format("%m-%d %H:%M")
        ),
        true,
    );
    state.scheduler_wake.notify_one();
    let _ = app.emit("capsule://tasks-updated", ());
    let _ = app.emit("capsule://history-updated", ());
    Ok(saved)
}

#[tauri::command]
pub fn create_followup_reminder(
    app: AppHandle,
    state: State<'_, AppState>,
    task_id: Option<String>,
    title: String,
    minutes: Option<u32>,
) -> Result<Task, String> {
    let mins = minutes.unwrap_or(15).clamp(1, 1440);
    let now = Local::now().fixed_offset();
    let base = strip_lead_suffix(title.trim());
    let clean = base
        .strip_prefix("复查：")
        .or_else(|| base.strip_prefix("复查:"))
        .unwrap_or(&base)
        .trim();
    let clean_title = if clean.is_empty() { "事项".to_string() } else { clean.to_string() };

    let inherited_open = task_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|tid| state.store.get_task(tid).ok().flatten())
        .and_then(|src| {
            src.actions.into_iter().find_map(|a| match a {
                Action::Open { target } => Some(target),
                _ => None,
            })
        });

    let mut actions = vec![Action::Notify {
        message: format!("{mins} 分钟前打开了「{clean_title}」，办完了吗？"),
        sound: true,
    }];
    if let Some(ref open_t) = inherited_open {
        actions.push(Action::Open {
            target: open_t.clone(),
        });
    }

    let run_at = now + Duration::minutes(i64::from(mins));
    let mut followup = Task {
        id: String::new(),
        title: format!("复查：{clean_title}"),
        enabled: true,
        source: TaskSource::Manual,
        status: TaskStatus::Active,
        fingerprint: None,
        schedule: Schedule {
            schedule_type: ScheduleType::Once,
            expr: None,
            run_at: Some(run_at),
            timezone: "local".to_string(),
            missed_policy: MissedPolicy::CatchUpOnce,
            check_interval_hours: None,
            expires_at: None,
            cooldown_hours: None,
            holiday_mode: HolidayMode::None,
            ..Default::default()
        },
        condition: None,
        actions,
        state: TaskState {
            created_at: Some(now),
            ..Default::default()
        },
        suggest_reason: Some(format!("打开目标后设定的 {mins} 分钟跟进复查")),
        category: Some(ReminderCategory::MeetingTodo),
        companion_run_at: None,
        group_id: None,
        quota_brand_key: None,
        needs_time_clarification: false,
        priority: Some(crate::models::ReminderPriority::Normal),
        provenance: Some(TaskProvenance {
            captured_at: Some(now),
            source_label: "弹窗复查".to_string(),
            app_or_window: None,
            source_url: inherited_open,
            matched_snippet: clip_snippet(&clean_title, 120),
            rule_reason: Some(format!("{mins} 分钟跟进复查是否办结")),
        }),
    };
    validate_and_prepare_task(&mut followup, now)?;
    let saved = state.store.upsert_task(followup)?;
    let root = crate::current_storage_root(&state);
    let _ = state.history.append(
        &root,
        "task_created",
        &saved.title,
        &format!("已设定 {mins} 分钟后跟进复查"),
        true,
    );
    state.scheduler_wake.notify_one();
    let _ = app.emit("capsule://tasks-updated", ());
    let _ = app.emit("capsule://history-updated", ());
    Ok(saved)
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

#[cfg(test)]
mod tests {
    use super::parse_clarified_run_at;
    use crate::commands::build_harness_prompt;
    use crate::models::strip_lead_suffix;
    use chrono::Local;

    #[test]
    fn harness_prompt_covers_routing_schema_and_conditional_auth() {
        let base = "http://127.0.0.1:17321";

        let no_auth = build_harness_prompt(base, false);
        assert!(no_auth.contains("POST http://127.0.0.1:17321/api/v1/suggest"));
        assert!(no_auth.contains("GET http://127.0.0.1:17321/api/v1/tasks"));
        assert!(no_auth.contains("schedule.type = \"once\""));
        assert!(no_auth.contains("schedule.type = \"cron\""));
        assert!(no_auth.contains("schedule.type = \"watch\""));
        assert!(no_auth.contains("probe_type: \"url_fetch\""));
        assert!(no_auth.contains("\"agent_search\""));
        assert!(no_auth.contains("\"shell\""));
        assert!(!no_auth.contains("X-Capsule-Token"));

        // 校验模板末尾 JSON 骨架为合法 JSON
        let json_line = no_auth.lines().last().unwrap_or("");
        let parsed: serde_json::Value =
            serde_json::from_str(json_line).expect("Harness 模板中的 JSON 骨架应可解析");
        assert_eq!(parsed["source"], "passive_harness");
        assert_eq!(parsed["mode"], "structured");

        let with_auth = build_harness_prompt(base, true);
        assert!(with_auth.contains("X-Capsule-Token"));
        assert!(with_auth.contains("POST http://127.0.0.1:17321/api/v1/suggest"));
    }

    #[test]
    fn clarify_time_parser_and_lead_suffix_helper_behave_cleanly() {
        let now = Local::now().fixed_offset();
        let hhmm = parse_clarified_run_at("23:58", now).unwrap();
        assert!(hhmm > now);
        assert_eq!(strip_lead_suffix("腾讯会议周报评审（提前15分钟）"), "腾讯会议周报评审");
        assert_eq!(strip_lead_suffix("产品评审 (提前30分钟)"), "产品评审");
    }

    #[test]
    fn base64_decoder_handles_padding_whitespace_and_rejects_invalid() {
        use super::decode_base64_standard;
        assert_eq!(decode_base64_standard("SGVsbG8=").unwrap(), b"Hello");
        assert_eq!(decode_base64_standard("SGVs\nbG8").unwrap(), b"Hello");
        assert_eq!(decode_base64_standard("QUI=").unwrap(), b"AB");
        assert_eq!(decode_base64_standard("QQ==").unwrap(), b"A");
        assert_eq!(decode_base64_standard("").unwrap(), b"");
        assert!(decode_base64_standard("A").is_err());
        assert!(decode_base64_standard("SGVs$G8=").is_err());
    }

    #[test]
    fn focus_stats_aggregates_today_and_total_sessions_accurately() {
        use super::compute_focus_stats_from_history;
        use crate::models::HistoryEntry;
        use chrono::Duration;
        let now = Local::now().fixed_offset();
        let today = now.date_naive();
        let yesterday = now - Duration::days(1);
        let entries = vec![
            HistoryEntry {
                id: "1".to_string(),
                timestamp: now,
                kind: "focus_completed".to_string(),
                title: "写周报".to_string(),
                detail: "完成第 1 个番茄专注 [secs=1500]".to_string(),
                ok: true,
            },
            HistoryEntry {
                id: "2".to_string(),
                timestamp: now,
                kind: "focus_completed".to_string(),
                title: "读文档".to_string(),
                detail: "完成第 2 个番茄专注 [secs=900]".to_string(),
                ok: true,
            },
            HistoryEntry {
                id: "3".to_string(),
                timestamp: yesterday,
                kind: "focus_completed".to_string(),
                title: "昨日任务".to_string(),
                detail: "完成第 1 个番茄专注 [secs=1500]".to_string(),
                ok: true,
            },
            HistoryEntry {
                id: "4".to_string(),
                timestamp: now,
                kind: "task_exec".to_string(),
                title: "普通提醒".to_string(),
                detail: "不计入番茄".to_string(),
                ok: true,
            },
        ];

        let stats = compute_focus_stats_from_history(&entries, today);
        assert_eq!(stats.today_pomodoros, 2);
        assert_eq!(stats.today_focus_minutes, 40);
        assert_eq!(stats.total_focus_sessions, 3);
    }

    #[test]
    fn skip_task_occurrence_and_safe_wemeet_protocol_behave_cleanly() {
        use super::compute_skipped_occurrence;
        use crate::executor::is_safe_wemeet_protocol;
        use crate::models::{Action, MissedPolicy, Schedule, ScheduleType, Task, TaskSource, TaskState, TaskStatus};
        use chrono::DateTime;

        let now = DateTime::parse_from_rfc3339("2026-11-26T10:00:00+08:00").unwrap();
        let make_cron = |next_iso: &str, snooze_iso: Option<&str>| Task {
            id: "c1".to_string(),
            title: "每日打卡".to_string(),
            enabled: true,
            source: TaskSource::Manual,
            status: TaskStatus::Active,
            fingerprint: None,
            schedule: Schedule {
                schedule_type: ScheduleType::Cron,
                expr: Some("0 18 * * *".to_string()),
                run_at: None,
                timezone: "local".to_string(),
                missed_policy: MissedPolicy::Skip,
                ..Default::default()
            },
            condition: None,
            actions: vec![Action::Notify {
                message: "打卡".to_string(),
                sound: true,
            }],
            state: TaskState {
                next_run_at: Some(DateTime::parse_from_rfc3339(next_iso).unwrap()),
                snooze_until: snooze_iso.map(|s| DateTime::parse_from_rfc3339(s).unwrap()),
                ..Default::default()
            },
            suggest_reason: None,
            category: None,
            companion_run_at: None,
            group_id: None,
            quota_brand_key: None,
            needs_time_clarification: false,
            priority: None,
            provenance: None,
        };

        // 1. 常规跳过今天 18:00 -> 推到明天 18:00
        let t1 = make_cron("2026-11-26T18:00:00+08:00", None);
        let (s1, n1) = compute_skipped_occurrence(&t1, now).unwrap();
        assert!(s1.is_none());
        assert_eq!(n1, DateTime::parse_from_rfc3339("2026-11-27T18:00:00+08:00").unwrap());

        // 2. 若已延后且 next_run_at 已指明明天 18:00 -> 仅清 snooze，绝不连跳至后天
        let t2 = make_cron("2026-11-27T18:00:00+08:00", Some("2026-11-26T18:15:00+08:00"));
        let (s2, n2) = compute_skipped_occurrence(&t2, now).unwrap();
        assert!(s2.is_none());
        assert_eq!(n2, DateTime::parse_from_rfc3339("2026-11-27T18:00:00+08:00").unwrap());

        // 3. 安全腾讯会议协议校验
        assert!(is_safe_wemeet_protocol("wemeet://page/inmeeting?meeting_code=123456789"));
        assert!(!is_safe_wemeet_protocol("wemeet://page/inmeeting?meeting_code=123&cmd=calc"));
        assert!(!is_safe_wemeet_protocol("cmd://calc.exe"));
    }
}
