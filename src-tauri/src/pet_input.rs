//! 极轻量、隐私优先的桌宠键鼠互动与全局视线感应模块。
//!
//! 设计原则：
//! 1. 仅在激活外挂桌宠皮肤（idle_mode == "pet"）且主窗口处于 idle 待机态时工作；默认 8px 侧边条零轮询、零 CPU 占用。
//! 2. 不安装任何全局低级钩子（无 WH_KEYBOARD_LL），仅以 16ms 间隔查询无侵入状态并结合 GetAsyncKeyState 边沿位（0x0001）防高速连击漏键：
//!    - 读取鼠标屏幕坐标，输出相对桌宠中心的视线方向（look_x / look_y）及归一化桌面坐标（mouse_nx / mouse_ny）；
//!    - 覆盖全尺寸 104/108/ISO/笔记本键盘（字母、数字、符号、反引号、F1-F24、小键盘、导航区、系统键、左右/通用修饰键、媒体与浏览键）以及鼠标五键（LMB/RMB/MMB/MB4/MB5）；
//!    - 仅映射为 65% 可视键盘槽位索引（0..66）与单键展示标签用于实时亮灯、小猫爪动画与飘出键帽气泡，绝不落盘、不记录日志、不拼凑输入文本。
//! 3. 静止无变化时不推送任何 IPC 事件，保持静默零功耗。

use crate::AppState;
use serde::Serialize;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

/// 计算桌宠输入轮询的自适应休眠间隔（ms）：
/// - 锁屏/熄屏或超长无输入暂停态 -> 1000ms（几乎零 CPU 唤醒）
/// - 连续 >= 3 秒无键鼠变化且光标不在桌宠窗口内 -> 100ms（降频 6 倍，省电降唤醒）
/// - 正常活跃输入或光标在桌宠窗口内 -> 16ms（60Hz 丝滑跟手键鼠与像素穿透）
pub fn compute_poll_sleep_ms(idle_ms: u64, cursor_in_win: bool, is_power_paused: bool) -> u64 {
    if is_power_paused {
        1000
    } else if !cursor_in_win && idle_ms >= 3000 {
        100
    } else {
        16
    }
}

/// 锁屏或超长无键鼠活动阈值（默认 5 分钟自动进入低功耗画布休眠，轻动鼠标/按键即瞬醒）
#[cfg(windows)]
const POWER_PAUSE_IDLE_MS: u64 = 5 * 60 * 1000;

#[cfg(windows)]
fn is_session_locked_or_long_idle() -> Option<&'static str> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId,
    };

    let fg = unsafe { GetForegroundWindow() };
    if !fg.is_null() {
        let mut pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(fg, &mut pid);
        }
        if pid != 0 {
            let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
            if !h.is_null() {
                let mut buf = [0u16; 260];
                let mut len = buf.len() as u32;
                let ok = unsafe { QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) != 0 };
                unsafe {
                    CloseHandle(h);
                }
                if ok && len > 0 {
                    let full = String::from_utf16_lossy(&buf[..len as usize]).to_ascii_lowercase();
                    let name = full.rsplit('\\').next().unwrap_or("");
                    if name == "lockapp.exe" || name == "logonui.exe" {
                        return Some("lock_screen");
                    }
                }
            }
        }
    }

    if crate::sensors::ocr::get_input_idle_ms() >= POWER_PAUSE_IDLE_MS {
        return Some("long_idle");
    }
    None
}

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
    /// 当前光标是否位于桌宠主窗口矩形范围内（用于像素级贴图轮廓命中与透明区自动穿透）
    pub cursor_in_win: bool,
    /// 光标相对主窗口宽度的归一化 X（0.0 ~ 1.0；不在窗口内时为 -1.0）
    pub win_nx: f64,
    /// 光标相对主窗口高度的归一化 Y（0.0 ~ 1.0；不在窗口内时为 -1.0）
    pub win_ny: f64,
    /// 左手键区新触发脉冲
    pub left_tap: bool,
    /// 右手键区新触发脉冲
    pub right_tap: bool,
    /// 鼠标任意键新点击脉冲
    pub mouse_tap: bool,
    /// 鼠标当前是否按住任意键
    pub mouse_down: bool,
    /// 鼠标左键当前按住态
    pub mouse_left: bool,
    /// 鼠标右键当前按住态
    pub mouse_right: bool,
    /// 鼠标中键当前按住态
    pub mouse_middle: bool,
    /// 本帧新触发的鼠标点击角标列表（如 ["LMB"] / ["RMB"] / ["MMB"] / ["MB4"] / ["MB5"]，防止高速短点漏角标）
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mouse_taps: Vec<&'static str>,
    /// 当前按住的 65% 可视键盘槽位索引列表（最多 8 个并发键）
    pub active_slots: Vec<u8>,
    /// 本帧新按下的 65% 可视键盘槽位索引列表（最多 6 个并发键）
    pub tapped_slots: Vec<u8>,
    /// 与 tapped_slots 一一对应的键帽气泡展示标签（如 "F5" / "Num7" / "Home" / "`"，空字符串表示空格键专用图标）
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tapped_labels: Vec<&'static str>,
}

/// 全键盘 VK 映射条目：(Windows VK 码, 对应 65% 可视键盘槽位 0..65, 是否左手区, 气泡展示标签)
/// 槽位索引与前端 pet_rig.js 中 KEYBOARD_65_KEYS 数组严格一一对应（共 66 枚可视键帽）。
#[cfg(any(windows, test))]
#[derive(Debug, Clone, Copy)]
struct KeySlotEntry {
    vk: i32,
    slot: u8,
    is_left: bool,
    label: &'static str,
}

#[cfg(any(windows, test))]
const fn entry(vk: i32, slot: u8, is_left: bool, label: &'static str) -> KeySlotEntry {
    KeySlotEntry {
        vk,
        slot,
        is_left,
        label,
    }
}

/// 完整全键盘映射表（104/108/ISO/笔记本/功能键/小键盘/媒体键全覆盖）
#[cfg(any(windows, test))]
const KEY_SLOT_TABLE: &[KeySlotEntry] = &[
    // ==================== 主键区 Row 0: Esc, `, 1..0, -, =, Backspace, Del ====================
    entry(0x1B, 0, true, "Esc"),
    entry(0xC0, 0, true, "`"), // ~ / `（65% 与 Esc 共享首格，气泡独立显示 `）
    entry(0x31, 1, true, "1"),
    entry(0x32, 2, true, "2"),
    entry(0x33, 3, true, "3"),
    entry(0x34, 4, true, "4"),
    entry(0x35, 5, true, "5"),
    entry(0x36, 6, false, "6"),
    entry(0x37, 7, false, "7"),
    entry(0x38, 8, false, "8"),
    entry(0x39, 9, false, "9"),
    entry(0x30, 10, false, "0"),
    entry(0xBD, 11, false, "-"),
    entry(0xBB, 12, false, "="),
    entry(0x08, 13, false, "Bksp"),
    entry(0x2E, 14, false, "Del"),
    // ==================== 主键区 Row 1: Tab, Q..P, [, ], \, PgUp ====================
    entry(0x09, 15, true, "Tab"),
    entry(0x51, 16, true, "Q"),
    entry(0x57, 17, true, "W"),
    entry(0x45, 18, true, "E"),
    entry(0x52, 19, true, "R"),
    entry(0x54, 20, true, "T"),
    entry(0x59, 21, false, "Y"),
    entry(0x55, 22, false, "U"),
    entry(0x49, 23, false, "I"),
    entry(0x4F, 24, false, "O"),
    entry(0x50, 25, false, "P"),
    entry(0xDB, 26, false, "["),
    entry(0xDD, 27, false, "]"),
    entry(0xDC, 28, false, "\\"),
    entry(0x21, 29, false, "PgUp"),
    // ==================== 主键区 Row 2: Caps, A..L, ;, ', Enter, PgDn ====================
    entry(0x14, 30, true, "Caps"),
    entry(0x41, 31, true, "A"),
    entry(0x53, 32, true, "S"),
    entry(0x44, 33, true, "D"),
    entry(0x46, 34, true, "F"),
    entry(0x47, 35, true, "G"),
    entry(0x48, 36, false, "H"),
    entry(0x4A, 37, false, "J"),
    entry(0x4B, 38, false, "K"),
    entry(0x4C, 39, false, "L"),
    entry(0xBA, 40, false, ";"),
    entry(0xDE, 41, false, "'"),
    entry(0x0D, 42, false, "Enter"), // 同时覆盖主回车与小键盘回车
    entry(0x22, 43, false, "PgDn"),
    // ==================== 主键区 Row 3: LShift, Z..M, ,, ., /, RShift, Up ====================
    entry(0xA0, 44, true, "Shift"),
    entry(0x5A, 45, true, "Z"),
    entry(0x58, 46, true, "X"),
    entry(0x43, 47, true, "C"),
    entry(0x56, 48, true, "V"),
    entry(0x42, 49, true, "B"),
    entry(0x4E, 50, false, "N"),
    entry(0x4D, 51, false, "M"),
    entry(0xBC, 52, false, ","),
    entry(0xBE, 53, false, "."),
    entry(0xBF, 54, false, "/"),
    entry(0xA1, 55, false, "Shift"),
    entry(0x26, 56, false, "↑"),
    // ==================== 主键区 Row 4: LCtrl, Win, LAlt, Space, RAlt, RCtrl, 方向键 ====================
    entry(0xA2, 57, true, "Ctrl"),
    entry(0x5B, 58, true, "Win"),
    entry(0xA4, 59, true, "Alt"),
    entry(0x20, 60, true, ""), // 空字符串触发空格键专属底座图标
    entry(0xA5, 61, false, "Alt"),
    entry(0x5C, 61, false, "Win"),  // 右 Win 键
    entry(0xA3, 62, false, "Ctrl"),
    entry(0x5D, 62, false, "Menu"), // 右键菜单键 Apps
    entry(0x25, 63, false, "←"),
    entry(0x28, 64, false, "↓"),
    entry(0x27, 65, false, "→"),
    // ==================== 全键盘 F1 ~ F24 功能键行 ====================
    entry(0x70, 1, true, "F1"),
    entry(0x71, 2, true, "F2"),
    entry(0x72, 3, true, "F3"),
    entry(0x73, 4, true, "F4"),
    entry(0x74, 5, true, "F5"),
    entry(0x75, 6, false, "F6"),
    entry(0x76, 7, false, "F7"),
    entry(0x77, 8, false, "F8"),
    entry(0x78, 9, false, "F9"),
    entry(0x79, 10, false, "F10"),
    entry(0x7A, 11, false, "F11"),
    entry(0x7B, 12, false, "F12"),
    entry(0x7C, 1, true, "F13"),
    entry(0x7D, 2, true, "F14"),
    entry(0x7E, 3, true, "F15"),
    entry(0x7F, 4, true, "F16"),
    entry(0x80, 5, true, "F17"),
    entry(0x81, 6, false, "F18"),
    entry(0x82, 7, false, "F19"),
    entry(0x83, 8, false, "F20"),
    entry(0x84, 9, false, "F21"),
    entry(0x85, 10, false, "F22"),
    entry(0x86, 11, false, "F23"),
    entry(0x87, 12, false, "F24"),
    // ==================== 全键盘导航与系统功能区 ====================
    entry(0x2D, 14, false, "Ins"),
    entry(0x24, 29, false, "Home"),
    entry(0x23, 43, false, "End"),
    entry(0x2C, 14, false, "PrtSc"),
    entry(0x91, 14, false, "ScrLk"),
    entry(0x13, 14, false, "Pause"),
    entry(0x90, 14, false, "NumLk"),
    entry(0x0C, 5, false, "Clear"), // NumLock 关闭时小键盘 5
    entry(0x2F, 14, false, "Help"),
    entry(0x5F, 14, false, "Sleep"),
    // ==================== 全键盘小键盘数字与运算区（Numpad） ====================
    entry(0x60, 10, false, "Num0"),
    entry(0x61, 1, false, "Num1"),
    entry(0x62, 2, false, "Num2"),
    entry(0x63, 3, false, "Num3"),
    entry(0x64, 4, false, "Num4"),
    entry(0x65, 5, false, "Num5"),
    entry(0x66, 6, false, "Num6"),
    entry(0x67, 7, false, "Num7"),
    entry(0x68, 8, false, "Num8"),
    entry(0x69, 9, false, "Num9"),
    entry(0x6A, 8, false, "Num*"),
    entry(0x6B, 12, false, "Num+"),
    entry(0x6C, 52, false, "Num,"),
    entry(0x6D, 11, false, "Num-"),
    entry(0x6E, 53, false, "Num."),
    entry(0x6F, 54, false, "Num/"),
    // ==================== 多媒体、音量、浏览器与 ISO/OEM 扩展键 ====================
    entry(0xAD, 43, false, "Mute"),
    entry(0xAE, 11, false, "Vol-"),
    entry(0xAF, 12, false, "Vol+"),
    entry(0xB0, 65, false, "Next"),
    entry(0xB1, 63, false, "Prev"),
    entry(0xB2, 64, false, "Stop"),
    entry(0xB3, 60, false, "Play"),
    entry(0xA6, 29, false, "Back"),
    entry(0xA7, 43, false, "Fwd"),
    entry(0xA8, 29, false, "Refr"),
    entry(0xA9, 43, false, "Stop"),
    entry(0xAA, 29, false, "Find"),
    entry(0xAB, 29, false, "Fav"),
    entry(0xAC, 29, false, "Web"),
    entry(0xB4, 29, false, "Mail"),
    entry(0xB5, 29, false, "Media"),
    entry(0xB6, 43, false, "App1"),
    entry(0xB7, 43, false, "App2"),
    entry(0xE2, 45, true, "<>"), // ISO 102 键盘左 Shift 右侧键
    entry(0xDF, 54, false, "OEM"),
    entry(0x15, 61, false, "IME"), // Kana/Hangul
    entry(0x19, 61, false, "IME"), // Hanja/Kanji
    entry(0x1C, 60, false, "Conv"),
    entry(0x1D, 60, true, "NoCv"),
];

/// 通用修饰键兜底表（仅当对应的左/右修饰键均未触发时才补采，兼容远程桌面/虚拟键盘/部分笔记本键盘）
/// 元组：(通用 VK, 左键 VK, 右键 VK, 映射槽位, 是否左手区, 气泡标签)
#[cfg(any(windows, test))]
const GENERIC_MOD_FALLBACKS: &[(i32, i32, i32, u8, bool, &'static str)] = &[
    (0x10, 0xA0, 0xA1, 44, true, "Shift"),
    (0x11, 0xA2, 0xA3, 57, true, "Ctrl"),
    (0x12, 0xA4, 0xA5, 59, true, "Alt"),
];

#[cfg(test)]
const MAX_VISUAL_SLOT: u8 = 65;

/// 鼠标按键轮询表：(VK 码, 角标文本)
#[cfg(windows)]
const MOUSE_BUTTON_TABLE: &[(i32, &'static str)] = &[
    (0x01, "LMB"),
    (0x02, "RMB"),
    (0x04, "MMB"),
    (0x05, "MB4"),
    (0x06, "MB5"),
];

pub fn spawn_pet_input_monitor(app: AppHandle) {
    #[cfg(not(windows))]
    {
        let _ = app;
        return;
    }

    #[cfg(windows)]
    tauri::async_runtime::spawn(async move {
        use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetCursorPos, GetForegroundWindow, GetWindowRect,
        };

        let mut prev_keys = vec![false; KEY_SLOT_TABLE.len()];
        let mut prev_generic_mods = [false; GENERIC_MOD_FALLBACKS.len()];
        let mut prev_mouse = [false; MOUSE_BUTTON_TABLE.len()];
        let mut needs_warmup = true;
        let mut last_cursor: Option<(i32, i32)> = None;
        let mut last_win_rect: Option<(i32, i32, i32, i32)> = None;
        let mut last_in_win = false;
        let mut cached_mon: Option<(f64, f64, f64, f64)> = None; // (mx, my, mw, mh)
        let mut geom_tick: u32 = 0;
        let mut last_active_at = Instant::now();
        let mut power_paused = false;
        let mut power_check_tick: u32 = 0;
        let mut expand_watch_armed = false;
        let mut expand_prev_lr = (false, false);

        loop {
            let (active, expand_unpinned) = {
                let state = app.state::<AppState>();
                let is_pet = state
                    .active_skin_layout
                    .read()
                    .map(|l| l.is_pet_mode())
                    .unwrap_or(false);
                let mode = state
                    .window_mode
                    .read()
                    .map(|m| m.clone())
                    .unwrap_or_else(|_| "idle".to_string());
                let is_floating = state
                    .config
                    .read()
                    .map(|c| c.ui.floating_mode)
                    .unwrap_or(false);
                let is_game_hidden = state.game_hidden.load(std::sync::atomic::Ordering::Acquire);
                (
                    is_pet && mode == "idle" && !is_floating && !is_game_hidden,
                    mode == "expand" && !is_floating,
                )
            };

            if !active {
                if power_paused {
                    power_paused = false;
                    let _ = app.emit(
                        "capsule://pet-power-pause",
                        serde_json::json!({ "paused": false, "reason": "inactive" }),
                    );
                }
                prev_keys.fill(false);
                prev_generic_mods.fill(false);
                prev_mouse.fill(false);
                needs_warmup = true;
                last_cursor = None;
                last_win_rect = None;
                last_in_win = false;
                cached_mon = None;

                // 展开态兜底：若窗口未能拿到系统前台焦点（如被高权限窗口或托盘浮层拦截），
                // 一旦检测到用户在主窗口外部产生新的鼠标点击，立刻通知前端自动收回，绝不卡死在桌面
                if expand_unpinned {
                    let l_down = (unsafe { GetAsyncKeyState(0x01) as u16 } & 0x8000) != 0;
                    let r_down = (unsafe { GetAsyncKeyState(0x02) as u16 } & 0x8000) != 0;
                    if !expand_watch_armed {
                        expand_watch_armed = true;
                        expand_prev_lr = (l_down, r_down);
                    } else {
                        let new_click =
                            (l_down && !expand_prev_lr.0) || (r_down && !expand_prev_lr.1);
                        expand_prev_lr = (l_down, r_down);
                        if new_click {
                            let should_emit_outside = app
                                .get_webview_window("main")
                                .and_then(|w| w.hwnd().ok())
                                .map(|h| {
                                    let main_hwnd = h.0 as HWND;
                                    let fg = unsafe { GetForegroundWindow() };
                                    if fg == main_hwnd {
                                        return false;
                                    }
                                    let mut pt = POINT { x: 0, y: 0 };
                                    let mut wr = RECT {
                                        left: 0,
                                        top: 0,
                                        right: 0,
                                        bottom: 0,
                                    };
                                    if unsafe {
                                        GetCursorPos(&mut pt) != 0
                                            && GetWindowRect(main_hwnd, &mut wr) != 0
                                    } {
                                        pt.x < wr.left
                                            || pt.x >= wr.right
                                            || pt.y < wr.top
                                            || pt.y >= wr.bottom
                                    } else {
                                        false
                                    }
                                })
                                .unwrap_or(false);
                            if should_emit_outside {
                                let _ = app.emit("capsule://outside-click", ());
                            }
                        }
                    }
                    tokio::time::sleep(Duration::from_millis(50)).await;
                } else {
                    expand_watch_armed = false;
                    tokio::time::sleep(Duration::from_millis(450)).await;
                }
                continue;
            }
            expand_watch_armed = false;

            // 锁屏 / 熄屏或超长无输入感知：暂停骨骼 Canvas 重绘并把轮询降频至 1000ms
            power_check_tick = power_check_tick.wrapping_add(1);
            if power_paused || power_check_tick % 16 == 0 {
                let pause_reason = is_session_locked_or_long_idle();
                let next_paused = pause_reason.is_some();
                if next_paused != power_paused {
                    power_paused = next_paused;
                    if !power_paused {
                        last_active_at = Instant::now();
                        needs_warmup = true;
                    }
                    let _ = app.emit(
                        "capsule://pet-power-pause",
                        serde_json::json!({
                            "paused": power_paused,
                            "reason": pause_reason.unwrap_or("resumed")
                        }),
                    );
                }
            }
            if power_paused {
                tokio::time::sleep(Duration::from_millis(compute_poll_sleep_ms(
                    POWER_PAUSE_IDLE_MS,
                    false,
                    true,
                )))
                .await;
                continue;
            }

            // 首次进入桌宠待机态时先排空 GetAsyncKeyState 历史 0x0001 边沿位，避免旧按键误弹气泡
            if needs_warmup {
                for (idx, item) in KEY_SLOT_TABLE.iter().enumerate() {
                    let raw = unsafe { GetAsyncKeyState(item.vk) as u16 };
                    prev_keys[idx] = (raw & 0x8000) != 0;
                }
                for (idx, &(vk, _, _, _, _, _)) in GENERIC_MOD_FALLBACKS.iter().enumerate() {
                    let raw = unsafe { GetAsyncKeyState(vk) as u16 };
                    prev_generic_mods[idx] = (raw & 0x8000) != 0;
                }
                for (idx, &(vk, _)) in MOUSE_BUTTON_TABLE.iter().enumerate() {
                    let raw = unsafe { GetAsyncKeyState(vk) as u16 };
                    prev_mouse[idx] = (raw & 0x8000) != 0;
                }
                needs_warmup = false;
                tokio::time::sleep(Duration::from_millis(16)).await;
                continue;
            }

            // 实时读取主窗口物理外框（Win32 GetWindowRect 微秒级无阻塞，确保自动贴边/拖拽后像素命中零偏差）
            let mut win_rect: Option<(i32, i32, i32, i32)> = None;
            if let Some(win) = app.get_webview_window("main") {
                if let Ok(hwnd) = win.hwnd() {
                    let mut wr = RECT {
                        left: 0,
                        top: 0,
                        right: 0,
                        bottom: 0,
                    };
                    if unsafe { GetWindowRect(hwnd.0 as HWND, &mut wr) } != 0
                        && wr.right > wr.left
                        && wr.bottom > wr.top
                    {
                        win_rect = Some((wr.left, wr.top, wr.right, wr.bottom));
                    }
                }
                if geom_tick % 24 == 0 || cached_mon.is_none() {
                    let mon = win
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
                    cached_mon = Some(mon);
                }
            }
            geom_tick = geom_tick.wrapping_add(1);

            let mut pt = POINT { x: 0, y: 0 };
            let cursor_ok = unsafe { GetCursorPos(&mut pt) != 0 };

            let mut left_tap = false;
            let mut right_tap = false;
            let mut keys_changed = false;
            let mut active_slots: Vec<u8> = Vec::with_capacity(8);
            let mut tapped_slots: Vec<u8> = Vec::with_capacity(6);
            let mut tapped_labels: Vec<&'static str> = Vec::with_capacity(6);

            // 记录左右独立修饰键本帧是否触发，用于通用 VK_SHIFT/CONTROL/MENU 兜底防重
            let mut specific_mod_active = [false; GENERIC_MOD_FALLBACKS.len()];

            for (idx, item) in KEY_SLOT_TABLE.iter().enumerate() {
                let raw = unsafe { GetAsyncKeyState(item.vk) as u16 };
                let down = (raw & 0x8000) != 0;
                let latched = (raw & 0x0001) != 0;
                let prev = prev_keys[idx];
                let newly_tapped = (down && !prev) || (!down && !prev && latched);

                if down || newly_tapped {
                    for (m_idx, &(_, l_vk, r_vk, _, _, _)) in GENERIC_MOD_FALLBACKS.iter().enumerate() {
                        if item.vk == l_vk || item.vk == r_vk {
                            specific_mod_active[m_idx] = true;
                        }
                    }
                }

                if down && active_slots.len() < 8 && !active_slots.contains(&item.slot) {
                    active_slots.push(item.slot);
                }

                if newly_tapped {
                    if tapped_slots.len() < 6 {
                        tapped_slots.push(item.slot);
                        tapped_labels.push(item.label);
                    }
                    if item.is_left {
                        left_tap = true;
                    } else {
                        right_tap = true;
                    }
                    keys_changed = true;
                } else if !down && prev {
                    keys_changed = true;
                }
                prev_keys[idx] = down;
            }

            // 通用修饰键兜底（兼容仅上报通用 VK_SHIFT/VK_CONTROL/VK_MENU 的输入源）
            for (idx, &(vk, _, _, slot, is_left, label)) in GENERIC_MOD_FALLBACKS.iter().enumerate() {
                let raw = unsafe { GetAsyncKeyState(vk) as u16 };
                let down = (raw & 0x8000) != 0;
                let latched = (raw & 0x0001) != 0;
                let prev = prev_generic_mods[idx];

                if !specific_mod_active[idx] {
                    let newly_tapped = (down && !prev) || (!down && !prev && latched);
                    if down && active_slots.len() < 8 && !active_slots.contains(&slot) {
                        active_slots.push(slot);
                    }
                    if newly_tapped {
                        if tapped_slots.len() < 6 {
                            tapped_slots.push(slot);
                            tapped_labels.push(label);
                        }
                        if is_left {
                            left_tap = true;
                        } else {
                            right_tap = true;
                        }
                        keys_changed = true;
                    } else if !down && prev {
                        keys_changed = true;
                    }
                }
                prev_generic_mods[idx] = down;
            }

            let mut mouse_taps: Vec<&'static str> = Vec::with_capacity(3);
            let mut mouse_changed = false;
            let mut mouse_down_arr = [false; MOUSE_BUTTON_TABLE.len()];
            for (idx, &(vk, badge)) in MOUSE_BUTTON_TABLE.iter().enumerate() {
                let raw = unsafe { GetAsyncKeyState(vk) as u16 };
                let down = (raw & 0x8000) != 0;
                let latched = (raw & 0x0001) != 0;
                let prev = prev_mouse[idx];
                let newly_tapped = (down && !prev) || (!down && !prev && latched);
                if newly_tapped {
                    mouse_taps.push(badge);
                    mouse_changed = true;
                } else if down != prev {
                    mouse_changed = true;
                }
                mouse_down_arr[idx] = down;
                prev_mouse[idx] = down;
            }

            let mouse_l = mouse_down_arr[0];
            let mouse_r = mouse_down_arr[1];
            let mouse_m = mouse_down_arr[2];
            let mouse_x1 = mouse_down_arr[3];
            let mouse_x2 = mouse_down_arr[4];
            let mouse_tap = !mouse_taps.is_empty();

            let (cursor_in_win, win_nx, win_ny) = if cursor_ok {
                if let Some((wl, wt, wr, wb)) = win_rect {
                    if pt.x >= wl && pt.x < wr && pt.y >= wt && pt.y < wb {
                        let w = (wr - wl).max(1) as f64;
                        let h = (wb - wt).max(1) as f64;
                        (
                            true,
                            ((pt.x - wl) as f64 / w).clamp(0.0, 1.0),
                            ((pt.y - wt) as f64 / h).clamp(0.0, 1.0),
                        )
                    } else {
                        (false, -1.0, -1.0)
                    }
                } else {
                    (false, -1.0, -1.0)
                }
            } else {
                (false, -1.0, -1.0)
            };

            let move_thresh = if cursor_in_win || last_in_win { 1 } else { 3 };
            let cursor_moved = if cursor_ok {
                match last_cursor {
                    Some((lx, ly)) => (pt.x - lx).abs() >= move_thresh || (pt.y - ly).abs() >= move_thresh,
                    None => true,
                }
            } else {
                false
            };
            let win_rect_changed = win_rect != last_win_rect;
            let in_win_changed = cursor_in_win != last_in_win;

            if cursor_moved || in_win_changed || win_rect_changed || keys_changed || mouse_tap || mouse_changed {
                last_active_at = Instant::now();
                if cursor_ok {
                    last_cursor = Some((pt.x, pt.y));
                }
                last_win_rect = win_rect;
                last_in_win = cursor_in_win;

                let (look_x, look_y, mouse_nx, mouse_ny) = if cursor_ok {
                    let (cx, cy) = win_rect
                        .map(|(wl, wt, wr, wb)| ((wl + wr) as f64 * 0.5, (wt + wb) as f64 * 0.5))
                        .unwrap_or((960.0, 540.0));
                    let (mx, my, mw, mh) = cached_mon.unwrap_or((0.0, 0.0, 1920.0, 1080.0));
                    let dx = ((pt.x as f64 - cx) / 520.0).clamp(-1.0, 1.0);
                    let dy = ((pt.y as f64 - cy) / 420.0).clamp(-1.0, 1.0);
                    let nx = ((pt.x as f64 - mx) / mw).clamp(0.0, 1.0);
                    let ny = ((pt.y as f64 - my) / mh).clamp(0.0, 1.0);
                    (dx, dy, nx, ny)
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
                        cursor_in_win,
                        win_nx,
                        win_ny,
                        left_tap,
                        right_tap,
                        mouse_tap,
                        mouse_down: mouse_l || mouse_r || mouse_m || mouse_x1 || mouse_x2,
                        mouse_left: mouse_l,
                        mouse_right: mouse_r,
                        mouse_middle: mouse_m,
                        mouse_taps,
                        active_slots,
                        tapped_slots,
                        tapped_labels,
                    },
                );
            }

            let idle_ms = last_active_at.elapsed().as_millis() as u64;
            let sleep_ms = compute_poll_sleep_ms(idle_ms, cursor_in_win, false);
            tokio::time::sleep(Duration::from_millis(sleep_ms)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn full_keyboard_table_has_unique_vks_and_valid_slots() {
        let mut seen = HashSet::new();
        for item in KEY_SLOT_TABLE {
            assert!(
                seen.insert(item.vk),
                "重复的 VK 映射: 0x{:02X} ({})",
                item.vk,
                item.label
            );
            assert!(
                item.slot <= MAX_VISUAL_SLOT,
                "槽位越界: VK=0x{:02X}, slot={}",
                item.vk,
                item.slot
            );
        }

        // 验证全键盘核心扩展键均已覆盖：反引号、F1-F12、小键盘0-9与运算键、Home/End/Ins/PrtSc/NumLk/RWin/Menu/音量媒体
        for required_vk in [
            0xC0, // `
            0x70, 0x74, 0x7B, // F1, F5, F12
            0x60, 0x67, 0x69, 0x6A, 0x6B, 0x6D, 0x6E, 0x6F, // Numpad
            0x2D, 0x24, 0x23, 0x2C, 0x90, 0x91, 0x13, // Nav & System
            0x5C, 0x5D, // RWin, Menu
            0xAD, 0xAE, 0xAF, 0xB3, // Media
            0xE2, // ISO OEM_102
        ] {
            assert!(
                seen.contains(&required_vk),
                "缺少全键盘按键映射 VK=0x{:02X}",
                required_vk
            );
        }

        // 通用修饰键不可直接出现在主表里，必须走防重兜底表
        for &(gen_vk, l_vk, r_vk, slot, _, _) in GENERIC_MOD_FALLBACKS {
            assert!(!seen.contains(&gen_vk));
            assert!(seen.contains(&l_vk));
            assert!(seen.contains(&r_vk));
            assert!(slot <= MAX_VISUAL_SLOT);
        }
    }

    #[test]
    fn adaptive_poll_interval_scales_down_when_idle_and_pauses_on_lock() {
        // 活跃态或光标在窗口内：满 60Hz（16ms）
        assert_eq!(compute_poll_sleep_ms(0, false, false), 16);
        assert_eq!(compute_poll_sleep_ms(2999, false, false), 16);
        assert_eq!(compute_poll_sleep_ms(12000, true, false), 16);
        // 连续 3 秒无输入且光标在窗口外：自动降频至 100ms（省电）
        assert_eq!(compute_poll_sleep_ms(3000, false, false), 100);
        assert_eq!(compute_poll_sleep_ms(60000, false, false), 100);
        // 锁屏/超长无输入休眠态：1000ms
        assert_eq!(compute_poll_sleep_ms(0, true, true), 1000);
    }
}
