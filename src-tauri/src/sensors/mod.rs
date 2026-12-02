pub mod clipboard;
pub mod ocr;
pub mod screen;

use tauri::AppHandle;

/// 启动 V2 轻量级被动感知哨兵（剪贴板 + Windows 离线 OCR 无感识屏）
pub fn spawn_sensors(app: AppHandle) {
    clipboard::spawn_clipboard_sensor(app.clone());
    screen::spawn_screen_sensor(app);
}
