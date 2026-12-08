//! 桌宠右键浮窗、窗口形态切换、拖拽、贴边、像素穿透、游戏隐藏与互动进度存档命令

use crate::config::Config;
use crate::AppState;
use tauri::{AppHandle, Emitter, Manager, State};
#[tauri::command]
pub async fn show_pet_context_menu(app: AppHandle) -> Result<(), String> {
    crate::show_pet_context_menu(&app)
}

#[tauri::command]
pub fn hide_pet_context_menu(app: AppHandle) {
    crate::hide_pet_context_menu(&app);
}

#[tauri::command]
pub fn get_pet_menu_state(app: AppHandle) -> crate::PetMenuState {
    crate::build_pet_menu_state(&app)
}

#[tauri::command]
pub async fn pet_menu_action(
    app: AppHandle,
    action: String,
    value: Option<serde_json::Value>,
) -> Result<crate::PetMenuState, String> {
    crate::handle_pet_menu_action(&app, &action, value)
}

#[tauri::command]
pub async fn set_capsule_window_state(
    app: AppHandle,
    mode: String,
    height: Option<f64>,
    focus: Option<bool>,
) -> Result<(), String> {
    crate::apply_capsule_window_geometry_opts(&app, &mode, height, focus)
}

#[tauri::command]
pub fn set_floating_mode(app: AppHandle, enabled: bool) -> Result<Config, String> {
    crate::apply_floating_mode(&app, enabled)
}

#[tauri::command]
pub fn set_click_through(app: AppHandle, enabled: bool) -> Result<Config, String> {
    crate::apply_click_through(&app, enabled)
}

#[tauri::command]
pub fn set_countdown_mode(app: AppHandle, enabled: bool) -> Result<Config, String> {
    crate::apply_countdown_mode(&app, enabled)
}

#[tauri::command]
pub fn begin_capsule_drag(app: AppHandle) -> Result<(), String> {
    crate::begin_capsule_drag(&app)
}

#[tauri::command]
pub fn update_capsule_drag(app: AppHandle) -> Result<(), String> {
    crate::update_capsule_drag(&app)
}

#[tauri::command]
pub async fn end_capsule_drag(app: AppHandle) -> Result<Config, String> {
    crate::end_capsule_drag(&app).await
}

#[tauri::command]
pub fn set_pet_auto_peek(app: AppHandle, active: bool) -> Result<String, String> {
    crate::set_pet_auto_peek(&app, active)
}

#[tauri::command]
pub fn set_pet_passthrough(app: AppHandle, enabled: bool) -> Result<bool, String> {
    crate::set_pet_passthrough(&app, enabled)
}

#[tauri::command]
pub fn set_hide_in_game(app: AppHandle, enabled: bool) -> Result<Config, String> {
    crate::apply_hide_in_game(&app, enabled)
}

#[tauri::command]
pub fn get_game_hide_status(app: AppHandle) -> crate::game_detect::GameHideStatusPayload {
    let state = app.state::<AppState>();
    let hidden = state
        .game_hidden
        .load(std::sync::atomic::Ordering::Acquire);
    let game_name = state
        .active_game_name
        .read()
        .ok()
        .and_then(|g| g.clone());
    crate::game_detect::GameHideStatusPayload { hidden, game_name }
}

#[tauri::command]
pub fn get_pet_game_progress(state: State<'_, AppState>) -> Option<serde_json::Value> {
    crate::storage::load_pet_progress(&state.data_dir)
}

#[tauri::command]
pub fn save_pet_game_progress(
    app: AppHandle,
    state: State<'_, AppState>,
    progress: serde_json::Value,
) -> Result<(), String> {
    crate::storage::save_pet_progress(&state.data_dir, &progress)?;
    let _ = app.emit("capsule://pet-progress-updated", &progress);
    Ok(())
}

