//! 外挂皮肤扫描、切换、本地导入、GitHub 链接安装与在线皮肤广场命令

use crate::models::{SkinPayload, SkinSummary};
use crate::AppState;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;
#[tauri::command]
pub fn list_skins(state: State<'_, AppState>) -> Result<Vec<SkinSummary>, String> {
    Ok(crate::skin::list_skins(&state.data_dir))
}

#[tauri::command]
pub fn get_active_skin(state: State<'_, AppState>) -> Result<SkinPayload, String> {
    let active_id = state
        .config
        .read()
        .map_err(|_| "读取配置锁失败".to_string())?
        .ui
        .active_skin
        .clone();
    Ok(crate::skin::load_skin(&state.data_dir, &active_id))
}

#[tauri::command]
pub fn set_active_skin(app: AppHandle, skin_id: String) -> Result<SkinPayload, String> {
    crate::apply_skin_by_id(&app, &skin_id)
}

/// 规范化外部皮肤下载链接（仅允许 https://，兼容将 GitHub /blob/ 链接自动转为 raw 直链）
fn normalize_skin_download_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("请输入皮肤压缩包下载链接（https://...zip）".to_string());
    }
    if trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("皮肤下载链接包含非法空白或控制字符".to_string());
    }
    if !trimmed.to_ascii_lowercase().starts_with("https://") {
        return Err("出于安全考虑，仅支持 https:// 开头的皮肤下载链接".to_string());
    }
    let after_scheme = &trimmed[8..];
    let host_part = after_scheme.split('/').next().unwrap_or("");
    if host_part.is_empty() || !host_part.contains('.') {
        return Err("皮肤下载链接缺少合法域名".to_string());
    }

    // 便捷兼容：若用户复制了 GitHub 仓库的 /blob/<branch>/... 链接，自动转成 raw 直链
    if let Some(rest) = trimmed.strip_prefix("https://github.com/") {
        if let Some((repo_part, file_part)) = rest.split_once("/blob/") {
            if !repo_part.is_empty() && !file_part.is_empty() {
                return Ok(format!(
                    "https://raw.githubusercontent.com/{repo_part}/{file_part}"
                ));
            }
        }
    }

    Ok(trimmed.to_string())
}

#[tauri::command]
pub async fn import_skin_zip(
    app: AppHandle,
    state: State<'_, AppState>,
    path: Option<String>,
    activate: Option<bool>,
) -> Result<Option<SkinSummary>, String> {
    let zip_path = if let Some(explicit) = path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        std::path::PathBuf::from(explicit)
    } else {
        let app_clone = app.clone();
        let picked = tauri::async_runtime::spawn_blocking(move || {
            let mut builder = app_clone
                .dialog()
                .file()
                .set_title("选择外部皮肤压缩包 (.zip)")
                .add_filter("Capsule 皮肤包", &["zip"]);
            if let Some(win) = app_clone.get_webview_window("settings") {
                builder = builder.set_parent(&win);
            }
            builder.blocking_pick_file()
        })
        .await
        .map_err(|e| format!("打开皮肤包选择框失败: {e}"))?;

        let Some(fp) = picked else {
            return Ok(None);
        };
        fp.into_path()
            .map_err(|e| format!("解析皮肤包路径失败: {e}"))?
    };

    let data_dir = state.data_dir.clone();
    let summary = tauri::async_runtime::spawn_blocking(move || {
        crate::skin::import_skin_zip_from_path(&data_dir, &zip_path)
    })
    .await
    .map_err(|e| format!("导入皮肤包任务异常: {e}"))??;

    if activate.unwrap_or(true) {
        let _ = crate::apply_skin_by_id(&app, &summary.id);
    } else {
        let _ = crate::rebuild_tray_menu(&app);
    }
    let _ = app.emit("capsule://skins-updated", ());
    Ok(Some(summary))
}

#[tauri::command]
pub async fn install_skin_from_url(
    app: AppHandle,
    state: State<'_, AppState>,
    url: String,
    activate: Option<bool>,
) -> Result<SkinSummary, String> {
    const MAX_DOWNLOAD_BYTES: usize = 30 * 1024 * 1024;
    let download_url = normalize_skin_download_url(&url)?;

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(45))
        .user_agent(concat!("Capsule-Reminder/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| format!("初始化网络客户端失败: {e}"))?;

    let mut resp = client
        .get(&download_url)
        .send()
        .await
        .map_err(|e| format!("下载皮肤包失败，请检查网络或代理设置: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("下载皮肤包失败（HTTP {}）", resp.status().as_u16()));
    }

    if let Some(len) = resp.content_length() {
        if len > MAX_DOWNLOAD_BYTES as u64 {
            return Err("远程皮肤包体积超过 30 MB 上限，拒绝下载".to_string());
        }
    }

    let tmp_path = std::env::temp_dir().join(format!(
        "capsule_skin_dl_{}.zip",
        uuid::Uuid::new_v4()
    ));

    let download_res: Result<(), String> = async {
        let mut buf: Vec<u8> = Vec::new();
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| format!("读取皮肤包数据流失败: {e}"))?
        {
            if buf.len().saturating_add(chunk.len()) > MAX_DOWNLOAD_BYTES {
                return Err("远程皮肤包体积超过 30 MB 上限，已中止下载".to_string());
            }
            buf.extend_from_slice(&chunk);
        }
        if buf.is_empty() {
            return Err("下载到的皮肤包内容为空".to_string());
        }
        std::fs::write(&tmp_path, &buf).map_err(|e| format!("写入临时皮肤包失败: {e}"))
    }
    .await;

    if let Err(err) = download_res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err);
    }

    let data_dir = state.data_dir.clone();
    let tmp_for_import = tmp_path.clone();
    let import_res = tauri::async_runtime::spawn_blocking(move || {
        crate::skin::import_skin_zip_from_path(&data_dir, &tmp_for_import)
    })
    .await
    .map_err(|e| format!("导入皮肤包任务异常: {e}"))?;

    let _ = std::fs::remove_file(&tmp_path);
    let summary = import_res?;

    if activate.unwrap_or(true) {
        let _ = crate::apply_skin_by_id(&app, &summary.id);
    } else {
        let _ = crate::rebuild_tray_menu(&app);
    }
    let _ = app.emit("capsule://skins-updated", ());
    Ok(summary)
}

#[tauri::command]
pub fn delete_skin(
    app: AppHandle,
    state: State<'_, AppState>,
    skin_id: String,
) -> Result<SkinPayload, String> {
    let target_id = skin_id.trim().to_string();
    crate::skin::delete_skin(&state.data_dir, &target_id)?;

    let active_id = state
        .config
        .read()
        .map_err(|_| "读取配置锁失败".to_string())?
        .ui
        .active_skin
        .clone();

    let payload = if active_id == target_id {
        crate::apply_skin_by_id(&app, "default")?
    } else {
        let _ = crate::rebuild_tray_menu(&app);
        crate::skin::load_skin(&state.data_dir, &active_id)
    };
    let _ = app.emit("capsule://skins-updated", ());
    Ok(payload)
}

#[derive(Debug, Clone, serde::Deserialize)]
struct RawCatalogEntry {
    id: String,
    name: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    author: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    idle_mode: String,
    #[serde(default)]
    has_rig: bool,
    #[serde(default)]
    preview_url: Option<String>,
    download_url: String,
    #[serde(default)]
    tags: Vec<String>,
}

#[derive(Debug, Clone, serde::Deserialize)]
struct RawCatalogFile {
    #[serde(default)]
    skins: Vec<RawCatalogEntry>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct SkinCatalogEntry {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub idle_mode: String,
    pub has_rig: bool,
    pub preview_url: Option<String>,
    pub download_url: String,
    pub tags: Vec<String>,
    pub installed: bool,
    pub installed_version: Option<String>,
    pub has_update: bool,
}

/// 将在线皮肤清单与本机已安装皮肤交叉比对，标出安装态与可更新态
pub(crate) fn merge_catalog_with_installed(
    raw_items: Vec<SkinCatalogEntry>,
    installed: &[SkinSummary],
) -> Vec<SkinCatalogEntry> {
    raw_items
        .into_iter()
        .map(|mut item| {
            if let Some(local) = installed.iter().find(|s| s.id == item.id) {
                item.installed = true;
                item.installed_version = Some(local.version.clone());
                item.has_update =
                    crate::commands::diagnostics::is_version_newer(&item.version, &local.version);
            } else {
                item.installed = false;
                item.installed_version = None;
                item.has_update = false;
            }
            item
        })
        .collect()
}

fn parse_catalog_entries_json(raw_text: &str) -> Result<Vec<SkinCatalogEntry>, String> {
    let trimmed = raw_text.trim_start_matches('\u{feff}').trim();
    let list: Vec<RawCatalogEntry> = if let Ok(wrapper) = serde_json::from_str::<RawCatalogFile>(trimmed) {
        wrapper.skins
    } else {
        serde_json::from_str::<Vec<RawCatalogEntry>>(trimmed)
            .map_err(|e| format!("解析皮肤广场清单失败: {e}"))?
    };

    let mut out = Vec::new();
    for item in list {
        let id = item.id.trim().to_string();
        let dl = item.download_url.trim().to_string();
        if id.is_empty() || !dl.starts_with("https://") {
            continue;
        }
        let preview = item
            .preview_url
            .map(|u| u.trim().to_string())
            .filter(|u| u.starts_with("https://"));
        out.push(SkinCatalogEntry {
            id,
            name: if item.name.trim().is_empty() {
                "未命名皮肤".to_string()
            } else {
                item.name.trim().to_string()
            },
            version: if item.version.trim().is_empty() {
                "1.0.0".to_string()
            } else {
                item.version.trim().trim_start_matches(['v', 'V']).to_string()
            },
            author: item.author.trim().to_string(),
            description: item.description.trim().to_string(),
            idle_mode: if item.idle_mode.trim().eq_ignore_ascii_case("pet") {
                "pet".to_string()
            } else {
                "pill".to_string()
            },
            has_rig: item.has_rig,
            preview_url: preview,
            download_url: dl,
            tags: item.tags,
            installed: false,
            installed_version: None,
            has_update: false,
        });
    }
    Ok(out)
}

#[tauri::command]
pub async fn fetch_skin_catalog(
    state: State<'_, AppState>,
    catalog_url: Option<String>,
) -> Result<Vec<SkinCatalogEntry>, String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(12))
        .user_agent(concat!("Capsule-Reminder/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| format!("初始化皮肤广场请求客户端失败: {e}"))?;

    let primary_url = catalog_url
        .as_deref()
        .map(str::trim)
        .filter(|u| u.starts_with("https://"))
        .unwrap_or("https://raw.githubusercontent.com/ghists/capsule-reminder-skins/main/catalog.json");

    let mut entries: Vec<SkinCatalogEntry> = Vec::new();

    // 1) 优先拉取 catalog.json 规范清单（含预览图、标签、版本与介绍）
    if let Ok(resp) = client.get(primary_url).send().await {
        if resp.status().is_success() {
            if let Ok(text) = resp.text().await {
                if let Ok(parsed) = parse_catalog_entries_json(&text) {
                    entries = parsed;
                }
            }
        }
    }

    // 2) 若远端尚无 catalog.json 或镜像不可达，自动回退读取官方皮肤仓库最新 Release 的 .zip 资产
    if entries.is_empty() {
        let rel_resp = client
            .get("https://api.github.com/repos/ghists/capsule-reminder-skins/releases/latest")
            .header("Accept", "application/vnd.github+json")
            .send()
            .await
            .map_err(|e| format!("拉取在线皮肤广场失败（请检查网络或代理）: {e}"))?;
        if !rel_resp.status().is_success() {
            return Err(format!(
                "在线皮肤仓库返回异常：HTTP {}",
                rel_resp.status()
            ));
        }
        let json: serde_json::Value = rel_resp
            .json()
            .await
            .map_err(|e| format!("解析皮肤仓库 Release 响应失败: {e}"))?;
        let rel_ver = json
            .get("tag_name")
            .and_then(|v| v.as_str())
            .unwrap_or("1.0.0")
            .trim()
            .trim_start_matches(['v', 'V'])
            .to_string();

        if let Some(assets) = json.get("assets").and_then(|v| v.as_array()) {
            for a in assets {
                let name = a.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
                let dl = a
                    .get("browser_download_url")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim();
                if !name.to_ascii_lowercase().ends_with(".zip") || !dl.starts_with("https://") {
                    continue;
                }
                let lower = name.to_ascii_lowercase();
                if lower.contains("template") {
                    continue;
                }
                let (id, display_name, desc, has_rig, preview) = if lower.contains("star-neko") {
                    (
                        "star-neko".to_string(),
                        "星夜猫娘".to_string(),
                        "原创二次元单图桌宠，含待机/悬停/闹钟/拖拽 5 套透明立绘、星铃音效与暗紫主题".to_string(),
                        false,
                        Some("https://raw.githubusercontent.com/ghists/capsule-reminder-skins/main/skins/star-neko/assets/pet_idle.png".to_string()),
                    )
                } else {
                    let stem = lower
                        .trim_end_matches(".zip")
                        .split("-v")
                        .next()
                        .unwrap_or("custom-skin")
                        .to_string();
                    (
                        stem.clone(),
                        stem,
                        "官方外部皮肤压缩包，一键下载安装即可使用".to_string(),
                        lower.contains("rig") || lower.contains("kurocat"),
                        None,
                    )
                };
                entries.push(SkinCatalogEntry {
                    id,
                    name: display_name,
                    version: rel_ver.clone(),
                    author: "Capsule Reminder".to_string(),
                    description: desc,
                    idle_mode: "pet".to_string(),
                    has_rig,
                    preview_url: preview,
                    download_url: dl.to_string(),
                    tags: if has_rig {
                        vec!["15层骨骼".to_string(), "官方示例".to_string()]
                    } else {
                        vec!["单图桌宠".to_string(), "官方示例".to_string()]
                    },
                    installed: false,
                    installed_version: None,
                    has_update: false,
                });
            }
        }
    }

    let installed = crate::skin::list_skins(&state.data_dir);
    Ok(merge_catalog_with_installed(entries, &installed))
}

