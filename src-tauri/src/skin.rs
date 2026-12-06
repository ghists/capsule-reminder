use crate::models::{
    PetRigManifest, SkinManifest, SkinPayload, SkinResolvedAssets, SkinSummary,
};
use std::io::Read;
use std::path::{Component, Path, PathBuf};

const BUILTIN_DEFAULT_MANIFEST: &str = include_str!("../../src/default-skin/manifest.json");
const BUILTIN_DEFAULT_CSS: &str = include_str!("../../src/default-skin/theme.css");
const MAX_SKIN_ZIP_BYTES: u64 = 30 * 1024 * 1024;
const MAX_SKIN_EXTRACTED_BYTES: u64 = 60 * 1024 * 1024;
const MAX_SKIN_FILES: usize = 128;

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

/// 校验皮肤 ID 合法性，防止路径穿越并跳过隐藏临时目录
fn is_valid_skin_id(skin_id: &str) -> bool {
    let trimmed = skin_id.trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." || trimmed.starts_with('.') {
        return false;
    }
    !trimmed.contains('/')
        && !trimmed.contains('\\')
        && !trimmed.contains(':')
        && !trimmed.contains('\0')
}

/// 校验通过压缩包导入的皮肤 ID（仅允许 ASCII 字母/数字/下划线/短横线，且禁止覆盖 default）
fn is_safe_import_skin_id(skin_id: &str) -> bool {
    let trimmed = skin_id.trim();
    if trimmed.is_empty()
        || trimmed.len() > 64
        || trimmed.eq_ignore_ascii_case("default")
        || trimmed.starts_with('.')
        || trimmed.starts_with('-')
    {
        return false;
    }
    trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// 仅允许皮肤包包含纯静态样式、清单、图片、音频与说明文本
fn is_allowed_skin_extension(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "json"
            | "css"
            | "png"
            | "webp"
            | "gif"
            | "svg"
            | "jpg"
            | "jpeg"
            | "apng"
            | "wav"
            | "mp3"
            | "ogg"
            | "m4a"
            | "txt"
            | "md"
    )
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
        if matches!(
            comp,
            Component::ParentDir | Component::Prefix(_) | Component::RootDir
        ) {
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

/// 解析皮肤包内的分层骨骼清单（兼容 KuroCat layers.json），阻止任意越界路径
fn resolve_pet_rig(canonical_skin_dir: &Path, rel: &str) -> Option<PetRigManifest> {
    let rig_path_str = resolve_asset_path(canonical_skin_dir, rel);
    if rig_path_str.is_empty() {
        return None;
    }
    let rig_path = PathBuf::from(&rig_path_str);
    let rig_parent = rig_path.parent()?;
    let raw = match std::fs::read_to_string(&rig_path) {
        Ok(text) => text,
        Err(e) => {
            eprintln!("[skin] 读取骨骼清单失败 ({}): {e}", rig_path.display());
            return None;
        }
    };
    let mut rig: PetRigManifest = match serde_json::from_str(raw.trim_start_matches('\u{feff}')) {
        Ok(parsed) => parsed,
        Err(e) => {
            eprintln!("[skin] 解析骨骼清单失败 ({}): {e}", rig_path.display());
            return None;
        }
    };
    if !(rig.canvas.w.is_finite() && rig.canvas.w > 0.0 && rig.canvas.h.is_finite() && rig.canvas.h > 0.0) {
        return None;
    }

    let mut valid_layers = Vec::with_capacity(rig.layers.len());
    for mut layer in rig.layers {
        let trimmed = layer.file.trim();
        if trimmed.is_empty() {
            continue;
        }
        let rel_layer = Path::new(trimmed);
        if rel_layer.is_absolute()
            || rel_layer
                .components()
                .any(|c| matches!(c, Component::ParentDir | Component::Prefix(_) | Component::RootDir))
        {
            eprintln!("[skin] 拒绝骨骼层非法路径: {trimmed}");
            continue;
        }
        let candidate = rig_parent.join(rel_layer);
        match std::fs::canonicalize(&candidate) {
            Ok(canon) if canon.starts_with(canonical_skin_dir) && canon.is_file() => {
                layer.resolved_path = canon.to_string_lossy().to_string();
                valid_layers.push(layer);
            }
            _ => {
                eprintln!("[skin] 跳过缺失或越界骨骼层: {}", candidate.display());
            }
        }
    }

    if valid_layers.is_empty() {
        return None;
    }
    valid_layers.sort_by_key(|l| l.z);
    rig.layers = valid_layers;
    Some(rig)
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

    let pet_rig = resolve_pet_rig(&canonical_dir, &manifest.assets.pet_rig);
    let assets = SkinResolvedAssets {
        avatar_idle: resolve_asset_path(&canonical_dir, &manifest.assets.avatar_idle),
        avatar_alert: resolve_asset_path(&canonical_dir, &manifest.assets.avatar_alert),
        avatar_suggest: resolve_asset_path(&canonical_dir, &manifest.assets.avatar_suggest),
        pet_idle: resolve_asset_path(&canonical_dir, &manifest.assets.pet_idle),
        pet_hover: resolve_asset_path(&canonical_dir, &manifest.assets.pet_hover),
        pet_drag: resolve_asset_path(&canonical_dir, &manifest.assets.pet_drag),
        pet_alert: resolve_asset_path(&canonical_dir, &manifest.assets.pet_alert),
        pet_suggest: resolve_asset_path(&canonical_dir, &manifest.assets.pet_suggest),
        pet_rig,
        sound_notify: resolve_asset_path(&canonical_dir, &manifest.assets.sound_notify),
        sound_launch: resolve_asset_path(&canonical_dir, &manifest.assets.sound_launch),
        sound_suggest: resolve_asset_path(&canonical_dir, &manifest.assets.sound_suggest),
    };

    // 规范化桌宠布局配置；若声称桌宠模式但既无 pet_rig 又缺失 pet_idle，自动平滑降级为 pill 模式
    let (norm_w, norm_h) = manifest.layout.normalized_idle_size();
    manifest.layout.idle_width = norm_w;
    manifest.layout.idle_height = norm_h;
    manifest.layout.pet_trigger = if manifest.layout.pet_trigger.eq_ignore_ascii_case("hover") {
        "hover".to_string()
    } else {
        "click".to_string()
    };
    let has_pet_visual = assets.pet_rig.is_some() || !assets.pet_idle.is_empty();
    manifest.layout.idle_mode = if manifest.layout.is_pet_mode() && has_pet_visual {
        "pet".to_string()
    } else {
        "pill".to_string()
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
        idle_mode: "pill".to_string(),
        has_rig: false,
        description: builtin.description,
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
                    idle_mode: payload.manifest.layout.idle_mode,
                    has_rig: payload.assets.pet_rig.is_some(),
                    description: payload.manifest.description,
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

/// 拆分并校验 Zip 条目相对路径，阻断 ZipSlip 与绝对路径
fn parse_safe_zip_components(raw_name: &str) -> Result<Vec<String>, String> {
    if raw_name.contains('\0') {
        return Err("压缩包包含非法空字符路径".to_string());
    }
    let normalized = raw_name.replace('\\', "/");
    if normalized.starts_with('/') {
        return Err(format!("压缩包包含绝对路径条目: {raw_name}"));
    }
    let mut parts = Vec::new();
    for seg in normalized.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." || seg.contains(':') {
            return Err(format!("压缩包包含越界路径条目: {raw_name}"));
        }
        parts.push(seg.to_string());
    }
    Ok(parts)
}

fn is_ignored_archive_entry(parts: &[String]) -> bool {
    if parts.is_empty() {
        return true;
    }
    if parts[0].eq_ignore_ascii_case("__MACOSX") {
        return true;
    }
    if let Some(last) = parts.last() {
        if last == ".DS_Store" || last.eq_ignore_ascii_case("Thumbs.db") || last.starts_with("._") {
            return true;
        }
    }
    false
}

/// 从本地 .zip 压缩包安全导入外部皮肤（支持根目录直放或单层顶层文件夹，含完整防 ZipSlip 与体积/扩展名白名单校验）
pub fn import_skin_zip_from_path(data_dir: &Path, zip_path: &Path) -> Result<SkinSummary, String> {
    let meta = std::fs::metadata(zip_path)
        .map_err(|e| format!("无法读取皮肤压缩包 ({}): {e}", zip_path.display()))?;
    if !meta.is_file() {
        return Err("所选路径不是有效文件".to_string());
    }
    if meta.len() == 0 {
        return Err("皮肤压缩包为空".to_string());
    }
    if meta.len() > MAX_SKIN_ZIP_BYTES {
        return Err("皮肤压缩包超过 30 MB 上限，拒绝导入".to_string());
    }

    let file = std::fs::File::open(zip_path)
        .map_err(|e| format!("打开皮肤压缩包失败: {e}"))?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| format!("解析 .zip 皮肤包失败，请确认文件完整: {e}"))?;

    let mut entries: Vec<(usize, Vec<String>)> = Vec::new();
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| format!("读取压缩包条目失败: {e}"))?;
        let raw_name = entry.name().to_string();
        let parts = parse_safe_zip_components(&raw_name)?;
        if entry.is_dir() || is_ignored_archive_entry(&parts) {
            continue;
        }
        entries.push((i, parts));
        if entries.len() > MAX_SKIN_FILES {
            return Err(format!("皮肤包内文件数超过上限（最多 {MAX_SKIN_FILES} 个）"));
        }
    }

    if entries.is_empty() {
        return Err("皮肤压缩包内未找到任何有效文件".to_string());
    }

    let has_root_manifest = entries
        .iter()
        .any(|(_, p)| p.len() == 1 && p[0].eq_ignore_ascii_case("manifest.json"));
    let strip_top_folder = if has_root_manifest {
        false
    } else {
        let first_root = &entries[0].1[0];
        let all_same_root = entries
            .iter()
            .all(|(_, p)| p.len() >= 2 && &p[0] == first_root);
        let has_nested_manifest = entries
            .iter()
            .any(|(_, p)| p.len() == 2 && p[0] == *first_root && p[1].eq_ignore_ascii_case("manifest.json"));
        if all_same_root && has_nested_manifest {
            true
        } else {
            return Err(
                "皮肤包缺少 manifest.json（请确保压缩包根目录或唯一顶层目录内包含 manifest.json 与 theme.css）"
                    .to_string(),
            );
        }
    };

    let root = skins_root(data_dir);
    std::fs::create_dir_all(&root).map_err(|e| format!("创建皮肤根目录失败: {e}"))?;

    let unique_tag = uuid::Uuid::new_v4().to_string();
    let staging_dir = root.join(format!(".staging_{unique_tag}"));
    std::fs::create_dir_all(&staging_dir).map_err(|e| format!("创建临时解压目录失败: {e}"))?;

    let extract_result: Result<SkinSummary, String> = (|| {
        let mut total_extracted: u64 = 0;

        for (idx, parts) in &entries {
            let rel_parts = if strip_top_folder { &parts[1..] } else { &parts[..] };
            if rel_parts.is_empty() {
                continue;
            }
            let mut rel_path = PathBuf::new();
            for seg in rel_parts {
                rel_path.push(seg);
            }
            if !is_allowed_skin_extension(&rel_path) {
                return Err(format!(
                    "皮肤包包含不允许的文件类型: {}",
                    rel_path.display()
                ));
            }

            let out_path = staging_dir.join(&rel_path);
            if let Some(parent) = out_path.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("创建皮肤子目录失败: {e}"))?;
            }

            let entry = archive
                .by_index(*idx)
                .map_err(|e| format!("读取压缩包条目失败: {e}"))?;
            let remaining = MAX_SKIN_EXTRACTED_BYTES.saturating_sub(total_extracted);
            let mut limited = entry.take(remaining.saturating_add(1));
            let mut out_file = std::fs::File::create(&out_path)
                .map_err(|e| format!("写入解压文件失败: {e}"))?;
            let written = std::io::copy(&mut limited, &mut out_file)
                .map_err(|e| format!("解压皮肤文件失败: {e}"))?;
            total_extracted = total_extracted.saturating_add(written);
            if total_extracted > MAX_SKIN_EXTRACTED_BYTES {
                return Err("皮肤包解压后体积超过 60 MB 上限，已中止导入".to_string());
            }
        }

        // 解析并校验 manifest.json 与 theme.css
        let manifest_path = staging_dir.join("manifest.json");
        let manifest_raw = std::fs::read_to_string(&manifest_path)
            .map_err(|e| format!("读取皮肤包 manifest.json 失败: {e}"))?;
        let manifest: SkinManifest =
            serde_json::from_str(manifest_raw.trim_start_matches('\u{feff}'))
                .map_err(|e| format!("皮肤包 manifest.json 格式无效: {e}"))?;

        let skin_id = manifest.id.trim().to_string();
        if !is_safe_import_skin_id(&skin_id) {
            return Err(format!(
                "皮肤 manifest.id ({skin_id}) 非法：仅支持英文字母、数字、短横线与下划线，且不能为 default"
            ));
        }

        let validated = try_load_skin_from_dir(&staging_dir, &skin_id)?;

        let target_dir = root.join(&skin_id);
        let backup_dir = root.join(format!(".backup_{unique_tag}"));
        let had_existing = target_dir.exists();
        if had_existing {
            std::fs::rename(&target_dir, &backup_dir)
                .map_err(|e| format!("替换已存在的同名皮肤失败: {e}"))?;
        }

        if let Err(e) = std::fs::rename(&staging_dir, &target_dir) {
            if had_existing {
                let _ = std::fs::rename(&backup_dir, &target_dir);
            }
            return Err(format!("写入目标皮肤目录失败: {e}"));
        }

        if had_existing {
            let _ = std::fs::remove_dir_all(&backup_dir);
        }

        Ok(SkinSummary {
            id: validated.manifest.id,
            name: validated.manifest.name,
            version: validated.manifest.version,
            is_builtin: false,
            idle_mode: validated.manifest.layout.idle_mode,
            has_rig: validated.assets.pet_rig.is_some(),
            description: validated.manifest.description,
        })
    })();

    if extract_result.is_err() {
        let _ = std::fs::remove_dir_all(&staging_dir);
    }

    extract_result
}

/// 删除已安装的外部皮肤（禁止删除内置 default 皮肤）
pub fn delete_skin(data_dir: &Path, skin_id: &str) -> Result<(), String> {
    let trimmed = skin_id.trim();
    if trimmed.eq_ignore_ascii_case("default") {
        return Err("内置默认皮肤不可删除".to_string());
    }
    if !is_valid_skin_id(trimmed) {
        return Err(format!("皮肤标识非法: {trimmed}"));
    }

    let root = skins_root(data_dir);
    let canonical_root = std::fs::canonicalize(&root)
        .map_err(|e| format!("皮肤目录不可访问: {e}"))?;
    let target = root.join(trimmed);
    if !target.exists() {
        return Err(format!("未找到皮肤: {trimmed}"));
    }
    let canonical_target = std::fs::canonicalize(&target)
        .map_err(|e| format!("无法访问目标皮肤目录: {e}"))?;
    if !canonical_target.starts_with(&canonical_root)
        || canonical_target == canonical_root
        || !canonical_target.is_dir()
    {
        return Err("拒绝删除越界或非皮肤目录".to_string());
    }

    std::fs::remove_dir_all(&canonical_target)
        .map_err(|e| format!("卸载皮肤目录失败: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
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

    fn write_test_zip(path: &Path, files: &[(&str, &[u8])]) {
        let file = std::fs::File::create(path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        for (name, bytes) in files {
            writer.start_file(*name, opts).unwrap();
            writer.write_all(bytes).unwrap();
        }
        writer.finish().unwrap();
    }

    #[test]
    fn ensure_default_skin_extracted_creates_copy_and_loads() {
        let dir = temp_skin_dir("extract");
        ensure_default_skin_extracted(&dir);

        assert!(dir.join("skins/default/manifest.json").is_file());
        assert!(dir.join("skins/default/theme.css").is_file());

        let payload = load_skin(&dir, "default");
        assert_eq!(payload.manifest.id, "default");
        assert_eq!(payload.manifest.layout.idle_mode, "pill");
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
        assert_eq!(skins[1].idle_mode, "pill");

        let payload = load_skin(&dir, "neon");
        assert!(!payload.degraded);
        assert_eq!(payload.manifest.name, "赛博霓虹");
        assert!(!payload.assets.avatar_idle.is_empty());
        assert!(payload.assets.avatar_alert.is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pet_skin_resolves_pet_assets_and_downgrades_when_pet_idle_missing() {
        let dir = temp_skin_dir("pet");
        ensure_default_skin_extracted(&dir);

        let pet_dir = dir.join("skins/neko");
        std::fs::create_dir_all(pet_dir.join("assets")).unwrap();
        std::fs::write(pet_dir.join("assets/pet_idle.png"), b"png1").unwrap();
        std::fs::write(pet_dir.join("assets/pet_hover.png"), b"png2").unwrap();
        std::fs::write(pet_dir.join("theme.css"), ":root { --accent: #c084fc; }").unwrap();
        std::fs::write(
            pet_dir.join("manifest.json"),
            r#"{
              "id": "neko",
              "name": "星夜猫娘",
              "version": "1.0.0",
              "description": "原创桌宠皮肤",
              "layout": {
                "idle_mode": "pet",
                "idle_width": 999,
                "idle_height": 10,
                "pet_trigger": "click",
                "pet_flip_on_left": true
              },
              "assets": {
                "pet_idle": "assets/pet_idle.png",
                "pet_hover": "assets/pet_hover.png"
              }
            }"#,
        )
        .unwrap();

        let payload = load_skin(&dir, "neko");
        assert!(!payload.degraded);
        assert_eq!(payload.manifest.layout.idle_mode, "pet");
        assert_eq!(payload.manifest.layout.idle_width, 360.0);
        assert_eq!(payload.manifest.layout.idle_height, 48.0);
        assert!(!payload.assets.pet_idle.is_empty());
        assert!(!payload.assets.pet_hover.is_empty());

        // 分层骨骼清单（layers.json）解析与越界层过滤校验
        let rig_dir = dir.join("skins/yanyan-test");
        std::fs::create_dir_all(rig_dir.join("rig/layers")).unwrap();
        std::fs::write(rig_dir.join("rig/layers/04_body.png"), b"pngbody").unwrap();
        std::fs::write(rig_dir.join("rig/layers/06_head.png"), b"pnghead").unwrap();
        std::fs::write(
            rig_dir.join("rig/layers.json"),
            r#"{
              "canvas": { "w": 1024, "h": 1024 },
              "headPivot": { "x": 512, "y": 595 },
              "showPaws": true,
              "layers": [
                { "file": "layers/06_head.png", "x": 200, "y": 160, "w": 600, "h": 650, "name": "head", "z": 6, "role": "head", "headGroup": true },
                { "file": "layers/04_body.png", "x": 330, "y": 600, "w": 350, "h": 240, "name": "body", "z": 3, "role": "body", "headGroup": false },
                { "file": "../../../evil.png", "x": 0, "y": 0, "w": 10, "h": 10, "name": "evil", "z": 1 }
              ]
            }"#,
        )
        .unwrap();
        std::fs::write(rig_dir.join("theme.css"), ":root {}").unwrap();
        std::fs::write(
            rig_dir.join("manifest.json"),
            r#"{
              "id": "yanyan-test",
              "name": "测试骨骼猫",
              "layout": { "idle_mode": "pet", "idle_width": 176, "idle_height": 188 },
              "assets": { "pet_rig": "rig/layers.json" }
            }"#,
        )
        .unwrap();
        let rig_payload = load_skin(&dir, "yanyan-test");
        assert!(!rig_payload.degraded);
        assert_eq!(rig_payload.manifest.layout.idle_mode, "pet");
        let rig = rig_payload.assets.pet_rig.expect("应成功解析分层骨骼");
        assert_eq!(rig.layers.len(), 2);
        assert_eq!(rig.layers[0].role, "body");
        assert_eq!(rig.layers[1].role, "head");
        assert!(rig.layers[1].head_group);
        assert!(list_skins(&dir).iter().any(|s| s.id == "yanyan-test" && s.has_rig));

        // 缺少 pet_idle 时自动安全降级为 pill 模式
        let broken_pet_dir = dir.join("skins/no-sprite");
        std::fs::create_dir_all(&broken_pet_dir).unwrap();
        std::fs::write(broken_pet_dir.join("theme.css"), ":root {}").unwrap();
        std::fs::write(
            broken_pet_dir.join("manifest.json"),
            r#"{
              "id": "no-sprite",
              "name": "缺图桌宠",
              "layout": { "idle_mode": "pet" },
              "assets": { "pet_idle": "assets/missing.png" }
            }"#,
        )
        .unwrap();
        let downgraded = load_skin(&dir, "no-sprite");
        assert!(!downgraded.degraded);
        assert_eq!(downgraded.manifest.layout.idle_mode, "pill");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn import_skin_zip_supports_nested_folder_blocks_zipslip_and_deletes_cleanly() {
        let dir = temp_skin_dir("zip");
        ensure_default_skin_extracted(&dir);

        // 1. 合法带单层顶层目录的桌宠皮肤包
        let ok_zip = dir.join("star-neko.zip");
        let manifest_json = r#"{
          "id": "star-neko",
          "name": "星夜猫娘",
          "version": "1.0.0",
          "description": "原创桌宠",
          "layout": { "idle_mode": "pet", "idle_width": 96, "idle_height": 112 },
          "assets": { "pet_idle": "assets/idle.png" }
        }"#
        .as_bytes();
        write_test_zip(
            &ok_zip,
            &[
                ("star-neko/manifest.json", manifest_json),
                ("star-neko/theme.css", b":root { --accent: #c084fc; }"),
                ("star-neko/assets/idle.png", b"pngbytes"),
                ("__MACOSX/._manifest.json", b"junk"),
            ],
        );
        let summary = import_skin_zip_from_path(&dir, &ok_zip).unwrap();
        assert_eq!(summary.id, "star-neko");
        assert_eq!(summary.idle_mode, "pet");
        assert!(list_skins(&dir).iter().any(|s| s.id == "star-neko" && s.idle_mode == "pet"));

        // 2. 拒绝 ZipSlip 路径穿越
        let evil_zip = dir.join("evil.zip");
        write_test_zip(
            &evil_zip,
            &[
                ("../pwn.txt", b"bad"),
                ("manifest.json", manifest_json),
                ("theme.css", b":root{}"),
            ],
        );
        assert!(import_skin_zip_from_path(&dir, &evil_zip).is_err());

        // 3. 拒绝危险可执行文件扩展名
        let exe_zip = dir.join("exe.zip");
        write_test_zip(
            &exe_zip,
            &[
                ("manifest.json", manifest_json),
                ("theme.css", b":root{}"),
                ("assets/run.exe", b"MZ"),
            ],
        );
        assert!(import_skin_zip_from_path(&dir, &exe_zip).is_err());

        // 4. 拒绝覆盖内置 default 皮肤
        let default_zip = dir.join("default.zip");
        write_test_zip(
            &default_zip,
            &[
                ("manifest.json", r#"{"id":"default","name":"伪造默认"}"#.as_bytes()),
                ("theme.css", b":root{}"),
            ],
        );
        assert!(import_skin_zip_from_path(&dir, &default_zip).is_err());

        // 5. 卸载外部皮肤并保护内置 default
        assert!(delete_skin(&dir, "default").is_err());
        delete_skin(&dir, "star-neko").unwrap();
        assert!(!list_skins(&dir).iter().any(|s| s.id == "star-neko"));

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
