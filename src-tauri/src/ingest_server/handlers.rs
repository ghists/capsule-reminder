use super::security::{
    check_auth, has_high_risk_action_or_probe, unauthorized_response,
};
use super::{
    is_usage_or_quota_url, mark_browser_ext_seen, submit_candidate_to_backend_inner, IngestBackend,
};
use crate::models::{
    clip_snippet, compute_task_fingerprint, source_display_label, validate_and_prepare_task,
    Action, AutoActivatedEventPayload, HolidayMode, MissedPolicy, ProbeType, ReminderCategory,
    Schedule, ScheduleType, SuggestEventPayload, Task, TaskProvenance, TaskSource, TaskState,
    TaskStatus, TriggerMode, WatchCondition,
};
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::{DateTime, Duration, FixedOffset, Local};
use serde::{Deserialize, Serialize};
use tauri::{Emitter, Manager};

#[derive(Debug, Serialize)]
struct HealthResponse {
    ok: bool,
    version: &'static str,
    active_watches: usize,
    pending_suggestions: usize,
    dnd_mode: bool,
}

#[derive(Debug, Serialize)]
struct TaskSummaryItem {
    id: String,
    title: String,
    enabled: bool,
    source: TaskSource,
    status: TaskStatus,
    schedule_type: ScheduleType,
    fingerprint: Option<String>,
    target: Option<String>,
    rule: Option<String>,
    next_run_at: Option<DateTime<FixedOffset>>,
    snooze_until: Option<DateTime<FixedOffset>>,
    last_checked_at: Option<DateTime<FixedOffset>>,
    last_summary: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub struct SuggestHttpRequest {
    pub source: Option<TaskSource>,
    pub mode: Option<String>,
    pub reason: Option<String>,
    pub task: Option<SuggestTaskDraft>,
    pub raw_text: Option<String>,
    pub url: Option<String>,
    pub page_title: Option<String>,
    pub auto_activate: bool,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub(super) struct QuickNlRequest {
    input: String,
    source_url: Option<String>,
    page_title: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub(super) struct ReportDomRequest {
    url: String,
    page_title: Option<String>,
    text: String,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub struct SuggestTaskDraft {
    pub id: String,
    pub title: String,
    pub fingerprint: Option<String>,
    pub category: Option<ReminderCategory>,
    pub priority: Option<crate::models::ReminderPriority>,
    pub schedule: Option<SuggestScheduleDraft>,
    pub condition: Option<SuggestConditionDraft>,
    pub actions: Vec<Action>,
    pub state: Option<TaskState>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub struct SuggestScheduleDraft {
    #[serde(rename = "type")]
    pub schedule_type: Option<ScheduleType>,
    pub expr: Option<String>,
    pub run_at: Option<DateTime<FixedOffset>>,
    pub timezone: Option<String>,
    pub missed_policy: Option<MissedPolicy>,
    pub check_interval_hours: Option<u32>,
    pub expires_at: Option<DateTime<FixedOffset>>,
    pub cooldown_hours: Option<u32>,
    pub holiday_mode: Option<HolidayMode>,
    pub interval_minutes: Option<u32>,
    pub active_start_hhmm: Option<String>,
    pub active_end_hhmm: Option<String>,
    pub skip_when_afk: bool,
    pub monthly_last_day: bool,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub struct SuggestConditionDraft {
    pub probe_type: ProbeType,
    pub target: String,
    pub rule: String,
    pub keywords: Vec<String>,
    pub trigger_mode: TriggerMode,
}


pub(super) async fn handle_health(State(backend): State<IngestBackend>, headers: HeaderMap) -> Response {
    let dnd_mode = {
        let Ok(guard) = backend.config.read() else {
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        };
        if !check_auth(&headers, &guard.ingest.auth_token) {
            return unauthorized_response();
        }
        guard.fatigue.dnd_mode
    };

    let tasks = backend.store.list_tasks().unwrap_or_default();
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

    Json(HealthResponse {
        ok: true,
        version: "0.2.0",
        active_watches,
        pending_suggestions,
        dnd_mode,
    })
    .into_response()
}

pub(super) async fn handle_list_tasks(State(backend): State<IngestBackend>, headers: HeaderMap) -> Response {
    let token = backend
        .config
        .read()
        .map(|g| g.ingest.auth_token.clone())
        .unwrap_or_default();
    if !check_auth(&headers, &token) {
        return unauthorized_response();
    }

    let tasks = backend.store.list_tasks().unwrap_or_default();
    let list: Vec<TaskSummaryItem> = tasks
        .into_iter()
        .filter(|t| matches!(t.status, TaskStatus::Active | TaskStatus::PendingConfirm))
        .map(|t| {
            let cond = t.condition;
            TaskSummaryItem {
                id: t.id,
                title: t.title,
                enabled: t.enabled,
                source: t.source,
                status: t.status,
                schedule_type: t.schedule.schedule_type,
                fingerprint: t.fingerprint,
                target: cond.as_ref().map(|c| c.target.clone()),
                rule: cond.as_ref().map(|c| c.rule.clone()),
                next_run_at: t.state.next_run_at,
                snooze_until: t.state.snooze_until,
                last_checked_at: cond.as_ref().and_then(|c| c.last_checked_at),
                last_summary: cond.and_then(|c| c.last_summary),
            }
        })
        .collect();

    Json(serde_json::json!({ "ok": true, "tasks": list })).into_response()
}

pub(super) async fn handle_post_suggest(
    State(backend): State<IngestBackend>,
    headers: HeaderMap,
    Json(payload): Json<SuggestHttpRequest>,
) -> Response {
    let cfg = match backend.config.read() {
        Ok(g) => g.clone(),
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    if !check_auth(&headers, &cfg.ingest.auth_token) {
        return unauthorized_response();
    }

    let source = payload.source.unwrap_or(TaskSource::PassiveHarness);
    if source == TaskSource::PassiveBrowser {
        mark_browser_ext_seen(&backend.last_browser_ext_seen_ms);
        mark_browser_ext_seen(&backend.last_fast_browser_ext_seen_ms);
        if let Some(pt) = payload.page_title.as_deref().map(str::trim) {
            if !pt.is_empty() {
                if let Ok(mut guard) = backend.last_fast_browser_ext_title.write() {
                    *guard = pt.to_string();
                }
            }
        }
    }
    let mode = payload
        .mode
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| if payload.task.is_some() { "structured" } else { "raw" });

    let now = Local::now().fixed_offset();

    let (candidate_task, reason, force_pending, extra_candidate_tasks) = if mode.eq_ignore_ascii_case("raw") {
        let raw_text = payload.raw_text.as_deref().unwrap_or("");
        let sanitized_url = payload
            .url
            .as_deref()
            .map(crate::models::sanitize_tracking_url)
            .filter(|s| !s.is_empty());
        let url_opt = sanitized_url.as_deref();
        let title_opt = payload.page_title.as_deref();
        let pre_fp = if is_usage_or_quota_url(url_opt) {
            String::new()
        } else {
            compute_task_fingerprint(title_opt.unwrap_or(raw_text), url_opt)
        };

        // 先走一次防打扰与去重拦截，拦截命中直接 0 Token 返回
        if let Err(block_reason) =
            backend
                .fatigue
                .check_can_suggest(&cfg.fatigue, source, url_opt, &pre_fp, now)
        {
            return Json(serde_json::json!({
                "accepted": false,
                "reason": block_reason
            }))
            .into_response();
        }

        match crate::llm::evaluate_passive_intent_guarded(
            &cfg.llm,
            &cfg.sensors,
            &backend.fatigue,
            source,
            raw_text,
            url_opt,
            title_opt,
            cfg.watcher.default_check_interval_hours,
            cfg.sensors.screen_lead_minutes,
            now,
            false,
        )
        .await
        {
            Ok(outcome) => {
                if !outcome.worth_watching {
                    return Json(serde_json::json!({
                        "accepted": false,
                        "reason": "low_intent"
                    }))
                    .into_response();
                }
                let Some(t) = outcome.task else {
                    return Json(serde_json::json!({
                        "accepted": false,
                        "reason": "low_intent"
                    }))
                    .into_response();
                };
                (t, outcome.reason, outcome.force_pending_confirm, outcome.extra_tasks)
            }
            Err(err) => {
                return (
                    StatusCode::BAD_GATEWAY,
                    Json(serde_json::json!({ "accepted": false, "reason": "llm_error", "error": err })),
                )
                    .into_response();
            }
        }
    } else {
        let Some(draft) = payload.task else {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "accepted": false, "error": "structured 模式缺少 task 字段" })),
            )
                .into_response();
        };
        let sched_draft = draft.schedule.unwrap_or_default();
        let resolved_type = sched_draft.schedule_type.unwrap_or(ScheduleType::Watch);
        if resolved_type == ScheduleType::Watch && draft.condition.is_none() {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "accepted": false, "error": "watch 模式缺少 task.condition 字段" })),
            )
                .into_response();
        }

        let draft_url = payload
            .url
            .as_deref()
            .map(crate::models::sanitize_tracking_url)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                draft
                    .condition
                    .as_ref()
                    .map(|c| crate::models::sanitize_tracking_url(&c.target))
                    .filter(|s| !s.is_empty())
            });
        let struct_reason = payload.reason.clone().unwrap_or_default();
        let t = Task {
            id: draft.id,
            title: draft.title,
            enabled: true,
            source,
            status: TaskStatus::PendingConfirm,
            fingerprint: draft.fingerprint,
            schedule: Schedule {
                schedule_type: resolved_type.clone(),
                expr: sched_draft.expr,
                run_at: sched_draft.run_at,
                timezone: sched_draft
                    .timezone
                    .unwrap_or_else(|| "local".to_string()),
                missed_policy: sched_draft.missed_policy.unwrap_or(MissedPolicy::Skip),
                check_interval_hours: if resolved_type == ScheduleType::Watch {
                    sched_draft
                        .check_interval_hours
                        .or(Some(cfg.watcher.default_check_interval_hours))
                } else {
                    None
                },
                expires_at: sched_draft.expires_at,
                cooldown_hours: if resolved_type == ScheduleType::Watch {
                    sched_draft.cooldown_hours.or(Some(24))
                } else {
                    None
                },
                holiday_mode: sched_draft.holiday_mode.unwrap_or_default(),
                interval_minutes: sched_draft.interval_minutes,
                active_start_hhmm: sched_draft.active_start_hhmm,
                active_end_hhmm: sched_draft.active_end_hhmm,
                skip_when_afk: sched_draft.skip_when_afk,
                monthly_last_day: sched_draft.monthly_last_day,
            },
            condition: draft.condition.map(|cond_draft| WatchCondition {
                probe_type: cond_draft.probe_type,
                target: cond_draft.target,
                rule: cond_draft.rule,
                keywords: cond_draft.keywords,
                trigger_mode: cond_draft.trigger_mode,
                ..Default::default()
            }),
            actions: draft.actions,
            state: draft.state.unwrap_or_default(),
            suggest_reason: None,
            category: draft.category,
            priority: draft.priority,
            companion_run_at: None,
            group_id: None,
            quota_brand_key: None,
            needs_time_clarification: false,
            provenance: Some(TaskProvenance {
                captured_at: Some(now),
                source_label: source_display_label(source).to_string(),
                app_or_window: payload
                    .page_title
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
                source_url: draft_url,
                matched_snippet: payload
                    .raw_text
                    .as_deref()
                    .and_then(|s| clip_snippet(s, 140)),
                rule_reason: if struct_reason.trim().is_empty() {
                    Some("外部结构化推送触发".to_string())
                } else {
                    clip_snippet(&struct_reason, 180)
                },
            }),
        };
        let is_high_risk = has_high_risk_action_or_probe(&t);
        if is_high_risk && source == TaskSource::PassiveBrowser {
            return (
                StatusCode::FORBIDDEN,
                Json(serde_json::json!({
                    "accepted": false,
                    "reason": "forbidden_high_risk_action",
                    "error": "安全策略禁止浏览器来源提交可执行命令/脚本"
                })),
            )
                .into_response();
        }
        let guarded_reason = if is_high_risk {
            if struct_reason.trim().is_empty() {
                "⚠ 包含本地命令/脚本动作，需人工确认后才会执行".to_string()
            } else {
                format!("⚠ 包含本地命令/脚本动作，需人工确认后才会执行 · {}", struct_reason.trim())
            }
        } else {
            struct_reason
        };
        (t, guarded_reason, is_high_risk, Vec::new())
    };

    let effective_auto_activate =
        payload.auto_activate && !has_high_risk_action_or_probe(&candidate_task);
    match submit_candidate_to_backend_inner(
        &backend,
        candidate_task,
        reason.clone(),
        force_pending,
        effective_auto_activate,
    ) {
        Ok(mut outcome) => {
            if !extra_candidate_tasks.is_empty() {
                for extra_cand in extra_candidate_tasks {
                    let extra_reason = extra_cand
                        .suggest_reason
                        .clone()
                        .unwrap_or_else(|| reason.clone());
                    if let Ok(extra_sub) = submit_candidate_to_backend_inner(
                        &backend,
                        extra_cand,
                        extra_reason,
                        force_pending,
                        payload.auto_activate,
                    ) {
                        if let Some(et) = extra_sub.task {
                            outcome.extra_tasks.push(et);
                        }
                    }
                }
            }
            Json(serde_json::json!({
                "accepted": outcome.accepted,
                "reason": outcome.status_reason,
                "task": outcome.task,
                "extra_tasks": outcome.extra_tasks,
                "updated_existing": outcome.updated_existing
            }))
            .into_response()
        }
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "accepted": false, "error": err })),
        )
            .into_response(),
    }
}

pub(super) async fn handle_wake(State(backend): State<IngestBackend>, headers: HeaderMap) -> Response {
    let token = backend
        .config
        .read()
        .map(|g| g.ingest.auth_token.clone())
        .unwrap_or_default();
    if !check_auth(&headers, &token) {
        return unauthorized_response();
    }

    if let Some(ref app) = backend.app {
        app.state::<crate::AppState>()
            .user_hidden
            .store(false, std::sync::atomic::Ordering::Release);
        let _ = crate::apply_capsule_window_geometry_opts(app, "expand", None, Some(true));
        let _ = app.emit("capsule://force-expand", ());
    }

    Json(serde_json::json!({ "ok": true, "woken": true })).into_response()
}

pub(super) async fn handle_ext_ping(
    State(backend): State<IngestBackend>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let token = backend
        .config
        .read()
        .map(|g| g.ingest.auth_token.clone())
        .unwrap_or_default();
    if !check_auth(&headers, &token) {
        return unauthorized_response();
    }
    mark_browser_ext_seen(&backend.last_browser_ext_seen_ms);
    let ping_json = serde_json::from_slice::<serde_json::Value>(&body).ok();
    let is_fast = ping_json
        .as_ref()
        .and_then(|v| v.get("fast"))
        .and_then(|f| f.as_bool())
        .unwrap_or(false);
    if is_fast {
        mark_browser_ext_seen(&backend.last_fast_browser_ext_seen_ms);
        let next_title = ping_json
            .as_ref()
            .and_then(|v| v.get("page_title"))
            .and_then(|t| t.as_str())
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        if let Ok(mut guard) = backend.last_fast_browser_ext_title.write() {
            *guard = next_title;
        }
    }

    let watched_urls: Vec<String> = backend
        .store
        .list_tasks()
        .unwrap_or_default()
        .into_iter()
        .filter(|t| {
            t.enabled
                && t.status == TaskStatus::Active
                && t.schedule.schedule_type == ScheduleType::Watch
        })
        .filter_map(|t| t.condition)
        .filter(|c| c.probe_type == ProbeType::UrlFetch)
        .filter_map(|c| {
            let clean = crate::models::sanitize_tracking_url(&c.target);
            (clean.starts_with("http://") || clean.starts_with("https://")).then_some(clean)
        })
        .collect();

    Json(serde_json::json!({
        "ok": true,
        "deferred": true,
        "fast": is_fast,
        "watched_urls": watched_urls
    }))
    .into_response()
}

pub(super) async fn handle_quick_nl(
    State(backend): State<IngestBackend>,
    headers: HeaderMap,
    Json(payload): Json<QuickNlRequest>,
) -> Response {
    let cfg = match backend.config.read() {
        Ok(g) => g.clone(),
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    if !check_auth(&headers, &cfg.ingest.auth_token) {
        return unauthorized_response();
    }
    mark_browser_ext_seen(&backend.last_browser_ext_seen_ms);
    mark_browser_ext_seen(&backend.last_fast_browser_ext_seen_ms);

    let trimmed = payload.input.trim();
    if trimmed.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "ok": false, "error": "请输入提醒描述" })),
        )
            .into_response();
    }

    let now = Local::now().fixed_offset();
    let storage_root = crate::history::resolve_storage_root(&backend.data_dir, &cfg.system.storage_dir);

    let preview_res = if let Some(ref app) = backend.app {
        let state = app.state::<crate::AppState>();
        crate::llm::compile_task_smart_with_storage(
            &cfg.llm,
            trimmed,
            now,
            &state.parse_cache,
            &state.parse_stats,
            Some(&storage_root),
        )
        .await
    } else {
        let tmp_cache = std::sync::Mutex::new(crate::llm::ParseCache::default());
        let tmp_stats = std::sync::Mutex::new(crate::models::ParseStats::default());
        crate::llm::compile_task_smart_with_storage(
            &cfg.llm,
            trimmed,
            now,
            &tmp_cache,
            &tmp_stats,
            Some(&storage_root),
        )
        .await
    };

    let mut preview = match preview_res {
        Ok(p) => p,
        Err(err) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "ok": false, "error": err })),
            )
                .into_response();
        }
    };

    let mut task = preview.task;
    if task.schedule.schedule_type == ScheduleType::Once && task.schedule.run_at.is_none() {
        task.schedule.run_at = Some(now + Duration::minutes(15));
    }
    task.needs_time_clarification = false;
    task.source = TaskSource::PassiveBrowser;
    let is_high_risk_qnl = has_high_risk_action_or_probe(&task);
    task.enabled = true;
    task.status = if is_high_risk_qnl {
        TaskStatus::PendingConfirm
    } else {
        TaskStatus::Active
    };

    let clean_url = payload
        .source_url
        .as_deref()
        .map(crate::models::sanitize_tracking_url)
        .filter(|s| s.starts_with("http://") || s.starts_with("https://"));
    let clean_title = payload
        .page_title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    task.provenance = Some(TaskProvenance {
        captured_at: Some(now),
        source_label: "浏览器伴侣快捷面板".to_string(),
        app_or_window: clean_title,
        source_url: clean_url,
        matched_snippet: clip_snippet(trimmed, 140),
        rule_reason: Some("通过浏览器伴侣扩展快捷输入创建".to_string()),
    });

    if let Err(err) = validate_and_prepare_task(&mut task, now) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "ok": false, "error": err })),
        )
            .into_response();
    }

    let saved = match backend.store.upsert_task(task) {
        Ok(t) => t,
        Err(err) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "ok": false, "error": err })),
            )
                .into_response();
        }
    };

    let _ = backend.history.append(
        &storage_root,
        if is_high_risk_qnl { "suggest_created" } else { "suggest_auto_activated" },
        &saved.title,
        &format!("浏览器快捷面板新建（{}）", preview.source),
        true,
    );

    if let Some(ref app) = backend.app {
        let cur_mode = app
            .state::<crate::AppState>()
            .window_mode
            .read()
            .map(|m| m.clone())
            .unwrap_or_else(|_| "idle".to_string());
        if is_high_risk_qnl {
            if (cur_mode == "idle" || cur_mode == "toast") && !cfg.ui.floating_mode {
                let _ = crate::apply_capsule_window_geometry_opts(app, "suggest", None, Some(false));
            }
            let _ = app.emit(
                "capsule://suggest",
                SuggestEventPayload {
                    task: saved.clone(),
                    reason: "⚠ 包含本地命令/脚本动作，需人工确认后才会执行".to_string(),
                },
            );
        } else {
            if cur_mode == "idle" && !cfg.ui.floating_mode {
                let _ = crate::apply_capsule_window_geometry_opts(app, "toast", None, Some(false));
            }
            let _ = app.emit(
                "capsule://auto-activated",
                AutoActivatedEventPayload {
                    task: saved.clone(),
                    extra_tasks: Vec::new(),
                    reason: "浏览器伴侣快捷面板已设提醒".to_string(),
                    updated_existing: false,
                },
            );
        }
        let _ = app.emit("capsule://tasks-updated", ());
        let _ = app.emit("capsule://history-updated", ());
    }

    preview.task = saved.clone();
    Json(serde_json::json!({
        "ok": true,
        "task": saved,
        "source": preview.source
    }))
    .into_response()
}

pub(super) async fn handle_watch_report_dom(
    State(backend): State<IngestBackend>,
    headers: HeaderMap,
    Json(payload): Json<ReportDomRequest>,
) -> Response {
    let cfg = match backend.config.read() {
        Ok(g) => g.clone(),
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    if !check_auth(&headers, &cfg.ingest.auth_token) {
        return unauthorized_response();
    }
    mark_browser_ext_seen(&backend.last_browser_ext_seen_ms);
    mark_browser_ext_seen(&backend.last_fast_browser_ext_seen_ms);

    let clean_url = crate::models::sanitize_tracking_url(payload.url.trim());
    let clean_text = payload.text.trim();
    if clean_url.is_empty() || clean_text.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "ok": false, "error": "缺少有效的 url 或 DOM 文本内容" })),
        )
            .into_response();
    }

    let snapshot = match payload.page_title.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(t) => format!("{t}\n{clean_text}"),
        None => clean_text.to_string(),
    };

    let now = Local::now().fixed_offset();
    let tasks = backend.store.list_tasks().unwrap_or_default();
    let storage_root = crate::history::resolve_storage_root(&backend.data_dir, &cfg.system.storage_dir);

    let mut evaluated = 0usize;
    let mut matched_count = 0usize;
    let mut results = Vec::new();
    let mut touched = false;

    for mut task in tasks {
        if !task.enabled || task.status != TaskStatus::Active || task.schedule.schedule_type != ScheduleType::Watch {
            continue;
        }
        let Some(ref cond) = task.condition else {
            continue;
        };
        if cond.probe_type != ProbeType::UrlFetch
            || !crate::watcher::watch_url_matches(&cond.target, &clean_url)
        {
            continue;
        }
        // 同一监控规则 30 秒内且已建立基线时节流防抖（避免前端 MutationObserver 连续推 DOM）
        if cond.last_snapshot_hash.is_some()
            && cond
                .last_checked_at
                .is_some_and(|dt| (now - dt).num_seconds().abs() < 30)
        {
            continue;
        }

        match crate::watcher::evaluate_watch_snapshot_core(
            &mut task,
            &snapshot,
            &cfg.llm,
            &cfg.watcher,
            now,
            false,
        )
        .await
        {
            Ok((check_res, maybe_exec)) => {
                evaluated += 1;
                touched = true;
                let _ = backend.store.upsert_task(task);
                if let Some(ref app) = backend.app {
                    let _ = app.emit("capsule://watch_update", &check_res);
                }
                if let Some(exec_task) = maybe_exec {
                    matched_count += 1;
                    let _ = backend.history.append(
                        &storage_root,
                        "watch_triggered",
                        &exec_task.title,
                        &format!("伴侣 DOM 实时触发：{}", check_res.summary),
                        true,
                    );
                    if let Some(ref app) = backend.app {
                        let _ = app.emit("capsule://history-updated", ());
                        let app_clone = app.clone();
                        tauri::async_runtime::spawn(async move {
                            crate::executor::execute_due_task(
                                app_clone,
                                crate::scheduler::DueExecution {
                                    task: exec_task,
                                    is_snooze_only: false,
                                },
                            )
                            .await;
                        });
                    }
                }
                results.push(check_res);
            }
            Err(err) => {
                eprintln!("[ingest] 伴侣 DOM 条件判定异常 ({}): {err}", task.title);
            }
        }
    }

    if touched {
        if let Some(ref app) = backend.app {
            let _ = app.emit("capsule://tasks-updated", ());
        }
    }

    Json(serde_json::json!({
        "ok": true,
        "evaluated": evaluated,
        "matched": matched_count,
        "results": results
    }))
    .into_response()
}
