use crate::models::{
    SkinManifest, SkinPayload, SkinResolvedAssets, SkinSummary,
};
use std::path::{Component, Path, PathBuf};

const BUILTIN_DEFAULT_MANIFEST: &str = include_str!("../../src/default-skin/manifest.json");
const BUILTIN_DEFAULT_CSS: &str = include_str!("../../src/default-skin/theme.css");

pub fn builtin_default_manifest() -> SkinManifest {
    serde_json::from_str(BUILTIN_DEFAULT_MANIFEST).expect("内置默认皮肤 manifest.json 必须合法")
}

pub fn builtin_default_payload(degraded: bool, message: Option<String>) -> SkinPayload {
    SkinPayload {
        manifest: builtin_default_manifest(),
        theme_css: BUILTIN_DEFAULT_CSS.to_string(),
        assets: SkinResolvedAssets::default(),
        degraded,
        message,
    }
}

/// 校验皮肤 ID 合法性，防止路径穿越
fn is_valid_skin_id(skin_id: &str) -> bool {
    let trimmed = skin_id.trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        return false;
    }
    !trimmed.contains('/') && !trimmed.contains('\\') && !trimmed.contains(':') && !trimmed.contains('\0')
}

/// 解析皮肤包内的相对媒体资源路径，阻止越界穿越或不存在的文件
fn resolve_asset_path(canonical_skin_dir: &Path, rel: &str) -> String {
    let trimmed = rel.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    let rel_path = Path::new(trimmed);
    if rel_path.is_absolute() {
        eprintln!("[skin] 拒绝绝对路径资源: {trimmed}");
        return String::new();
    }
    for comp in rel_path.components() {
        if matches!(comp, Component::ParentDir | Component::Prefix(_) | Component::RootDir) {
            eprintln!("[skin] 拒绝非法相对路径资源: {trimmed}");
            return String::new();
        }
    }

    let joined = canonical_skin_dir.join(rel_path);
    match std::fs::canonicalize(&joined) {
        Ok(canonical_file) => {
            if canonical_file.starts_with(canonical_skin_dir) && canonical_file.is_file() {
                canonical_file.to_string_lossy().to_string()
            } else {
                eprintln!("[skin] 皮肤资源越界或不是普通文件: {}", joined.display());
                String::new()
            }
        }
        Err(e) => {
            eprintln!("[skin] 皮肤资源不存在 ({}): {e}", joined.display());
            String::new()
        }
    }
}

fn skins_root(data_dir: &Path) -> PathBuf {
    data_dir.join("skins")
}

/// 启动时自动在 <APP_DATA_DIR>/skins/default/ 释放默认皮肤副本，供用户参考扩展
pub fn ensure_default_skin_extracted(data_dir: &Path) {
    let default_dir = skins_root(data_dir).join("default");
    if let Err(e) = std::fs::create_dir_all(&default_dir) {
        eprintln!("[skin] 创建默认皮肤目录失败: {e}");
        return;
    }

    let manifest_path = default_dir.join("manifest.json");
    if !manifest_path.exists() {
        if let Err(e) = std::fs::write(&manifest_path, BUILTIN_DEFAULT_MANIFEST) {
            eprintln!("[skin] 释放默认 manifest.json 失败: {e}");
        }
    }

    let css_path = default_dir.join("theme.css");
    if !css_path.exists() {
        if let Err(e) = std::fs::write(&css_path, BUILTIN_DEFAULT_CSS) {
            eprintln!("[skin] 释放默认 theme.css 失败: {e}");
        }
    } else if let Ok(existing) = std::fs::read_to_string(&css_path) {
        // 若仍为旧版高透明内置暗夜样式，则平滑升级为高对比度版本而不覆盖用户自定义版本
        if existing.contains("/* 内置默认皮肤：极简暗夜 */")
            && existing.contains("rgba(24, 24, 27, 0.85)")
        {
            if let Err(e) = std::fs::write(&css_path, BUILTIN_DEFAULT_CSS) {
                eprintln!("[skin] 更新内置默认 theme.css 失败: {e}");
            }
        }
    }
}

fn try_load_skin_from_dir(skin_dir: &Path, expected_id: &str) -> Result<SkinPayload, String> {
    let canonical_dir = std::fs::canonicalize(skin_dir)
        .map_err(|e| format!("皮肤目录不可访问 ({}): {e}", skin_dir.display()))?;

    let manifest_raw = std::fs::read_to_string(canonical_dir.join("manifest.json"))
        .map_err(|e| format!("读取 manifest.json 失败: {e}"))?;
    let mut manifest: SkinManifest =
        serde_json::from_str(manifest_raw.trim_start_matches('\u{feff}'))
            .map_err(|e| format!("解析 manifest.json 失败: {e}"))?;

    if manifest.id.trim().is_empty() {
        manifest.id = expected_id.to_string();
    } else if manifest.id != expected_id {
        return Err(format!(
            "manifest.id ({}) 与目录名 ({expected_id}) 不一致",
            manifest.id
        ));
    }

    if manifest.name.trim().is_empty() {
        manifest.name = expected_id.to_string();
    }

    let theme_css = std::fs::read_to_string(canonical_dir.join("theme.css"))
        .map_err(|e| format!("读取 theme.css 失败: {e}"))?;

    let assets = SkinResolvedAssets {
        avatar_idle: resolve_asset_path(&canonical_dir, &manifest.assets.avatar_idle),
        avatar_alert: resolve_asset_path(&canonical_dir, &manifest.assets.avatar_alert),
        avatar_suggest: resolve_asset_path(&canonical_dir, &manifest.assets.avatar_suggest),
        sound_notify: resolve_asset_path(&canonical_dir, &manifest.assets.sound_notify),
        sound_launch: resolve_asset_path(&canonical_dir, &manifest.assets.sound_launch),
        sound_suggest: resolve_asset_path(&canonical_dir, &manifest.assets.sound_suggest),
    };

    Ok(SkinPayload {
        manifest,
        theme_css,
        assets,
        degraded: false,
        message: None,
    })
}

/// 扫描 <APP_DATA_DIR>/skins/ 下所有合法皮肤包，保证内置 default 始终可用
pub fn list_skins(data_dir: &Path) -> Vec<SkinSummary> {
    let builtin = builtin_default_manifest();
    let mut result = vec![SkinSummary {
        id: builtin.id,
        name: builtin.name,
        version: builtin.version,
        is_builtin: true,
    }];

    let root = skins_root(data_dir);
    let Ok(entries) = std::fs::read_dir(&root) else {
        return result;
    };

    let mut custom = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(dir_name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if dir_name == "default" || !is_valid_skin_id(dir_name) {
            continue;
        }

        match try_load_skin_from_dir(&path, dir_name) {
            Ok(payload) => {
                custom.push(SkinSummary {
                    id: payload.manifest.id,
                    name: payload.manifest.name,
                    version: payload.manifest.version,
                    is_builtin: false,
                });
            }
            Err(e) => {
                eprintln!("[skin] 跳过损坏皮肤目录 {dir_name}: {e}");
            }
        }
    }

    custom.sort_by(|a, b| a.id.cmp(&b.id));
    result.extend(custom);
    result
}

/// 加载指定皮肤；任何错误都静默降级到内置 default 皮肤，严禁阻断主流程
pub fn load_skin(data_dir: &Path, skin_id: &str) -> SkinPayload {
    let requested = skin_id.trim();
    if requested.is_empty() || requested == "default" {
        let default_dir = skins_root(data_dir).join("default");
        if default_dir.is_dir() {
            if let Ok(payload) = try_load_skin_from_dir(&default_dir, "default") {
                return payload;
            }
        }
        return builtin_default_payload(false, None);
    }

    if !is_valid_skin_id(requested) {
        let msg = format!("皮肤标识非法 ({requested})，已降级为内置默认皮肤");
        eprintln!("[skin] {msg}");
        return builtin_default_payload(true, Some(msg));
    }

    let target_dir = skins_root(data_dir).join(requested);
    match try_load_skin_from_dir(&target_dir, requested) {
        Ok(payload) => payload,
        Err(e) => {
            let msg = format!("加载皮肤 {requested} 失败，已自动降级为默认皮肤: {e}");
            eprintln!("[skin] {msg}");
            builtin_default_payload(true, Some(msg))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_skin_dir(prefix: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("capsule_skin_test_{prefix}_{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn ensure_default_skin_extracted_creates_copy_and_loads() {
        let dir = temp_skin_dir("extract");
        ensure_default_skin_extracted(&dir);

        assert!(dir.join("skins/default/manifest.json").is_file());
        assert!(dir.join("skins/default/theme.css").is_file());

        let payload = load_skin(&dir, "default");
        assert_eq!(payload.manifest.id, "default");
        assert!(!payload.degraded);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn custom_skin_resolves_safe_assets_and_blocks_traversal() {
        let dir = temp_skin_dir("custom");
        ensure_default_skin_extracted(&dir);

        let custom_dir = dir.join("skins/neon");
        std::fs::create_dir_all(custom_dir.join("assets")).unwrap();
        std::fs::write(custom_dir.join("assets/idle.png"), b"pngdata").unwrap();
        std::fs::write(custom_dir.join("theme.css"), ":root { --edge-color: #0ff; }").unwrap();
        std::fs::write(
            custom_dir.join("manifest.json"),
            r#"{
              "id": "neon",
              "name": "赛博霓虹",
              "version": "1.0.0",
              "layout": { "edge_width": "5px", "capsule_radius": "12px" },
              "assets": {
                "avatar_idle": "assets/idle.png",
                "avatar_alert": "../../default/manifest.json"
              }
            }"#,
        )
        .unwrap();

        let skins = list_skins(&dir);
        assert_eq!(skins.len(), 2);
        assert_eq!(skins[1].id, "neon");

        let payload = load_skin(&dir, "neon");
        assert!(!payload.degraded);
        assert_eq!(payload.manifest.name, "赛博霓虹");
        assert!(!payload.assets.avatar_idle.is_empty());
        assert!(payload.assets.avatar_alert.is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn broken_or_missing_skin_silently_degrades_to_default() {
        let dir = temp_skin_dir("broken");
        let broken_dir = dir.join("skins/broken");
        std::fs::create_dir_all(&broken_dir).unwrap();
        std::fs::write(broken_dir.join("manifest.json"), "{not-valid-json").unwrap();

        let from_broken = load_skin(&dir, "broken");
        assert!(from_broken.degraded);
        assert_eq!(from_broken.manifest.id, "default");

        let from_missing = load_skin(&dir, "nonexistent");
        assert!(from_missing.degraded);
        assert_eq!(from_missing.manifest.id, "default");

        let from_traversal = load_skin(&dir, "../evil");
        assert!(from_traversal.degraded);
        assert_eq!(from_traversal.manifest.id, "default");

        // 列表跳过损坏皮肤且保留内置 default
        let list = list_skins(&dir);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, "default");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
