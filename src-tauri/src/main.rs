#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod backup;
mod commands;
mod companion_ext;
mod config;
mod countdown;
mod executor;
mod fatigue;
mod game_detect;
mod history;
mod holidays;
mod ics;
mod ingest_server;
mod llm;
mod local_parser;
mod models;
mod passive_rules;
mod pet_input;
mod scheduler;
mod sensors;
mod skin;
use tauri_plugin_notification::NotificationExt;
mod storage;
mod watcher;

use crate::config::{resolve_app_data_dir, Config};
use crate::models::SkinPayload;
use crate::storage::{JsonTaskStore, TaskRepository};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;
use tauri::menu::{CheckMenuItemBuilder, MenuBuilder, MenuItemBuilder, SubmenuBuilder};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{
    AppHandle, Emitter, Manager, Monitor, PhysicalPosition, PhysicalSize, WebviewWindow,
    WindowEvent,
};
use tauri_plugin_autostart::ManagerExt as AutostartManagerExt;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

pub const MAIN_TRAY_ID: &str = "main-tray";

/// WebView2 极致低内存启动参数（参考 KuroCat 优化实践；必须与 tauri.conf.json 中 additionalBrowserArgs 逐字节一致，否则第 2 个窗口会触发 HRESULT 0x8007139F）
#[cfg(any(windows, test))]
pub const WEBVIEW_BROWSER_ARGS: &str = "--autoplay-policy=no-user-gesture-required --disable-background-networking --disable-sync --disable-extensions --disable-gpu-shader-disk-cache --disable-component-update --disable-default-apps --disable-domain-reliability --disable-speech-api --disable-print-preview --no-pings --renderer-process-limit=1 --num-raster-threads=1 --disk-cache-size=1048576 --disable-features=Translate,BackForwardCache,MediaRouter,OptimizationHints,SpareRendererForSitePerProcess,SpellCheck,AutofillServerCommunication,AudioServiceOutOfProcess,GlobalMediaControls,HardwareMediaKeyHandling,MediaSessionService,PictureInPicture,LiveCaption,HeavyAdIntervention,InterestFeedContentSuggestions,OptimizationTargetPrediction --js-flags=\"--max-old-space-size=48 --optimize-for-size\"";

const PET_MENU_IDLE_DESTROY_SECS: u64 = 15;

/// 应用全局共享状态
pub struct AppState {
    pub data_dir: PathBuf,
    pub config: Arc<RwLock<Config>>,
    pub store: Arc<dyn TaskRepository>,
    pub active_hotkey: Arc<Mutex<Option<String>>>,
    pub drag_offset: Arc<Mutex<Option<(f64, f64)>>>,
    pub drag_seq: Arc<AtomicU64>,
    pub window_mode: Arc<RwLock<String>>,
    /// 当前激活皮肤的布局元数据（用于决定 idle 态是 8px 侧边条还是外挂桌宠尺寸）
    pub active_skin_layout: Arc<RwLock<models::SkinLayout>>,
    pub parse_cache: Arc<Mutex<llm::ParseCache>>,
    pub parse_stats: Arc<Mutex<models::ParseStats>>,
    pub history: Arc<history::HistoryStore>,
    pub countdown: Arc<countdown::CountdownManager>,
    pub fatigue: Arc<fatigue::FatigueEngine>,
    pub missed_digest: Arc<scheduler::MissedDigestManager>,
    /// 最近一次收到浏览器伴侣扩展心跳或上报的时间戳（Epoch ms），用于扩展在线状态显示
    pub last_browser_ext_seen_ms: Arc<AtomicU64>,
    /// 最近一次收到新版极速伴侣扩展（fast=true）心跳或上报的时间戳，用于桌面识屏安全退让
    pub last_fast_browser_ext_seen_ms: Arc<AtomicU64>,
    /// 最近一次收到新版极速伴侣扩展（fast=true）心跳或上报的当前浏览器页面标题，用于按标签页精准退让
    pub last_fast_browser_ext_title: Arc<RwLock<String>>,
    /// 事件驱动精准调度器唤醒信号（任务/配置/倒计时变更后立刻重新计算最近唤醒时刻）
    pub scheduler_wake: Arc<tokio::sync::Notify>,
    /// 全局热键注册警告/降级提示（为空表示用户指定热键已正常激活）
    pub hotkey_warning: Arc<RwLock<Option<String>>>,
    /// 右键快捷浮窗最近一次打开或交互的时间戳（用于失焦自动收起时的防误关闭宽限）
    pub pet_menu_opened_at: Arc<Mutex<std::time::Instant>>,
    /// 右键快捷浮窗当前是否可见
    pub pet_menu_visible: Arc<AtomicBool>,
    /// 右键快捷浮窗关闭代次计数器（隐藏 15 秒未再打开时自动销毁释放 WebView2 渲染资源）
    pub pet_menu_close_gen: Arc<AtomicU64>,
    /// 右键快捷浮窗当前是否正在拖拽标题栏（拖拽期间禁止失焦自动隐藏）
    pub pet_menu_dragging: Arc<AtomicBool>,
    /// 桌宠拖动过程中的实时边框藏匿预览侧（"none" | "left" | "right"）
    pub pet_drag_peek_preview: Arc<Mutex<String>>,
    /// 桌宠因长时间不打字自动缩边前记住的原位置（再次打字时自动滑回原位）
    pub pet_auto_peek_saved_pos: Arc<Mutex<Option<(i32, i32)>>>,
    /// 当前是否因检测到前台运行 PC 游戏而处于自动隐藏态
    pub game_hidden: Arc<AtomicBool>,
    /// 本次进入游戏隐藏态时是否实际隐藏了原本可见的主窗口（避免覆盖用户手动隐藏）
    pub game_did_hide_window: Arc<AtomicBool>,
    /// 当前识别到的前台游戏显示名称（仅用于状态反馈）
    pub active_game_name: Arc<RwLock<Option<String>>>,
    /// 桌宠待机透明空白区像素级动态鼠标穿透态（仅在 pet+idle+!floating 下启用，防止大透明矩形挡住底层点击）
    pub pet_passthrough: Arc<AtomicBool>,
}

/// 解析当前生效的缓存与历史存储根目录
pub fn current_storage_root(state: &AppState) -> PathBuf {
    let custom = state
        .config
        .read()
        .map(|c| c.system.storage_dir.clone())
        .unwrap_or_default();
    history::resolve_storage_root(&state.data_dir, &custom)
}

/// 根据贴边方向与垂直比例计算窗口左上角物理坐标，并保留上下安全边距避免溢出屏幕
pub fn compute_dock_position(
    mon_pos: (i32, i32),
    mon_size: (u32, u32),
    scale_factor: f64,
    win_size: (u32, u32),
    dock_edge: &str,
    dock_y_ratio: f64,
) -> (i32, i32) {
    let (mx, my) = mon_pos;
    let (mw, mh) = (mon_size.0 as i32, mon_size.1 as i32);
    let (ww, wh) = (win_size.0 as i32, win_size.1 as i32);

    let x = if dock_edge == "left" {
        mx
    } else {
        mx + mw - ww
    };

    let ratio = if dock_y_ratio.is_finite() {
        dock_y_ratio.clamp(0.05, 0.95)
    } else {
        0.5
    };
    let margin = (12.0 * scale_factor.max(1.0)).round() as i32;
    let min_y = my + margin;
    let max_y = (my + mh - wh - margin).max(min_y);
    let desired_center_y = my as f64 + (mh as f64) * ratio;
    let raw_y = (desired_center_y - (wh as f64) / 2.0).round() as i32;
    let y = raw_y.clamp(min_y, max_y);

    (x, y)
}

/// 根据当前窗口在显示器上的位置判定应吸附左/右边缘与新的垂直锚定比例
pub fn compute_snap_result(
    win_pos: (i32, i32),
    win_size: (u32, u32),
    mon_pos: (i32, i32),
    mon_size: (u32, u32),
) -> (&'static str, f64) {
    let win_center_x = win_pos.0 as f64 + (win_size.0 as f64) / 2.0;
    let win_center_y = win_pos.1 as f64 + (win_size.1 as f64) / 2.0;

    let mon_mid_x = mon_pos.0 as f64 + (mon_size.0 as f64) / 2.0;
    let edge = if win_center_x < mon_mid_x {
        "left"
    } else {
        "right"
    };

    let mh = (mon_size.1 as f64).max(1.0);
    let ratio = ((win_center_y - mon_pos.1 as f64) / mh).clamp(0.05, 0.95);
    (edge, ratio)
}

fn find_monitor_at_point(window: &WebviewWindow, px: i32, py: i32) -> Option<Monitor> {
    if let Ok(monitors) = window.available_monitors() {
        for mon in monitors {
            let pos = mon.position();
            let size = mon.size();
            if px >= pos.x
                && px < pos.x + size.width as i32
                && py >= pos.y
                && py < pos.y + size.height as i32
            {
                return Some(mon);
            }
        }
    }

    window
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| window.primary_monitor().ok().flatten())
        .or_else(|| {
            window
                .available_monitors()
                .ok()
                .and_then(|list| list.into_iter().next())
        })
}

/// 根据悬浮窗坐标与屏幕边界计算安全不溢出的常驻悬浮位置
pub fn compute_floating_position(
    mon_pos: (i32, i32),
    mon_size: (u32, u32),
    scale_factor: f64,
    win_size: (u32, u32),
    dock_edge: &str,
    dock_y_ratio: f64,
    float_x: Option<i32>,
    float_y: Option<i32>,
) -> (i32, i32) {
    let (mx, my) = mon_pos;
    let (mw, mh) = (mon_size.0 as i32, mon_size.1 as i32);
    let (ww, wh) = (win_size.0 as i32, win_size.1 as i32);

    let margin = (8.0 * scale_factor.max(1.0)).round() as i32;
    let min_x = mx + margin;
    let max_x = (mx + mw - ww - margin).max(min_x);
    let min_y = my + margin;
    let max_y = (my + mh - wh - margin).max(min_y);

    if let (Some(fx), Some(fy)) = (float_x, float_y) {
        return (fx.clamp(min_x, max_x), fy.clamp(min_y, max_y));
    }

    let edge_inset = (16.0 * scale_factor.max(1.0)).round() as i32;
    let default_x = if dock_edge == "left" {
        mx + edge_inset
    } else {
        mx + mw - ww - edge_inset
    };
    let ratio = if dock_y_ratio.is_finite() {
        dock_y_ratio.clamp(0.05, 0.95)
    } else {
        0.5
    };
    let desired_center_y = my as f64 + (mh as f64) * ratio;
    let default_y = (desired_center_y - (wh as f64) / 2.0).round() as i32;

    (default_x.clamp(min_x, max_x), default_y.clamp(min_y, max_y))
}

#[cfg(windows)]
fn set_window_no_activate(window: &WebviewWindow, enable: bool) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetWindowLongPtrW, GWL_EXSTYLE, WS_EX_NOACTIVATE,
    };
    if let Ok(hwnd) = window.hwnd() {
        unsafe {
            let hwnd_sys = hwnd.0 as windows_sys::Win32::Foundation::HWND;
            let ex_style = GetWindowLongPtrW(hwnd_sys, GWL_EXSTYLE);
            let next_style = if enable {
                ex_style | (WS_EX_NOACTIVATE as isize)
            } else {
                ex_style & !(WS_EX_NOACTIVATE as isize)
            };
            if next_style != ex_style {
                SetWindowLongPtrW(hwnd_sys, GWL_EXSTYLE, next_style);
            }
        }
    }
}

#[cfg(not(windows))]
fn set_window_no_activate(_window: &WebviewWindow, _enable: bool) {}

#[cfg(windows)]
fn show_window_no_activate(window: &WebviewWindow) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
    };
    if let Ok(hwnd) = window.hwnd() {
        unsafe {
            let hwnd_sys = hwnd.0 as windows_sys::Win32::Foundation::HWND;
            SetWindowPos(
                hwnd_sys,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
    } else {
        let _ = window.show();
        let _ = window.set_always_on_top(true);
    }
}

#[cfg(not(windows))]
fn show_window_no_activate(window: &WebviewWindow) {
    let _ = window.show();
    let _ = window.set_always_on_top(true);
}

/// 根据状态与模式动态调整胶囊窗口尺寸、位置与焦点策略
pub fn apply_capsule_window_geometry_opts(
    app: &AppHandle,
    mode: &str,
    desired_height: Option<f64>,
    focus_override: Option<bool>,
) -> Result<(), String> {
    let window = app
        .get_webview_window("main")
        .ok_or_else(|| "未找到主胶囊窗口".to_string())?;

    let state = app.state::<AppState>();
    state.drag_seq.fetch_add(1, Ordering::SeqCst);

    let ui_cfg = {
        let guard = state
            .config
            .read()
            .map_err(|_| "读取配置锁失败".to_string())?;
        guard.ui.clone()
    };

    // 常驻悬浮窗模式下拦截多余 idle 收缩，映射回常驻主态
    let effective_mode = if ui_cfg.floating_mode && mode == "idle" {
        if ui_cfg.countdown_mode {
            "countdown"
        } else {
            "expand"
        }
    } else {
        mode
    };

    if let Ok(mut mode_guard) = state.window_mode.write() {
        *mode_guard = effective_mode.to_string();
    }

    let skin_layout = state
        .active_skin_layout
        .read()
        .map(|l| l.clone())
        .unwrap_or_default();
    let is_pet_skin = skin_layout.is_pet_mode();

    let monitor = if ui_cfg.floating_mode {
        if let (Some(fx), Some(fy)) = (ui_cfg.float_x, ui_cfg.float_y) {
            find_monitor_at_point(&window, fx, fy)
        } else {
            None
        }
    } else if is_pet_skin {
        if let (Some(px), Some(py)) = (ui_cfg.pet_x, ui_cfg.pet_y) {
            find_monitor_at_point(&window, px, py)
        } else {
            None
        }
    } else {
        None
    }
    .or_else(|| window.current_monitor().ok().flatten())
    .or_else(|| window.primary_monitor().ok().flatten())
    .or_else(|| {
        window
            .available_monitors()
            .ok()
            .and_then(|list| list.into_iter().next())
    });

    let scale = ui_cfg.ui_scale.clamp(0.70, 1.50);
    let minimal_ct = ui_cfg.floating_mode && ui_cfg.click_through;

    let (logical_w, logical_h) = match effective_mode {
        "expand" => {
            if minimal_ct {
                (
                    260.0 * scale,
                    desired_height
                        .unwrap_or(96.0 * scale)
                        .clamp(54.0 * scale, 420.0 * scale),
                )
            } else {
                (
                    344.0 * scale,
                    desired_height
                        .unwrap_or(340.0 * scale)
                        .clamp(200.0 * scale, 660.0 * scale),
                )
            }
        }
        "countdown" => {
            if minimal_ct {
                (
                    228.0 * scale,
                    desired_height
                        .unwrap_or(92.0 * scale)
                        .clamp(64.0 * scale, 220.0 * scale),
                )
            } else {
                (
                    316.0 * scale,
                    desired_height
                        .unwrap_or(246.0 * scale)
                        .clamp(170.0 * scale, 460.0 * scale),
                )
            }
        }
        "alert" => (
            344.0 * scale,
            desired_height
                .unwrap_or(246.0 * scale)
                .clamp(180.0 * scale, 480.0 * scale),
        ),
        "launch" => (
            344.0 * scale,
            desired_height
                .unwrap_or(146.0 * scale)
                .clamp(104.0 * scale, 300.0 * scale),
        ),
        "suggest" => (
            288.0 * scale,
            desired_height
                .unwrap_or(178.0 * scale)
                .clamp(132.0 * scale, 380.0 * scale),
        ),
        "toast" => (
            312.0 * scale,
            desired_height
                .unwrap_or(114.0 * scale)
                .clamp(84.0 * scale, 300.0 * scale),
        ),
        _ => {
            if is_pet_skin {
                let (pw, ph) = skin_layout.normalized_idle_size();
                (pw * scale, ph * scale)
            } else {
                (8.0, 96.0)
            }
        }
    };

    if let Some(mon) = monitor {
        let sf = mon.scale_factor();
        let m_pos = mon.position();
        let m_size = mon.size();

        let pw_cap = m_size.width.saturating_sub(32).max(6);
        let ph_cap = m_size.height.saturating_sub(32).max(40);
        let pw = ((logical_w * sf).round().max(6.0) as u32).min(pw_cap);
        let ph = ((logical_h * sf).round().max(40.0) as u32).min(ph_cap);

        let (x, y) = if ui_cfg.floating_mode && effective_mode != "idle" {
            compute_floating_position(
                (m_pos.x, m_pos.y),
                (m_size.width, m_size.height),
                sf,
                (pw, ph),
                &ui_cfg.dock_edge,
                ui_cfg.dock_y_ratio,
                ui_cfg.float_x,
                ui_cfg.float_y,
            )
        } else if effective_mode == "idle"
            && is_pet_skin
            && (ui_cfg.pet_peek_edge == "left" || ui_cfg.pet_peek_edge == "right")
        {
            // 手动缩进边框探头时严格紧贴屏幕最外侧 0px 边缘，使小猫爪正好扒住边框无悬空缝隙
            let flush_x = if ui_cfg.pet_peek_edge == "left" {
                m_pos.x
            } else {
                m_pos.x + (m_size.width as i32) - (pw as i32)
            };
            let min_y = m_pos.y;
            let max_y = (m_pos.y + m_size.height as i32 - ph as i32).max(min_y);
            let default_y = m_pos.y
                + (((m_size.height as i32 - ph as i32).max(0)) as f64
                    * ui_cfg.dock_y_ratio.clamp(0.05, 0.95))
                .round() as i32;
            let flush_y = ui_cfg.pet_y.unwrap_or(default_y).clamp(min_y, max_y);
            (flush_x, flush_y)
        } else if is_pet_skin && ui_cfg.pet_x.is_some() && ui_cfg.pet_y.is_some() {
            let px = ui_cfg.pet_x.unwrap();
            let py = ui_cfg.pet_y.unwrap();
            let margin = (6.0 * sf.max(1.0)).round() as i32;
            let min_x = m_pos.x + margin;
            let max_x = (m_pos.x + m_size.width as i32 - pw as i32 - margin).max(min_x);
            let min_y = m_pos.y + margin;
            let max_y = (m_pos.y + m_size.height as i32 - ph as i32 - margin).max(min_y);
            if effective_mode == "idle" {
                (px.clamp(min_x, max_x), py.clamp(min_y, max_y))
            } else {
                // 桌宠自由停靠在桌面时，点击或提醒弹出就近在桌宠原位展开，收起后原位回到桌宠
                let (idle_w, idle_h) = skin_layout.normalized_idle_size();
                let pet_pw = (idle_w * scale * sf).round() as i32;
                let pet_ph = (idle_h * scale * sf).round() as i32;
                let pet_cx = px + pet_pw / 2;
                let pet_cy = py + pet_ph / 2;
                let mon_mid_x = m_pos.x + (m_size.width as i32) / 2;
                let desired_x = if pet_cx >= mon_mid_x {
                    px + pet_pw - pw as i32
                } else {
                    px
                };
                let desired_y = pet_cy - (ph as i32) / 2;
                (desired_x.clamp(min_x, max_x), desired_y.clamp(min_y, max_y))
            }
        } else {
            compute_dock_position(
                (m_pos.x, m_pos.y),
                (m_size.width, m_size.height),
                sf,
                (pw, ph),
                &ui_cfg.dock_edge,
                ui_cfg.dock_y_ratio,
            )
        };

        window
            .set_size(PhysicalSize::new(pw, ph))
            .map_err(|e| format!("调整窗口尺寸失败: {e}"))?;
        window
            .set_position(PhysicalPosition::new(x, y))
            .map_err(|e| format!("调整窗口位置失败: {e}"))?;
    } else {
        window
            .set_size(tauri::LogicalSize::new(logical_w, logical_h))
            .map_err(|e| format!("调整窗口逻辑尺寸失败: {e}"))?;
    }

    if effective_mode != "idle" {
        if let Ok(mut saved) = state.pet_auto_peek_saved_pos.lock() {
            *saved = None;
        }
    }

    let is_game_hidden = state.game_hidden.load(Ordering::Acquire);

    if effective_mode == "suggest"
        || effective_mode == "toast"
        || effective_mode == "alert"
        || effective_mode == "launch"
    {
        // 到期弹窗/建议/轻提示即便处于悬浮穿透模式也必须临时可点击，且禁止抢占前台焦点；
        // 打游戏自动隐藏期间禁止被动轻建议/Toast/执行气泡弹窗打断游戏，仅放行紧急 alert 提醒
        state.pet_passthrough.store(false, Ordering::Release);
        let _ = window.set_ignore_cursor_events(false);
        set_window_no_activate(&window, true);
        if !is_game_hidden || effective_mode == "alert" {
            show_window_no_activate(&window);
        }
    } else if ui_cfg.floating_mode {
        state.pet_passthrough.store(false, Ordering::Release);
        set_window_no_activate(&window, false);
        if focus_override == Some(true) && !ui_cfg.click_through {
            let _ = window.set_ignore_cursor_events(false);
            let _ = window.show();
            let _ = window.set_always_on_top(true);
            let _ = window.set_focus();
        } else {
            let _ = window.set_ignore_cursor_events(ui_cfg.click_through);
            if !is_game_hidden {
                show_window_no_activate(&window);
            }
        }
    } else {
        state.pet_passthrough.store(false, Ordering::Release);
        let _ = window.set_ignore_cursor_events(false);
        match effective_mode {
            "expand" | "countdown" => {
                set_window_no_activate(&window, false);
                if focus_override != Some(false) {
                    let _ = window.show();
                    let _ = window.set_always_on_top(true);
                    let _ = window.set_focus();
                } else if !is_game_hidden {
                    show_window_no_activate(&window);
                }
            }
            _ => {
                set_window_no_activate(&window, false);
                if is_game_hidden {
                    let _ = window.hide();
                } else {
                    let _ = window.set_always_on_top(true);
                }
            }
        }
    }

    Ok(())
}

/// 根据状态与贴边方向动态调整胶囊窗口物理尺寸和屏幕边缘位置
pub fn apply_capsule_window_geometry(
    app: &AppHandle,
    mode: &str,
    desired_height: Option<f64>,
) -> Result<(), String> {
    apply_capsule_window_geometry_opts(app, mode, desired_height, None)
}

/// 开始手动拖动：记录光标相对窗口左上角的物理偏移，中止正在进行的磁吸动画
/// 参考 KuroCat detect_corner_safe_peek_edge：判断桌宠拖动是否已推入屏幕左/右边框触发藏匿探头
pub fn detect_pet_peek_edge(
    cursor_x: i32,
    cursor_y: i32,
    win_x: i32,
    win_w: i32,
    m_x: i32,
    m_y: i32,
    m_w: i32,
    m_h: i32,
) -> &'static str {
    let m_r = m_x + m_w;
    let m_b = m_y + m_h;
    let left_push = m_x - win_x;
    let right_push = (win_x + win_w) - m_r;
    let deep_side = ((win_w as f64) * 0.16).round() as i32;
    let very_deep_side = ((win_w as f64) * 0.25).round() as i32;
    let mild_side = ((win_w as f64) * 0.04).round() as i32;

    let cursor_at_left = cursor_x <= m_x + 12;
    let cursor_at_right = cursor_x >= m_r - 12;

    // 96px 四角安全区：停靠在角落时不轻易误触侧边藏匿，除非用户明确深度推进边框
    let corner_guard = 96;
    let in_corner = ((cursor_x - m_x) < corner_guard || (m_r - cursor_x) < corner_guard)
        && ((cursor_y - m_y) < corner_guard || (m_b - cursor_y) < corner_guard);
    if in_corner {
        if left_push >= very_deep_side {
            return "left";
        }
        if right_push >= very_deep_side {
            return "right";
        }
        return "none";
    }

    if (cursor_at_left && left_push >= mild_side) || left_push >= deep_side {
        return "left";
    }
    if (cursor_at_right && right_push >= mild_side) || right_push >= deep_side {
        return "right";
    }
    "none"
}

/// 长时间不打字时自动将自由停靠中的桌宠平滑滑入最近屏幕侧边框，打字唤醒后自动滑回原位
pub fn set_pet_auto_peek(app: &AppHandle, active: bool) -> Result<String, String> {
    let window = app
        .get_webview_window("main")
        .ok_or_else(|| "未找到主胶囊窗口".to_string())?;
    let state = app.state::<AppState>();
    if state.game_hidden.load(Ordering::Acquire) {
        return Ok("none".to_string());
    }

    let (is_pet_idle, dock_edge, saved_free_pos, manual_peek) = {
        let is_pet = state
            .active_skin_layout
            .read()
            .map(|l| l.is_pet_mode())
            .unwrap_or(false);
        let is_idle = state
            .window_mode
            .read()
            .map(|m| m.as_str() == "idle")
            .unwrap_or(false);
        let cfg = state
            .config
            .read()
            .map(|c| c.clone())
            .unwrap_or_default();
        let free = match (cfg.ui.pet_x, cfg.ui.pet_y) {
            (Some(px), Some(py)) => Some((px, py)),
            _ => None,
        };
        (
            is_pet && is_idle && !cfg.ui.floating_mode,
            cfg.ui.dock_edge,
            free,
            cfg.ui.pet_peek_edge,
        )
    };

    if !is_pet_idle {
        return Ok("none".to_string());
    }
    if manual_peek == "left" || manual_peek == "right" {
        return Ok(manual_peek);
    }

    let win_pos = window
        .outer_position()
        .map_err(|e| format!("读取桌宠位置失败: {e}"))?;
    let win_size = window
        .outer_size()
        .map_err(|e| format!("读取桌宠尺寸失败: {e}"))?;
    let cx = win_pos.x + (win_size.width as i32) / 2;
    let cy = win_pos.y + (win_size.height as i32) / 2;
    let monitor = find_monitor_at_point(&window, cx, cy)
        .or_else(|| window.current_monitor().ok().flatten())
        .or_else(|| window.primary_monitor().ok().flatten());

    if active {
        let Some(mon) = monitor else {
            return Ok(if dock_edge == "left" {
                "left".to_string()
            } else {
                "right".to_string()
            });
        };
        let m_pos = mon.position();
        let m_size = mon.size();
        let mid_x = m_pos.x + (m_size.width as i32) / 2;
        let edge = if cx < mid_x { "left" } else { "right" };
        let flush_x = if edge == "left" {
            m_pos.x
        } else {
            m_pos.x + (m_size.width as i32) - (win_size.width as i32)
        };
        if (win_pos.x - flush_x).abs() > 4 {
            if let Ok(mut guard) = state.pet_auto_peek_saved_pos.lock() {
                if guard.is_none() {
                    *guard = Some((win_pos.x, win_pos.y));
                }
            }
            let _ = window.set_position(PhysicalPosition::new(flush_x, win_pos.y));
        }
        Ok(edge.to_string())
    } else {
        let restore_pos = state
            .pet_auto_peek_saved_pos
            .lock()
            .ok()
            .and_then(|mut g| g.take())
            .or(saved_free_pos);
        if let Some((rx, ry)) = restore_pos {
            if (win_pos.x - rx).abs() > 4 || (win_pos.y - ry).abs() > 4 {
                let _ = window.set_position(PhysicalPosition::new(rx, ry));
            }
        }
        Ok("none".to_string())
    }
}

pub fn begin_capsule_drag(app: &AppHandle) -> Result<(), String> {
    let window = app
        .get_webview_window("main")
        .ok_or_else(|| "未找到主胶囊窗口".to_string())?;
    let state = app.state::<AppState>();
    state.pet_passthrough.store(false, Ordering::Release);
    let _ = window.set_ignore_cursor_events(false);
    state.drag_seq.fetch_add(1, Ordering::SeqCst);
    if let Ok(mut g) = state.pet_drag_peek_preview.lock() {
        *g = "none".to_string();
    }
    if let Ok(mut g) = state.pet_auto_peek_saved_pos.lock() {
        *g = None;
    }

    let cursor = window
        .cursor_position()
        .map_err(|e| format!("读取鼠标坐标失败: {e}"))?;
    let win_pos = window
        .outer_position()
        .map_err(|e| format!("读取窗口位置失败: {e}"))?;

    let mut guard = state
        .drag_offset
        .lock()
        .map_err(|_| "获取拖动状态锁失败".to_string())?;
    *guard = Some((cursor.x - win_pos.x as f64, cursor.y - win_pos.y as f64));
    Ok(())
}

/// 拖动过程中实时更新窗口位置
pub fn update_capsule_drag(app: &AppHandle) -> Result<(), String> {
    let window = app
        .get_webview_window("main")
        .ok_or_else(|| "未找到主胶囊窗口".to_string())?;
    let state = app.state::<AppState>();

    let offset = {
        let guard = state
            .drag_offset
            .lock()
            .map_err(|_| "获取拖动状态锁失败".to_string())?;
        *guard
    };
    let Some((dx, dy)) = offset else {
        return Ok(());
    };

    let cursor = window
        .cursor_position()
        .map_err(|e| format!("读取鼠标坐标失败: {e}"))?;
    let win_size = window
        .outer_size()
        .map_err(|e| format!("读取窗口尺寸失败: {e}"))?;

    let is_floating = state
        .config
        .read()
        .map(|c| c.ui.floating_mode)
        .unwrap_or(false);
    let is_pet_idle = state
        .active_skin_layout
        .read()
        .map(|l| l.is_pet_mode())
        .unwrap_or(false)
        && state
            .window_mode
            .read()
            .map(|m| m.as_str() == "idle")
            .unwrap_or(false);

    let mut target_x = (cursor.x - dx).round() as i32;
    let mut target_y = (cursor.y - dy).round() as i32;

    if let Some(mon) = find_monitor_at_point(&window, cursor.x.round() as i32, cursor.y.round() as i32)
    {
        let m_pos = mon.position();
        let m_size = mon.size();
        if is_pet_idle {
            // 允许桌宠向左右屏幕边框推进最多 28% 宽度以触发 KuroCat 风格贴边躲猫猫预览
            let overhang = ((win_size.width as f64) * 0.28).round() as i32;
            let min_x = m_pos.x - overhang;
            let max_x = (m_pos.x + m_size.width as i32 - win_size.width as i32 + overhang).max(min_x);
            target_x = target_x.clamp(min_x, max_x);
            let min_y = m_pos.y;
            let max_y = (m_pos.y + m_size.height as i32 - win_size.height as i32).max(min_y);
            target_y = target_y.clamp(min_y, max_y);

            let preview = detect_pet_peek_edge(
                cursor.x.round() as i32,
                cursor.y.round() as i32,
                target_x,
                win_size.width as i32,
                m_pos.x,
                m_pos.y,
                m_size.width as i32,
                m_size.height as i32,
            );
            let mut changed = false;
            if let Ok(mut prev) = state.pet_drag_peek_preview.lock() {
                if prev.as_str() != preview {
                    *prev = preview.to_string();
                    changed = true;
                }
            }
            if changed {
                let _ = app.emit("capsule://pet-peek-preview", preview);
            }
        } else {
            if is_floating {
                let min_x = m_pos.x;
                let max_x = (m_pos.x + m_size.width as i32 - win_size.width as i32).max(min_x);
                target_x = target_x.clamp(min_x, max_x);
            }
            let min_y = m_pos.y;
            let max_y = (m_pos.y + m_size.height as i32 - win_size.height as i32).max(min_y);
            target_y = target_y.clamp(min_y, max_y);
        }
    }

    window
        .set_position(PhysicalPosition::new(target_x, target_y))
        .map_err(|e| format!("更新窗口位置失败: {e}"))?;
    Ok(())
}

/// 结束拖动：悬浮窗模式记忆自由坐标不贴边吸附；贴边模式自动吸附左右边缘并播放补间动画
pub async fn end_capsule_drag(app: &AppHandle) -> Result<Config, String> {
    let window = app
        .get_webview_window("main")
        .ok_or_else(|| "未找到主胶囊窗口".to_string())?;
    let state = app.state::<AppState>();

    if let Ok(mut guard) = state.drag_offset.lock() {
        *guard = None;
    }

    let seq = state.drag_seq.fetch_add(1, Ordering::SeqCst) + 1;

    let win_pos = window
        .outer_position()
        .map_err(|e| format!("读取窗口位置失败: {e}"))?;
    let win_size = window
        .outer_size()
        .map_err(|e| format!("读取窗口尺寸失败: {e}"))?;

    let is_floating = state
        .config
        .read()
        .map(|c| c.ui.floating_mode)
        .unwrap_or(false);

    let center_x = win_pos.x + (win_size.width as i32) / 2;
    let center_y = win_pos.y + (win_size.height as i32) / 2;
    let monitor = find_monitor_at_point(&window, center_x, center_y);

    if is_floating {
        let (clamped_x, clamped_y) = if let Some(mon) = monitor {
            let m_pos = mon.position();
            let m_size = mon.size();
            let sf = mon.scale_factor();
            let margin = (8.0 * sf.max(1.0)).round() as i32;
            let min_x = m_pos.x + margin;
            let max_x = (m_pos.x + m_size.width as i32 - win_size.width as i32 - margin).max(min_x);
            let min_y = m_pos.y + margin;
            let max_y =
                (m_pos.y + m_size.height as i32 - win_size.height as i32 - margin).max(min_y);
            (win_pos.x.clamp(min_x, max_x), win_pos.y.clamp(min_y, max_y))
        } else {
            (win_pos.x, win_pos.y)
        };

        let _ = window.set_position(PhysicalPosition::new(clamped_x, clamped_y));

        let updated_cfg = {
            let mut guard = state
                .config
                .write()
                .map_err(|_| "写入配置锁失败".to_string())?;
            guard.ui.float_x = Some(clamped_x);
            guard.ui.float_y = Some(clamped_y);
            guard.validate()?;
            guard.clone()
        };

        if let Err(e) = storage::save_config(&state.data_dir, &updated_cfg) {
            eprintln!("[drag] 保存悬浮窗位置失败: {e}");
        }
        let _ = app.emit("capsule://config-changed", &updated_cfg);
        return Ok(updated_cfg);
    }

    let (is_pet_free_idle, _) = {
        let layout = state
            .active_skin_layout
            .read()
            .map(|l| l.clone())
            .unwrap_or_default();
        let is_idle = state
            .window_mode
            .read()
            .map(|m| m.as_str() == "idle")
            .unwrap_or(false);
        (is_idle && layout.is_pet_mode() && layout.pet_free_drag, layout)
    };

    // 桌宠待机自由停靠 + 推入左右边框藏匿模式
    if is_pet_free_idle {
        if let Ok(mut prev) = state.pet_drag_peek_preview.lock() {
            *prev = "none".to_string();
        }
        let _ = app.emit("capsule://pet-peek-preview", "none");

        if let Some(mon) = monitor.as_ref() {
            let m_pos = mon.position();
            let m_size = mon.size();
            let sf = mon.scale_factor();
            let cursor_pt = window
                .cursor_position()
                .map(|p| (p.x.round() as i32, p.y.round() as i32))
                .unwrap_or((center_x, center_y));

            // 1. 检测是否主动推进左右屏幕边框 -> 缩进边框探头藏匿（参考 KuroCat）
            let peek_edge = detect_pet_peek_edge(
                cursor_pt.0,
                cursor_pt.1,
                win_pos.x,
                win_size.width as i32,
                m_pos.x,
                m_pos.y,
                m_size.width as i32,
                m_size.height as i32,
            );
            if peek_edge != "none" {
                let flush_x = if peek_edge == "left" {
                    m_pos.x
                } else {
                    m_pos.x + (m_size.width as i32) - (win_size.width as i32)
                };
                let margin = (8.0 * sf.max(1.0)).round() as i32;
                let min_y = m_pos.y + margin;
                let max_y = (m_pos.y + m_size.height as i32 - win_size.height as i32 - margin).max(min_y);
                let cy = win_pos.y.clamp(min_y, max_y);
                let _ = window.set_position(PhysicalPosition::new(flush_x, cy));

                let (_, ratio) = compute_snap_result(
                    (flush_x, cy),
                    (win_size.width, win_size.height),
                    (m_pos.x, m_pos.y),
                    (m_size.width, m_size.height),
                );
                let updated_cfg = {
                    let mut guard = state
                        .config
                        .write()
                        .map_err(|_| "写入配置锁失败".to_string())?;
                    guard.ui.dock_edge = peek_edge.to_string();
                    guard.ui.dock_y_ratio = ratio;
                    guard.ui.pet_x = None;
                    guard.ui.pet_y = None;
                    guard.ui.pet_peek_edge = peek_edge.to_string();
                    guard.validate()?;
                    guard.clone()
                };
                if let Err(e) = storage::save_config(&state.data_dir, &updated_cfg) {
                    eprintln!("[drag] 保存桌宠贴边藏匿状态失败: {e}");
                }
                let _ = app.emit("capsule://config-changed", &updated_cfg);
                return Ok(updated_cfg);
            }

            // 2. 否则解除手动藏匿：放桌面中央/角落则停在原位，距边缘 24px 内柔和贴边正坐
            let snap_px = (24.0 * sf.max(1.0)).round() as i32;
            let near_left = (win_pos.x - m_pos.x).abs() <= snap_px;
            let near_right =
                ((m_pos.x + m_size.width as i32) - (win_pos.x + win_size.width as i32)).abs()
                    <= snap_px;

            if !near_left && !near_right {
                let margin = (4.0 * sf.max(1.0)).round() as i32;
                let min_x = m_pos.x + margin;
                let max_x = (m_pos.x + m_size.width as i32 - win_size.width as i32 - margin).max(min_x);
                let min_y = m_pos.y + margin;
                let max_y = (m_pos.y + m_size.height as i32 - win_size.height as i32 - margin).max(min_y);
                let cx = win_pos.x.clamp(min_x, max_x);
                let cy = win_pos.y.clamp(min_y, max_y);
                let _ = window.set_position(PhysicalPosition::new(cx, cy));

                let (edge, ratio) = compute_snap_result(
                    (cx, cy),
                    (win_size.width, win_size.height),
                    (m_pos.x, m_pos.y),
                    (m_size.width, m_size.height),
                );
                let updated_cfg = {
                    let mut guard = state
                        .config
                        .write()
                        .map_err(|_| "写入配置锁失败".to_string())?;
                    guard.ui.pet_x = Some(cx);
                    guard.ui.pet_y = Some(cy);
                    guard.ui.dock_edge = edge.to_string();
                    guard.ui.dock_y_ratio = ratio;
                    guard.ui.pet_peek_edge = "none".to_string();
                    guard.validate()?;
                    guard.clone()
                };
                if let Err(e) = storage::save_config(&state.data_dir, &updated_cfg) {
                    eprintln!("[drag] 保存桌宠自由停靠位置失败: {e}");
                }
                let _ = app.emit("capsule://config-changed", &updated_cfg);
                return Ok(updated_cfg);
            }
        }
    }

    let (new_edge, new_y_ratio, target_pos) = if let Some(mon) = monitor {
        let m_pos = mon.position();
        let m_size = mon.size();
        let sf = mon.scale_factor();
        let (edge, ratio) = compute_snap_result(
            (win_pos.x, win_pos.y),
            (win_size.width, win_size.height),
            (m_pos.x, m_pos.y),
            (m_size.width, m_size.height),
        );
        let target = compute_dock_position(
            (m_pos.x, m_pos.y),
            (m_size.width, m_size.height),
            sf,
            (win_size.width, win_size.height),
            edge,
            ratio,
        );
        (edge.to_string(), ratio, Some(target))
    } else {
        let cfg_guard = state
            .config
            .read()
            .map_err(|_| "读取配置锁失败".to_string())?;
        (
            cfg_guard.ui.dock_edge.clone(),
            cfg_guard.ui.dock_y_ratio,
            None,
        )
    };

    let updated_cfg = {
        let mut guard = state
            .config
            .write()
            .map_err(|_| "写入配置锁失败".to_string())?;
        guard.ui.dock_edge = new_edge;
        guard.ui.dock_y_ratio = new_y_ratio;
        guard.ui.pet_x = None;
        guard.ui.pet_y = None;
        guard.ui.pet_peek_edge = "none".to_string();
        guard.validate()?;
        guard.clone()
    };

    if let Err(e) = storage::save_config(&state.data_dir, &updated_cfg) {
        eprintln!("[drag] 保存贴边位置配置失败: {e}");
    }

    if let Some((tx, ty)) = target_pos {
        let start_x = win_pos.x as f64;
        let start_y = win_pos.y as f64;
        let end_x = tx as f64;
        let end_y = ty as f64;

        let steps = 10u32;
        for step in 1..=steps {
            if state.drag_seq.load(Ordering::SeqCst) != seq {
                break;
            }
            let t = f64::from(step) / f64::from(steps);
            let ease = 1.0 - (1.0 - t).powi(3);
            let cur_x = (start_x + (end_x - start_x) * ease).round() as i32;
            let cur_y = (start_y + (end_y - start_y) * ease).round() as i32;
            let _ = window.set_position(PhysicalPosition::new(cur_x, cur_y));
            if step < steps {
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
        }
    }

    let _ = app.emit("capsule://config-changed", &updated_cfg);
    Ok(updated_cfg)
}

/// 切换常驻悬浮窗模式（不自动收起且不抢占前台焦点）
pub fn apply_floating_mode(app: &AppHandle, enabled: bool) -> Result<Config, String> {
    let state = app.state::<AppState>();
    let updated_cfg = {
        let mut guard = state
            .config
            .write()
            .map_err(|_| "写入配置锁失败".to_string())?;
        guard.ui.floating_mode = enabled;
        if !enabled {
            guard.ui.click_through = false;
        }
        guard.validate()?;
        guard.clone()
    };

    storage::save_config(&state.data_dir, &updated_cfg)?;

    let target_mode = if enabled {
        if updated_cfg.ui.countdown_mode {
            "countdown"
        } else {
            "expand"
        }
    } else {
        "idle"
    };
    let _ = apply_capsule_window_geometry_opts(app, target_mode, None, Some(false));
    let _ = rebuild_tray_menu(app);
    let _ = app.emit("capsule://config-changed", &updated_cfg);
    Ok(updated_cfg)
}

/// 切换悬浮窗鼠标穿透模式（使点击穿透到底层应用，不影响前台操作）
pub fn apply_click_through(app: &AppHandle, enabled: bool) -> Result<Config, String> {
    let state = app.state::<AppState>();
    let is_floating = state
        .config
        .read()
        .map_err(|_| "读取配置锁失败".to_string())?
        .ui
        .floating_mode;

    if enabled && !is_floating {
        return Err("请先开启「常驻悬浮窗模式」后再启用鼠标穿透".to_string());
    }

    if let Some(win) = app.get_webview_window("main") {
        win.set_ignore_cursor_events(enabled)
            .map_err(|e| format!("设置鼠标穿透失败: {e}"))?;
    }

    let updated_cfg = {
        let mut guard = state
            .config
            .write()
            .map_err(|_| "写入配置锁失败".to_string())?;
        guard.ui.click_through = enabled;
        guard.validate()?;
        guard.clone()
    };

    storage::save_config(&state.data_dir, &updated_cfg)?;
    let target_mode = if updated_cfg.ui.countdown_mode {
        "countdown"
    } else {
        "expand"
    };
    let _ = apply_capsule_window_geometry_opts(app, target_mode, None, Some(false));
    let _ = rebuild_tray_menu(app);
    let _ = app.emit("capsule://config-changed", &updated_cfg);
    Ok(updated_cfg)
}

/// 切换倒计时紧凑模式
pub fn apply_countdown_mode(app: &AppHandle, enabled: bool) -> Result<Config, String> {
    let state = app.state::<AppState>();
    let updated_cfg = {
        let mut guard = state
            .config
            .write()
            .map_err(|_| "写入配置锁失败".to_string())?;
        guard.ui.countdown_mode = enabled;
        guard.validate()?;
        guard.clone()
    };

    storage::save_config(&state.data_dir, &updated_cfg)?;

    let cur_mode = state
        .window_mode
        .read()
        .map(|m| m.clone())
        .unwrap_or_else(|_| "idle".to_string());
    if updated_cfg.ui.floating_mode || cur_mode == "expand" || cur_mode == "countdown" {
        let next_mode = if enabled { "countdown" } else { "expand" };
        let _ = apply_capsule_window_geometry_opts(
            app,
            next_mode,
            None,
            Some(!updated_cfg.ui.floating_mode),
        );
    }

    let _ = rebuild_tray_menu(app);
    let _ = app.emit("capsule://config-changed", &updated_cfg);
    Ok(updated_cfg)
}

/// 切换 V2 防打扰勿扰模式（暂停被动无感建议，不影响已有定时提醒）
pub fn apply_dnd_mode(app: &AppHandle, enabled: bool) -> Result<Config, String> {
    let state = app.state::<AppState>();
    let updated_cfg = {
        let mut guard = state
            .config
            .write()
            .map_err(|_| "写入配置锁失败".to_string())?;
        guard.fatigue.dnd_mode = enabled;
        guard.validate()?;
        guard.clone()
    };
    storage::save_config(&state.data_dir, &updated_cfg)?;
    let _ = rebuild_tray_menu(app);
    let _ = app.emit("capsule://config-changed", &updated_cfg);
    Ok(updated_cfg)
}

/// 响应 PC 游戏前后台切换：进入游戏时在 UI 主线程原子隐藏主窗口与右键浮窗并通知前端暂停渲染，退出或切回桌面自动无焦点恢复
pub fn apply_game_auto_hide(app: &AppHandle, hidden: bool, game_name: Option<String>) {
    let state = app.state::<AppState>();
    let prev_hidden = state.game_hidden.swap(hidden, Ordering::AcqRel);
    if let Ok(mut guard) = state.active_game_name.write() {
        *guard = if hidden { game_name.clone() } else { None };
    }

    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let st = handle.state::<AppState>();
        if hidden {
            hide_pet_context_menu(&handle);
            if let Some(win) = handle.get_webview_window("main") {
                let was_visible = win.is_visible().unwrap_or(true);
                if was_visible {
                    st.game_did_hide_window.store(true, Ordering::Release);
                }
                #[cfg(windows)]
                if let Ok(hwnd) = win.hwnd() {
                    use windows_sys::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE};
                    unsafe {
                        ShowWindow(hwnd.0 as windows_sys::Win32::Foundation::HWND, SW_HIDE);
                    }
                }
                let _ = win.hide();
            }
        } else {
            let should_restore = st.game_did_hide_window.swap(false, Ordering::AcqRel);
            if should_restore {
                if let Some(win) = handle.get_webview_window("main") {
                    show_window_no_activate(&win);
                    let _ = win.set_always_on_top(true);
                }
            }
        }
    });

    if prev_hidden != hidden {
        let _ = app.emit(
            "capsule://game-hidden",
            game_detect::GameHideStatusPayload { hidden, game_name },
        );
    }
}

/// 桌宠待机态透明空白区像素级动态鼠标穿透控制（严格受限于 pet + idle + 非悬浮 + 非拖拽，杜绝异步竞态误穿透面板）
pub fn set_pet_passthrough(app: &AppHandle, enabled: bool) -> Result<bool, String> {
    let window = app
        .get_webview_window("main")
        .ok_or_else(|| "未找到主胶囊窗口".to_string())?;
    let state = app.state::<AppState>();
    let allow = {
        let is_pet = state
            .active_skin_layout
            .read()
            .map(|l| l.is_pet_mode())
            .unwrap_or(false);
        let is_idle = state
            .window_mode
            .read()
            .map(|m| m.as_str() == "idle")
            .unwrap_or(false);
        let is_floating = state
            .config
            .read()
            .map(|c| c.ui.floating_mode)
            .unwrap_or(false);
        let is_dragging = state
            .drag_offset
            .lock()
            .map(|g| g.is_some())
            .unwrap_or(false);
        is_pet && is_idle && !is_floating && !is_dragging
    };

    if !allow {
        if state.pet_passthrough.swap(false, Ordering::AcqRel) {
            let is_floating_ct = state
                .config
                .read()
                .map(|c| c.ui.floating_mode && c.ui.click_through)
                .unwrap_or(false);
            if !is_floating_ct {
                let _ = window.set_ignore_cursor_events(false);
            }
        }
        return Ok(false);
    }

    let prev = state.pet_passthrough.swap(enabled, Ordering::AcqRel);
    if prev != enabled {
        window
            .set_ignore_cursor_events(enabled)
            .map_err(|e| format!("设置桌宠透明穿透失败: {e}"))?;
    }
    Ok(enabled)
}

/// 切换「打游戏/全屏自动隐藏」开关并持久化（关闭时立即解除隐藏态）
pub fn apply_hide_in_game(app: &AppHandle, enabled: bool) -> Result<Config, String> {
    let state = app.state::<AppState>();
    let updated_cfg = {
        let mut guard = state
            .config
            .write()
            .map_err(|_| "写入配置锁失败".to_string())?;
        guard.ui.hide_in_game = enabled;
        guard.validate()?;
        guard.clone()
    };
    storage::save_config(&state.data_dir, &updated_cfg)?;
    if !enabled && state.game_hidden.load(Ordering::Acquire) {
        apply_game_auto_hide(app, false, None);
    }
    let _ = rebuild_tray_menu(app);
    let _ = app.emit("capsule://config-changed", &updated_cfg);
    Ok(updated_cfg)
}

/// 按需懒创建并聚焦独立设置窗口（支持指定直达页签如 `calendar`，关闭时直接销毁释放 WebView 内存）
pub fn open_settings_window(app: &AppHandle) -> Result<(), String> {
    open_settings_window_tab(app, None)
}

/// 打开设置/日历工作台并跳转到指定页签
pub fn open_settings_window_tab(app: &AppHandle, tab: Option<String>) -> Result<(), String> {
    let tab_clean = tab
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    if let Some(existing) = app.get_webview_window("settings") {
        let _ = existing.unminimize();
        let _ = existing.show();
        let _ = existing.set_focus();
        if let Some(t) = tab_clean {
            let _ = app.emit("capsule://settings-select-tab", t);
        }
        return Ok(());
    }

    let url = if let Some(ref t) = tab_clean {
        format!("settings.html?tab={t}")
    } else {
        "settings.html".to_string()
    };

    let mut builder = tauri::WebviewWindowBuilder::new(
        app,
        "settings",
        tauri::WebviewUrl::App(url.into()),
    )
    .title("Capsule Reminder · 工作台与设置")
    .inner_size(740.0, 600.0)
    .min_inner_size(580.0, 480.0)
    .resizable(true)
    .decorations(true)
    .transparent(false)
    .always_on_top(false)
    .skip_taskbar(false)
    .center();
    #[cfg(windows)]
    {
        builder = builder.additional_browser_args(WEBVIEW_BROWSER_ARGS);
    }
    let win = builder
        .build()
        .map_err(|e| format!("打开设置窗口失败: {e}"))?;

    #[cfg(windows)]
    win_apply_webview_low_memory(&win);
    let _ = win.set_focus();
    Ok(())
}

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

/// 同步系统开机自启状态（失败仅记日志，不中断主流程）
pub fn sync_autostart(app: &AppHandle, enabled: bool) {
    let autostart = app.autolaunch();
    let result = if enabled {
        autostart.enable()
    } else {
        autostart.disable()
    };
    if let Err(e) = result {
        eprintln!("[autostart] 同步开机自启({enabled})失败: {e}");
    }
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

fn setup_tray(app: &AppHandle) -> Result<(), String> {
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
                        let _ = win.hide();
                    } else {
                        let is_ct = app
                            .state::<AppState>()
                            .config
                            .read()
                            .map(|c| c.ui.click_through)
                            .unwrap_or(false);
                        if is_ct {
                            let _ = apply_click_through(app, false);
                        }
                        let _ = win.show();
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
                let is_ct = app
                    .state::<AppState>()
                    .config
                    .read()
                    .map(|c| c.ui.click_through)
                    .unwrap_or(false);
                if is_ct {
                    let _ = apply_click_through(app, false);
                }
                if let Some(win) = app.get_webview_window("main") {
                    let _ = win.show();
                }
                let _ = app.emit("capsule://force-expand", ());
            }
        })
        .build(app)
        .map_err(|e| format!("初始化系统托盘失败: {e}"))?;

    rebuild_tray_menu(app)?;
    Ok(())
}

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

fn touch_pet_menu_grace(app: &AppHandle) {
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

#[cfg(windows)]
fn resolve_early_data_dir() -> PathBuf {
    if let Ok(custom) = std::env::var("CAPSULE_DATA_DIR") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    if let Ok(appdata) = std::env::var("APPDATA") {
        let trimmed = appdata.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed).join("capsule-reminder");
        }
    }
    std::env::temp_dir().join("capsule-reminder")
}

/// 根据有效数据目录计算隔离的 Windows Named Mutex 名称，防止多开端口/文件冲突且不干扰隔离 E2E 实例
#[cfg_attr(not(windows), allow(dead_code))]
pub fn compute_instance_mutex_name(data_dir: &std::path::Path) -> String {
    let canonical = std::fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_path_buf());
    let raw = canonical.to_string_lossy();
    let stripped = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
    let norm = stripped
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_ascii_lowercase();
    let hex = models::sha256_hex(&norm);
    let short: String = hex.chars().take(16).collect();
    format!("Local\\CapsuleReminder_{short}")
}

#[cfg(windows)]
struct SingleInstanceGuard(windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(self.0);
            }
        }
    }
}

#[cfg(windows)]
fn wake_existing_instance(data_dir: &std::path::Path) {
    use std::io::{Read, Write};
    use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};

    let cfg = std::fs::read_to_string(data_dir.join("config.json"))
        .ok()
        .and_then(|raw| serde_json::from_str::<Config>(raw.trim_start_matches('\u{feff}')).ok())
        .unwrap_or_default();

    let mut http_woken = false;
    if cfg.ingest.enabled {
        let port = if cfg.ingest.port >= 1024 {
            cfg.ingest.port
        } else {
            17321
        };
        let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port);
        if let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(300)) {
            let _ = stream.set_write_timeout(Some(Duration::from_millis(300)));
            let _ = stream.set_read_timeout(Some(Duration::from_millis(300)));
            let token_hdr = if cfg.ingest.auth_token.trim().is_empty() {
                String::new()
            } else {
                format!("X-Capsule-Token: {}\r\n", cfg.ingest.auth_token.trim())
            };
            let req = format!(
                "POST /api/v1/wake HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{token_hdr}Content-Length: 0\r\nConnection: close\r\n\r\n"
            );
            if stream.write_all(req.as_bytes()).is_ok() && stream.flush().is_ok() {
                let mut resp_buf = [0u8; 256];
                if let Ok(n) = stream.read(&mut resp_buf) {
                    let head = String::from_utf8_lossy(&resp_buf[..n]);
                    if head.contains(" 200 ") || head.contains("\"woken\":true") {
                        http_woken = true;
                    }
                }
            }
        }
    }

    if !http_woken {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            FindWindowW, SetForegroundWindow, ShowWindow, SW_SHOW,
        };
        let title_w: Vec<u16> = "Capsule Reminder\0".encode_utf16().collect();
        unsafe {
            let hwnd = FindWindowW(std::ptr::null(), title_w.as_ptr());
            if !hwnd.is_null() {
                ShowWindow(hwnd, SW_SHOW);
                SetForegroundWindow(hwnd);
            }
        }
    }
}

#[cfg(windows)]
fn acquire_single_instance_or_wake() -> Option<SingleInstanceGuard> {
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::CreateMutexW;

    let data_dir = resolve_early_data_dir();
    let mutex_name = compute_instance_mutex_name(&data_dir);
    let wide: Vec<u16> = mutex_name.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let handle = CreateMutexW(std::ptr::null(), 0, wide.as_ptr());
        let err = GetLastError();
        if !handle.is_null() && err == ERROR_ALREADY_EXISTS {
            CloseHandle(handle);
            wake_existing_instance(&data_dir);
            return None;
        }
        if handle.is_null() && err == ERROR_ALREADY_EXISTS {
            wake_existing_instance(&data_dir);
            return None;
        }
        Some(SingleInstanceGuard(handle))
    }
}

fn main() {
    #[cfg(windows)]
    let Some(_single_instance_guard) = acquire_single_instance_or_wake() else {
        return;
    };

    tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| {
                    if event.state == ShortcutState::Pressed {
                        let (is_floating, is_ct) = app
                            .state::<AppState>()
                            .config
                            .read()
                            .map(|c| (c.ui.floating_mode, c.ui.click_through))
                            .unwrap_or((false, false));
                        if is_ct {
                            let _ = apply_click_through(app, false);
                        }
                        if let Some(win) = app.get_webview_window("main") {
                            let _ = win.show();
                            if is_floating {
                                let _ = win.set_focus();
                            }
                        }
                        if is_floating {
                            let _ = app.emit("capsule://force-expand", ());
                        } else {
                            let _ = app.emit("capsule://toggle-expand", ());
                        }
                    }
                })
                .build(),
        )
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .setup(|app| {
            let handle = app.handle().clone();
            let data_dir = resolve_app_data_dir(&handle)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;

            skin::ensure_default_skin_extracted(&data_dir);
            if let Err(e) = handle
                .asset_protocol_scope()
                .allow_directory(data_dir.join("skins"), true)
            {
                eprintln!("[skin] 授权皮肤资源协议目录失败: {e}");
            }

            let mut cfg = storage::load_config(&data_dir).unwrap_or_else(|e| {
                eprintln!("[config] 加载配置失败，使用默认配置: {e}");
                Config::default()
            });
            let _ = cfg.validate();
            if cfg.ingest.enabled && cfg.ingest.auth_token.trim().is_empty() {
                cfg.ingest.auth_token = ingest_server::generate_random_ingest_token();
                if let Err(e) = storage::save_config(&data_dir, &cfg) {
                    eprintln!("[ingest] 自动生成随机本地 HTTP 认证密钥并保存失败: {e}");
                }
            }
            if let Err(e) = companion_ext::ensure_companion_extension_extracted(&data_dir, &cfg) {
                eprintln!("[companion_ext] 启动释放伴侣扩展失败: {e}");
            }

            let storage_root = history::resolve_storage_root(&data_dir, &cfg.system.storage_dir);
            let loaded_cache = llm::ParseCache::load_from_dir(&storage_root);
            let loaded_countdown = countdown::CountdownManager::load_from_dir(&storage_root);
            let loaded_fatigue = fatigue::FatigueEngine::load_from_dir(&data_dir);
            let loaded_missed = scheduler::MissedDigestManager::load_from_dir(&storage_root);

            let tasks_root = if cfg.system.sync_tasks_in_storage_dir {
                storage_root.clone()
            } else {
                data_dir.clone()
            };
            let scheduler_wake = Arc::new(tokio::sync::Notify::new());
            let store: Arc<dyn TaskRepository> = Arc::new(JsonTaskStore::new_with_notify(
                &tasks_root,
                scheduler_wake.clone(),
            ));
            let hotkey_to_register = cfg.ui.hotkey.clone();
            let autostart_enabled = cfg.system.autostart;
            let first_run = !cfg.ui.onboarding_completed;
            let initial_mode = if first_run || cfg.ui.floating_mode {
                if !first_run && cfg.ui.countdown_mode {
                    "countdown"
                } else {
                    "expand"
                }
            } else {
                "idle"
            };

            let initial_skin = skin::load_skin(&data_dir, &cfg.ui.active_skin);
            let initial_skin_layout = initial_skin.manifest.layout.clone();

            app.manage(AppState {
                data_dir,
                config: Arc::new(RwLock::new(cfg)),
                store,
                active_hotkey: Arc::new(Mutex::new(None)),
                drag_offset: Arc::new(Mutex::new(None)),
                drag_seq: Arc::new(AtomicU64::new(0)),
                window_mode: Arc::new(RwLock::new(initial_mode.to_string())),
                active_skin_layout: Arc::new(RwLock::new(initial_skin_layout)),
                parse_cache: Arc::new(Mutex::new(loaded_cache)),
                parse_stats: Arc::new(Mutex::new(models::ParseStats::default())),
                history: Arc::new(history::HistoryStore::new()),
                countdown: Arc::new(loaded_countdown),
                fatigue: Arc::new(loaded_fatigue),
                missed_digest: Arc::new(loaded_missed),
                last_browser_ext_seen_ms: Arc::new(AtomicU64::new(0)),
                last_fast_browser_ext_seen_ms: Arc::new(AtomicU64::new(0)),
                last_fast_browser_ext_title: Arc::new(RwLock::new(String::new())),
                scheduler_wake,
                hotkey_warning: Arc::new(RwLock::new(None)),
                pet_menu_opened_at: Arc::new(Mutex::new(std::time::Instant::now())),
                pet_menu_visible: Arc::new(AtomicBool::new(false)),
                pet_menu_close_gen: Arc::new(AtomicU64::new(0)),
                pet_menu_dragging: Arc::new(AtomicBool::new(false)),
                pet_drag_peek_preview: Arc::new(Mutex::new("none".to_string())),
                pet_auto_peek_saved_pos: Arc::new(Mutex::new(None)),
                game_hidden: Arc::new(AtomicBool::new(false)),
                game_did_hide_window: Arc::new(AtomicBool::new(false)),
                active_game_name: Arc::new(RwLock::new(None)),
                pet_passthrough: Arc::new(AtomicBool::new(false)),
            });

            #[cfg(windows)]
            if let Some(main_win) = handle.get_webview_window("main") {
                win_apply_webview_low_memory(&main_win);
            }

            let init_height = if first_run { Some(500.0) } else { None };
            let init_focus = Some(first_run);
            if let Err(e) =
                apply_capsule_window_geometry_opts(&handle, initial_mode, init_height, init_focus)
            {
                eprintln!("[window] 初始化窗口位置失败: {e}");
            }

            if let Err(e) = setup_tray(&handle) {
                eprintln!("[tray] 初始化托盘失败: {e}");
            }

            let (_active_hk, hk_warn) = register_hotkey_with_fallback(&handle, &hotkey_to_register);
            if let Some(w) = hk_warn {
                eprintln!("[hotkey] {w}");
            }

            sync_autostart(&handle, autostart_enabled);
            scheduler::spawn_scheduler(handle.clone());
            ingest_server::spawn_ingest_server(handle.clone());
            sensors::spawn_sensors(handle.clone());
            pet_input::spawn_pet_input_monitor(handle.clone());
            game_detect::spawn_game_hide_monitor(handle.clone());

            #[cfg(windows)]
            {
                let trim_handle = handle.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
                    trim_process_tree_working_set(true);
                    tokio::time::sleep(std::time::Duration::from_millis(3800)).await;
                    trim_process_tree_working_set(true);
                    tokio::time::sleep(std::time::Duration::from_secs(7)).await;
                    trim_process_tree_working_set(false);
                    // 后台定期空闲裁剪整棵进程树（含 WebView2 渲染/GPU/浏览器子进程与 OCR 瞬时缓冲）
                    loop {
                        tokio::time::sleep(std::time::Duration::from_secs(60)).await;
                        let st = trim_handle.state::<AppState>();
                        let is_idle = st
                            .window_mode
                            .read()
                            .map(|m| m.as_str() == "idle")
                            .unwrap_or(false);
                        let menu_open = st.pet_menu_visible.load(Ordering::Acquire);
                        let settings_open = trim_handle.get_webview_window("settings").is_some();
                        if is_idle && !menu_open && !settings_open {
                            trim_process_tree_working_set(false);
                        }
                    }
                });
            }

            Ok(())
        })
        .on_window_event(|window, event| match event {
            WindowEvent::CloseRequested { api, .. } => {
                if window.label() == "main" {
                    api.prevent_close();
                    let _ = window.hide();
                } else if window.label() == "pet-menu" {
                    api.prevent_close();
                    hide_pet_context_menu(window.app_handle());
                }
            }
            WindowEvent::Destroyed => {
                if window.label() == "settings" {
                    #[cfg(windows)]
                    tauri::async_runtime::spawn(async {
                        tokio::time::sleep(Duration::from_millis(320)).await;
                        trim_process_tree_working_set(true);
                    });
                }
            }
            WindowEvent::Moved(_) => {
                if window.label() == "pet-menu" {
                    touch_pet_menu_grace(window.app_handle());
                }
            }
            WindowEvent::Focused(false) => {
                if window.label() == "pet-menu" {
                    let st = window.app_handle().state::<AppState>();
                    let is_dragging = st.pet_menu_dragging.load(Ordering::Acquire);
                    let should_hide = !is_dragging
                        && st
                            .pet_menu_opened_at
                            .lock()
                            .map(|t| t.elapsed() >= Duration::from_millis(280))
                            .unwrap_or(true);
                    if should_hide {
                        hide_pet_context_menu(window.app_handle());
                    }
                }
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            commands::parse_natural_language,
            commands::parse_image_natural_language,
            commands::save_task,
            commands::save_tasks_batch,
            commands::list_tasks,
            commands::toggle_task,
            commands::delete_task,
            commands::snooze_task,
            commands::snooze_task_preset,
            commands::skip_task_occurrence,
            commands::create_followup_reminder,
            commands::get_config,
            commands::save_config,
            commands::list_skins,
            commands::get_active_skin,
            commands::set_active_skin,
            commands::import_skin_zip,
            commands::install_skin_from_url,
            commands::delete_skin,
            commands::show_pet_context_menu,
            commands::hide_pet_context_menu,
            commands::get_pet_menu_state,
            commands::pet_menu_action,
            commands::set_capsule_window_state,
            commands::set_floating_mode,
            commands::set_click_through,
            commands::set_countdown_mode,
            commands::begin_capsule_drag,
            commands::update_capsule_drag,
            commands::end_capsule_drag,
            commands::set_pet_auto_peek,
            commands::set_pet_passthrough,
            commands::set_hide_in_game,
            commands::get_game_hide_status,
            commands::open_data_dir,
            commands::open_skins_dir,
            commands::open_settings_window,
            commands::test_llm_connection,
            commands::fetch_llm_models,
            commands::get_parse_stats,
            commands::send_system_notification,
            commands::get_countdown,
            commands::start_countdown,
            commands::pause_countdown,
            commands::resume_countdown,
            commands::reset_countdown,
            commands::add_countdown_seconds,
            commands::set_countdown_time,
            commands::set_countdown_title,
            commands::pick_storage_dir,
            commands::get_storage_info,
            commands::open_storage_dir,
            commands::list_history,
            commands::clear_history,
            commands::clear_parse_cache,
            commands::list_suggestions,
            commands::confirm_suggestion,
            commands::dismiss_suggestion,
            commands::run_watch_now,
            commands::toggle_dnd,
            commands::get_ingest_info,
            commands::get_fatigue_status,
            commands::clear_muted_sources,
            commands::unmute_source,
            commands::mute_task_source,
            commands::set_category_policy,
            commands::get_ocr_status,
            commands::list_open_windows,
            commands::scan_screen_now,
            commands::undo_auto_reminder,
            commands::resolve_fuzzy_reminder,
            commands::adjust_task_lead_minutes,
            commands::list_calendar_month,
            commands::export_calendar_ics,
            commands::import_calendar_ics,
            commands::test_webhook_notify,
            commands::open_provenance_url,
            commands::execute_open_target,
            commands::cancel_companion_reminder,
            commands::complete_onboarding,
            commands::get_hotkey_status,
            commands::get_app_diagnostics,
            commands::export_diagnostic_report,
            commands::get_companion_extension_status,
            commands::install_companion_extension,
            commands::open_companion_extension_dir,
            commands::list_missed_digest,
            commands::dismiss_missed_digest,
            commands::snooze_missed_digest,
            commands::run_missed_digest_now,
            commands::shift_task_time,
            commands::start_task_pomodoro,
            commands::set_pomodoro_cycle,
            commands::get_focus_stats,
            commands::export_full_backup,
            commands::import_full_backup,
        ])
        .run(tauri::generate_context!())
        .expect("启动 Capsule Reminder 失败");
}

/// 启用 Microsoft WebView2 官方低内存目标级别（ICoreWebView2_19::SetMemoryUsageTargetLevel(LOW)）
/// 让 Chromium/Blink/V8/Skia 在空闲期主动释放冷缓存；旧版 Runtime 下自动静默忽略。
#[cfg(windows)]
fn win_apply_webview_low_memory(win: &tauri::WebviewWindow) {
    let _ = win.with_webview(|wv| {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
        };
        use windows_core::Interface;
        unsafe {
            if let Ok(core) = wv.controller().CoreWebView2() {
                if let Ok(wv19) = core.cast::<ICoreWebView2_19>() {
                    let _ =
                        wv19.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW);
                }
            }
        }
    });
}

/// 裁剪本程序及全部后代子进程（含全部 msedgewebview2.exe 浏览器/渲染/GPU/工具进程）的空闲工作集
#[cfg(windows)]
fn trim_process_tree_working_set(force: bool) {
    static LAST_TRIM_MS: AtomicU64 = AtomicU64::new(0);
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let prev = LAST_TRIM_MS.load(Ordering::Relaxed);
    if !force && now_ms.saturating_sub(prev) < 6_000 {
        return;
    }
    LAST_TRIM_MS.store(now_ms, Ordering::Relaxed);

    use std::collections::HashSet;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, OpenProcess, SetProcessWorkingSetSize, PROCESS_SET_QUOTA,
    };

    unsafe {
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);

        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE || snap.is_null() {
            return;
        }
        let mut pairs: Vec<(u32, u32)> = Vec::with_capacity(128);
        let mut pe: PROCESSENTRY32W = std::mem::zeroed();
        pe.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snap, &mut pe) != 0 {
            loop {
                pairs.push((pe.th32ProcessID, pe.th32ParentProcessID));
                if Process32NextW(snap, &mut pe) == 0 {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);

        let self_pid = std::process::id();
        let mut tree: HashSet<u32> = HashSet::new();
        tree.insert(self_pid);
        let mut grew = true;
        while grew {
            grew = false;
            for &(pid, ppid) in &pairs {
                if tree.contains(&ppid) && tree.insert(pid) {
                    grew = true;
                }
            }
        }
        tree.remove(&self_pid);

        for pid in tree {
            let h = OpenProcess(PROCESS_SET_QUOTA, 0, pid);
            if !h.is_null() {
                let _ = SetProcessWorkingSetSize(h, usize::MAX, usize::MAX);
                let _ = CloseHandle(h);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compute_snap_result_chooses_nearest_edge_and_clamps_y() {
        // 1920x1080 屏幕，中线 x=960
        let (edge_left, ratio_top) =
            compute_snap_result((100, -50), (344, 320), (0, 0), (1920, 1080));
        assert_eq!(edge_left, "left");
        assert!(ratio_top >= 0.05 && ratio_top <= 0.95);

        let (edge_right, ratio_bottom) =
            compute_snap_result((1500, 1020), (344, 320), (0, 0), (1920, 1080));
        assert_eq!(edge_right, "right");
        assert!((ratio_bottom - 0.95).abs() < f64::EPSILON);
    }

    #[test]
    fn compute_dock_position_clamps_within_monitor_bounds() {
        let (rx, ry_top) =
            compute_dock_position((0, 0), (1920, 1080), 1.0, (344, 320), "right", 0.05);
        assert_eq!(rx, 1920 - 344);
        assert_eq!(ry_top, 12);

        let (lx, ry_bot) =
            compute_dock_position((100, 50), (1920, 1080), 1.0, (344, 320), "left", 0.95);
        assert_eq!(lx, 100);
        assert_eq!(ry_bot, 50 + 1080 - 320 - 12);
    }

    #[test]
    fn compute_floating_position_clamps_within_work_area() {
        let (x1, y1) = compute_floating_position(
            (0, 0),
            (1920, 1080),
            1.0,
            (344, 340),
            "right",
            0.5,
            Some(-100),
            Some(2000),
        );
        assert_eq!(x1, 8);
        assert_eq!(y1, 1080 - 340 - 8);

        let (x2, y2) = compute_floating_position(
            (0, 0),
            (1920, 1080),
            1.0,
            (344, 340),
            "right",
            0.5,
            None,
            None,
        );
        assert_eq!(x2, 1920 - 344 - 16);
        assert_eq!(y2, (1080 - 340) / 2);
    }

    #[test]
    fn instance_mutex_name_normalizes_and_isolates_by_data_dir() {
        let a = PathBuf::from(r"C:\Temp\CapsuleDataA\");
        let b = PathBuf::from(r"c:/temp/capsuledataa");
        let c = PathBuf::from(r"C:\Temp\CapsuleDataB");
        assert_eq!(
            compute_instance_mutex_name(&a),
            compute_instance_mutex_name(&b)
        );
        assert_ne!(
            compute_instance_mutex_name(&a),
            compute_instance_mutex_name(&c)
        );
        assert!(compute_instance_mutex_name(&a).starts_with("Local\\CapsuleReminder_"));
    }

    #[test]
    fn webview_browser_args_matches_tauri_conf_byte_for_byte() {
        let conf_raw = include_str!("../tauri.conf.json");
        let conf: serde_json::Value = serde_json::from_str(conf_raw).expect("解析 tauri.conf.json 失败");
        let main_args = conf["app"]["windows"][0]["additionalBrowserArgs"]
            .as_str()
            .expect("tauri.conf.json 主窗口缺少 additionalBrowserArgs");
        assert_eq!(
            main_args, WEBVIEW_BROWSER_ARGS,
            "WEBVIEW_BROWSER_ARGS 必须与 tauri.conf.json 逐字节一致，否则第 2 个窗口会触发 0x8007139F"
        );
    }

    #[test]
    fn detect_pet_peek_edge_supports_left_right_and_corner_safe_zone() {
        // 1920x1080 显示器，桌宠宽 248px
        assert_eq!(
            detect_pet_peek_edge(1918, 500, 1700, 248, 0, 0, 1920, 1080),
            "right"
        );
        assert_eq!(
            detect_pet_peek_edge(2, 500, -30, 248, 0, 0, 1920, 1080),
            "left"
        );
        // 屏幕中央不触发藏匿
        assert_eq!(
            detect_pet_peek_edge(960, 500, 840, 248, 0, 0, 1920, 1080),
            "none"
        );
        // 右下角 96px 安全区轻推不误触发
        assert_eq!(
            detect_pet_peek_edge(1916, 1040, 1690, 248, 0, 0, 1920, 1080),
            "none"
        );
    }
}
