//! 桌宠右键快捷控制浮窗（内嵌实时提醒胶囊、皮肤主题同步与闲置销毁回收）

use crate::config::Config;
use crate::{
    apply_capsule_window_geometry_opts, apply_click_through, apply_dnd_mode, apply_floating_mode,
    apply_hide_in_game, apply_skin_by_id, find_monitor_at_point, models, open_settings_window_tab,
    rebuild_tray_menu, show_window_no_activate, skin, storage, sync_autostart, AppState,
    PET_MENU_IDLE_DESTROY_SECS,
};
#[cfg(windows)]
use crate::{trim_process_tree_working_set, win_apply_webview_low_memory, WEBVIEW_BROWSER_ARGS};
use std::sync::atomic::Ordering;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
#[derive(Debug, Clone, serde::Serialize)]
pub struct PetMenuState {
    pub version: String,
    pub config: Config,
    pub skins: Vec<models::SkinSummary>,
    pub active_skin_id: String,
    pub active_skin_name: String,
    pub active_skin_is_rig: bool,
    pub theme_css: String,
    pub active_tasks_count: usize,
    pub pending_suggestions_count: usize,
    pub missed_digest_count: usize,
    pub countdown_running: bool,
    pub countdown: models::CountdownState,
    pub upcoming_tasks: Vec<models::Task>,
    pub pending_suggestions: Vec<models::Task>,
    pub game_hidden: bool,
    pub active_game_name: Option<String>,
}

pub fn build_pet_menu_state(app: &AppHandle) -> PetMenuState {
    let state = app.state::<AppState>();
    let cfg = state
        .config
        .read()
        .map(|g| g.clone())
        .unwrap_or_default();
    let skins = skin::list_skins(&state.data_dir);
    let mut active_skin_name = "默认胶囊".to_string();
    let mut active_skin_is_rig = false;
    for s in &skins {
        if s.id == cfg.ui.active_skin {
            active_skin_name = s.name.clone();
            active_skin_is_rig = s.has_rig;
        }
    }
    let skin_payload = skin::load_skin(&state.data_dir, &cfg.ui.active_skin);
    let theme_css = skin_payload.theme_css;

    let tasks = state.store.list_tasks().unwrap_or_default();
    let mut upcoming_tasks: Vec<models::Task> = tasks
        .iter()
        .filter(|t| t.status == models::TaskStatus::Active)
        .cloned()
        .collect();
    let active_tasks_count = upcoming_tasks.len();
    upcoming_tasks.sort_by(|a, b| {
        match (&a.state.next_run_at, &b.state.next_run_at) {
            (Some(ta), Some(tb)) => ta.cmp(tb),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => a.title.cmp(&b.title),
        }
    });
    upcoming_tasks.truncate(6);

    let mut pending_suggestions: Vec<models::Task> = tasks
        .iter()
        .filter(|t| t.status == models::TaskStatus::PendingConfirm)
        .cloned()
        .collect();
    let pending_suggestions_count = pending_suggestions.len();
    pending_suggestions.truncate(3);

    let missed_digest_count = state.missed_digest.list().len();
    let countdown = state
        .countdown
        .snapshot(chrono::Local::now().fixed_offset())
        .unwrap_or_default();
    let countdown_running = countdown.status == models::CountdownStatus::Running;

    let game_hidden = state.game_hidden.load(Ordering::Acquire);
    let active_game_name = state
        .active_game_name
        .read()
        .ok()
        .and_then(|g| g.clone());

    PetMenuState {
        version: env!("CARGO_PKG_VERSION").to_string(),
        active_skin_id: cfg.ui.active_skin.clone(),
        config: cfg,
        skins,
        active_skin_name,
        active_skin_is_rig,
        theme_css,
        active_tasks_count,
        pending_suggestions_count,
        missed_digest_count,
        countdown_running,
        countdown,
        upcoming_tasks,
        pending_suggestions,
        game_hidden,
        active_game_name,
    }
}

fn schedule_pet_menu_idle_destroy(app: AppHandle) {
    let gen = app
        .state::<AppState>()
        .pet_menu_close_gen
        .fetch_add(1, Ordering::AcqRel)
        + 1;
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(320)).await;
        #[cfg(windows)]
        trim_process_tree_working_set(false);

        tokio::time::sleep(Duration::from_secs(PET_MENU_IDLE_DESTROY_SECS)).await;
        let state = app.state::<AppState>();
        if state.pet_menu_visible.load(Ordering::Acquire)
            || state.pet_menu_close_gen.load(Ordering::Acquire) != gen
        {
            return;
        }
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            let st = handle.state::<AppState>();
            if !st.pet_menu_visible.load(Ordering::Acquire)
                && st.pet_menu_close_gen.load(Ordering::Acquire) == gen
            {
                if let Some(menu_win) = handle.get_webview_window("pet-menu") {
                    let _ = menu_win.destroy();
                }
            }
        });
        tokio::time::sleep(Duration::from_millis(350)).await;
        #[cfg(windows)]
        trim_process_tree_working_set(true);
    });
}

pub fn hide_pet_context_menu(app: &AppHandle) {
    let state = app.state::<AppState>();
    state.pet_menu_dragging.store(false, Ordering::Release);
    let was_visible = state.pet_menu_visible.swap(false, Ordering::AcqRel);
    if let Some(win) = app.get_webview_window("pet-menu") {
        let _ = win.hide();
    }
    if was_visible {
        schedule_pet_menu_idle_destroy(app.clone());
    }
}

pub(crate) fn touch_pet_menu_grace(app: &AppHandle) {
    if let Ok(mut guard) = app.state::<AppState>().pet_menu_opened_at.lock() {
        *guard = std::time::Instant::now();
    }
}

/// 弹出自定义深色圆角右键浮窗（顶部内嵌实时提醒胶囊，支持标题栏拖动与自动跟随皮肤主题/装饰）
pub fn show_pet_context_menu(app: &AppHandle) -> Result<(), String> {
    let main_win = app
        .get_webview_window("main")
        .ok_or_else(|| "未找到主胶囊窗口".to_string())?;

    // 读取当前物理光标位置（回退主窗口中心）
    let (anchor_x, anchor_y) = {
        #[cfg(windows)]
        {
            use windows_sys::Win32::Foundation::POINT;
            use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
            let mut pt = POINT { x: 0, y: 0 };
            if unsafe { GetCursorPos(&mut pt) != 0 } {
                (pt.x, pt.y)
            } else if let (Ok(pos), Ok(size)) = (main_win.outer_position(), main_win.outer_size()) {
                (pos.x + (size.width as i32) / 2, pos.y + (size.height as i32) / 2)
            } else {
                (600, 400)
            }
        }
        #[cfg(not(windows))]
        {
            if let (Ok(pos), Ok(size)) = (main_win.outer_position(), main_win.outer_size()) {
                (pos.x + (size.width as i32) / 2, pos.y + (size.height as i32) / 2)
            } else {
                (600, 400)
            }
        }
    };

    let monitor = find_monitor_at_point(&main_win, anchor_x, anchor_y)
        .or_else(|| main_win.current_monitor().ok().flatten())
        .or_else(|| main_win.primary_monitor().ok().flatten());

    let (m_x, m_y, m_w, m_h, sf) = monitor
        .map(|m| {
            let p = m.position();
            let s = m.size();
            (p.x, p.y, s.width as i32, s.height as i32, m.scale_factor().max(1.0))
        })
        .unwrap_or((0, 0, 1920, 1080, 1.0));

    let logical_w = 342.0_f64;
    let max_logical_h = ((m_h as f64) / sf - 48.0).clamp(460.0, 770.0);
    let logical_h = 758.0_f64.min(max_logical_h);
    let phys_w = (logical_w * sf).round() as i32;
    let phys_h = (logical_h * sf).round() as i32;

    let margin_px = (12.0 * sf).round() as i32;
    let taskbar_pad = (50.0 * sf).round() as i32;
    let open_left = anchor_x > m_x + m_w / 2;
    let raw_x = if open_left {
        anchor_x - phys_w - margin_px
    } else {
        anchor_x + margin_px
    };
    let max_x = (m_x + m_w - phys_w - margin_px).max(m_x + margin_px);
    let pos_x = raw_x.clamp(m_x + margin_px, max_x);

    let raw_y = anchor_y - phys_h / 2;
    let max_y = (m_y + m_h - phys_h - taskbar_pad).max(m_y + margin_px);
    let pos_y = raw_y.clamp(m_y + margin_px, max_y);

    let state = app.state::<AppState>();
    state.pet_menu_close_gen.fetch_add(1, Ordering::AcqRel);
    state.pet_menu_visible.store(true, Ordering::Release);
    state.pet_menu_dragging.store(false, Ordering::Release);
    touch_pet_menu_grace(app);

    let menu_win = if let Some(existing) = app.get_webview_window("pet-menu") {
        existing
    } else {
        let mut builder = tauri::WebviewWindowBuilder::new(
            app,
            "pet-menu",
            tauri::WebviewUrl::App("pet_menu.html".into()),
        )
        .title("Capsule Reminder · 快捷菜单")
        .inner_size(logical_w, logical_h)
        .resizable(false)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .visible(false);
        #[cfg(windows)]
        {
            builder = builder.additional_browser_args(WEBVIEW_BROWSER_ARGS);
        }
        let created = builder
            .build()
            .map_err(|e| format!("创建右键快捷浮窗失败: {e}"))?;
        #[cfg(windows)]
        win_apply_webview_low_memory(&created);
        created
    };

    let _ = menu_win.set_size(tauri::Size::Logical(tauri::LogicalSize::new(
        logical_w, logical_h,
    )));
    let _ = menu_win.set_position(tauri::Position::Physical(tauri::PhysicalPosition::new(
        pos_x, pos_y,
    )));
    let _ = menu_win.set_always_on_top(true);
    let _ = menu_win.show();
    let _ = menu_win.set_focus();

    let snapshot = build_pet_menu_state(app);
    let _ = menu_win.emit("capsule://pet-menu-sync", &snapshot);
    Ok(())
}

/// 处理右键快捷浮窗的所有交互指令（实时刷新桌宠状态并返回最新菜单快照）
pub fn handle_pet_menu_action(
    app: &AppHandle,
    action: &str,
    value: Option<serde_json::Value>,
) -> Result<PetMenuState, String> {
    match action {
        "expand_capsule" => {
            hide_pet_context_menu(app);
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.show();
            }
            let _ = app.emit("capsule://open-tasks", ());
        }
        "open_countdown" => {
            hide_pet_context_menu(app);
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.show();
            }
            let _ = app.emit("capsule://open-countdown", ());
        }
        "open_calendar" => {
            hide_pet_context_menu(app);
            open_settings_window_tab(app, Some("calendar".to_string()))?;
        }
        "open_settings" => {
            hide_pet_context_menu(app);
            open_settings_window_tab(app, None)?;
        }
        "open_settings_skins" => {
            hide_pet_context_menu(app);
            open_settings_window_tab(app, Some("skins".to_string()))?;
        }
        "open_settings_about" => {
            hide_pet_context_menu(app);
            open_settings_window_tab(app, Some("about".to_string()))?;
        }
        "open_data_dir" => {
            hide_pet_context_menu(app);
            let data_dir = app.state::<AppState>().data_dir.clone();
            opener::open(&data_dir).map_err(|e| format!("打开数据目录失败: {e}"))?;
        }
        "switch_skin" => {
            touch_pet_menu_grace(app);
            let skin_id = value
                .as_ref()
                .and_then(|v| v.as_str())
                .ok_or_else(|| "缺少皮肤 ID".to_string())?;
            apply_skin_by_id(app, skin_id)?;
        }
        "toggle_desk" => {
            touch_pet_menu_grace(app);
            let state = app.state::<AppState>();
            let updated = {
                let mut guard = state.config.write().map_err(|_| "写入配置锁失败".to_string())?;
                guard.ui.pet_show_desk = !guard.ui.pet_show_desk;
                guard.clone()
            };
            storage::save_config(&state.data_dir, &updated)?;
            let _ = app.emit("capsule://config-changed", &updated);
        }
        "toggle_bubbles" => {
            touch_pet_menu_grace(app);
            let state = app.state::<AppState>();
            let updated = {
                let mut guard = state.config.write().map_err(|_| "写入配置锁失败".to_string())?;
                guard.ui.pet_key_bubbles = !guard.ui.pet_key_bubbles;
                guard.clone()
            };
            storage::save_config(&state.data_dir, &updated)?;
            let _ = app.emit("capsule://config-changed", &updated);
        }
        "set_dock_edge" => {
            touch_pet_menu_grace(app);
            let edge = value
                .as_ref()
                .and_then(|v| v.as_str())
                .unwrap_or("right");
            let normalized = if edge == "left" { "left" } else { "right" };
            let state = app.state::<AppState>();
            let updated = {
                let mut guard = state.config.write().map_err(|_| "写入配置锁失败".to_string())?;
                guard.ui.dock_edge = normalized.to_string();
                guard.ui.pet_x = None;
                guard.ui.pet_y = None;
                if guard.ui.pet_peek_edge != "none" {
                    guard.ui.pet_peek_edge = normalized.to_string();
                }
                guard.clone()
            };
            storage::save_config(&state.data_dir, &updated)?;
            let cur_mode = state
                .window_mode
                .read()
                .map(|m| m.clone())
                .unwrap_or_else(|_| "idle".to_string());
            let _ = apply_capsule_window_geometry_opts(app, &cur_mode, None, Some(false));
            let _ = app.emit("capsule://config-changed", &updated);
        }
        "set_scale" => {
            touch_pet_menu_grace(app);
            let raw = value
                .as_ref()
                .and_then(|v| v.as_f64())
                .ok_or_else(|| "无效的缩放比例".to_string())?;
            let state = app.state::<AppState>();
            let updated = {
                let mut guard = state.config.write().map_err(|_| "写入配置锁失败".to_string())?;
                guard.ui.ui_scale = raw.clamp(0.70, 1.50);
                guard.clone()
            };
            storage::save_config(&state.data_dir, &updated)?;
            let cur_mode = state
                .window_mode
                .read()
                .map(|m| m.clone())
                .unwrap_or_else(|_| "idle".to_string());
            let _ = apply_capsule_window_geometry_opts(app, &cur_mode, None, Some(false));
            let _ = app.emit("capsule://config-changed", &updated);
        }
        "set_opacity" => {
            touch_pet_menu_grace(app);
            let raw = value
                .as_ref()
                .and_then(|v| v.as_f64())
                .ok_or_else(|| "无效的不透明度".to_string())?;
            let state = app.state::<AppState>();
            let updated = {
                let mut guard = state.config.write().map_err(|_| "写入配置锁失败".to_string())?;
                guard.ui.opacity = raw.clamp(0.20, 1.00);
                guard.clone()
            };
            storage::save_config(&state.data_dir, &updated)?;
            let _ = app.emit("capsule://config-changed", &updated);
        }
        "emote" => {
            touch_pet_menu_grace(app);
            let emote = value
                .as_ref()
                .and_then(|v| v.as_str())
                .unwrap_or("happy");
            let _ = app.emit("capsule://pet-emote", emote.to_string());
        }
        "pet_game" => {
            let cmd = value
                .as_ref()
                .and_then(|v| v.get("cmd"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if cmd == "start" {
                hide_pet_context_menu(app);
                if !app.state::<AppState>().game_hidden.load(Ordering::Acquire) {
                    if let Some(win) = app.get_webview_window("main") {
                        show_window_no_activate(&win);
                    }
                }
            } else {
                touch_pet_menu_grace(app);
            }
            let payload = value.unwrap_or_else(|| serde_json::json!({}));
            let _ = app.emit("capsule://pet-game", payload);
        }
        "reset_pos" => {
            touch_pet_menu_grace(app);
            let state = app.state::<AppState>();
            if let Ok(mut g) = state.pet_auto_peek_saved_pos.lock() {
                *g = None;
            }
            let updated = {
                let mut guard = state.config.write().map_err(|_| "写入配置锁失败".to_string())?;
                guard.ui.pet_x = None;
                guard.ui.pet_y = None;
                guard.ui.pet_peek_edge = "none".to_string();
                guard.clone()
            };
            storage::save_config(&state.data_dir, &updated)?;
            let _ = apply_capsule_window_geometry_opts(app, "idle", None, Some(false));
            let _ = app.emit("capsule://config-changed", &updated);
        }
        "set_auto_peek_secs" => {
            touch_pet_menu_grace(app);
            let secs = value
                .as_ref()
                .and_then(|v| v.as_u64())
                .unwrap_or(30)
                .min(600) as u32;
            let state = app.state::<AppState>();
            let updated = {
                let mut guard = state.config.write().map_err(|_| "写入配置锁失败".to_string())?;
                guard.ui.pet_auto_peek_secs = secs;
                guard.clone()
            };
            storage::save_config(&state.data_dir, &updated)?;
            let _ = app.emit("capsule://config-changed", &updated);
        }
        "toggle_manual_peek" => {
            touch_pet_menu_grace(app);
            let state = app.state::<AppState>();
            if let Ok(mut g) = state.pet_auto_peek_saved_pos.lock() {
                *g = None;
            }
            let updated = {
                let mut guard = state.config.write().map_err(|_| "写入配置锁失败".to_string())?;
                if guard.ui.pet_peek_edge == "none" {
                    let edge = if guard.ui.dock_edge == "left" {
                        "left"
                    } else {
                        "right"
                    };
                    guard.ui.pet_peek_edge = edge.to_string();
                    guard.ui.pet_x = None;
                    guard.ui.pet_y = None;
                } else {
                    guard.ui.pet_peek_edge = "none".to_string();
                }
                guard.clone()
            };
            storage::save_config(&state.data_dir, &updated)?;
            let _ = apply_capsule_window_geometry_opts(app, "idle", None, Some(false));
            let _ = app.emit("capsule://config-changed", &updated);
        }
        "toggle_dnd" => {
            touch_pet_menu_grace(app);
            let cur = app
                .state::<AppState>()
                .config
                .read()
                .map(|c| c.fatigue.dnd_mode)
                .unwrap_or(false);
            let _ = apply_dnd_mode(app, !cur)?;
        }
        "toggle_hide_in_game" => {
            touch_pet_menu_grace(app);
            let cur = app
                .state::<AppState>()
                .config
                .read()
                .map(|c| c.ui.hide_in_game)
                .unwrap_or(true);
            let _ = apply_hide_in_game(app, !cur)?;
        }
        "toggle_floating" => {
            touch_pet_menu_grace(app);
            let cur = app
                .state::<AppState>()
                .config
                .read()
                .map(|c| c.ui.floating_mode)
                .unwrap_or(false);
            let _ = apply_floating_mode(app, !cur)?;
        }
        "toggle_click_through" => {
            touch_pet_menu_grace(app);
            let cur = app
                .state::<AppState>()
                .config
                .read()
                .map(|c| c.ui.click_through)
                .unwrap_or(false);
            let _ = apply_click_through(app, !cur)?;
        }
        "toggle_autostart" => {
            touch_pet_menu_grace(app);
            let state = app.state::<AppState>();
            let updated = {
                let mut guard = state.config.write().map_err(|_| "写入配置锁失败".to_string())?;
                guard.system.autostart = !guard.system.autostart;
                guard.clone()
            };
            sync_autostart(app, updated.system.autostart);
            storage::save_config(&state.data_dir, &updated)?;
            let _ = rebuild_tray_menu(app);
            let _ = app.emit("capsule://config-changed", &updated);
        }
        "begin_drag" => {
            touch_pet_menu_grace(app);
            app.state::<AppState>()
                .pet_menu_dragging
                .store(true, Ordering::Release);
            let app_c = app.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_millis(1600)).await;
                app_c
                    .state::<AppState>()
                    .pet_menu_dragging
                    .store(false, Ordering::Release);
            });
        }
        "end_drag" => {
            touch_pet_menu_grace(app);
            app.state::<AppState>()
                .pet_menu_dragging
                .store(false, Ordering::Release);
        }
        "quit" => {
            app.exit(0);
        }
        other => return Err(format!("未知右键菜单动作: {other}")),
    }

    Ok(build_pet_menu_state(app))
}

