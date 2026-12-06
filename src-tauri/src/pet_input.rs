//! 极轻量、隐私优先的桌宠键鼠互动与全局视线感应模块。
//!
//! 设计原则：
//! 1. 仅在激活外挂桌宠皮肤（idle_mode == "pet"）且主窗口处于 idle 待机态时工作；默认 8px 侧边条零轮询、零 CPU 占用。
//! 2. 不安装任何全局低级钩子（无 WH_KEYBOARD_LL），仅以 33ms 间隔查询无侵入状态：
//!    - 读取鼠标屏幕坐标，输出相对桌宠中心的视线方向（look_x / look_y）及归一化桌面坐标（mouse_nx / mouse_ny）；
//!    - 仅将当前按下的键映射为 65% 可视键盘槽位索引（0..66）与左右手脉冲用于实时亮灯与小猫爪动画，绝不落盘、不记录日志、不拼凑输入文本。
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
    /// 当前显示器归一化鼠标 X（0.0 ~ 1.0，用于驱动小白鼠平滑滑动）
    pub mouse_nx: f64,
    /// 当前显示器归一化鼠标 Y（0.0 ~ 1.0）
    pub mouse_ny: f64,
    /// 鼠标位移是否刚刚发生变化
    pub mouse_moved: bool,
    /// 左手键区新触发脉冲
    pub left_tap: bool,
    /// 右手键区新触发脉冲
    pub right_tap: bool,
    /// 鼠标左右中键新点击脉冲
    pub mouse_tap: bool,
    /// 鼠标当前是否按住任意键
    pub mouse_down: bool,
    /// 鼠标左键当前按住态
    pub mouse_left: bool,
    /// 鼠标右键当前按住态
    pub mouse_right: bool,
    /// 鼠标中键当前按住态
    pub mouse_middle: bool,
    /// 当前按住的 65% 可视键盘槽位索引列表（最多 6 个并发键）
    pub active_slots: Vec<u8>,
    /// 本帧新按下的 65% 可视键盘槽位索引列表
    pub tapped_slots: Vec<u8>,
}

/// 65% 可视机械键盘槽位映射：(VK 码, 槽位索引 0..65, 是否属于左手区)
/// 槽位索引与前端 pet_rig.js 中 KEYBOARD_65_KEYS 数组严格一一对应
#[cfg(windows)]
const KEY_SLOT_TABLE: &[(i32, u8, bool)] = &[
    // Row 0: Esc, 1..0, -, =, Backspace, Del (slots 0..14)
    (0x1B, 0, true),   // Esc
    (0x31, 1, true),   // 1
    (0x32, 2, true),   // 2
    (0x33, 3, true),   // 3
    (0x34, 4, true),   // 4
    (0x35, 5, true),   // 5
    (0x36, 6, false),  // 6
    (0x37, 7, false),  // 7
    (0x38, 8, false),  // 8
    (0x39, 9, false),  // 9
    (0x30, 10, false), // 0
    (0xBD, 11, false), // -
    (0xBB, 12, false), // =
    (0x08, 13, false), // Backspace
    (0x2E, 14, false), // Del
    // Row 1: Tab, Q..P, [, ], \, PgUp (slots 15..29)
    (0x09, 15, true),  // Tab
    (0x51, 16, true),  // Q
    (0x57, 17, true),  // W
    (0x45, 18, true),  // E
    (0x52, 19, true),  // R
    (0x54, 20, true),  // T
    (0x59, 21, false), // Y
    (0x55, 22, false), // U
    (0x49, 23, false), // I
    (0x4F, 24, false), // O
    (0x50, 25, false), // P
    (0xDB, 26, false), // [
    (0xDD, 27, false), // ]
    (0xDC, 28, false), // \
    (0x21, 29, false), // PgUp
    // Row 2: Caps, A..L, ;, ', Enter, PgDn (slots 30..43)
    (0x14, 30, true),  // Caps
    (0x41, 31, true),  // A
    (0x53, 32, true),  // S
    (0x44, 33, true),  // D
    (0x46, 34, true),  // F
    (0x47, 35, true),  // G
    (0x48, 36, false), // H
    (0x4A, 37, false), // J
    (0x4B, 38, false), // K
    (0x4C, 39, false), // L
    (0xBA, 40, false), // ;
    (0xDE, 41, false), // '
    (0x0D, 42, false), // Enter
    (0x22, 43, false), // PgDn
    // Row 3: LShift, Z..M, ,, ., /, RShift, Up, End (slots 44..56)
    (0xA0, 44, true),  // LShift
    (0x5A, 45, true),  // Z
    (0x58, 46, true),  // X
    (0x43, 47, true),  // C
    (0x56, 48, true),  // V
    (0x42, 49, true),  // B
    (0x4E, 50, false), // N
    (0x4D, 51, false), // M
    (0xBC, 52, false), // ,
    (0xBE, 53, false), // .
    (0xBF, 54, false), // /
    (0xA1, 55, false), // RShift
    (0x26, 56, false), // Up
    // Row 4: LCtrl, Win, LAlt, Space, RAlt, RCtrl, Left, Down, Right (slots 57..65)
    (0xA2, 57, true),  // LCtrl
    (0x5B, 58, true),  // LWin
    (0xA4, 59, true),  // LAlt
    (0x20, 60, true),  // Space
    (0xA5, 61, false), // RAlt
    (0xA3, 62, false), // RCtrl
    (0x25, 63, false), // Left
    (0x28, 64, false), // Down
    (0x27, 65, false), // Right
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

        let mut prev_keys = vec![false; KEY_SLOT_TABLE.len()];
        let mut prev_mouse_l = false;
        let mut prev_mouse_r = false;
        let mut prev_mouse_m = false;
        let mut last_cursor: Option<(i32, i32)> = None;
        let mut cached_geom: Option<(f64, f64, f64, f64, f64, f64)> = None; // (cx, cy, mx, my, mw, mh)
        let mut geom_tick: u32 = 0;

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
                prev_keys.fill(false);
                prev_mouse_l = false;
                prev_mouse_r = false;
                prev_mouse_m = false;
                last_cursor = None;
                cached_geom = None;
                tokio::time::sleep(Duration::from_millis(450)).await;
                continue;
            }

            if geom_tick % 12 == 0 || cached_geom.is_none() {
                if let Some(win) = app.get_webview_window("main") {
                    if let (Ok(pos), Ok(size)) = (win.outer_position(), win.outer_size()) {
                        let cx = pos.x as f64 + (size.width as f64) * 0.5;
                        let cy = pos.y as f64 + (size.height as f64) * 0.5;
                        let (mx, my, mw, mh) = win
                            .current_monitor()
                            .ok()
                            .flatten()
                            .or_else(|| win.primary_monitor().ok().flatten())
                            .map(|m| {
                                let mp = m.position();
                                let ms = m.size();
                                (
                                    mp.x as f64,
                                    mp.y as f64,
                                    (ms.width as f64).max(1.0),
                                    (ms.height as f64).max(1.0),
                                )
                            })
                            .unwrap_or((0.0, 0.0, 1920.0, 1080.0));
                        cached_geom = Some((cx, cy, mx, my, mw, mh));
                    }
                }
            }
            geom_tick = geom_tick.wrapping_add(1);

            let mut pt = POINT { x: 0, y: 0 };
            let cursor_ok = unsafe { GetCursorPos(&mut pt) != 0 };

            let mut left_tap = false;
            let mut right_tap = false;
            let mut keys_changed = false;
            let mut active_slots: Vec<u8> = Vec::with_capacity(6);
            let mut tapped_slots: Vec<u8> = Vec::with_capacity(4);

            for (idx, &(vk, slot, is_left)) in KEY_SLOT_TABLE.iter().enumerate() {
                let down = unsafe { (GetAsyncKeyState(vk) as u16 & 0x8000) != 0 };
                if down {
                    if active_slots.len() < 6 {
                        active_slots.push(slot);
                    }
                    if !prev_keys[idx] {
                        if tapped_slots.len() < 4 {
                            tapped_slots.push(slot);
                        }
                        if is_left {
                            left_tap = true;
                        } else {
                            right_tap = true;
                        }
                        keys_changed = true;
                    }
                } else if prev_keys[idx] {
                    keys_changed = true;
                }
                prev_keys[idx] = down;
            }

            let mouse_l = unsafe { (GetAsyncKeyState(0x01) as u16 & 0x8000) != 0 };
            let mouse_r = unsafe { (GetAsyncKeyState(0x02) as u16 & 0x8000) != 0 };
            let mouse_m = unsafe { (GetAsyncKeyState(0x04) as u16 & 0x8000) != 0 };
            let mouse_tap =
                (mouse_l && !prev_mouse_l) || (mouse_r && !prev_mouse_r) || (mouse_m && !prev_mouse_m);
            let mouse_changed =
                (mouse_l != prev_mouse_l) || (mouse_r != prev_mouse_r) || (mouse_m != prev_mouse_m);
            prev_mouse_l = mouse_l;
            prev_mouse_r = mouse_r;
            prev_mouse_m = mouse_m;

            let cursor_moved = if cursor_ok {
                match last_cursor {
                    Some((lx, ly)) => (pt.x - lx).abs() >= 3 || (pt.y - ly).abs() >= 3,
                    None => true,
                }
            } else {
                false
            };

            if cursor_moved || keys_changed || mouse_tap || mouse_changed {
                if cursor_ok {
                    last_cursor = Some((pt.x, pt.y));
                }
                let (look_x, look_y, mouse_nx, mouse_ny) = if cursor_ok {
                    if let Some((cx, cy, mx, my, mw, mh)) = cached_geom {
                        let dx = ((pt.x as f64 - cx) / 520.0).clamp(-1.0, 1.0);
                        let dy = ((pt.y as f64 - cy) / 420.0).clamp(-1.0, 1.0);
                        let nx = ((pt.x as f64 - mx) / mw).clamp(0.0, 1.0);
                        let ny = ((pt.y as f64 - my) / mh).clamp(0.0, 1.0);
                        (dx, dy, nx, ny)
                    } else {
                        (0.0, 0.0, 0.5, 0.5)
                    }
                } else {
                    (0.0, 0.0, 0.5, 0.5)
                };

                let _ = app.emit(
                    "capsule://pet-input",
                    PetInputPulse {
                        look_x,
                        look_y,
                        mouse_nx,
                        mouse_ny,
                        mouse_moved: cursor_moved,
                        left_tap,
                        right_tap,
                        mouse_tap,
                        mouse_down: mouse_l || mouse_r || mouse_m,
                        mouse_left: mouse_l,
                        mouse_right: mouse_r,
                        mouse_middle: mouse_m,
                        active_slots,
                        tapped_slots,
                    },
                );
            }

            tokio::time::sleep(Duration::from_millis(33)).await;
        }
    });
}
