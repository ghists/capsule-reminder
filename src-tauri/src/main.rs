#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autostart;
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
mod pet_menu;
mod storage;
mod tray;
mod window_mgr;

pub use pet_menu::*;
pub use tray::*;
pub use window_mgr::*;
mod watcher;

use crate::config::{resolve_app_data_dir, Config};
use crate::storage::{JsonTaskStore, TaskRepository};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;
use tauri::{Emitter, Manager, WindowEvent};
use tauri_plugin_global_shortcut::ShortcutState;

pub const MAIN_TRAY_ID: &str = "main-tray";

/// WebView2 极致低内存启动参数（参考 KuroCat 优化实践；必须与 tauri.conf.json 中 additionalBrowserArgs 逐字节一致，否则第 2 个窗口会触发 HRESULT 0x8007139F）
#[cfg(any(windows, test))]
pub const WEBVIEW_BROWSER_ARGS: &str = "--autoplay-policy=no-user-gesture-required --disable-background-networking --disable-sync --disable-extensions --disable-gpu-shader-disk-cache --disable-component-update --disable-default-apps --disable-domain-reliability --disable-speech-api --disable-print-preview --no-pings --renderer-process-limit=1 --num-raster-threads=1 --disk-cache-size=1048576 --disable-features=Translate,BackForwardCache,MediaRouter,OptimizationHints,SpareRendererForSitePerProcess,SpellCheck,AutofillServerCommunication,AudioServiceOutOfProcess,GlobalMediaControls,HardwareMediaKeyHandling,MediaSessionService,PictureInPicture,LiveCaption,HeavyAdIntervention,InterestFeedContentSuggestions,OptimizationTargetPrediction --js-flags=\"--max-old-space-size=48 --optimize-for-size\"";

pub(crate) const PET_MENU_IDLE_DESTROY_SECS: u64 = 15;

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
    pub ui_ready: AtomicBool,
    pub pending_alerts: Mutex<Vec<models::AlertEventPayload>>,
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
    /// 用户是否显式手动隐藏了主窗口（仅由托盘「显示/隐藏胶囊」或关闭窗口到托盘置位，避免游戏恢复时误覆写手动隐藏，且彻底消除脆弱的 is_visible 竞态）
    pub user_hidden: Arc<AtomicBool>,
    /// 游戏自动恢复代次计数器（用于取消过期延时校准并确保分辨率/DWM 恢复稳定后重贴边）
    pub game_restore_gen: Arc<AtomicU64>,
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
                        app.state::<AppState>()
                            .user_hidden
                            .store(false, Ordering::Release);
                        if let Some(win) = app.get_webview_window("main") {
                            focus_window_reliably(&win);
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
            let loaded_countdown = countdown::CountdownManager::load_from_dir(&storage_root).map_err(std::io::Error::other)?;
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
                ui_ready: AtomicBool::new(false),
                pending_alerts: Mutex::new(Vec::new()),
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
                user_hidden: Arc::new(AtomicBool::new(false)),
                game_restore_gen: Arc::new(AtomicU64::new(0)),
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

            // 仅在开启时启动自愈（修正被移动/覆盖安装后的路径）；关闭状态由用户显式切换时再清理，避免隔离测试误删系统自启项
            if autostart_enabled {
                sync_autostart(&handle, true);
            }
            // 开机自启时任务栏 / 工作区 / DPI 可能在登录后数秒内才稳定，延时两次重新贴边校准，杜绝桌宠落在屏幕外或位置错乱
            if autostart::is_autostart_launch() {
                let realign_handle = handle.clone();
                tauri::async_runtime::spawn(async move {
                    for delay_ms in [3000u64, 9000] {
                        tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                        let h = realign_handle.clone();
                        let _ = realign_handle.run_on_main_thread(move || {
                            let st = h.state::<AppState>();
                            let is_idle = st
                                .window_mode
                                .read()
                                .map(|m| m.as_str() == "idle")
                                .unwrap_or(false);
                            let hidden = st.game_hidden.load(Ordering::Acquire);
                            let dragging = st.drag_offset.lock().map(|g| g.is_some()).unwrap_or(false);
                            if is_idle && !hidden && !dragging {
                                let _ = apply_capsule_window_geometry_opts(&h, "idle", None, Some(false));
                            }
                        });
                    }
                });
            }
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
                    window
                        .app_handle()
                        .state::<AppState>()
                        .user_hidden
                        .store(true, Ordering::Release);
                    if let Some(win) = window.app_handle().get_webview_window("main") {
                        hide_window_silently(&win);
                    } else {
                        let _ = window.hide();
                    }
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
        .invoke_handler(commands::invoke_handler())
        .run(tauri::generate_context!())
        .expect("启动 Capsule Reminder 失败");
}

/// 启用 Microsoft WebView2 官方低内存目标级别（ICoreWebView2_19::SetMemoryUsageTargetLevel(LOW)）
/// 让 Chromium/Blink/V8/Skia 在空闲期主动释放冷缓存；旧版 Runtime 下自动静默忽略。
#[cfg(windows)]
pub(crate) fn win_apply_webview_low_memory(win: &tauri::WebviewWindow) {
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
pub(crate) fn trim_process_tree_working_set(force: bool) {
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
