//! 系统托盘菜单、全局热键注册、开机自启与皮肤切换调度

use crate::{
    apply_capsule_window_geometry_opts, apply_click_through, apply_countdown_mode, apply_dnd_mode,
    apply_floating_mode, apply_hide_in_game, open_settings_window, skin, storage, AppState,
    MAIN_TRAY_ID,
};
use crate::models::SkinPayload;
use tauri::menu::{CheckMenuItemBuilder, MenuBuilder, MenuItemBuilder, SubmenuBuilder};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut};
use tauri_plugin_notification::NotificationExt;
/// 绑定或更新全局热键（先清除旧热键再注册新热键）
pub fn register_configured_hotkey(app: &AppHandle, hotkey: &str) -> Result<(), String> {
    let shortcut_str = hotkey.trim();
    if shortcut_str.is_empty() {
        return Err("全局热键不能为空".to_string());
    }

    let parsed: Shortcut = shortcut_str
        .parse()
        .map_err(|e| format!("热键格式无效 ({shortcut_str}): {e}"))?;

    let manager = app.global_shortcut();
    if let Err(e) = manager.unregister_all() {
        eprintln!("[hotkey] 清理旧全局热键失败: {e}");
    }

    manager
        .register(parsed)
        .map_err(|e| format!("注册全局热键失败 ({shortcut_str}): {e}"))?;

    let state = app.state::<AppState>();
    if let Ok(mut guard) = state.active_hotkey.lock() {
        *guard = Some(shortcut_str.to_string());
    }

    Ok(())
}

pub fn update_tray_hotkey_tooltip(app: &AppHandle, active_hotkey: Option<&str>) {
    if let Some(tray) = app.tray_by_id(MAIN_TRAY_ID) {
        let tip = match active_hotkey {
            Some(hk) if !hk.trim().is_empty() => format!("Capsule Reminder (快捷键: {hk})"),
            _ => "Capsule Reminder (右键托盘打开设置)".to_string(),
        };
        let _ = tray.set_tooltip(Some(&tip));
    }
}

/// 注册全局热键并在被其他程序占用时自动降级到备用组合键，记录可读提示并通知用户
pub fn register_hotkey_with_fallback(app: &AppHandle, preferred: &str) -> (Option<String>, Option<String>) {
    let pref = preferred.trim();
    if register_configured_hotkey(app, pref).is_ok() {
        let state = app.state::<AppState>();
        if let Ok(mut w) = state.hotkey_warning.write() {
            *w = None;
        }
        update_tray_hotkey_tooltip(app, Some(pref));
        return (Some(pref.to_string()), None);
    }

    for cand in ["Alt+Shift+Space", "Ctrl+Alt+R", "Alt+Shift+K"] {
        if cand.eq_ignore_ascii_case(pref) {
            continue;
        }
        if register_configured_hotkey(app, cand).is_ok() {
            let warn = format!(
                "热键「{pref}」已被系统或其他软件占用，已自动切换为「{cand}」（可在设置 → 外观与交互中修改）"
            );
            let state = app.state::<AppState>();
            if let Ok(mut w) = state.hotkey_warning.write() {
                *w = Some(warn.clone());
            }
            update_tray_hotkey_tooltip(app, Some(cand));
            let _ = app
                .notification()
                .builder()
                .title("Capsule Reminder · 快捷键自动切换")
                .body(&warn)
                .show();
            return (Some(cand.to_string()), Some(warn));
        }
    }

    let warn = format!(
        "热键「{pref}」及备用组合键均已被占用，可通过桌面右侧边缘细条或系统托盘图标打开胶囊"
    );
    let state = app.state::<AppState>();
    if let Ok(mut guard) = state.active_hotkey.lock() {
        *guard = None;
    }
    if let Ok(mut w) = state.hotkey_warning.write() {
        *w = Some(warn.clone());
    }
    update_tray_hotkey_tooltip(app, None);
    let _ = app
        .notification()
        .builder()
        .title("Capsule Reminder · 快捷键被占用")
        .body(&warn)
        .show();
    (None, Some(warn))
}

/// 同步系统开机自启状态（任务计划登录即启动优先，后台线程执行，失败仅记日志，不中断主流程）
pub fn sync_autostart(_app: &AppHandle, enabled: bool) {
    crate::autostart::sync_in_background(enabled);
}

/// 统一执行皮肤切换、持久化并更新托盘与前端
pub fn apply_skin_by_id(app: &AppHandle, skin_id: &str) -> Result<SkinPayload, String> {
    let state = app.state::<AppState>();
    let payload = skin::load_skin(&state.data_dir, skin_id);

    // 即使发生降级，也将最终生效的 id 同步进配置与托盘勾选态
    let effective_id = payload.manifest.id.clone();
    let updated_cfg = {
        let mut guard = state
            .config
            .write()
            .map_err(|_| "写入配置锁失败".to_string())?;
        guard.ui.active_skin = effective_id;
        guard.clone()
    };

    // 同步当前皮肤布局缓存（决定待机态窗口尺寸）
    if let Ok(mut layout_guard) = state.active_skin_layout.write() {
        *layout_guard = payload.manifest.layout.clone();
    }

    if let Err(e) = storage::save_config(&state.data_dir, &updated_cfg) {
        eprintln!("[skin] 持久化当前皮肤配置失败: {e}");
    }

    // 若当前处于贴边待机态且非悬浮模式，立刻按新皮肤布局调整待机窗口尺寸（pill <-> pet 无缝切换）
    let cur_mode = state
        .window_mode
        .read()
        .map(|m| m.clone())
        .unwrap_or_else(|_| "idle".to_string());
    if cur_mode == "idle" && !updated_cfg.ui.floating_mode {
        let _ = apply_capsule_window_geometry_opts(app, "idle", None, Some(false));
    }

    let _ = rebuild_tray_menu(app);
    let _ = app.emit("capsule://skin-changed", &payload);
    Ok(payload)
}

/// 构建并刷新系统托盘菜单（含显示/隐藏、悬浮窗/穿透/倒计时切换、皮肤子菜单、自启、目录、退出）
pub fn rebuild_tray_menu(app: &AppHandle) -> Result<(), String> {
    let state = app.state::<AppState>();
    let (
        active_skin,
        autostart_enabled,
        floating_mode,
        click_through,
        countdown_mode,
        dnd_mode,
        hide_in_game,
    ) = {
        let guard = state
            .config
            .read()
            .map_err(|_| "读取配置锁失败".to_string())?;
        (
            guard.ui.active_skin.clone(),
            guard.system.autostart,
            guard.ui.floating_mode,
            guard.ui.click_through,
            guard.ui.countdown_mode,
            guard.fatigue.dnd_mode,
            guard.ui.hide_in_game,
        )
    };

    let toggle_item = MenuItemBuilder::with_id("toggle_capsule", "显示/隐藏胶囊")
        .build(app)
        .map_err(|e| format!("创建托盘菜单项失败: {e}"))?;

    let floating_item =
        CheckMenuItemBuilder::with_id("toggle_floating_mode", "常驻悬浮窗（不自动收起）")
            .checked(floating_mode)
            .build(app)
            .map_err(|e| format!("创建悬浮窗菜单项失败: {e}"))?;

    let click_through_item =
        CheckMenuItemBuilder::with_id("toggle_click_through", "悬浮窗鼠标穿透")
            .checked(click_through)
            .enabled(floating_mode)
            .build(app)
            .map_err(|e| format!("创建穿透菜单项失败: {e}"))?;

    let countdown_item = CheckMenuItemBuilder::with_id("toggle_countdown_mode", "倒计时模式")
        .checked(countdown_mode)
        .build(app)
        .map_err(|e| format!("创建倒计时菜单项失败: {e}"))?;

    let dnd_item = CheckMenuItemBuilder::with_id("toggle_dnd", "勿扰模式（暂停无感建议）")
        .checked(dnd_mode)
        .build(app)
        .map_err(|e| format!("创建勿扰菜单项失败: {e}"))?;

    let hide_game_item = CheckMenuItemBuilder::with_id("toggle_hide_in_game", "打游戏/全屏自动隐藏")
        .checked(hide_in_game)
        .build(app)
        .map_err(|e| format!("创建游戏隐藏菜单项失败: {e}"))?;

    let settings_item = MenuItemBuilder::with_id("open_settings", "打开设置...")
        .build(app)
        .map_err(|e| format!("创建设置菜单项失败: {e}"))?;

    let mut skin_sub = SubmenuBuilder::new(app, "切换皮肤");
    for s in skin::list_skins(&state.data_dir) {
        let item_id = format!("skin::{}", s.id);
        let label = if s.is_builtin {
            format!("{} (内置)", s.name)
        } else if s.has_rig {
            format!("{} [骨骼桌宠]", s.name)
        } else if s.idle_mode == "pet" {
            format!("{} [桌宠]", s.name)
        } else {
            s.name.clone()
        };
        let checked = s.id == active_skin;
        let skin_item = CheckMenuItemBuilder::with_id(item_id, label)
            .checked(checked)
            .build(app)
            .map_err(|e| format!("创建皮肤菜单项失败: {e}"))?;
        skin_sub = skin_sub.item(&skin_item);
    }
    let skin_submenu = skin_sub
        .build()
        .map_err(|e| format!("构建皮肤子菜单失败: {e}"))?;

    let autostart_item = CheckMenuItemBuilder::with_id("toggle_autostart", "开机自启")
        .checked(autostart_enabled)
        .build(app)
        .map_err(|e| format!("创建自启菜单项失败: {e}"))?;

    let open_dir_item = MenuItemBuilder::with_id("open_data_dir", "打开数据目录")
        .build(app)
        .map_err(|e| format!("创建目录菜单项失败: {e}"))?;

    let quit_item = MenuItemBuilder::with_id("quit", "退出程序")
        .build(app)
        .map_err(|e| format!("创建退出菜单项失败: {e}"))?;

    let menu = MenuBuilder::new(app)
        .item(&toggle_item)
        .item(&floating_item)
        .item(&click_through_item)
        .item(&countdown_item)
        .item(&dnd_item)
        .item(&hide_game_item)
        .separator()
        .item(&settings_item)
        .item(&skin_submenu)
        .item(&autostart_item)
        .item(&open_dir_item)
        .separator()
        .item(&quit_item)
        .build()
        .map_err(|e| format!("构建托盘菜单失败: {e}"))?;

    if let Some(tray) = app.tray_by_id(MAIN_TRAY_ID) {
        tray.set_menu(Some(menu))
            .map_err(|e| format!("更新托盘菜单失败: {e}"))?;
    }

    Ok(())
}

pub(crate) fn setup_tray(app: &AppHandle) -> Result<(), String> {
    let icon = app
        .default_window_icon()
        .cloned()
        .ok_or_else(|| "缺少默认窗口图标".to_string())?;

    TrayIconBuilder::with_id(MAIN_TRAY_ID)
        .icon(icon)
        .tooltip("Capsule Reminder")
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| {
            let id = event.id().as_ref();
            if id == "quit" {
                app.exit(0);
            } else if id == "open_settings" {
                let app_clone = app.clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(e) = open_settings_window(&app_clone) {
                        eprintln!("[tray] 打开设置窗口失败: {e}");
                    }
                });
            } else if id == "toggle_floating_mode" {
                let cur = app
                    .state::<AppState>()
                    .config
                    .read()
                    .map(|c| c.ui.floating_mode)
                    .unwrap_or(false);
                if let Err(e) = apply_floating_mode(app, !cur) {
                    eprintln!("[tray] 切换悬浮窗模式失败: {e}");
                }
            } else if id == "toggle_click_through" {
                let cur = app
                    .state::<AppState>()
                    .config
                    .read()
                    .map(|c| c.ui.click_through)
                    .unwrap_or(false);
                if let Err(e) = apply_click_through(app, !cur) {
                    eprintln!("[tray] 切换鼠标穿透失败: {e}");
                }
            } else if id == "toggle_countdown_mode" {
                let cur = app
                    .state::<AppState>()
                    .config
                    .read()
                    .map(|c| c.ui.countdown_mode)
                    .unwrap_or(false);
                if let Err(e) = apply_countdown_mode(app, !cur) {
                    eprintln!("[tray] 切换倒计时模式失败: {e}");
                }
            } else if id == "toggle_dnd" {
                let cur = app
                    .state::<AppState>()
                    .config
                    .read()
                    .map(|c| c.fatigue.dnd_mode)
                    .unwrap_or(false);
                if let Err(e) = apply_dnd_mode(app, !cur) {
                    eprintln!("[tray] 切换勿扰模式失败: {e}");
                }
            } else if id == "toggle_hide_in_game" {
                let cur = app
                    .state::<AppState>()
                    .config
                    .read()
                    .map(|c| c.ui.hide_in_game)
                    .unwrap_or(true);
                if let Err(e) = apply_hide_in_game(app, !cur) {
                    eprintln!("[tray] 切换打游戏自动隐藏失败: {e}");
                }
            } else if id == "toggle_capsule" {
                if let Some(win) = app.get_webview_window("main") {
                    let visible = win.is_visible().unwrap_or(false);
                    if visible {
                        app.state::<AppState>()
                            .user_hidden
                            .store(true, std::sync::atomic::Ordering::Release);
                        crate::hide_window_silently(&win);
                    } else {
                        app.state::<AppState>()
                            .user_hidden
                            .store(false, std::sync::atomic::Ordering::Release);
                        let is_ct = app
                            .state::<AppState>()
                            .config
                            .read()
                            .map(|c| c.ui.click_through)
                            .unwrap_or(false);
                        if is_ct {
                            let _ = apply_click_through(app, false);
                        }
                        crate::focus_window_reliably(&win);
                        let _ = app.emit("capsule://force-expand", ());
                    }
                }
            } else if id == "open_data_dir" {
                let data_dir = app.state::<AppState>().data_dir.clone();
                if let Err(e) = opener::open(&data_dir) {
                    eprintln!("[tray] 打开数据目录失败: {e}");
                }
            } else if id == "toggle_autostart" {
                let state = app.state::<AppState>();
                let new_cfg = {
                    if let Ok(mut guard) = state.config.write() {
                        guard.system.autostart = !guard.system.autostart;
                        Some(guard.clone())
                    } else {
                        None
                    }
                };
                if let Some(cfg) = new_cfg {
                    sync_autostart(app, cfg.system.autostart);
                    if let Err(e) = storage::save_config(&state.data_dir, &cfg) {
                        eprintln!("[tray] 保存自启配置失败: {e}");
                    }
                    let _ = rebuild_tray_menu(app);
                    let _ = app.emit("capsule://config-changed", &cfg);
                }
            } else if let Some(skin_id) = id.strip_prefix("skin::") {
                if let Err(e) = apply_skin_by_id(app, skin_id) {
                    eprintln!("[tray] 切换皮肤失败: {e}");
                }
            }
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let app = tray.app_handle();
                let (is_ct, is_floating, cur_mode, is_game_hidden) = {
                    let st = app.state::<AppState>();
                    let (ct, fl) = st
                        .config
                        .read()
                        .map(|c| (c.ui.click_through, c.ui.floating_mode))
                        .unwrap_or((false, false));
                    let mode = st
                        .window_mode
                        .read()
                        .map(|m| m.clone())
                        .unwrap_or_else(|_| "idle".to_string());
                    let gh = st.game_hidden.load(std::sync::atomic::Ordering::Acquire);
                    (ct, fl, mode, gh)
                };
                if is_ct {
                    let _ = apply_click_through(app, false);
                }
                if let Some(win) = app.get_webview_window("main") {
                    app.state::<AppState>()
                        .user_hidden
                        .store(false, std::sync::atomic::Ordering::Release);
                    let already_expanded = win.is_visible().unwrap_or(false)
                        && !is_game_hidden
                        && !is_floating
                        && matches!(cur_mode.as_str(), "expand" | "countdown");
                    if already_expanded {
                        let _ = app.emit("capsule://toggle-expand", ());
                    } else {
                        crate::focus_window_reliably(&win);
                        let _ = app.emit("capsule://force-expand", ());
                    }
                } else {
                    let _ = app.emit("capsule://force-expand", ());
                }
            }
        })
        .build(app)
        .map_err(|e| format!("初始化系统托盘失败: {e}"))?;

    rebuild_tray_menu(app)?;
    Ok(())
}

