use crate::models::{compute_task_fingerprint, sha256_hex, ScreenScanResult, TaskSource};
use crate::sensors::clipboard::prefilter_intent_with_extras;
use crate::sensors::ocr::{
    capture_window_and_ocr_with_margins, get_foreground_window_info, get_input_idle_ms,
    is_browser_process, is_chat_process, is_window_fullscreen, try_extract_browser_meta,
    ForegroundWindowInfo,
};
use chrono::Local;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

/// 检查窗口标题是否命中隐私敏感黑名单（命中则绝不截屏）
pub fn is_title_privacy_blocked(title: &str, ignored_titles: &[String]) -> bool {
    let lower = title.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return true;
    }
    ignored_titles.iter().any(|kw| {
        let needle = kw.trim().to_ascii_lowercase();
        !needle.is_empty() && lower.contains(&needle)
    })
}

/// 综合判断前台窗口是否允许进行无感识屏：支持白名单/黑名单双模式，始终强校验隐私标题黑名单
pub fn is_window_allowed(
    info: &ForegroundWindowInfo,
    filter_mode: &str,
    target_apps: &[String],
    excluded_apps: &[String],
    ignored_titles: &[String],
) -> bool {
    if is_title_privacy_blocked(&info.title, ignored_titles) {
        return false;
    }
    let proc_lower = info.process_name.trim().to_ascii_lowercase();
    if proc_lower.is_empty() {
        return false;
    }
    if filter_mode.trim().eq_ignore_ascii_case("blacklist") {
        // 黑名单模式下，桌面系统壳和用户指定的排除列表不扫描，其余软件全放行
        let is_shell = matches!(
            proc_lower.as_str(),
            "shellexperiencehost.exe"
                | "searchhost.exe"
                | "startmenuexperiencehost.exe"
                | "textinputhost.exe"
                | "lockapp.exe"
        );
        if is_shell {
            return false;
        }
        return !excluded_apps
            .iter()
            .any(|app| app.trim().eq_ignore_ascii_case(&proc_lower));
    }
    target_apps
        .iter()
        .any(|app| app.trim().eq_ignore_ascii_case(&proc_lower))
}

type ScreenConfigSnapshot = (
    crate::config::SensorsConfig,
    bool,
    crate::config::LlmConfig,
    crate::config::FatigueConfig,
    u32,
);

fn read_screen_cfg(app: &AppHandle) -> Option<ScreenConfigSnapshot> {
    let state = app.state::<crate::AppState>();
    let cfg = state.config.read().ok()?;
    Some((
        cfg.sensors.clone(),
        cfg.fatigue.dnd_mode,
        cfg.llm.clone(),
        cfg.fatigue.clone(),
        cfg.watcher.default_check_interval_hours,
    ))
}

/// 在停留满足 dwell_secs 后，仅要求最近极短时间内无连续输入即可抓取，避免轻晃鼠标拖慢触发
pub fn screen_input_settle_ms(dwell_secs: u64) -> u64 {
    dwell_secs.saturating_mul(100).clamp(150, 250)
}

/// 判断前台窗口标题是否命中高信号快车道（用量/额度/商品详情/AI站点/活动抢购/聊天会议等）
pub fn is_high_signal_window_title(title: &str) -> bool {
    let lower = title.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return false;
    }
    const FAST_HINTS: &[&str] = &[
        "用量",
        "限额",
        "配额",
        "额度",
        "usage",
        "quota",
        "limits",
        "ai studio",
        "gemini",
        "claude",
        "chatgpt",
        "antigravity",
        "京东",
        "天猫",
        "淘宝",
        "活动",
        "抢购",
        "秒杀",
        "开售",
        "周年",
        "福利",
        "会议",
        "discord",
        "微信",
        "qq",
        "钉钉",
        "飞书",
    ];
    FAST_HINTS.iter().any(|kw| lower.contains(kw))
}

/// 根据桌面进程名识别所属 AI 客户端名称（用于在窗口标题省略客户端名时补充宿主上下文）。
pub fn desktop_ai_client_display_name(process_name: &str) -> Option<&'static str> {
    let lower = process_name.trim().to_ascii_lowercase();
    let stem = lower.strip_suffix(".exe").unwrap_or(&lower);
    match stem {
        "antigravity" | "antigravity-ide" => Some("Antigravity"),
        "cursor" => Some("Cursor"),
        "windsurf" => Some("Windsurf"),
        "trae" => Some("Trae"),
        "claude" => Some("Claude"),
        "chatgpt" => Some("ChatGPT"),
        _ => None,
    }
}

/// 若窗口标题未包含宿主 AI 客户端名称，则附加进程识别到的客户端名称以隔离网页端同名模型页。
pub fn enrich_window_title_with_process(title: &str, process_name: &str) -> String {
    let trimmed = title.trim();
    match desktop_ai_client_display_name(process_name) {
        Some(client) => {
            if trimmed.is_empty() {
                client.to_string()
            } else if trimmed
                .to_ascii_lowercase()
                .contains(&client.to_ascii_lowercase())
            {
                trimmed.to_string()
            } else {
                format!("{trimmed} - {client}")
            }
        }
        None => trimmed.to_string(),
    }
}

/// 仅对桌面 AI 客户端或聊天/会议软件附加本地进程一键唤醒动作（排除浏览器、办公文档等）
pub fn should_attach_desktop_wakeup(process_name: &str) -> bool {
    desktop_ai_client_display_name(process_name).is_some() || is_chat_process(process_name)
}

fn attach_desktop_wakeup_if_needed(
    task: &mut crate::models::Task,
    win: &ForegroundWindowInfo,
    effective_url: Option<&str>,
) {
    if effective_url.is_some() || !should_attach_desktop_wakeup(&win.process_name) {
        return;
    }
    let Some(ref exe_path) = win.process_path else {
        return;
    };
    let trimmed = exe_path.trim();
    if trimmed.is_empty()
        || task
            .actions
            .iter()
            .any(|a| matches!(a, crate::models::Action::Open { .. }))
    {
        return;
    }
    task.actions.push(crate::models::Action::Open {
        target: trimmed.to_string(),
    });
}

/// 判定焦点窗口或标签页标题是否发生切换（同浏览器窗口切换 Tab 也会视为新视图）
pub fn is_new_focus_view(prev_hwnd: isize, prev_title: &str, cur: &ForegroundWindowInfo) -> bool {
    cur.hwnd != prev_hwnd || cur.title.trim() != prev_title.trim()
}

/// P2 自适应识屏轮询间隔：
/// 1) 键鼠离席 >= 30s -> 2000ms；
/// 2) 离席 >= 15s 或同一稳定窗口已扫描完毕等待最小复扫间隔 -> 1000ms；
/// 3) 切窗/活跃操作期 -> 200ms 快车道响应。
pub fn compute_screen_poll_interval_ms(
    has_fresh_focus: bool,
    idle_ms: u64,
    already_scanned_stable: bool,
) -> u64 {
    if idle_ms >= 30_000 {
        2000
    } else if idle_ms >= 15_000 || (already_scanned_stable && !has_fresh_focus) {
        1000
    } else {
        200
    }
}

#[allow(clippy::too_many_arguments)]
async fn process_ocr_text_to_suggestion(
    app: &AppHandle,
    win: &ForegroundWindowInfo,
    ocr_text: &str,
    sensors_cfg: &crate::config::SensorsConfig,
    llm_cfg: &crate::config::LlmConfig,
    fatigue_cfg: &crate::config::FatigueConfig,
    default_interval_h: u32,
    bypass_budget: bool,
    pre_browser_url: Option<String>,
) -> ScreenScanResult {
    let snippet: String = ocr_text.chars().take(120).collect();
    let ocr_chars = ocr_text.chars().count();

    // 复用抓取阶段已通过浅层 UIA 获取的地址栏 URL，避免重复跨进程遍历
    let browser_url = pre_browser_url;

    if sensors_cfg.is_source_blocked_by_rules(
        browser_url.as_deref(),
        Some(&win.title),
        Some(&win.process_name),
    ) {
        return ScreenScanResult {
            window_title: win.title.clone(),
            process_name: win.process_name.clone(),
            ocr_chars,
            snippet,
            matched_reason: None,
            url: browser_url,
            suggested: false,
            status_reason: "source_blocked".to_string(),
            task_title: None,
            extra_count: 0,
        };
    }

    let Some(signal) = prefilter_intent_with_extras(
        ocr_text,
        Some(&win.title),
        browser_url.as_deref(),
        &sensors_cfg.ignored_keywords,
        &sensors_cfg.screen_extra_keywords,
        6000,
        true,
    ) else {
        return ScreenScanResult {
            window_title: win.title.clone(),
            process_name: win.process_name.clone(),
            ocr_chars,
            snippet,
            matched_reason: None,
            url: browser_url,
            suggested: false,
            status_reason: "prefilter_skipped".to_string(),
            task_title: None,
            extra_count: 0,
        };
    };

    let effective_url = browser_url.or_else(|| signal.url.clone());
    let enriched_title = enrich_window_title_with_process(&win.title, &win.process_name);
    let page_title_arg = if enriched_title.is_empty() {
        None
    } else {
        Some(enriched_title.as_str())
    };
    let bucket_target = crate::fatigue::derive_bucket_target(
        effective_url.as_deref(),
        page_title_arg,
    );

    let now = Local::now().fixed_offset();
    let pre_fp = if crate::ingest_server::is_usage_or_quota_url(effective_url.as_deref()) {
        String::new()
    } else {
        compute_task_fingerprint(&signal.text, effective_url.as_deref())
    };
    let fatigue_engine = {
        let state = app.state::<crate::AppState>();
        if let Err(block_reason) = state.fatigue.check_can_suggest(
            fatigue_cfg,
            TaskSource::PassiveScreen,
            bucket_target.as_deref(),
            &pre_fp,
            now,
        ) {
            return ScreenScanResult {
                window_title: win.title.clone(),
                process_name: win.process_name.clone(),
                ocr_chars,
                snippet,
                matched_reason: Some(signal.matched_reason),
                url: effective_url,
                suggested: false,
                status_reason: block_reason.to_string(),
                task_title: None,
                extra_count: 0,
            };
        }
        state.fatigue.clone()
    };

    let lead_minutes = sensors_cfg.screen_lead_minutes.clamp(0, 60);
    match crate::llm::evaluate_passive_intent_guarded(
        llm_cfg,
        sensors_cfg,
        &fatigue_engine,
        TaskSource::PassiveScreen,
        &signal.text,
        effective_url.as_deref(),
        page_title_arg,
        default_interval_h,
        lead_minutes,
        now,
        bypass_budget,
    )
    .await
    {
        Ok(outcome) if outcome.worth_watching => {
            if let Some(mut task) = outcome.task {
                attach_desktop_wakeup_if_needed(&mut task, win, effective_url.as_deref());
                let candidate_title = task.title.clone();
                match crate::ingest_server::submit_candidate_from_app_with_opts(
                    app,
                    task,
                    outcome.reason,
                    outcome.force_pending_confirm,
                ) {
                    Ok(sub) => {
                        let mut extra_count = sub.extra_tasks.len();
                        for mut extra_t in outcome.extra_tasks {
                            attach_desktop_wakeup_if_needed(
                                &mut extra_t,
                                win,
                                effective_url.as_deref(),
                            );
                            let extra_reason = extra_t
                                .suggest_reason
                                .clone()
                                .unwrap_or_else(|| "多子池额度补充提醒".to_string());
                            if let Ok(esub) =
                                crate::ingest_server::submit_candidate_from_app_with_opts(
                                    app,
                                    extra_t,
                                    extra_reason,
                                    outcome.force_pending_confirm,
                                )
                            {
                                if esub.accepted {
                                    extra_count += 1;
                                }
                            }
                        }
                        ScreenScanResult {
                            window_title: win.title.clone(),
                            process_name: win.process_name.clone(),
                            ocr_chars,
                            snippet,
                            matched_reason: Some(signal.matched_reason),
                            url: effective_url,
                            suggested: sub.accepted,
                            status_reason: sub.status_reason,
                            task_title: sub.task.map(|t| t.title).or(Some(candidate_title)),
                            extra_count,
                        }
                    }
                    Err(e) => ScreenScanResult {
                        window_title: win.title.clone(),
                        process_name: win.process_name.clone(),
                        ocr_chars,
                        snippet,
                        matched_reason: Some(signal.matched_reason),
                        url: effective_url,
                        suggested: false,
                        status_reason: format!("submit_error: {e}"),
                        task_title: None,
                        extra_count: 0,
                    },
                }
            } else {
                ScreenScanResult {
                    window_title: win.title.clone(),
                    process_name: win.process_name.clone(),
                    ocr_chars,
                    snippet,
                    matched_reason: Some(signal.matched_reason),
                    url: effective_url,
                    suggested: false,
                    status_reason: "low_intent".to_string(),
                    task_title: None,
                    extra_count: 0,
                }
            }
        }
        Ok(outcome) => ScreenScanResult {
            window_title: win.title.clone(),
            process_name: win.process_name.clone(),
            ocr_chars,
            snippet,
            matched_reason: Some(signal.matched_reason),
            url: effective_url,
            suggested: false,
            status_reason: outcome.reason,
            task_title: None,
            extra_count: 0,
        },
        Err(e) => ScreenScanResult {
            window_title: win.title.clone(),
            process_name: win.process_name.clone(),
            ocr_chars,
            snippet,
            matched_reason: Some(signal.matched_reason),
            url: effective_url,
            suggested: false,
            status_reason: format!("eval_error: {e}"),
            task_title: None,
            extra_count: 0,
        },
    }
}

pub fn should_defer_for_ext_title(
    last_seen_ms: u64,
    now_ms: u64,
    active_window_ms: u64,
    ext_title: &str,
    win_title: &str,
    focused_elapsed_ms: u128,
) -> bool {
    if last_seen_ms == 0 || now_ms.saturating_sub(last_seen_ms) > active_window_ms {
        return false;
    }
    let ext = ext_title.trim().to_ascii_lowercase();
    if ext.is_empty() {
        return true;
    }
    let win = win_title.trim().to_ascii_lowercase();
    if !win.is_empty() && (win.contains(&ext) || ext.contains(&win)) {
        return true;
    }
    focused_elapsed_ms < 1500
}

fn should_defer_browser_ocr_to_extension(
    app: &AppHandle,
    win_title: &str,
    focused_elapsed_ms: u128,
) -> bool {
    let state = app.state::<crate::AppState>();
    let last_ms = state
        .last_fast_browser_ext_seen_ms
        .load(std::sync::atomic::Ordering::Relaxed);
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let ext_title = state
        .last_fast_browser_ext_title
        .read()
        .map(|s| s.clone())
        .unwrap_or_default();
    should_defer_for_ext_title(
        last_ms,
        now_ms,
        120_000,
        &ext_title,
        win_title,
        focused_elapsed_ms,
    )
}

fn compute_capture_browser_meta_and_margins(
    hwnd: isize,
    process_name: &str,
    crop_chat_sidebar: bool,
) -> (Option<String>, (f32, f32)) {
    if crop_chat_sidebar && is_chat_process(process_name) {
        return (None, (0.28, 0.0));
    }
    if is_browser_process(process_name) {
        // 通过单次浅层 UIA 遍历同时拿到地址栏 URL 与网页文档主体边界（拿不到边距则兜底裁顶 12%）
        let (url, margins) = try_extract_browser_meta(hwnd);
        return (url, margins.unwrap_or((0.0, 0.12)));
    }
    (None, (0.0, 0.0))
}

/// 立即扫描指定窗口并尝试提炼无感建议（供设置页手动测试识别使用）
pub async fn scan_window_for_suggestion(
    app: &AppHandle,
    target_win: ForegroundWindowInfo,
) -> Result<ScreenScanResult, String> {
    let Some((sensors_cfg, _dnd_mode, llm_cfg, fatigue_cfg, default_interval_h)) =
        read_screen_cfg(app)
    else {
        return Err("读取应用配置失败".to_string());
    };

    if is_title_privacy_blocked(&target_win.title, &sensors_cfg.screen_ignored_titles) {
        return Err(format!(
            "当前目标窗口「{}」命中隐私标题黑名单，已自动跳过截屏保护隐私",
            target_win.title
        ));
    }

    let hwnd = target_win.hwnd;
    let proc_name = target_win.process_name.clone();
    let crop_chat = sensors_cfg.screen_crop_chat_sidebar;
    let (browser_url, ocr_text) =
        tokio::task::spawn_blocking(move || -> Result<(Option<String>, String), String> {
            let (url, (crop_left, crop_top)) =
                compute_capture_browser_meta_and_margins(hwnd, &proc_name, crop_chat);
            let (_, text) =
                capture_window_and_ocr_with_margins(hwnd, None, 0, crop_left, crop_top)?
                    .ok_or_else(|| "窗口画面为空或未识别到文本".to_string())?;
            Ok((url, text))
        })
        .await
        .map_err(|e| format!("识屏工作线程异常: {e}"))??;

    Ok(process_ocr_text_to_suggestion(
        app,
        &target_win,
        &ocr_text,
        &sensors_cfg,
        &llm_cfg,
        &fatigue_cfg,
        default_interval_h,
        true,
        browser_url,
    )
    .await)
}

/// 启动无感屏幕感知哨兵（纯本地零模型，待机零分配；300ms 细粒度探测与高信号快车道极速识屏）
pub fn spawn_screen_sensor(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        // 延迟启动，确保不干扰应用冷启动时序
        tokio::time::sleep(Duration::from_secs(5)).await;

        let mut focused_hwnd: isize = 0;
        let mut focused_title = String::new();
        let mut focused_since = Instant::now();
        let mut force_fresh_tab = false;
        let mut fresh_retry_left: u8 = 0;
        let mut last_scan_by_hwnd: HashMap<isize, (Instant, u64)> = HashMap::new();
        let mut last_text_hash = String::new();
        let mut next_poll_ms: u64 = 200;

        loop {
            tokio::time::sleep(Duration::from_millis(next_poll_ms)).await;

            let Some((sensors_cfg, dnd_mode, llm_cfg, fatigue_cfg, default_interval_h)) =
                read_screen_cfg(&app)
            else {
                next_poll_ms = 1000;
                continue;
            };

            if !sensors_cfg.screen_enabled
                || dnd_mode
                || app
                    .state::<crate::AppState>()
                    .game_hidden
                    .load(std::sync::atomic::Ordering::Acquire)
            {
                focused_hwnd = 0;
                focused_title.clear();
                force_fresh_tab = false;
                fresh_retry_left = 0;
                next_poll_ms = 1000;
                continue;
            }

            let Some(win) = get_foreground_window_info() else {
                focused_hwnd = 0;
                focused_title.clear();
                force_fresh_tab = false;
                fresh_retry_left = 0;
                next_poll_ms = 1000;
                continue;
            };

            if sensors_cfg.screen_pause_fullscreen && is_window_fullscreen(win.hwnd) {
                focused_hwnd = 0;
                focused_title.clear();
                force_fresh_tab = false;
                fresh_retry_left = 0;
                next_poll_ms = 1000;
                continue;
            }

            let idle_ms = get_input_idle_ms();
            let stable_scanned = !force_fresh_tab
                && last_scan_by_hwnd
                    .get(&win.hwnd)
                    .is_some_and(|(ts, _)| {
                        ts.elapsed() < Duration::from_secs(sensors_cfg.screen_min_interval_secs.clamp(5, 600))
                    });
            next_poll_ms = compute_screen_poll_interval_ms(force_fresh_tab, idle_ms, stable_scanned);

            if !is_window_allowed(
                &win,
                &sensors_cfg.screen_filter_mode,
                &sensors_cfg.screen_target_apps,
                &sensors_cfg.screen_excluded_apps,
                &sensors_cfg.screen_ignored_titles,
            ) {
                focused_hwnd = 0;
                focused_title.clear();
                force_fresh_tab = false;
                fresh_retry_left = 0;
                continue;
            }

            if is_new_focus_view(focused_hwnd, &focused_title, &win) {
                focused_hwnd = win.hwnd;
                focused_title = win.title.trim().to_string();
                focused_since = Instant::now();
                force_fresh_tab = true;
                fresh_retry_left = 2;
                continue;
            }

            let dwell_secs = sensors_cfg.screen_dwell_secs.clamp(1, 30);
            let min_interval_secs = sensors_cfg.screen_min_interval_secs.clamp(5, 600);
            let dwell_ms = dwell_secs.saturating_mul(1000);
            let focused_elapsed_ms = focused_since.elapsed().as_millis();
            let effective_dwell_ms = if is_high_signal_window_title(&win.title)
                || desktop_ai_client_display_name(&win.process_name).is_some()
            {
                dwell_ms.min(500)
            } else {
                dwell_ms
            };
            if focused_elapsed_ms < u128::from(effective_dwell_ms) {
                continue;
            }

            let settle_ms = screen_input_settle_ms(dwell_secs);
            if get_input_idle_ms() < settle_ms {
                continue;
            }

            let was_fresh_tab = force_fresh_tab;
            let prev_entry = last_scan_by_hwnd.get(&win.hwnd).copied();
            if !was_fresh_tab {
                if let Some((last_at, _)) = prev_entry {
                    let cooldown = if fresh_retry_left > 0 {
                        Duration::from_millis(700)
                    } else {
                        Duration::from_secs(min_interval_secs)
                    };
                    if last_at.elapsed() < cooldown {
                        continue;
                    }
                }
            }

            // 仅当伴侣扩展命中同一标签页或切页 1.5s 缓冲窗口内才退让；未刷新旧标签或海报图页由桌面 OCR 极速接管
            if sensors_cfg.screen_defer_to_extension
                && is_browser_process(&win.process_name)
                && should_defer_browser_ocr_to_extension(&app, &win.title, focused_elapsed_ms)
            {
                continue;
            }

            let prev_dhash = if was_fresh_tab {
                None
            } else {
                prev_entry.map(|(_, h)| h)
            };
            let hwnd = win.hwnd;
            let proc_name = win.process_name.clone();
            let crop_chat = sensors_cfg.screen_crop_chat_sidebar;
            let capture_res = tokio::task::spawn_blocking(move || {
                let (browser_url, (crop_left, crop_top)) =
                    compute_capture_browser_meta_and_margins(hwnd, &proc_name, crop_chat);
                let ocr_res = capture_window_and_ocr_with_margins(
                    hwnd, prev_dhash, 3, crop_left, crop_top,
                )?;
                Ok::<_, String>((browser_url, ocr_res))
            })
            .await;

            if last_scan_by_hwnd.len() >= 32 {
                last_scan_by_hwnd.retain(|_, (ts, _)| ts.elapsed() < Duration::from_secs(600));
            }
            force_fresh_tab = false;

            match capture_res {
                Ok(Ok((_, None))) => {
                    last_scan_by_hwnd.insert(win.hwnd, (Instant::now(), prev_dhash.unwrap_or(0)));
                    fresh_retry_left = fresh_retry_left.saturating_sub(1);
                }
                Ok(Ok((browser_url, Some((dhash, text))))) => {
                    last_scan_by_hwnd.insert(win.hwnd, (Instant::now(), dhash));
                    let text_hash = sha256_hex(text.trim());
                    if text.trim().is_empty() {
                        fresh_retry_left = fresh_retry_left.saturating_sub(1);
                        continue;
                    }
                    if !was_fresh_tab && text_hash == last_text_hash {
                        fresh_retry_left = 0;
                        continue;
                    }
                    last_text_hash = text_hash;

                    let scan_res = process_ocr_text_to_suggestion(
                        &app,
                        &win,
                        &text,
                        &sensors_cfg,
                        &llm_cfg,
                        &fatigue_cfg,
                        default_interval_h,
                        false,
                        browser_url,
                    )
                    .await;

                    if scan_res.suggested
                        || matches!(
                            scan_res.status_reason.as_str(),
                            "dnd_mode"
                                | "source_muted"
                                | "daily_quota_reached"
                                | "dedup_cooldown"
                                | "negative_cached"
                        )
                    {
                        fresh_retry_left = 0;
                    } else {
                        fresh_retry_left = fresh_retry_left.saturating_sub(1);
                    }
                }
                Ok(Err(e)) => {
                    last_scan_by_hwnd
                        .insert(win.hwnd, (Instant::now(), prev_dhash.unwrap_or(0)));
                    fresh_retry_left = fresh_retry_left.saturating_sub(1);
                    eprintln!("[screen] 识屏跳过 ({}): {e}", win.process_name);
                }
                Err(e) => {
                    eprintln!("[screen] 后台工作线程异常: {e}");
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mock_win(proc_name: &str, title: &str) -> ForegroundWindowInfo {
        ForegroundWindowInfo {
            hwnd: 12345,
            process_name: proc_name.to_string(),
            title: title.to_string(),
            process_path: None,
        }
    }

    #[test]
    fn privacy_filter_blocks_sensitive_titles_and_supports_whitelist_or_blacklist() {
        let apps = vec!["qq.exe".to_string(), "msedge.exe".to_string()];
        let excluded = vec!["explorer.exe".to_string(), "vlc.exe".to_string()];
        let ignored = vec![
            "密码".to_string(),
            "InPrivate".to_string(),
            "银行".to_string(),
        ];

        assert!(is_window_allowed(
            &mock_win("msedge.exe", "哔哩哔哩周年庆活动 - Microsoft Edge"),
            "whitelist",
            &apps,
            &excluded,
            &ignored
        ));
        assert!(is_window_allowed(
            &mock_win("QQ.exe", "福利情报交流群"),
            "whitelist",
            &apps,
            &excluded,
            &ignored
        ));
        assert!(!is_window_allowed(
            &mock_win("msedge.exe", "[InPrivate] 网页登录"),
            "whitelist",
            &apps,
            &excluded,
            &ignored
        ));
        assert!(!is_window_allowed(
            &mock_win("msedge.exe", "XX银行网银转账密码验证"),
            "whitelist",
            &apps,
            &excluded,
            &ignored
        ));
        assert!(!is_window_allowed(
            &mock_win("notepad.exe", "个人备忘录"),
            "whitelist",
            &apps,
            &excluded,
            &ignored
        ));

        // 黑名单模式：未知软件自动放行，但系统壳、排除进程和隐私标题黑名单依然拦截
        assert!(is_window_allowed(
            &mock_win("notion.exe", "团队待办清单"),
            "blacklist",
            &apps,
            &excluded,
            &ignored
        ));
        assert!(!is_window_allowed(
            &mock_win("vlc.exe", "电影播放"),
            "blacklist",
            &apps,
            &excluded,
            &ignored
        ));
        assert!(!is_window_allowed(
            &mock_win("searchhost.exe", "搜索"),
            "blacklist",
            &apps,
            &excluded,
            &ignored
        ));
        assert!(!is_window_allowed(
            &mock_win("notion.exe", "个人银行卡密码备忘"),
            "blacklist",
            &apps,
            &excluded,
            &ignored
        ));
    }

    #[test]
    fn screen_settle_threshold_and_tab_switch_detection_work() {
        assert_eq!(screen_input_settle_ms(4), 250);
        assert_eq!(screen_input_settle_ms(10), 250);
        assert_eq!(screen_input_settle_ms(2), 200);
        assert_eq!(screen_input_settle_ms(1), 150);

        assert!(is_high_signal_window_title("用量 - Google Chrome"));
        assert!(is_high_signal_window_title("Gemini Quota & Limits"));
        assert!(is_high_signal_window_title("iPhone 17 - 京东"));
        assert!(is_high_signal_window_title("双十一抢购活动 - Microsoft Edge"));
        assert!(!is_high_signal_window_title("哔哩哔哩 - 首页"));

        assert!(!should_defer_for_ext_title(0, 10_000, 120_000, "用量", "用量 - Chrome", 500));
        assert!(should_defer_for_ext_title(9_000, 10_000, 120_000, "", "任意网页 - Chrome", 3000));
        assert!(should_defer_for_ext_title(9_000, 10_000, 120_000, "用量", "用量 - Google Chrome", 3000));
        assert!(should_defer_for_ext_title(9_000, 10_000, 120_000, "其他页", "周年活动 - Chrome", 1000));
        assert!(!should_defer_for_ext_title(9_000, 10_000, 120_000, "其他页", "周年活动 - Chrome", 1600));

        let tab1 = mock_win("msedge.exe", "哔哩哔哩活动 - Microsoft Edge");
        let tab2 = mock_win("msedge.exe", "用量 - Google Chrome");
        assert!(is_new_focus_view(0, "", &tab1));
        assert!(!is_new_focus_view(12345, "哔哩哔哩活动 - Microsoft Edge", &tab1));
        assert!(
            is_new_focus_view(12345, "哔哩哔哩活动 - Microsoft Edge", &tab2),
            "同 hwnd 下标签页标题变更应触发新视图扫描"
        );

        assert_eq!(
            desktop_ai_client_display_name("Antigravity.exe"),
            Some("Antigravity")
        );
        assert_eq!(desktop_ai_client_display_name("chrome.exe"), None);
        assert_eq!(
            enrich_window_title_with_process("Capsule Reminder / Spec", "antigravity.exe"),
            "Capsule Reminder / Spec - Antigravity"
        );
        assert_eq!(
            enrich_window_title_with_process("Capsule Reminder - Antigravity", "antigravity.exe"),
            "Capsule Reminder - Antigravity"
        );
        assert_eq!(
            enrich_window_title_with_process("用量 - Google Chrome", "chrome.exe"),
            "用量 - Google Chrome"
        );
        assert!(should_attach_desktop_wakeup("Antigravity.exe"));
        assert!(should_attach_desktop_wakeup("WeChat.exe"));
        assert!(!should_attach_desktop_wakeup("chrome.exe"));
        assert!(!should_attach_desktop_wakeup("WINWORD.EXE"));
    }

    #[test]
    fn adaptive_screen_poll_interval_scales_by_input_idle() {
        assert_eq!(compute_screen_poll_interval_ms(true, 200, false), 200);
        assert_eq!(compute_screen_poll_interval_ms(true, 200, true), 200);
        assert_eq!(compute_screen_poll_interval_ms(false, 200, true), 1_000);
        assert_eq!(compute_screen_poll_interval_ms(false, 14_999, false), 200);
        assert_eq!(compute_screen_poll_interval_ms(true, 15_000, false), 1_000);
        assert_eq!(compute_screen_poll_interval_ms(true, 30_000, false), 2_000);
        assert_eq!(compute_screen_poll_interval_ms(false, 120_000, true), 2_000);
    }
}
