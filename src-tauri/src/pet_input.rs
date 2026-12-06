//! 极轻量、隐私优先的桌宠输入节奏与全局视线感应模块。
//!
//! 设计原则：
//! 1. 仅在激活外挂桌宠皮肤（idle_mode == "pet"）且主窗口处于 idle 待机态时工作；默认 8px 侧边条零轮询、零 CPU 占用。
//! 2. 不安装任何全局低级钩子（无 WH_KEYBOARD_LL），仅在待机态以 33ms 间隔查询无侵入状态：
//!    - 读取鼠标屏幕坐标换算相对桌宠中心的视线方向（look_x / look_y）；
//!    - 仅统计左手键区/右手键区及鼠标点击的布尔触发脉冲（绝不记录、存储或透传具体按键内容）。
//! 3. 静止无变化时不推送任何 IPC 事件，保持静默零功耗。

use crate::AppState;
use serde::Serialize;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

#[derive(Debug, Clone, Serialize)]
pub struct PetInputPulse {
    /// 相对桌宠中心的水平视线偏移（-1.0 ~ 1.0）
    pub look_x: f64,
    /// 相对桌宠中心的垂直视线偏移（-1.0 ~ 1.0）
    pub look_y: f64,
    /// 左手键区新触发脉冲（不含任何具体按键信息）
    pub left_tap: bool,
    /// 右手键区新触发脉冲（不含任何具体按键信息）
    pub right_tap: bool,
    /// 鼠标左右键新点击脉冲
    pub mouse_tap: bool,
    /// 鼠标当前是否按住
    pub mouse_down: bool,
}

#[cfg(windows)]
const LEFT_HAND_VKS: &[i32] = &[
    0x31, 0x32, 0x33, 0x34, 0x35, // 1..5
    0x51, 0x57, 0x45, 0x52, 0x54, // Q W E R T
    0x41, 0x53, 0x44, 0x46, 0x47, // A S D F G
    0x5A, 0x58, 0x43, 0x56, 0x42, // Z X C V B
    0x09, 0x20, 0x10, 0x11, 0x14, // Tab Space Shift Ctrl Caps
];

#[cfg(windows)]
const RIGHT_HAND_VKS: &[i32] = &[
    0x36, 0x37, 0x38, 0x39, 0x30, // 6..0
    0x59, 0x55, 0x49, 0x4F, 0x50, // Y U I O P
    0x48, 0x4A, 0x4B, 0x4C, // H J K L
    0x4E, 0x4D, // N M
    0x08, 0x0D, 0xBC, 0xBE, 0xBF, // Backspace Enter , . /
    0x25, 0x26, 0x27, 0x28, // 方向键
];

pub fn spawn_pet_input_monitor(app: AppHandle) {
    #[cfg(not(windows))]
    {
        let _ = app;
        return;
    }

    #[cfg(windows)]
    tauri::async_runtime::spawn(async move {
        use windows_sys::Win32::Foundation::POINT;
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
        use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;

        let mut prev_left = vec![false; LEFT_HAND_VKS.len()];
        let mut prev_right = vec![false; RIGHT_HAND_VKS.len()];
        let mut prev_mouse_l = false;
        let mut prev_mouse_r = false;
        let mut last_cursor: Option<(i32, i32)> = None;
        let mut cached_center: Option<(f64, f64)> = None;
        let mut center_tick: u32 = 0;

        loop {
            let active = {
                let state = app.state::<AppState>();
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
                is_pet && is_idle && !is_floating
            };

            if !active {
                // 非桌宠待机态彻底休眠，保持 0% CPU 与极低唤醒率
                prev_left.fill(false);
                prev_right.fill(false);
                prev_mouse_l = false;
                prev_mouse_r = false;
                last_cursor = None;
                cached_center = None;
                tokio::time::sleep(Duration::from_millis(450)).await;
                continue;
            }

            // 每 12 帧（约 0.4s）同步一次窗口中心坐标，避免每帧跨线程查窗体矩形
            if center_tick % 12 == 0 || cached_center.is_none() {
                if let Some(win) = app.get_webview_window("main") {
                    if let (Ok(pos), Ok(size)) = (win.outer_position(), win.outer_size()) {
                        cached_center = Some((
                            pos.x as f64 + (size.width as f64) * 0.5,
                            pos.y as f64 + (size.height as f64) * 0.5,
                        ));
                    }
                }
            }
            center_tick = center_tick.wrapping_add(1);

            let mut pt = POINT { x: 0, y: 0 };
            let cursor_ok = unsafe { GetCursorPos(&mut pt) != 0 };

            let mut left_tap = false;
            for (idx, &vk) in LEFT_HAND_VKS.iter().enumerate() {
                let down = unsafe { (GetAsyncKeyState(vk) as u16 & 0x8000) != 0 };
                if down && !prev_left[idx] {
                    left_tap = true;
                }
                prev_left[idx] = down;
            }

            let mut right_tap = false;
            for (idx, &vk) in RIGHT_HAND_VKS.iter().enumerate() {
                let down = unsafe { (GetAsyncKeyState(vk) as u16 & 0x8000) != 0 };
                if down && !prev_right[idx] {
                    right_tap = true;
                }
                prev_right[idx] = down;
            }

            let mouse_l = unsafe { (GetAsyncKeyState(0x01) as u16 & 0x8000) != 0 };
            let mouse_r = unsafe { (GetAsyncKeyState(0x02) as u16 & 0x8000) != 0 };
            let mouse_tap = (mouse_l && !prev_mouse_l) || (mouse_r && !prev_mouse_r);
            let mouse_changed = (mouse_l != prev_mouse_l) || (mouse_r != prev_mouse_r);
            prev_mouse_l = mouse_l;
            prev_mouse_r = mouse_r;

            let cursor_moved = if cursor_ok {
                match last_cursor {
                    Some((lx, ly)) => (pt.x - lx).abs() >= 4 || (pt.y - ly).abs() >= 4,
                    None => true,
                }
            } else {
                false
            };

            if cursor_moved || left_tap || right_tap || mouse_tap || mouse_changed {
                if cursor_ok {
                    last_cursor = Some((pt.x, pt.y));
                }
                let (look_x, look_y) = if cursor_ok {
                    if let Some((cx, cy)) = cached_center {
                        let dx = (pt.x as f64 - cx) / 520.0;
                        let dy = (pt.y as f64 - cy) / 420.0;
                        (dx.clamp(-1.0, 1.0), dy.clamp(-1.0, 1.0))
                    } else {
                        (0.0, 0.0)
                    }
                } else {
                    (0.0, 0.0)
                };

                let _ = app.emit(
                    "capsule://pet-input",
                    PetInputPulse {
                        look_x,
                        look_y,
                        left_tap,
                        right_tap,
                        mouse_tap,
                        mouse_down: mouse_l || mouse_r,
                    },
                );
            }

            tokio::time::sleep(Duration::from_millis(33)).await;
        }
    });
}
