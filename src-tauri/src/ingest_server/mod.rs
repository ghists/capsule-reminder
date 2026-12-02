mod handlers;
mod security;
#[cfg(test)]
mod tests;

pub use security::generate_random_ingest_token;

use crate::config::{CategoryPolicy, Config};
use crate::fatigue::FatigueEngine;
use crate::models::{
    clip_snippet, compute_task_fingerprint, infer_task_category, is_false, source_display_label,
    validate_and_prepare_task, Action, AutoActivatedEventPayload, ProbeType, ScheduleType,
    SuggestEventPayload, Task, TaskProvenance, TaskStatus,
};
use crate::storage::TaskRepository;
use axum::middleware;
use axum::routing::{get, post};
use axum::Router;
use chrono::{Duration, Local};
use serde::Serialize;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use tauri::{AppHandle, Emitter, Manager};
use tokio::net::TcpListener;

fn now_epoch_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn mark_browser_ext_seen(slot: &AtomicU64) {
    let ts = now_epoch_ms();
    if ts > 0 {
        slot.store(ts, Ordering::Relaxed);
    }
}

#[derive(Clone)]
pub struct IngestBackend {
    pub app: Option<AppHandle>,
    pub config: Arc<RwLock<Config>>,
    pub store: Arc<dyn TaskRepository>,
    pub fatigue: Arc<FatigueEngine>,
    pub history: Arc<crate::history::HistoryStore>,
    pub data_dir: std::path::PathBuf,
    pub last_browser_ext_seen_ms: Arc<AtomicU64>,
    pub last_fast_browser_ext_seen_ms: Arc<AtomicU64>,
    pub last_fast_browser_ext_title: Arc<RwLock<String>>,
}

/// 判断来源网址是否为 AI 额度/配额页（此类页面允许按新重置时刻覆盖更新，不应被纯 URL 指纹 24h 拦截）
pub fn is_usage_or_quota_url(url: Option<&str>) -> bool {
    url.is_some_and(|raw| {
        let low = raw.trim().to_ascii_lowercase();
        low.contains("/usage")
            || low.contains("/limits")
            || low.contains("/quota")
            || low.contains("/plan_information")
            || low.contains("aistudio.google.com")
    })
}

#[derive(Debug, Serialize)]
pub struct SubmitOutcome {
    pub accepted: bool,
    pub status_reason: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task: Option<Task>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extra_tasks: Vec<Task>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub updated_existing: bool,
}

/// 候选监控建议统一入口（供单测与历史签名调用，生产路径使用带 opts 版本）
#[cfg(test)]
pub fn submit_candidate_to_backend(
    backend: &IngestBackend,
    task: Task,
    reason: String,
) -> Result<SubmitOutcome, String> {
    submit_candidate_to_backend_with_opts(backend, task, reason, false)
}

/// 带强制待确认标记的候选任务统一入口
pub fn submit_candidate_to_backend_with_opts(
    backend: &IngestBackend,
    task: Task,
    reason: String,
    force_pending: bool,
) -> Result<SubmitOutcome, String> {
    submit_candidate_to_backend_inner(backend, task, reason, force_pending, false)
}

fn is_coarse_quota_countdown_reason(reason: &str) -> bool {
    let body = reason
        .split("将在 ")
        .nth(1)
        .and_then(|s| s.split(" 重置").next())
        .unwrap_or("");
    (body.contains("小时后") || body.contains("天后")) && !body.contains("分钟")
}

fn submit_candidate_to_backend_inner(
    backend: &IngestBackend,
    mut task: Task,
    reason: String,
    force_pending: bool,
    force_activate: bool,
) -> Result<SubmitOutcome, String> {
    let now = Local::now().fixed_offset();
    let cfg = backend
        .config
        .read()
        .map_err(|_| "读取配置锁失败".to_string())?
        .clone();

    let tasks = backend.store.list_tasks()?;
    let is_watch = task.schedule.schedule_type == ScheduleType::Watch;
    let is_agent_watch = is_watch
        && task
            .condition
            .as_ref()
            .is_some_and(|c| c.probe_type == ProbeType::AgentSearch);
    if is_watch {
        let active_watches = tasks
            .iter()
            .filter(|t| {
                t.enabled
                    && t.status == TaskStatus::Active
                    && t.schedule.schedule_type == ScheduleType::Watch
            })
            .count();

        if active_watches >= cfg.watcher.max_active_watches {
            return Ok(SubmitOutcome {
                accepted: false,
                status_reason: "max_active_watches".to_string(),
                task: None,
                extra_tasks: Vec::new(),
                updated_existing: false,
            });
        }

        if is_agent_watch {
            let active_agent_watches = tasks
                .iter()
                .filter(|t| {
                    t.enabled
                        && t.status == TaskStatus::Active
                        && t.schedule.schedule_type == ScheduleType::Watch
                        && t.condition
                            .as_ref()
                            .is_some_and(|c| c.probe_type == ProbeType::AgentSearch)
                })
                .count();
            if active_agent_watches >= cfg.watcher.max_active_agent_watches {
                return Ok(SubmitOutcome {
                    accepted: false,
                    status_reason: "max_active_agent_watches".to_string(),
                    task: None,
                    extra_tasks: Vec::new(),
                    updated_existing: false,
                });
            }
        }
    }

    let target_str = task
        .condition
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
        });
    let bucket_target = crate::fatigue::derive_bucket_target(
        target_str.as_deref(),
        task.provenance.as_ref().and_then(|p| p.app_or_window.as_deref()),
    );

    let task_category = infer_task_category(&task);
    task.category = Some(task_category);
    let category_decision = cfg
        .sensors
        .resolve_category_decision(task.source, task_category);
    if !force_activate && category_decision == CategoryPolicy::Off {
        return Ok(SubmitOutcome {
            accepted: false,
            status_reason: "category_disabled".to_string(),
            task: None,
            extra_tasks: Vec::new(),
            updated_existing: false,
        });
    }

    let mut auto_confirm = force_activate || category_decision == CategoryPolicy::Auto;
    if force_pending || task.needs_time_clarification {
        auto_confirm = false;
    } else if !force_activate
        && task.quota_brand_key.is_none()
        && backend.fatigue.is_source_downgraded(
            &cfg.fatigue,
            task.source,
            bucket_target.as_deref(),
        )
    {
        // 来源连续多次被忽略或撤销，自动从直设降级为待确认轻建议
        auto_confirm = false;
    }

    task.enabled = true;
    task.status = if auto_confirm {
        TaskStatus::Active
    } else {
        TaskStatus::PendingConfirm
    };
    if auto_confirm {
        task.state.paused = false;
        if task.state.created_at.is_none() {
            task.state.created_at = Some(now);
        }
    }
    if is_watch {
        if task.schedule.check_interval_hours.is_none() {
            task.schedule.check_interval_hours = Some(if is_agent_watch {
                cfg.watcher.agent_search_interval_hours
            } else {
                cfg.watcher.default_check_interval_hours
            });
        }
        if task.schedule.expires_at.is_none() {
            let ttl_days = if is_agent_watch {
                cfg.watcher.agent_search_ttl_days
            } else {
                cfg.watcher.default_ttl_days
            };
            task.schedule.expires_at = Some(now + Duration::days(i64::from(ttl_days)));
        }
    }
    if task.actions.is_empty() {
        let notify_msg = match task.schedule.schedule_type {
            ScheduleType::Watch => format!("「{}」条件已满足", task.title),
            ScheduleType::Once | ScheduleType::Cron | ScheduleType::Interval => {
                format!("提醒：{}", task.title)
            }
        };
        let mut fallback = vec![Action::Notify {
            message: notify_msg,
            sound: true,
        }];
        if let Some(cond) = &task.condition {
            let t = cond.target.trim();
            if t.starts_with("http://") || t.starts_with("https://") {
                fallback.push(Action::Open {
                    target: t.to_string(),
                });
            }
        }
        task.actions = fallback;
    }

    validate_and_prepare_task(&mut task, now)?;

    let fp = task.fingerprint.clone().unwrap_or_else(|| {
        compute_task_fingerprint(&task.title, target_str.as_deref())
    });
    task.fingerprint = Some(fp.clone());

    let clean_reason = if reason.trim().is_empty() {
        format!("发现你关注「{}」", task.title)
    } else {
        reason.trim().to_string()
    };
    task.suggest_reason = Some(clean_reason.clone());
    if task.provenance.is_none() {
        task.provenance = Some(TaskProvenance {
            captured_at: Some(now),
            source_label: source_display_label(task.source).to_string(),
            app_or_window: None,
            source_url: target_str.clone(),
            matched_snippet: None,
            rule_reason: clip_snippet(&clean_reason, 180),
        });
    } else if let Some(prov) = task.provenance.as_mut() {
        if prov.captured_at.is_none() {
            prov.captured_at = Some(now);
        }
        if prov.source_label.trim().is_empty() {
            prov.source_label = source_display_label(task.source).to_string();
        }
        if prov.rule_reason.as_deref().unwrap_or("").trim().is_empty() {
            prov.rule_reason = clip_snippet(&clean_reason, 180);
        }
    }

    // 同一品牌 AI 额度刷新任务按 quota_brand_key 原位覆盖，避免反复堆积
    if let Some(brand_key) = task.quota_brand_key.clone() {
        if let Some(existing) = tasks.iter().find(|t| {
            matches!(t.status, TaskStatus::Active | TaskStatus::PendingConfirm)
                && t.quota_brand_key.as_deref() == Some(brand_key.as_str())
        }) {
            let diff_secs = match (existing.schedule.run_at, task.schedule.run_at) {
                (Some(a), Some(b)) => (a - b).num_seconds().abs(),
                (None, None) => 0,
                _ => i64::MAX,
            };
            let dup_tolerance_secs = if is_coarse_quota_countdown_reason(&clean_reason) {
                4200
            } else {
                120
            };
            if existing.enabled && diff_secs < dup_tolerance_secs {
                return Ok(SubmitOutcome {
                    accepted: false,
                    status_reason: "quota_brand_duplicate".to_string(),
                    task: None,
                    extra_tasks: Vec::new(),
                    updated_existing: false,
                });
            }
            let mut updated = existing.clone();
            updated.title = task.title.clone();
            updated.schedule.run_at = task.schedule.run_at;
            updated.actions = task.actions.clone();
            updated.fingerprint = task.fingerprint.clone();
            updated.suggest_reason = task.suggest_reason.clone();
            updated.provenance = task.provenance.clone();
            updated.needs_time_clarification = task.needs_time_clarification;
            if auto_confirm
                && (existing.status == TaskStatus::PendingConfirm
                    || (!existing.enabled && !existing.state.paused))
            {
                updated.status = TaskStatus::Active;
                updated.enabled = true;
                updated.state.paused = false;
                updated.state.snooze_until = None;
                updated.state.last_run_at = None;
                if updated.state.created_at.is_none() {
                    updated.state.created_at = Some(now);
                }
            } else if existing.enabled {
                updated.state.snooze_until = None;
            }
            validate_and_prepare_task(&mut updated, now)?;
            let saved_upd = backend.store.upsert_task(updated)?;
            let storage_root =
                crate::history::resolve_storage_root(&backend.data_dir, &cfg.system.storage_dir);
            let _ = backend.history.append(
                &storage_root,
                "quota_brand_updated",
                &saved_upd.title,
                &clean_reason,
                true,
            );
            if let Some(app) = &backend.app {
                if saved_upd.status == TaskStatus::Active && saved_upd.enabled {
                    let cur_mode = app
                        .state::<crate::AppState>()
                        .window_mode
                        .read()
                        .map(|m| m.clone())
                        .unwrap_or_else(|_| "idle".to_string());
                    if cur_mode == "idle" && !cfg.ui.floating_mode {
                        let _ = crate::apply_capsule_window_geometry_opts(
                            app,
                            "toast",
                            None,
                            Some(false),
                        );
                    }
                    let _ = app.emit(
                        "capsule://auto-activated",
                        AutoActivatedEventPayload {
                            task: saved_upd.clone(),
                            extra_tasks: Vec::new(),
                            reason: clean_reason,
                            updated_existing: true,
                        },
                    );
                }
                let _ = app.emit("capsule://tasks-updated", ());
                let _ = app.emit("capsule://history-updated", ());
            }
            return Ok(SubmitOutcome {
                accepted: true,
                status_reason: "quota_brand_updated".to_string(),
                task: Some(saved_upd),
                extra_tasks: Vec::new(),
                updated_existing: true,
            });
        }
    }

    let duplicate = tasks.iter().any(|t| {
        matches!(t.status, TaskStatus::Active | TaskStatus::PendingConfirm)
            && t.fingerprint.as_deref() == Some(fp.as_str())
    });
    if duplicate {
        return Ok(SubmitOutcome {
            accepted: false,
            status_reason: "duplicate_task".to_string(),
            task: None,
            extra_tasks: Vec::new(),
            updated_existing: false,
        });
    }

    if let Err(block_reason) = backend.fatigue.check_can_suggest(
        &cfg.fatigue,
        task.source,
        bucket_target.as_deref(),
        &fp,
        now,
    ) {
        return Ok(SubmitOutcome {
            accepted: false,
            status_reason: block_reason.to_string(),
            task: None,
            extra_tasks: Vec::new(),
            updated_existing: false,
        });
    }

    // 双提醒共用 group_id，确保提前/准点成组展示与联动操作
    if task.id.trim().is_empty() {
        task.id = format!("task-{}", uuid::Uuid::new_v4());
    }
    let has_companion = auto_confirm
        && task.companion_run_at.filter(|dt| *dt > now).is_some()
        && !task.needs_time_clarification;
    if has_companion && task.group_id.is_none() {
        task.group_id = Some(format!("grp-{}", task.id));
    }

    let saved = backend.store.upsert_task(task)?;
    backend.fatigue.record_suggested(&cfg.fatigue, &fp, now);

    let storage_root =
        crate::history::resolve_storage_root(&backend.data_dir, &cfg.system.storage_dir);
    let _ = backend.history.append(
        &storage_root,
        if auto_confirm {
            "suggest_auto_activated"
        } else {
            "suggest_created"
        },
        &saved.title,
        &clean_reason,
        true,
    );

    // 若自动启用且带双提醒伴生准点时间，同步创建准点开始第 2 条提醒（不重复扣每日建议配额）
    let mut extra_tasks = Vec::new();
    if auto_confirm {
        if let Some(on_time_dt) = saved.companion_run_at.filter(|dt| *dt > now) {
            if let Ok(ontime_task) =
                crate::models::build_companion_ontime_task(&saved, on_time_dt, now)
            {
                let ontime_dup = ontime_task.fingerprint.as_deref().is_some_and(|ofp| {
                    tasks.iter().any(|t| {
                        matches!(t.status, TaskStatus::Active | TaskStatus::PendingConfirm)
                            && t.fingerprint.as_deref() == Some(ofp)
                    })
                });
                if !ontime_dup {
                    if let Ok(saved_extra) = backend.store.upsert_task(ontime_task) {
                        let _ = backend.history.append(
                            &storage_root,
                            "suggest_auto_activated",
                            &saved_extra.title,
                            "已同步设置准点开始第 2 条提醒",
                            true,
                        );
                        extra_tasks.push(saved_extra);
                    }
                }
            }
        }
    }

    if let Some(app) = &backend.app {
        let cur_mode = app
            .state::<crate::AppState>()
            .window_mode
            .read()
            .map(|m| m.clone())
            .unwrap_or_else(|_| "idle".to_string());
        let is_floating = cfg.ui.floating_mode;

        if auto_confirm {
            // 默认直接设为正式提醒：若处于 idle 则展示 5 秒无焦点撤销+溯源轻提示，否则静默更新
            if cur_mode == "idle" && !is_floating {
                let _ = crate::apply_capsule_window_geometry_opts(app, "toast", None, Some(false));
            }
            let _ = app.emit(
                "capsule://auto-activated",
                AutoActivatedEventPayload {
                    task: saved.clone(),
                    extra_tasks: extra_tasks.clone(),
                    reason: clean_reason,
                    updated_existing: false,
                },
            );
            let _ = app.emit("capsule://tasks-updated", ());
            let _ = app.emit("capsule://history-updated", ());
        } else {
            // 如果当前已在展开任务或弹窗提醒中，仅更新微光角标/inbox，避免打断当前操作（允许抢占 5s toast）
            if (cur_mode == "idle" || cur_mode == "toast") && !is_floating {
                let _ = crate::apply_capsule_window_geometry_opts(app, "suggest", None, Some(false));
            }
            let _ = app.emit(
                "capsule://suggest",
                SuggestEventPayload {
                    task: saved.clone(),
                    reason: clean_reason,
                },
            );
            let _ = app.emit("capsule://tasks-updated", ());
            let _ = app.emit("capsule://history-updated", ());
        }
    }

    Ok(SubmitOutcome {
        accepted: true,
        status_reason: if auto_confirm {
            "auto_activated".to_string()
        } else {
            "suggested".to_string()
        },
        task: Some(saved),
        extra_tasks,
        updated_existing: false,
    })
}

pub fn submit_candidate_from_app_with_opts(
    app: &AppHandle,
    task: Task,
    reason: String,
    force_pending: bool,
) -> Result<SubmitOutcome, String> {
    let state = app.state::<crate::AppState>();
    let backend = IngestBackend {
        app: Some(app.clone()),
        config: state.config.clone(),
        store: state.store.clone(),
        fatigue: state.fatigue.clone(),
        history: state.history.clone(),
        data_dir: state.data_dir.clone(),
        last_browser_ext_seen_ms: state.last_browser_ext_seen_ms.clone(),
        last_fast_browser_ext_seen_ms: state.last_fast_browser_ext_seen_ms.clone(),
        last_fast_browser_ext_title: state.last_fast_browser_ext_title.clone(),
    };
    submit_candidate_to_backend_with_opts(&backend, task, reason, force_pending)
}

pub fn build_router(backend: IngestBackend) -> Router {
    Router::new()
        .route("/api/v1/health", get(handlers::handle_health))
        .route("/api/v1/tasks", get(handlers::handle_list_tasks))
        .route("/api/v1/suggest", post(handlers::handle_post_suggest))
        .route("/api/v1/wake", post(handlers::handle_wake))
        .route("/api/v1/ext/ping", post(handlers::handle_ext_ping))
        .route("/api/v1/quick_nl", post(handlers::handle_quick_nl))
        .route("/api/v1/watch/report_dom", post(handlers::handle_watch_report_dom))
        .layer(middleware::from_fn(security::security_and_cors_middleware))
        .with_state(backend)
}

/// 启动本地轻量级 HTTP 无感接入服务（严格仅监听回环地址）
pub fn spawn_ingest_server(app: AppHandle) {
    let state = app.state::<crate::AppState>();
    let cfg = state
        .config
        .read()
        .map(|g| g.clone())
        .unwrap_or_default();

    if !cfg.ingest.enabled {
        eprintln!("[ingest] 配置已禁用本地 HTTP 接入服务");
        return;
    }

    let host = match cfg.ingest.host.as_str() {
        "127.0.0.1" | "localhost" => "127.0.0.1",
        "::1" | "[::1]" => "::1",
        _ => "127.0.0.1",
    };
    let bind_addr = format!("{host}:{}", cfg.ingest.port);
    let backend = IngestBackend {
        app: Some(app.clone()),
        config: state.config.clone(),
        store: state.store.clone(),
        fatigue: state.fatigue.clone(),
        history: state.history.clone(),
        data_dir: state.data_dir.clone(),
        last_browser_ext_seen_ms: state.last_browser_ext_seen_ms.clone(),
        last_fast_browser_ext_seen_ms: state.last_fast_browser_ext_seen_ms.clone(),
        last_fast_browser_ext_title: state.last_fast_browser_ext_title.clone(),
    };

    tauri::async_runtime::spawn(async move {
        let listener = match TcpListener::bind(&bind_addr).await {
            Ok(l) => l,
            Err(e) => {
                eprintln!("[ingest] 绑定 {bind_addr} 失败（端口可能被占用，服务未启动）: {e}");
                return;
            }
        };
        let router = build_router(backend);
        if let Err(e) = axum::serve(listener, router).await {
            eprintln!("[ingest] HTTP 服务运行异常: {e}");
        }
    });
}
