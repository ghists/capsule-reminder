//! 主胶囊与设置窗口几何布局、贴边吸附、自由拖动、悬浮穿透与自动隐藏窗口控制

use crate::config::Config;
use crate::{
    game_detect, hide_pet_context_menu, rebuild_tray_menu, storage, AppState,
};
#[cfg(windows)]
use crate::{win_apply_webview_low_memory, WEBVIEW_BROWSER_ARGS};
use std::sync::atomic::Ordering;
use std::time::Duration;
use tauri::{
    AppHandle, Emitter, Manager, Monitor, PhysicalPosition, PhysicalSize, WebviewWindow,
};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Visibility { Visible, UserHidden, AutoHidden }

#[derive(Clone)]
pub(crate) struct WindowSnapshot {
    pub mode: String,
    pub game: Option<String>,
    manual: bool,
    through: bool,
    focus: bool,
    generation: u64,
}

impl WindowSnapshot {
    fn visibility(&self) -> Visibility {
        if self.manual { Visibility::UserHidden }
        else if self.game.is_some() { Visibility::AutoHidden }
        else { Visibility::Visible }
    }

    pub fn visible(&self) -> bool { self.visibility() == Visibility::Visible }

    fn apply(&mut self, change: WindowChange) {
        match change {
            WindowChange::Layout { mode, through, focus } => {
                self.through = through && !matches!(mode.as_str(), "alert" | "toast" | "suggest" | "launch");
                self.focus = focus && !self.through;
                self.mode = mode;
            }
            WindowChange::User(hide) => {
                self.manual = hide;
                self.focus = !hide;
                self.through = false;
                self.generation += 1;
            }
            WindowChange::Game(name) => {
                self.game = name;
                self.focus = false;
                self.generation += 1;
            }
            WindowChange::Through(enabled) => {
                self.through = enabled && self.visible() && self.mode == "idle";
            }
            WindowChange::Restore => self.focus = false,
        }
    }
}

pub struct WindowState(std::sync::RwLock<WindowSnapshot>);

impl WindowState {
    pub fn new(mode: &str) -> Self {
        Self(std::sync::RwLock::new(WindowSnapshot {
            mode: mode.into(), game: None, manual: false,
            through: false, focus: false, generation: 0,
        }))
    }

    pub(crate) fn snapshot(&self) -> WindowSnapshot {
        self.0.read().expect("窗口状态锁异常").clone()
    }
}

enum WindowChange {
    Layout { mode: String, through: bool, focus: bool },
    User(bool),
    Game(Option<String>),
    Through(bool),
    Restore,
}

// 在同一处提交模式、穿透、显示和焦点意图。调用系统窗口接口前释放锁，避免消息重入死锁。
fn transition_window(app: &AppHandle, change: WindowChange) -> Result<WindowSnapshot, String> {
    let win = app.get_webview_window("main").ok_or("未找到主胶囊窗口")?;
    let state = app.state::<AppState>();
    let pointer_only = matches!(change, WindowChange::Through(_));
    let alert = matches!(&change, WindowChange::Layout { mode, .. } if mode == "alert");
    let view = {
        let mut view = state.window.0.write().map_err(|_| "无法更新窗口状态")?;
        if pointer_only && (!view.visible() || view.mode != "idle") {
            return Ok(view.clone());
        }
        if let WindowChange::Through(on) = &change {
            if view.through == *on { return Ok(view.clone()); }
        }
        view.apply(change);
        view.clone()
    };
    let handle = app.clone();
    app.run_on_main_thread(move || {
        let current = handle.state::<AppState>().window.snapshot();
        if let Err(e) = set_window_click_through(&win, current.through) {
            crate::scheduler::report_error(&handle, &e);
        }
        if pointer_only { return; }
        let passive = matches!(current.mode.as_str(), "alert" | "launch" | "suggest" | "toast");
        set_window_no_activate(&win, passive);
        if !(current.visible() || (alert && current.mode == "alert")) {
            hide_window_silently(&win);
        } else if current.focus && !passive {
            focus_window_reliably(&win);
        } else {
            show_window_no_activate(&win);
        }
    }).map_err(|e| format!("主窗口切换失败：{e}"))?;
    Ok(view)
}

pub(crate) fn request_user_visibility(app: &AppHandle, hide: bool) {
    if let Err(e) = transition_window(app, WindowChange::User(hide)) {
        crate::scheduler::report_error(app, &e);
    }
}

pub(crate) fn restore_visible_window(app: &AppHandle) -> Result<(), String> {
    transition_window(app, WindowChange::Restore).map(|_| ())
}

#[cfg(test)]
#[test]
fn manual_hide_survives_game_and_passthrough() {
    let mut s = WindowState::new("idle").snapshot();
    s.apply(WindowChange::Game(Some("测试".into())));
    assert_eq!(s.visibility(), Visibility::AutoHidden);
    s.apply(WindowChange::User(true));
    s.apply(WindowChange::Game(None));
    s.apply(WindowChange::Through(true));
    assert_eq!(s.visibility(), Visibility::UserHidden);
    assert!(!s.through);
    s.apply(WindowChange::User(false));
    assert!(s.visible() && s.focus);
    s.apply(WindowChange::Layout {mode:"alert".into(), through:true, focus:false});
    assert!(!s.through && !s.focus);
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

pub(crate) fn find_monitor_at_point(window: &WebviewWindow, px: i32, py: i32) -> Option<Monitor> {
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
pub(crate) fn set_webview_visible(window: &WebviewWindow, visible: bool) {
    let hwnd_raw = window.hwnd().ok().map(|h| h.0 as isize);
    let _ = window.with_webview(move |wv| unsafe {
        let ctrl = wv.controller();
        if visible {
            if let Some(raw) = hwnd_raw {
                let hwnd_sys = raw as windows_sys::Win32::Foundation::HWND;
                let mut rc = windows_sys::Win32::Foundation::RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                };
                if windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd_sys, &mut rc)
                    != 0
                    && rc.right > rc.left
                    && rc.bottom > rc.top
                {
                    let _ = ctrl.SetBounds(windows::Win32::Foundation::RECT {
                        left: rc.left,
                        top: rc.top,
                        right: rc.right,
                        bottom: rc.bottom,
                    });
                }
            }
            let _ = ctrl.SetIsVisible(true);
            let _ = ctrl.NotifyParentWindowPositionChanged();
        } else {
            let _ = ctrl.SetIsVisible(false);
        }
    });
}

#[cfg(not(windows))]
pub(crate) fn set_webview_visible(_window: &WebviewWindow, _visible: bool) {}

/// 直接通过 Win32 GWL_EXSTYLE 切换鼠标穿透（WS_EX_TRANSPARENT | WS_EX_LAYERED），
/// 彻底绕开 tao::WindowState::apply_diff 附带的 ShowWindow(SW_HIDE/SW_SHOW) 与 SWP_FRAMECHANGED 副作用，
/// 保证悬停/移开桌宠绝不会误隐窗口，也不会在游戏隐藏期间把窗口意外弹出
#[cfg(windows)]
fn set_window_click_through(window: &WebviewWindow, enabled: bool) -> Result<(), String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetWindowLongPtrW, GWL_EXSTYLE, WS_EX_LAYERED, WS_EX_TRANSPARENT,
    };
    let mask = (WS_EX_TRANSPARENT | WS_EX_LAYERED) as isize;
    let hwnd = window.hwnd().map_err(|e| e.to_string())?.0 as windows_sys::Win32::Foundation::HWND;
    unsafe {
        let old = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let next = if enabled { old | mask } else { old & !mask };
        if next != old {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next);
            if GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & mask != next & mask {
                return Err("Windows 未应用鼠标穿透状态".into());
            }
        }
    }
    Ok(())
}

#[cfg(not(windows))]
fn set_window_click_through(window: &WebviewWindow, enabled: bool) -> Result<(), String> {
    window.set_ignore_cursor_events(enabled).map_err(|e| e.to_string())
}

/// 隐藏主窗口并暂停 WebView2 渲染，同时保持 tao 内部 WindowFlags::VISIBLE 不失步：
/// 避免先 win.hide() 再 SW_SHOWNOACTIVATE 恢复后，任何 tao 窗口状态修改触发 apply_diff 误执行 ShowWindow(SW_HIDE)
#[cfg(windows)]
pub(crate) fn hide_window_silently(window: &WebviewWindow) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE};
    set_webview_visible(window, false);
    if let Ok(hwnd) = window.hwnd() {
        unsafe {
            ShowWindow(hwnd.0 as windows_sys::Win32::Foundation::HWND, SW_HIDE);
        }
    } else {
        let _ = window.hide();
    }
}

#[cfg(not(windows))]
pub(crate) fn hide_window_silently(window: &WebviewWindow) {
    let _ = window.hide();
}

#[cfg(windows)]
pub(crate) fn show_window_no_activate(window: &WebviewWindow) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, ShowWindow, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        SWP_SHOWWINDOW, SW_SHOWNOACTIVATE,
    };
    // 顺序至关重要：必须先让父 HWND 可见并置顶，再调用 ICoreWebView2Controller::SetIsVisible(true) +
    // SetBounds + NotifyParentWindowPositionChanged，确保 D3D 全屏退出/分辨率切换后 DirectComposition 表面必然重绘
    if let Ok(hwnd) = window.hwnd() {
        unsafe {
            let hwnd_sys = hwnd.0 as windows_sys::Win32::Foundation::HWND;
            ShowWindow(hwnd_sys, SW_SHOWNOACTIVATE);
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
        set_webview_visible(window, true);
    } else {
        let _ = window.show();
        let _ = window.set_always_on_top(true);
        set_webview_visible(window, true);
    }
}

#[cfg(not(windows))]
pub(crate) fn show_window_no_activate(window: &WebviewWindow) {
    let _ = window.show();
    let _ = window.set_always_on_top(true);
}

/// 可靠显示并获取前台焦点（突破从任务栏/托盘浮层点出时 Explorer 前台焦点锁，杜绝展开面板拿不到焦点而卡死不收回）
#[cfg(windows)]
pub(crate) fn focus_window_reliably(window: &WebviewWindow) {
    use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId, SetForegroundWindow,
        SetWindowPos, HWND_TOPMOST, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
    };
    let _ = window.show();
    let _ = window.set_always_on_top(true);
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
                SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
            );
            if SetForegroundWindow(hwnd_sys) == 0 || GetForegroundWindow() != hwnd_sys {
                let fg = GetForegroundWindow();
                let fg_tid = if !fg.is_null() {
                    GetWindowThreadProcessId(fg, std::ptr::null_mut())
                } else {
                    0
                };
                let cur_tid = GetCurrentThreadId();
                if fg_tid != 0 && fg_tid != cur_tid {
                    let attached = AttachThreadInput(cur_tid, fg_tid, 1) != 0;
                    let _ = BringWindowToTop(hwnd_sys);
                    let _ = SetForegroundWindow(hwnd_sys);
                    if attached {
                        let _ = AttachThreadInput(cur_tid, fg_tid, 0);
                    }
                } else {
                    let _ = BringWindowToTop(hwnd_sys);
                    let _ = SetForegroundWindow(hwnd_sys);
                }
            }
        }
    }
    set_webview_visible(window, true);
    let _ = window.set_focus();
}

#[cfg(not(windows))]
pub(crate) fn focus_window_reliably(window: &WebviewWindow) {
    let _ = window.show();
    let _ = window.set_always_on_top(true);
    let _ = window.set_focus();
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

    let focus = if ui_cfg.floating_mode {
        focus_override == Some(true) && !ui_cfg.click_through
    } else {
        matches!(effective_mode, "expand" | "countdown") && focus_override != Some(false)
    };
    transition_window(app, WindowChange::Layout {
        mode: effective_mode.to_string(),
        through: ui_cfg.floating_mode && ui_cfg.click_through,
        focus,
    })?;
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
    if state.window.snapshot().game.is_some() {
        return Ok("none".to_string());
    }

    let (is_pet_idle, dock_edge, saved_free_pos, manual_peek) = {
        let is_pet = state
            .active_skin_layout
            .read()
            .map(|l| l.is_pet_mode())
            .unwrap_or(false);
        let is_idle = state.window.snapshot().mode == "idle";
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
    transition_window(app, WindowChange::Through(false))?;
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
        && state.window.snapshot().mode == "idle";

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
        let is_idle = state.window.snapshot().mode == "idle";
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

    let cur_mode = state.window.snapshot().mode;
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

/// 响应 PC 游戏/全屏视频前后台切换：进入时在 UI 主线程原子隐藏主窗口与右键浮窗并暂停 WebView2，
/// 退出或切回桌面时无焦点恢复、立即重贴边并在 +450ms/+1200ms 延时自愈（覆盖独占全屏分辨率切换与 DWM 重置）
pub fn apply_game_auto_hide(app: &AppHandle, game_name: Option<String>) {
    let hidden = game_name.is_some();
    let handle = app.clone();
    let payload_name = game_name.clone();
    if let Err(e) = app.run_on_main_thread(move || {
        let st = handle.state::<AppState>();
        let prev_hidden = st.window.snapshot().game.is_some();
        let after = match transition_window(&handle, WindowChange::Game(game_name)) {
            Ok(view) => view,
            Err(e) => return crate::scheduler::report_error(&handle, &e),
        };
        let restore_gen = after.generation;
        let emit_change = prev_hidden != hidden;
        if hidden {
            hide_pet_context_menu(&handle);
        } else if !after.manual {
            {
                let is_idle = st.window.snapshot().mode == "idle";
                let is_floating = st
                    .config
                    .read()
                    .map(|c| c.ui.floating_mode)
                    .unwrap_or(false);
                let is_dragging = st.drag_offset.lock().map(|g| g.is_some()).unwrap_or(false);

                // 独占全屏游戏（如 4:3 拉伸或低分辨率切换）会把隐藏窗口挤压到屏幕内部，
                // 因此恢复到待机态时无条件重新贴边校准，而不仅仅只在完全出屏时校准
                if is_idle && !is_floating && !is_dragging {
                    let _ = apply_capsule_window_geometry_opts(&handle, "idle", None, Some(false));
                }
            }

            // 延时自愈：独占全屏游戏切回桌面时分辨率/DPI 与 DWM 合成恢复常耗时 300~1200ms，
            // 若在恢复瞬间仍处于旧分辨率或 D3D 设备重置期，延时两次补做贴边与 WebView2 表面重同步
            let heal_handle = handle.clone();
            tauri::async_runtime::spawn(async move {
                for (idx, delay_ms) in [450u64, 1200].into_iter().enumerate() {
                    tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                    let h = heal_handle.clone();
                    let _ = heal_handle.run_on_main_thread(move || {
                        let st = h.state::<AppState>();
                        let view = st.window.snapshot();
                        if view.generation != restore_gen || !view.visible()
                        {
                            return;
                        }
                        let is_idle = st.window.snapshot().mode == "idle";
                        let is_floating = st
                            .config
                            .read()
                            .map(|c| c.ui.floating_mode)
                            .unwrap_or(false);
                        let is_dragging = st.drag_offset.lock().map(|g| g.is_some()).unwrap_or(false);
                        if is_dragging {
                            return;
                        }
                        if is_idle && !is_floating {
                            let _ = apply_capsule_window_geometry_opts(&h, "idle", None, Some(false));
                        } else if let Err(e) = restore_visible_window(&h) {
                            eprintln!("[窗口] 恢复显示失败：{e}");
                        }
                        // 第 1 次自愈时再发一次非隐藏通知，兜底 D3D 设备重置期间前端刚恢复的首帧绘制
                        if idx == 0 {
                            let _ = h.emit(
                                "capsule://game-hidden",
                                game_detect::GameHideStatusPayload {
                                    hidden: false,
                                    game_name: None,
                                },
                            );
                        }
                    });
                }
            });
        }
        // 在主线程恢复/隐藏 WebView2 可见性之后再通知前端，保证收到 hidden=false 时 rAF 立即能绘制首帧
        if emit_change || !hidden {
            let _ = handle.emit(
                "capsule://game-hidden",
                game_detect::GameHideStatusPayload {
                    hidden,
                    game_name: payload_name,
                },
            );
        }
    }) {
        crate::scheduler::report_error(app, &format!("游戏窗口切换失败：{e}"));
    }
}

/// 桌宠待机态透明空白区像素级动态鼠标穿透控制（严格受限于 pet + idle + 非悬浮 + 非拖拽，杜绝异步竞态误穿透面板）
pub fn set_pet_passthrough(app: &AppHandle, enabled: bool) -> Result<bool, String> {
    let state = app.state::<AppState>();
    let view = state.window.snapshot();
    if !view.visible() || view.mode != "idle" || state.config.read().map_err(|_| "配置锁异常")?.ui.floating_mode {
        return Ok(false);
    }
    let allow = state.active_skin_layout.read().map_err(|_| "皮肤锁异常")?.is_pet_mode()
        && state.drag_offset.lock().map_err(|_| "拖动锁异常")?.is_none();
    Ok(transition_window(app, WindowChange::Through(enabled && allow))?.through)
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
    if !enabled && state.window.snapshot().game.is_some() {
        apply_game_auto_hide(app, None);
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

