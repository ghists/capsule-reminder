use crate::executor;
use crate::models::{
    compute_next_runs, Action, AlertEventPayload, MissedPolicy, MissedReminderItem, ScheduleType,
    Task, TaskStatus,
};
use crate::storage::atomic_write_json;
use crate::AppState;
use chrono::{DateTime, Duration as ChronoDuration, FixedOffset, Local};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_notification::NotificationExt;

/// 休眠错过 & 离座未读提醒持久化管理器（cache/missed_digest.json）
pub struct MissedDigestManager {
    items: Mutex<Vec<MissedReminderItem>>,
}

pub(crate) fn needs_confirmation(item: &MissedReminderItem) -> bool {
    matches!(item.reason_kind.as_str(),
        "awaiting_ack" | "afk_unread" | "unconfirmed" | "startup_overflow" | "delivery_failed")
}

impl Default for MissedDigestManager {
    fn default() -> Self {
        Self::new()
    }
}

impl MissedDigestManager {
    const MAX_ITEMS: usize = 30;

    pub fn new() -> Self {
        Self {
            items: Mutex::new(Vec::new()),
        }
    }

    fn cache_file(storage_root: &Path) -> PathBuf {
        crate::history::cache_dir_for(storage_root).join("missed_digest.json")
    }

    pub fn load_from_dir(root: &Path) -> Result<Self, String> {
        let raw = match std::fs::read_to_string(Self::cache_file(root)) {
            Ok(raw) => raw,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::new()),
            Err(e) => return Err(format!("读取补报箱失败：{e}")),
        };
        let mut items: Vec<MissedReminderItem> = serde_json::from_str(raw.trim_start_matches('\u{feff}'))
            .map_err(|e| format!("补报箱解析失败，已保留原文件：{e}"))?;
        for item in &mut items {
            if matches!(item.reason_kind.as_str(), "awaiting_ack" | "afk_unread") {
                item.reason_kind = "unconfirmed".into();
            }
        }
        Ok(Self { items: Mutex::new(items) })
    }

    fn persist(list: &[MissedReminderItem], root: &Path) -> Result<(), String> {
        atomic_write_json(&Self::cache_file(root), list).map_err(|e| format!("补报箱写入失败：{e}"))
    }

    pub fn list(&self) -> Vec<MissedReminderItem> {
        self.items.lock().expect("补报箱锁异常").iter()
            .filter(|it| it.reason_kind != "awaiting_ack").cloned().collect()
    }

    pub fn record_items(
        &self,
        new_items: &[MissedReminderItem],
        storage_root: &Path,
    ) -> Result<(), String> {
        let mut stored = self.items.lock().map_err(|_| "补报箱锁异常".to_string())?;
        let mut guard = stored.clone();
        for item in new_items {
            guard.retain(|old| old.task_id != item.task_id);
            guard.insert(0, item.clone());
        }
        // 正在等待确认和崩溃恢复的提醒不占用普通补报的三十个位置。
        let mut regular = 0;
        guard.retain(|it| {
            if needs_confirmation(it) {
                return true;
            }
            regular += 1;
            regular <= Self::MAX_ITEMS
        });
        Self::persist(&guard, storage_root)?;
        *stored = guard;
        Ok(())
    }

    pub fn dismiss(&self, task_id: Option<&str>, storage_root: &Path) -> Result<usize, String> {
        let mut stored = self
            .items
            .lock()
            .map_err(|_| "获取错过提醒锁失败".to_string())?;
        let mut guard = stored.clone();
        let removed = match task_id.map(str::trim).filter(|s| !s.is_empty()) {
            Some(tid) => {
                let before = guard.len();
                guard.retain(|it| it.task_id != tid);
                before.saturating_sub(guard.len())
            }
            None => {
                let before = guard.len();
                guard.retain(|it| it.reason_kind == "awaiting_ack");
                before - guard.len()
            }
        };
        if removed > 0 {
            Self::persist(&guard, storage_root)?;
            *stored = guard;
        }
        Ok(removed)
    }

    pub fn prune_expired(
        &self,
        now: DateTime<FixedOffset>,
        max_age_hours: i64,
        storage_root: &Path,
    ) -> usize {
        let Ok(mut guard) = self.items.lock() else {
            return 0;
        };
        let max_h = max_age_hours.max(1);
        let mut kept = guard.clone();
        let before = guard.len();
        kept.retain(|it| needs_confirmation(it)
            || (now - it.detected_at).num_hours() < max_h);
        let removed = before.saturating_sub(kept.len());
        if removed > 0 {
            if let Err(e) = Self::persist(&kept, storage_root) {
                eprintln!("[补报箱] 过期清理失败，保留原有条目：{e}");
                return 0;
            }
            *guard = kept;
        }
        removed
    }
}

/// 到期需要执行的任务单元
#[derive(Debug, Clone)]
pub struct DueExecution {
    pub task: Task,
    /// 为 true 表示由 snooze_until 触发的提醒延后，仅重发 notify 而不重复拉起外部自动化动作
    pub is_snooze_only: bool,
}

/// 单轮调度扫描结果
#[derive(Debug, Default)]
pub struct TickEvaluation {
    pub due_tasks: Vec<DueExecution>,
    pub due_watches: Vec<Task>,
    pub expired_pending: Vec<Task>,
    pub missed_tasks: Vec<MissedReminderItem>,
    pub dirty: bool,
}

/// 评估所有任务在当前时间点 now 的状态变迁：常规到期、条件探针到期、24h 待确认过期与有效期归档
#[cfg(test)]
pub fn evaluate_tick(tasks: &mut [Task], now: DateTime<FixedOffset>) -> TickEvaluation {
    evaluate_tick_with_idle(tasks, now, false)
}

/// 带离座状态感知的调度扫描：支持 Interval 离座跳过与 AI 额度刷新休眠唤醒自动补通知
pub fn evaluate_tick_with_idle(
    tasks: &mut [Task],
    now: DateTime<FixedOffset>,
    user_afk_3m: bool,
) -> TickEvaluation {
    let mut out = TickEvaluation::default();

    for task in tasks.iter_mut() {
        // 1. 优先检查 snooze_until：单次任务首次执行后 enabled 已变为 false，仍允许用户点击“延后 10 分钟”
        if let Some(snooze_at) = task.state.snooze_until {
            if now >= snooze_at {
                task.state.snooze_until = None;
                task.state.last_run_at = Some(now);
                out.dirty = true;
                out.due_tasks.push(DueExecution {
                    task: task.clone(),
                    is_snooze_only: true,
                });
            }
        }

        // 2. 自动清理超过 24 小时未确认的 PendingConfirm 建议
        if task.status == TaskStatus::PendingConfirm {
            if let Some(created_at) = task.state.created_at {
                if now >= created_at + ChronoDuration::hours(24) {
                    task.status = TaskStatus::Expired;
                    task.enabled = false;
                    task.state.next_run_at = None;
                    out.dirty = true;
                    out.expired_pending.push(task.clone());
                }
            }
            continue;
        }

        if !task.enabled || task.status != TaskStatus::Active {
            continue;
        }

        // 3. V2 柔性条件监控：先检查 expires_at 保质期，再按 check_interval_hours 扫描到期探针
        if task.schedule.schedule_type == ScheduleType::Watch {
            if let Some(exp) = task.schedule.expires_at {
                if now >= exp {
                    task.status = TaskStatus::Expired;
                    task.enabled = false;
                    task.state.next_run_at = None;
                    out.dirty = true;
                    continue;
                }
            }

            let interval_h = i64::from(task.schedule.check_interval_hours.unwrap_or(12).clamp(1, 168));
            if task.state.next_run_at.is_none() {
                task.state.next_run_at = Some(now + ChronoDuration::hours(interval_h));
                out.dirty = true;
                continue;
            }

            if let Some(due_at) = task.state.next_run_at {
                if now >= due_at {
                    out.due_watches.push(task.clone());
                    // 先推迟下次巡检时间，防止异步探针耗时期间下一轮重复并发触发
                    task.state.next_run_at = Some(now + ChronoDuration::hours(interval_h));
                    out.dirty = true;
                }
            }
            continue;
        }

        // 4. 补充缺失的 next_run_at（或自愈清理已触发却仍残留在激活状态的 Once 任务，杜绝「下次 未排期」幽灵态）
        if task.state.next_run_at.is_none() {
            match task.schedule.schedule_type {
                ScheduleType::Once => {
                    if task.state.last_run_at.is_none() {
                        if let Some(run_at) = task.schedule.run_at {
                            task.state.next_run_at = Some(run_at);
                            out.dirty = true;
                        } else {
                            task.enabled = false;
                            task.state.paused = false;
                            out.dirty = true;
                            continue;
                        }
                    } else {
                        task.enabled = false;
                        task.state.paused = false;
                        out.dirty = true;
                        continue;
                    }
                }
                ScheduleType::Cron | ScheduleType::Interval => {
                    if let Ok(next) = compute_next_runs(&task.schedule, now, 1) {
                        if let Some(first) = next.into_iter().next() {
                            task.state.next_run_at = Some(first);
                            out.dirty = true;
                        }
                    }
                }
                ScheduleType::Watch => {}
            }
        }

        // 5. 检查常规调度到期及休眠/关机漏跑策略（判定阈值 > 60s）
        let Some(due_at) = task.state.next_run_at else {
            continue;
        };

        if now < due_at {
            continue;
        }

        let late_secs = (now - due_at).num_seconds();
        if task.schedule.schedule_type == ScheduleType::Interval
            && task.schedule.skip_when_afk
            && user_afk_3m
        {
            task.state.next_run_at = compute_next_runs(&task.schedule, now, 1)
                .ok()
                .and_then(|v| v.into_iter().next());
            out.dirty = true;
            continue;
        }

        let is_late_quota_wakeup = late_secs > 60
            && task.schedule.missed_policy == MissedPolicy::Skip
            && late_secs <= 12 * 3600
            && crate::models::infer_task_category(task) == crate::models::ReminderCategory::AiQuota;
        let should_execute = !(late_secs > 60 && task.schedule.missed_policy == MissedPolicy::Skip)
            || is_late_quota_wakeup;

        if should_execute {
            let mut exec_task = task.clone();
            if is_late_quota_wakeup {
                for act in &mut exec_task.actions {
                    if let Action::Notify { message, .. } = act {
                        if !message.contains("休眠期间已刷新可用") {
                            message.push_str("（休眠期间已刷新可用）");
                        }
                    }
                }
            }
            out.due_tasks.push(DueExecution {
                task: exec_task,
                is_snooze_only: false,
            });
            task.state.last_run_at = Some(now);
        } else if late_secs <= 7 * 86_400 {
            let source_url = task
                .actions
                .iter()
                .find_map(|a| match a {
                    Action::Open { target }
                        if target.starts_with("http://")
                            || target.starts_with("https://")
                            || target.starts_with("wemeet://")
                            || target.to_ascii_lowercase().ends_with(".exe") =>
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
            out.missed_tasks.push(MissedReminderItem {
                task_id: task.id.clone(),
                title: task.title.clone(),
                due_at,
                detected_at: now,
                schedule_type: task.schedule.schedule_type.clone(),
                reason_kind: "missed_sleep".to_string(),
                source_url,
            });
        }

        match task.schedule.schedule_type {
            ScheduleType::Once => {
                task.enabled = false;
                task.state.next_run_at = None;
                task.state.paused = false;
            }
            ScheduleType::Cron | ScheduleType::Interval | ScheduleType::Watch => {
                task.state.next_run_at = compute_next_runs(&task.schedule, now, 1)
                    .ok()
                    .and_then(|v| v.into_iter().next());
            }
        }
        out.dirty = true;
    }

    out
}

fn evaluate_and_commit(
    store: &dyn crate::storage::TaskRepository,
    mut evaluate: impl FnMut(&mut [Task]) -> TickEvaluation,
) -> Result<TickEvaluation, String> {
    let mut eval = TickEvaluation::default();
    store.mutate_tasks(&mut |tasks| {
        eval = evaluate(tasks);
        Ok(eval.dirty)
    })?;
    Ok(eval)
}

pub fn report_error(app: &AppHandle, reason: &str) {
    eprintln!("[提醒异常] {reason}");
    if let Err(e) = app.notification().builder().title("胶囊提醒 · 操作失败").body(reason).show() {
        eprintln!("[提醒异常] 系统通知失败: {e}");
    }
    if let Err(e) = app.emit("capsule://delivery-error", reason) {
        eprintln!("[提醒异常] 界面提示失败: {e}");
    }
}

fn run_single_tick(app: &AppHandle) -> Result<(), String> {
    let state = app.state::<AppState>();
    let now = Local::now().fixed_offset();
    let user_afk_3m = crate::sensors::ocr::get_input_idle_ms() >= 180_000;
    let eval = evaluate_and_commit(state.store.as_ref(), |tasks| evaluate_tick_with_idle(tasks, now, user_afk_3m))
        .map_err(|e| format!("任务调度已中止：{e}"))?;

    if !eval.expired_pending.is_empty() {
        let fatigue_cfg = state
            .config
            .read()
            .map(|c| c.fatigue.clone())
            .unwrap_or_default();
        for exp in &eval.expired_pending {
            let target = exp.condition.as_ref().map(|c| c.target.as_str());
            state.fatigue.record_ignored(&fatigue_cfg, exp.source, target);
        }
    }

    if !eval.missed_tasks.is_empty() {
        let storage_root = crate::current_storage_root(&state);
        if let Err(e) = state.missed_digest.record_items(&eval.missed_tasks, &storage_root) {
            report_error(app, &e);
        } else {
            let cnt = eval.missed_tasks.len();
            let preview_titles: Vec<&str> = eval
                .missed_tasks
                .iter()
                .take(3)
                .map(|m| m.title.as_str())
                .collect();
            let summary_msg = if cnt == 1 {
                format!("错过了提醒「{}」，展开胶囊可一键补提醒或延后", preview_titles[0])
            } else {
                format!(
                    "错过了 {cnt} 条提醒（{}），展开胶囊可一键处理",
                    preview_titles.join("、")
                )
            };
            if let Err(e) = state.history.append(&storage_root, "task_missed", "休眠错过提醒", &summary_msg, true) {
                eprintln!("[补报箱] 已入箱，历史记录写入失败：{e}");
            }
            for event in ["capsule://missed-updated", "capsule://history-updated"] {
                if let Err(e) = app.emit(event, ()) {
                    eprintln!("[补报箱] 刷新界面失败：{e}");
                }
            }
            if let Err(e) = app
                .notification()
                .builder()
                .title("Capsule Reminder · 错过提醒汇总")
                .body(&summary_msg)
                .show()
            {
                eprintln!("[scheduler] 发送错过提醒汇总通知失败: {e}");
            }
        }
    }

    if eval.dirty {
        if let Err(e) = app.emit("capsule://tasks-updated", ()) {
            eprintln!("[调度] 状态已写入，刷新任务列表失败：{e}");
        }
    }

    for due in eval.due_tasks {
        let app_clone = app.clone();
        tauri::async_runtime::spawn(async move {
            executor::execute_due_task(app_clone, due).await;
        });
    }

    for watch in eval.due_watches {
        let app_clone = app.clone();
        let watch_id = watch.id.clone();
        tauri::async_runtime::spawn(async move {
            if let Err(e) = crate::watcher::run_watch_probe(app_clone, watch_id, false).await {
                eprintln!("[scheduler] 条件探针巡检异常: {e}");
            }
        });
    }
    Ok(())
}

fn check_countdown_tick(app: &AppHandle) {
    let state = app.state::<AppState>();
    let storage_root = crate::current_storage_root(&state);
    let now = Local::now().fixed_offset();

    // 同一时刻到期的多个计时器在本轮处理完，避免每项多等一次唤醒。
    loop {
        match state.countdown.check_tick_transition(now, &storage_root) {
            Ok(Some(tr)) => notify_countdown(app, now, tr),
            Ok(None) => return,
            Err(e) => return report_error(app, &e),
        }
    }
}

fn notify_countdown(app: &AppHandle, now: DateTime<FixedOffset>, tr: crate::countdown::CountdownTickTransition) {
    let state = app.state::<AppState>();
    let storage_root = crate::current_storage_root(&state);
    let cd = tr.finished;

    let (notif_title, alert_title, msg, emit_cd) = if let Some(next_cd) = tr.next_auto_started {
        if let Some(focus_secs) = tr.completed_focus_secs {
            let mins = ((focus_secs + 59) / 60).max(1);
            let hist_detail = format!(
                "完成第 {} 个番茄专注（{mins} 分钟），自动进入短休 [secs={focus_secs}]",
                cd.completed_pomodoros
            );
            let _ = state
                .history
                .append(&storage_root, "focus_completed", &cd.title, &hist_detail, true);
            let _ = app.emit("capsule://history-updated", ());
            (
                "番茄专注完成！".to_string(),
                format!("番茄完成 · {}", cd.title),
                format!(
                    "「{}」第 {} 个番茄专注已完成，已自动进入 {} 分钟休息",
                    cd.title,
                    cd.completed_pomodoros,
                    ((next_cd.total_secs + 59) / 60).max(1)
                ),
                next_cd,
            )
        } else {
            let _ = state.history.append(
                &storage_root,
                "countdown",
                &cd.title,
                "番茄休息结束，自动开启下一轮专注",
                true,
            );
            let _ = app.emit("capsule://history-updated", ());
            (
                "休息结束，继续专注".to_string(),
                format!("开始专注 · {}", cd.title),
                format!("休息结束，已为您自动开启「{}」下一轮番茄专注", cd.title),
                next_cd,
            )
        }
    } else {
        let m = format!("倒计时「{}」（{} 秒）时间到", cd.title, cd.total_secs);
        let _ = state
            .history
            .append(&storage_root, "countdown", &cd.title, &m, true);
        let _ = app.emit("capsule://history-updated", ());
        (
            "倒计时结束".to_string(),
            format!("倒计时结束 · {}", cd.title),
            m,
            cd.clone(),
        )
    };

    if let Err(e) = app.emit("capsule://countdown-updated", &emit_cd) {
        eprintln!("[倒计时] 界面刷新失败：{e}");
    }
    let payload = AlertEventPayload {
        countdown_title: Some(cd.title.clone()),
        task_id: format!("__countdown__{}", cd.id),
        title: alert_title,
        message: msg.clone(),
        sound: true,
        triggered_at: now,
        provenance: None,
        source_url: None,
        user_idle: crate::sensors::ocr::get_input_idle_ms() >= 90_000,
        priority: crate::models::ReminderPriority::Normal,
        nag_repeat_secs: 0,
        nag_max_repeats: 0,
        primary_open_target: None,
        primary_open_label: None,
        has_companion_pending: false,
        group_id: None,
    };
    if let Err(e) = executor::deliver_alert(app, payload, ScheduleType::Once, &notif_title, false) {
        report_error(app, &e);
    }
}

pub(crate) fn earliest_task_due_at(tasks: &[Task]) -> Option<DateTime<FixedOffset>> {
    tasks.iter().flat_map(|t| {
        let due = match t.status {
            TaskStatus::PendingConfirm => t.state.created_at.map(|at| at + ChronoDuration::hours(24)),
            TaskStatus::Active if t.enabled && t.schedule.schedule_type == ScheduleType::Watch =>
                t.state.next_run_at.into_iter().chain(t.schedule.expires_at).min(),
            TaskStatus::Active if t.enabled => t.state.next_run_at,
            _ => None,
        };
        [t.state.snooze_until, due].into_iter().flatten()
    }).min()
}

/// 秒数显示由前端刷新，后端只等待任务、计时器或例行维护。
pub fn compute_next_scheduler_sleep(
    due: Option<DateTime<FixedOffset>>,
    timer: Option<DateTime<FixedOffset>>,
    now: DateTime<FixedOffset>,
    max_poll_secs: u64,
) -> Duration {
    let poll = max_poll_secs.clamp(1, 30) * 1000;
    let ms = [due, timer].into_iter().flatten()
        .map(|t| (t - now).num_milliseconds().max(200) as u64)
        .fold(poll, u64::min);
    Duration::from_millis(ms)
}

fn run_archive_maintenance(app: &AppHandle) {
    let state = app.state::<AppState>();
    let now = Local::now().fixed_offset();
    match state.store.archive_stale_tasks(now, 30) {
        Ok(count) if count > 0 => {
            eprintln!("[archive] 已自动归档 {count} 条超过 30 天的历史任务到 tasks_archive.json");
            let root = crate::current_storage_root(&state);
            let _ = state.history.append(
                &root,
                "task_archived",
                "历史任务自动归档",
                &format!("已自动归档 {count} 条超过 30 天的已完成/已忽略任务"),
                true,
            );
        }
        Ok(_) => {}
        Err(e) => eprintln!("[archive] 历史任务归档失败: {e}"),
    }
}

/// 离座归来回座检测器：捕捉「长时离座 >= threshold -> 重新活跃 < 20s」的瞬间，避免重复刷屏
#[derive(Debug, Default)]
pub struct AfkReturnTracker {
    peak_idle_ms: u64,
    last_notified_sig: String,
    last_notified_epoch_secs: u64,
}

impl AfkReturnTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset_peak(&mut self) {
        self.peak_idle_ms = 0;
    }

    pub fn observe(
        &mut self,
        idle_ms: u64,
        threshold_ms: u64,
        now_epoch_secs: u64,
        digest_sig: &str,
    ) -> Option<u64> {
        let eff_thresh = threshold_ms.max(60_000);
        if idle_ms > self.peak_idle_ms {
            self.peak_idle_ms = idle_ms;
        }
        if self.peak_idle_ms >= eff_thresh && idle_ms < 20_000 && idle_ms < self.peak_idle_ms {
            let away_mins = (self.peak_idle_ms / 60_000).max(1);
            self.peak_idle_ms = 0;
            if digest_sig.is_empty() {
                return None;
            }
            let cooldown_elapsed = now_epoch_secs.saturating_sub(self.last_notified_epoch_secs) >= 300;
            if digest_sig != self.last_notified_sig || cooldown_elapsed {
                self.last_notified_sig = digest_sig.to_string();
                self.last_notified_epoch_secs = now_epoch_secs;
                return Some(away_mins);
            }
        }
        None
    }
}

fn check_afk_return_digest(app: &AppHandle, tracker: &mut AfkReturnTracker) {
    let state = app.state::<AppState>();
    let (notify_cfg, is_floating, cur_mode) = {
        let cfg = state
            .config
            .read()
            .map(|c| (c.notify.clone(), c.ui.floating_mode))
            .unwrap_or_else(|_| (Default::default(), false));
        let mode = state.window.snapshot().mode;
        (cfg.0, cfg.1, mode)
    };
    if !notify_cfg.afk_return_digest_enabled {
        tracker.reset_peak();
        return;
    }

    let now = Local::now().fixed_offset();
    if notify_cfg.is_in_quiet_hours(now) {
        return;
    }
    if notify_cfg.defer_normal_in_fullscreen
        && crate::sensors::ocr::get_foreground_window_info()
            .is_some_and(|info| crate::sensors::ocr::is_window_fullscreen(info.hwnd))
    {
        return;
    }

    let items = state.missed_digest.list();
    let sig = items
        .iter()
        .map(|it| format!("{}:{}", it.task_id, it.detected_at.timestamp()))
        .collect::<Vec<_>>()
        .join("|");
    let idle_ms = crate::sensors::ocr::get_input_idle_ms();
    let threshold_ms = notify_cfg.afk_return_min_secs.clamp(60, 3600) * 1000;
    let now_epoch = now.timestamp().max(0) as u64;

    if let Some(away_mins) = tracker.observe(idle_ms, threshold_ms, now_epoch, &sig) {
        if !items.is_empty() {
            if cur_mode == "idle" && !is_floating {
                let _ = crate::apply_capsule_window_geometry_opts(app, "toast", None, Some(false));
            }
            let _ = app.emit(
                "capsule://afk-return-digest",
                crate::models::AfkReturnDigestPayload { items, away_mins },
            );
        }
    }
}

/// 启动后台事件驱动精准调度器（任务/配置/倒计时变更立刻重算最近唤醒点，实现 ±0.5s 准点触发）
pub fn spawn_scheduler(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        // 启动后先清理超 24h 的陈旧补报 & 归档 30 天历史任务，再立即执行一次漏跑扫描
        {
            let state = app.state::<AppState>();
            let root = crate::current_storage_root(&state);
            let now = Local::now().fixed_offset();
            if state.missed_digest.prune_expired(now, 24, &root) > 0 {
                let _ = app.emit("capsule://missed-updated", ());
            }
        }
        run_archive_maintenance(&app);
        check_countdown_tick(&app);
        let mut last_revision = 0;
        let mut last_error = None;
        let mut last_prune = std::time::Instant::now();
        let mut last_archive = std::time::Instant::now();
        let mut afk_tracker = AfkReturnTracker::new();
        let wake = {
            let state = app.state::<AppState>();
            state.scheduler_wake.clone()
        };

        loop {
            let state = app.state::<AppState>();
            let now = Local::now().fixed_offset();
            state.scheduler_heartbeat.store(now.timestamp_millis() as u64, std::sync::atomic::Ordering::Release);
            let poll = match state.config.read() {
                Ok(cfg) => cfg.system.poll_interval_secs,
                Err(_) => return report_error(&app, "调度器无法读取轮询间隔"),
            };
            let timer = match state.countdown.next_end() {
                Ok(end) => end,
                Err(e) => return report_error(&app, &e),
            };
            let mut due = None;
            match state.store.schedule_cache() {
                Ok(cache) => {
                    let changed = last_revision != cache.revision;
                    last_revision = cache.revision;
                    due = cache.earliest_due_at;
                    if changed || due.is_some_and(|t| t <= now) {
                        match run_single_tick(&app) {
                            Ok(()) => {
                                last_error = None;
                                // 提交后需要获取下一次到期时间。
                                continue;
                            }
                            Err(e) => {
                                if last_error.as_ref() != Some(&e) { report_error(&app, &e); }
                                last_error = Some(e);
                                due = None;
                            }
                        }
                    }
                }
                Err(e) => {
                    if last_error.as_ref() != Some(&e) { report_error(&app, &e); }
                    last_error = Some(e);
                }
            }
            let sleep_dur = compute_next_scheduler_sleep(due, timer, now, poll);
            tokio::select! {
                _ = tokio::time::sleep(sleep_dur) => (),
                _ = wake.notified() => (),
            }
            let now_after = Local::now().fixed_offset();
            if timer.is_some_and(|t| t <= now_after) {
                check_countdown_tick(&app);
            }
            check_afk_return_digest(&app, &mut afk_tracker);

            if last_prune.elapsed() >= Duration::from_secs(3600) {
                last_revision = 0;
                last_prune = std::time::Instant::now();
                let state = app.state::<AppState>();
                let root = crate::current_storage_root(&state);
                if state.missed_digest.prune_expired(now_after, 24, &root) > 0 {
                    let _ = app.emit("capsule://missed-updated", ());
                }
            }

            if last_archive.elapsed() >= Duration::from_secs(86_400) {
                last_archive = std::time::Instant::now();
                run_archive_maintenance(&app);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{Action, Schedule, TaskSource, TaskState, TaskStatus};

    fn dt(s: &str) -> DateTime<FixedOffset> {
        DateTime::parse_from_rfc3339(s).unwrap()
    }

    fn make_once_task(run_at: &str, policy: MissedPolicy) -> Task {
        let t = dt(run_at);
        Task {
            id: "once-1".to_string(),
            title: "单次测试".to_string(),
            enabled: true,
            source: TaskSource::Manual,
            status: TaskStatus::Active,
            fingerprint: None,
            schedule: Schedule {
                schedule_type: ScheduleType::Once,
                expr: None,
                run_at: Some(t),
                timezone: "local".to_string(),
                missed_policy: policy,
                check_interval_hours: None,
                expires_at: None,
                cooldown_hours: None,
                holiday_mode: Default::default(),
                ..Default::default()
            },
            condition: None,
            actions: vec![Action::Notify {
                message: "到点了".to_string(),
                sound: true,
            }],
            state: TaskState {
                created_at: Some(dt("2026-11-19T08:00:00+08:00")),
                last_run_at: None,
                next_run_at: Some(t),
                snooze_until: None,
                paused: false,
            },
            suggest_reason: None,
            category: None,
            companion_run_at: None,
            group_id: None,
            quota_brand_key: None,
            needs_time_clarification: false,
            priority: None,
            provenance: None,
        }
    }

    #[test]
    fn tick_does_not_lose_concurrent_insert() {
        use crate::storage::{JsonTaskStore, TaskRepository};
        use std::sync::{mpsc, Arc};
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let store = Arc::new(JsonTaskStore::new(&root));
        let task = make_once_task("2026-11-24T10:00:00+08:00", MissedPolicy::Skip);
        let now = task.state.next_run_at.unwrap();
        store.upsert_task(task.clone()).unwrap();
        let (tx, rx) = mpsc::channel();
        let (done, wait) = mpsc::channel();
        let other = store.clone();
        let writer = std::thread::spawn(move || {
            rx.recv().unwrap();
            let mut extra = task;
            extra.id = "extra".into();
            other.upsert_task(extra).unwrap();
            done.send(()).unwrap();
        });
        evaluate_and_commit(store.as_ref(), |tasks| {
            tx.send(()).unwrap();
            // 旧流程能在写回前插入，新流程写线程必须等到提交后才解锁。
            match wait.recv_timeout(Duration::from_millis(150)) {
                Ok(()) | Err(mpsc::RecvTimeoutError::Timeout) => (),
                Err(e) => panic!("{e}"),
            }
            evaluate_tick(tasks, now)
        }).unwrap();
        writer.join().unwrap();
        let list = store.list_tasks().unwrap();
        std::fs::remove_dir_all(root).unwrap();
        assert!(list.iter().any(|t| t.id == "extra"));
        assert!(!list.iter().find(|t| t.id == "once-1").unwrap().enabled);
    }

    #[test]
    fn tick_write_failure_blocks_all_dispatch() {
        use crate::storage::{JsonTaskStore, TaskRepository};
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let store = JsonTaskStore::new(&root);
        let task = make_once_task("2026-11-24T10:00:00+08:00", MissedPolicy::Skip);
        let now = task.state.next_run_at.unwrap();
        store.upsert_task(task.clone()).unwrap();
        let mut calls = 0;
        let result = evaluate_and_commit(&store, |tasks| {
            // 仅在临时测试目录制造同名目录阻止文件替换。
            std::fs::rename(root.join("tasks.json"),root.join("original.json")).unwrap();
            std::fs::create_dir(root.join("tasks.json")).unwrap();
            let mut eval = evaluate_tick(tasks, now);
            eval.due_watches.push(task.clone());
            eval
        }).map(|eval| calls += eval.due_tasks.len() + eval.due_watches.len());
        std::fs::remove_dir_all(root).unwrap();
        assert_eq!(calls, 0);
        assert!(result.is_err());
    }

    fn make_cron_task(expr: &str, next_run: &str, policy: MissedPolicy) -> Task {
        Task {
            id: "cron-1".to_string(),
            title: "循环测试".to_string(),
            enabled: true,
            source: TaskSource::Manual,
            status: TaskStatus::Active,
            fingerprint: None,
            schedule: Schedule {
                schedule_type: ScheduleType::Cron,
                expr: Some(expr.to_string()),
                run_at: None,
                timezone: "+08:00".to_string(),
                missed_policy: policy,
                check_interval_hours: None,
                expires_at: None,
                cooldown_hours: None,
                holiday_mode: Default::default(),
                ..Default::default()
            },
            condition: None,
            actions: vec![Action::Notify {
                message: "循环提醒".to_string(),
                sound: true,
            }],
            state: TaskState {
                created_at: Some(dt("2026-11-19T08:00:00+08:00")),
                last_run_at: None,
                next_run_at: Some(dt(next_run)),
                snooze_until: None,
                paused: false,
            },
            suggest_reason: None,
            category: None,
            companion_run_at: None,
            group_id: None,
            quota_brand_key: None,
            needs_time_clarification: false,
            priority: None,
            provenance: None,
        }
    }

    #[test]
    fn on_time_once_executes_and_disables() {
        let mut tasks = vec![make_once_task("2026-11-19T14:00:00+08:00", MissedPolicy::Skip)];
        let now = dt("2026-11-19T14:00:15+08:00");
        let eval = evaluate_tick(&mut tasks, now);

        assert!(eval.dirty);
        assert_eq!(eval.due_tasks.len(), 1);
        assert!(!eval.due_tasks[0].is_snooze_only);
        assert!(!tasks[0].enabled);
        assert_eq!(tasks[0].state.last_run_at, Some(now));
        assert!(tasks[0].state.next_run_at.is_none());
    }

    #[test]
    fn missed_skip_does_not_execute_but_advances_cron() {
        let mut tasks = vec![make_cron_task(
            "0 20 * * 1-5",
            "2026-11-19T20:00:00+08:00",
            MissedPolicy::Skip,
        )];
        // 晚于预定时间 3 分钟（> 60s）
        let now = dt("2026-11-19T20:03:00+08:00");
        let eval = evaluate_tick(&mut tasks, now);

        assert!(eval.dirty);
        assert!(eval.due_tasks.is_empty());
        assert!(tasks[0].state.last_run_at.is_none());
        assert!(tasks[0].state.next_run_at.unwrap() > now);
    }

    #[test]
    fn missed_catch_up_once_executes_and_updates_next() {
        let mut tasks = vec![make_cron_task(
            "0 20 * * 1-5",
            "2026-11-19T20:00:00+08:00",
            MissedPolicy::CatchUpOnce,
        )];
        let now = dt("2026-11-19T20:15:00+08:00");
        let eval = evaluate_tick(&mut tasks, now);

        assert!(eval.dirty);
        assert_eq!(eval.due_tasks.len(), 1);
        assert_eq!(tasks[0].state.last_run_at, Some(now));
        assert!(tasks[0].state.next_run_at.unwrap() > now);
    }

    #[test]
    fn snoozed_once_task_triggers_even_when_disabled() {
        let mut task = make_once_task("2026-11-19T14:00:00+08:00", MissedPolicy::Skip);
        task.enabled = false;
        task.state.next_run_at = None;
        task.state.snooze_until = Some(dt("2026-11-19T14:10:00+08:00"));

        let mut tasks = vec![task];
        let now = dt("2026-11-19T14:10:05+08:00");
        let eval = evaluate_tick(&mut tasks, now);

        assert!(eval.dirty);
        assert_eq!(eval.due_tasks.len(), 1);
        assert!(eval.due_tasks[0].is_snooze_only);
        assert!(tasks[0].state.snooze_until.is_none());
    }

    #[test]
    fn watch_due_advances_and_pending_or_expired_tasks_archive() {
        use crate::models::{ProbeType, TriggerMode, WatchCondition};

        let now = dt("2026-11-20T12:00:00+08:00");
        let active_watch = Task {
            id: "w-1".to_string(),
            title: "到期监控".to_string(),
            enabled: true,
            source: TaskSource::PassiveHarness,
            status: TaskStatus::Active,
            fingerprint: None,
            schedule: Schedule {
                schedule_type: ScheduleType::Watch,
                expr: None,
                run_at: None,
                timezone: "local".to_string(),
                missed_policy: MissedPolicy::Skip,
                check_interval_hours: Some(6),
                expires_at: Some(now + ChronoDuration::days(10)),
                cooldown_hours: Some(24),
                holiday_mode: Default::default(),
                ..Default::default()
            },
            condition: Some(WatchCondition {
                probe_type: ProbeType::UrlFetch,
                target: "https://example.com".to_string(),
                rule: "开售".to_string(),
                keywords: vec![],
                trigger_mode: TriggerMode::OneShot,
                ..Default::default()
            }),
            actions: vec![Action::Notify {
                message: "ok".to_string(),
                sound: true,
            }],
            state: TaskState {
                created_at: Some(now - ChronoDuration::hours(6)),
                next_run_at: Some(now - ChronoDuration::minutes(1)),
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

        let mut stale_pending = active_watch.clone();
        stale_pending.id = "p-old".to_string();
        stale_pending.status = TaskStatus::PendingConfirm;
        stale_pending.state.created_at = Some(now - ChronoDuration::hours(25));

        let mut expired_watch = active_watch.clone();
        expired_watch.id = "w-exp".to_string();
        expired_watch.schedule.expires_at = Some(now - ChronoDuration::minutes(5));

        let mut tasks = vec![active_watch, stale_pending, expired_watch];
        let eval = evaluate_tick(&mut tasks, now);

        assert!(eval.dirty);
        assert_eq!(eval.due_watches.len(), 1);
        assert_eq!(eval.due_watches[0].id, "w-1");
        assert_eq!(
            tasks[0].state.next_run_at,
            Some(now + ChronoDuration::hours(6))
        );

        assert_eq!(eval.expired_pending.len(), 1);
        assert_eq!(tasks[1].status, TaskStatus::Expired);
        assert!(!tasks[1].enabled);

        assert_eq!(tasks[2].status, TaskStatus::Expired);
        assert!(!tasks[2].enabled);
        assert!(tasks[2].state.next_run_at.is_none());
    }

    #[test]
    fn stale_once_without_next_run_self_heals_instead_of_unscheduled() {
        let now = dt("2026-11-22T20:00:00+08:00");
        // 1. 已运行过但遗留 enabled=true, next_run_at=None 的 Once 任务 -> 自动停用消除「未排期」
        let mut stale_ran = make_once_task("2026-11-21T19:01:00+08:00", MissedPolicy::Skip);
        stale_ran.state.last_run_at = Some(dt("2026-11-21T19:01:05+08:00"));
        stale_ran.state.next_run_at = None;

        // 2. 从未运行过、时间已过超过 60s、missed_policy=Skip、next_run_at=None -> 补写后立即跳过并停用
        let mut stale_missed = make_once_task("2026-11-21T19:01:00+08:00", MissedPolicy::Skip);
        stale_missed.state.next_run_at = None;

        let mut tasks = vec![stale_ran, stale_missed];
        let eval = evaluate_tick(&mut tasks, now);
        assert!(eval.dirty);
        assert!(eval.due_tasks.is_empty());
        assert!(!tasks[0].enabled);
        assert!(!tasks[1].enabled);
        assert!(tasks[1].state.next_run_at.is_none());
        assert_eq!(eval.missed_tasks.len(), 1, "Skip 超过 60s 的 Once 任务应进入补报列表");
        assert_eq!(eval.missed_tasks[0].task_id, "once-1");
        assert_eq!(eval.missed_tasks[0].reason_kind, "missed_sleep");
    }

    #[test]
    fn pending_alert_survives_clear_expiry_and_failed_ack() {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let now = dt("2026-11-24T10:00:00+08:00");
        let mgr = MissedDigestManager::new();
        mgr.record_items(&[MissedReminderItem {
            task_id: "重启".into(), title: "待确认".into(), due_at: now, detected_at: now,
            schedule_type: ScheduleType::Once, reason_kind: "awaiting_ack".into(), source_url: None,
        }], &root).unwrap();
        assert_eq!(mgr.dismiss(None, &root).unwrap(), 0);
        assert_eq!(mgr.prune_expired(now + ChronoDuration::days(2), 24, &root), 0);
        let recovered = MissedDigestManager::load_from_dir(&root).unwrap();
        let path = MissedDigestManager::cache_file(&root);
        std::fs::rename(&path, root.join("saved.json")).unwrap();
        std::fs::create_dir(&path).unwrap();
        assert!(recovered.dismiss(Some("重启"), &root).is_err());
        assert_eq!(recovered.list()[0].reason_kind, "unconfirmed");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn missed_digest_manager_persists_dedups_and_dismisses() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("capsule_missed_{nanos}"));
        std::fs::create_dir_all(&root).unwrap();

        let now = dt("2026-11-24T10:00:00+08:00");
        let mgr = MissedDigestManager::new();
        mgr.record_items(
            &[
                MissedReminderItem {
                    task_id: "t1".to_string(),
                    title: "错过任务1".to_string(),
                    due_at: now - ChronoDuration::minutes(10),
                    detected_at: now,
                    schedule_type: ScheduleType::Once,
                    reason_kind: "missed_sleep".to_string(),
                    source_url: None,
                },
                MissedReminderItem {
                    task_id: "t2".to_string(),
                    title: "离座未读2".to_string(),
                    due_at: now - ChronoDuration::minutes(2),
                    detected_at: now,
                    schedule_type: ScheduleType::Cron,
                    reason_kind: "afk_unread".to_string(),
                    source_url: Some("https://example.com".to_string()),
                },
            ],
            &root,
        ).unwrap();
        // 重复记录相同 task_id 去重更新
        mgr.record_items(
            &[MissedReminderItem {
                task_id: "t1".to_string(),
                title: "错过任务1-更新".to_string(),
                due_at: now - ChronoDuration::minutes(5),
                detected_at: now,
                schedule_type: ScheduleType::Once,
                reason_kind: "missed_sleep".to_string(),
                source_url: None,
            }],
            &root,
        ).unwrap();

        let reloaded = MissedDigestManager::load_from_dir(&root).unwrap();
        let list = reloaded.list();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].task_id, "t1");
        assert_eq!(list[0].title, "错过任务1-更新");

        assert_eq!(reloaded.dismiss(Some("t1"), &root).unwrap(), 1);
        assert_eq!(reloaded.list().len(), 1);
        assert_eq!(reloaded.dismiss(None, &root).unwrap(), 1);
        assert!(reloaded.list().is_empty());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn afk_skips_wellness_interval_without_missing_and_ai_quota_wakes_within_12h() {
        let now = dt("2026-11-24T10:30:00+08:00");
        let mut interval_task = Task {
            id: "int-1".to_string(),
            title: "喝水".to_string(),
            enabled: true,
            source: TaskSource::Manual,
            status: TaskStatus::Active,
            fingerprint: None,
            schedule: Schedule {
                schedule_type: ScheduleType::Interval,
                expr: None,
                run_at: None,
                timezone: "local".to_string(),
                missed_policy: MissedPolicy::Skip,
                interval_minutes: Some(60),
                active_start_hhmm: Some("09:00".to_string()),
                active_end_hhmm: Some("18:00".to_string()),
                skip_when_afk: true,
                ..Default::default()
            },
            condition: None,
            actions: vec![Action::Notify {
                message: "喝水".to_string(),
                sound: true,
            }],
            state: TaskState {
                next_run_at: Some(dt("2026-11-24T10:00:00+08:00")),
                ..Default::default()
            },
            suggest_reason: None,
            category: Some(crate::models::ReminderCategory::RecurringCheckin),
            companion_run_at: None,
            group_id: None,
            quota_brand_key: None,
            needs_time_clarification: false,
            priority: None,
            provenance: None,
        };

        let mut quota_task = make_once_task("2026-11-24T08:00:00+08:00", MissedPolicy::Skip);
        quota_task.id = "q-1".to_string();
        quota_task.title = "Claude 额度刷新".to_string();
        quota_task.category = Some(crate::models::ReminderCategory::AiQuota);

        let mut tasks = vec![interval_task.clone(), quota_task];
        let eval = evaluate_tick_with_idle(&mut tasks, now, true);

        // 喝水因离座被静默跳过且推进下一次排期；AI 额度虽然迟到 2.5h (<12h) 且 Skip，仍转为唤醒自动补报
        assert!(eval.dirty);
        assert!(eval.missed_tasks.is_empty());
        assert_eq!(eval.due_tasks.len(), 1);
        assert_eq!(eval.due_tasks[0].task.id, "q-1");
        assert!(matches!(
            &eval.due_tasks[0].task.actions[0],
            Action::Notify { message, .. } if message.contains("休眠期间已刷新可用")
        ));
        assert!(tasks[0].state.next_run_at.unwrap() > now);

        // 非离座状态下同一间隔任务按时触发
        interval_task.state.next_run_at = Some(dt("2026-11-24T10:30:00+08:00"));
        let mut active_list = vec![interval_task];
        let eval_active = evaluate_tick_with_idle(&mut active_list, now, false);
        assert_eq!(eval_active.due_tasks.len(), 1);
    }

    #[test]
    fn scheduler_sleep_targets_nearest_due_and_prune_expired_clears_24h_items() {
        let now = dt("2026-11-24T10:00:00+08:00");
        let t = make_once_task("2026-11-24T10:00:03+08:00", MissedPolicy::Skip);
        let dur = compute_next_scheduler_sleep(earliest_task_due_at(&[t]), None, now, 15);
        assert_eq!(dur, Duration::from_secs(3));

        let cd_dur = compute_next_scheduler_sleep(None, Some(now + ChronoDuration::seconds(40)), now, 15);
        assert_eq!(cd_dur, Duration::from_secs(15));

        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("capsule_prune_{nanos}"));
        std::fs::create_dir_all(&root).unwrap();
        let mgr = MissedDigestManager::new();
        mgr.record_items(
            &[
                MissedReminderItem {
                    task_id: "old".to_string(),
                    title: "25小时前".to_string(),
                    due_at: now - ChronoDuration::hours(25),
                    detected_at: now - ChronoDuration::hours(25),
                    schedule_type: ScheduleType::Once,
                    reason_kind: "missed_sleep".to_string(),
                    source_url: None,
                },
                MissedReminderItem {
                    task_id: "fresh".to_string(),
                    title: "2小时前".to_string(),
                    due_at: now - ChronoDuration::hours(2),
                    detected_at: now - ChronoDuration::hours(2),
                    schedule_type: ScheduleType::Once,
                    reason_kind: "quiet_hours_deferred".to_string(),
                    source_url: None,
                },
            ],
            &root,
        ).unwrap();
        assert_eq!(mgr.prune_expired(now, 24, &root), 1);
        let left = mgr.list();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].task_id, "fresh");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn afk_return_tracker_triggers_once_on_return_after_threshold() {
        let mut tracker = AfkReturnTracker::new();
        // 短离座 (< 5m) 回座不触发
        assert!(tracker.observe(120_000, 300_000, 1000, "t1:100").is_none());
        assert!(tracker.observe(500, 300_000, 1010, "t1:100").is_none());

        // 长离座 (>= 5m) -> 回到电脑前 idle < 20s 触发一次
        assert!(tracker.observe(360_000, 300_000, 2000, "t1:100|t2:200").is_none());
        let mins = tracker.observe(800, 300_000, 2005, "t1:100|t2:200").expect("应触发回座汇总");
        assert_eq!(mins, 6);

        // 连续活跃期不重复触发
        assert!(tracker.observe(200, 300_000, 2010, "t1:100|t2:200").is_none());

        // 冷却期内即使再次短离座也不重复刷同条
        assert!(tracker.observe(310_000, 300_000, 2050, "t1:100|t2:200").is_none());
        assert!(tracker.observe(300, 300_000, 2060, "t1:100|t2:200").is_none());

        // 有新补报条目变化则允许重新提示
        assert!(tracker.observe(310_000, 300_000, 2100, "t1:100|t2:200|t3:300").is_none());
        assert_eq!(
            tracker.observe(300, 300_000, 2110, "t1:100|t2:200|t3:300"),
            Some(5)
        );
    }
}
