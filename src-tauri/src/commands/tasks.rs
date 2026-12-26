//! 任务解析、截图离线 OCR、提醒 CRUD、延后/跳过/复查、建议确认、补报箱与番茄钟命令

use crate::models::{
    clip_snippet, compute_next_runs, compute_task_fingerprint, sha256_hex, source_display_label,
    strip_lead_suffix, validate_and_prepare_task, Action, CountdownState, FocusStatsSummary,
    HistoryEntry, HolidayMode, MissedPolicy, MissedReminderItem, ParsedTaskPreview, ProbeType,
    ReminderCategory, Schedule, ScheduleType, Task, TaskProvenance, TaskSource, TaskState,
    TaskStatus, WatchCheckResult,
};
use crate::AppState;
use chrono::{DateTime, Duration, FixedOffset, Local, NaiveDateTime, NaiveTime, TimeZone};
use tauri::{AppHandle, Emitter, State};
#[tauri::command]
pub fn mark_ui_ready(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let mut pending = state.pending_alerts.lock().map_err(|_| "启动提醒缓冲锁异常".to_string())?;
    while let Some(item) = pending.first() {
        crate::executor::show_alert(&app, item)?;
        pending.remove(0);
    }
    state.ui_ready.store(true, std::sync::atomic::Ordering::Release);
    Ok(())
}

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

pub(super) fn extract_task_confirm_target(task: &Task) -> Option<String> {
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
pub fn list_countdowns(state: State<'_, AppState>) -> Result<Vec<CountdownState>, String> {
    state.countdown.list(Local::now().fixed_offset())
}

#[tauri::command]
pub fn select_countdown(state: State<'_, AppState>, id: String) -> Result<CountdownState, String> {
    state.countdown.select(&id, Local::now().fixed_offset(), &crate::current_storage_root(&state))
}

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
    id: Option<String>,
    state: State<'_, AppState>,
) -> Result<CountdownState, String> {
    let now = Local::now().fixed_offset();
    let root = crate::current_storage_root(&state);
    let snap = state.countdown.pause(id.as_deref(), now, &root)?;
    let _ = app.emit("capsule://countdown-updated", &snap);
    Ok(snap)
}

#[tauri::command]
pub fn resume_countdown(
    app: AppHandle,
    id: Option<String>,
    state: State<'_, AppState>,
) -> Result<CountdownState, String> {
    let now = Local::now().fixed_offset();
    let root = crate::current_storage_root(&state);
    let snap = state.countdown.resume(id.as_deref(), now, &root)?;
    state.scheduler_wake.notify_one();
    let _ = app.emit("capsule://countdown-updated", &snap);
    Ok(snap)
}

#[tauri::command]
pub fn reset_countdown(
    app: AppHandle,
    id: Option<String>,
    state: State<'_, AppState>,
) -> Result<CountdownState, String> {
    let now = Local::now().fixed_offset();
    let root = crate::current_storage_root(&state);
    let snap = state.countdown.reset(id.as_deref(), now, &root)?;
    let _ = app.emit("capsule://countdown-updated", &snap);
    Ok(snap)
}

#[tauri::command]
pub fn add_countdown_seconds(
    app: AppHandle,
    id: Option<String>,
    state: State<'_, AppState>,
    delta_secs: i64,
) -> Result<CountdownState, String> {
    let now = Local::now().fixed_offset();
    let root = crate::current_storage_root(&state);
    let snap = state.countdown.add_seconds(id.as_deref(), delta_secs, now, &root)?;
    state.scheduler_wake.notify_one();
    let _ = app.emit("capsule://countdown-updated", &snap);
    Ok(snap)
}

#[tauri::command]
pub fn set_countdown_time(
    app: AppHandle,
    id: Option<String>,
    state: State<'_, AppState>,
    title: Option<String>,
    duration_secs: u64,
) -> Result<CountdownState, String> {
    let now = Local::now().fixed_offset();
    let root = crate::current_storage_root(&state);
    let snap = state
        .countdown
        .set_duration(id.as_deref(), title, duration_secs, now, &root)?;
    state.scheduler_wake.notify_one();
    let _ = app.emit("capsule://countdown-updated", &snap);
    Ok(snap)
}

#[tauri::command]
pub fn set_countdown_title(
    app: AppHandle,
    id: Option<String>,
    state: State<'_, AppState>,
    title: String,
) -> Result<CountdownState, String> {
    let now = Local::now().fixed_offset();
    let root = crate::current_storage_root(&state);
    let snap = state.countdown.set_title(id.as_deref(), title, now, &root)?;
    let _ = app.emit("capsule://countdown-updated", &snap);
    Ok(snap)
}

// ===== 自定义存储目录、缓存与历史记录命令 =====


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


pub(super) fn parse_clarified_run_at(raw: &str, now: DateTime<FixedOffset>) -> Result<DateTime<FixedOffset>, String> {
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
        match state.countdown.start(Some(saved.title.clone()), secs, now, &root) {
            Ok(snap) => {
                state.scheduler_wake.notify_one();
                if let Err(e) = app.emit("capsule://countdown-updated", &snap) {
                    eprintln!("[倒计时] 已保存，界面刷新失败：{e}");
                }
            }
            Err(e) => crate::scheduler::report_error(&app, &format!("任务已保存，附加倒计时启动失败：{e}")),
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
        .find(|m| m.task_id == task_id)
        .ok_or("该补报已处理，请刷新列表")?;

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
        let cd_title = digest_item.title;
        let snap = state.countdown.start(Some(cd_title), (mins * 60) as u64, now, &root)?;
        state.scheduler_wake.notify_one();
        let _ = app.emit("capsule://countdown-updated", &snap);
    }

    state.missed_digest.dismiss(Some(&task_id), &root)?;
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
    let digest_item = state
        .missed_digest
        .list()
        .into_iter()
        .find(|m| m.task_id == task_id)
        .ok_or("该补报已处理，请刷新列表")?;

    let notify_only = crate::scheduler::needs_confirmation(&digest_item);
    let exec_task = if let Some(task) = state.store.get_task(&task_id)? {
        task
    } else {
        let item = digest_item;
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
    };

    let app_clone = app.clone();
    tauri::async_runtime::spawn(async move {
        crate::executor::execute_due_task_with_opts(
            app_clone,
            crate::scheduler::DueExecution {
                task: exec_task,
                is_snooze_only: notify_only,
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
    id: Option<String>,
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<CountdownState, String> {
    let now = Local::now().fixed_offset();
    let root = crate::current_storage_root(&state);
    let snap = state.countdown.set_pomodoro_cycle(id.as_deref(), enabled, now, &root)?;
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

