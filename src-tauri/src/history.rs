use crate::models::HistoryEntry;
use crate::storage::atomic_write_json;
use chrono::Local;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

const HISTORY_MAX_ENTRIES: usize = 200;

/// 展开自定义目录中的 ~ 或 Windows %ENV% 变量
pub fn expand_user_dir(raw: &str) -> PathBuf {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("~/").or_else(|| trimmed.strip_prefix("~\\")) {
        if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
            return PathBuf::from(home).join(rest);
        }
    }
    if trimmed == "~" {
        if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
            return PathBuf::from(home);
        }
    }
    if let Some(after_first) = trimmed.strip_prefix('%') {
        if let Some(end_pct) = after_first.find('%') {
            let var_name = &after_first[..end_pct];
            let tail = after_first[end_pct + 1..].trim_start_matches(['\\', '/']);
            if let Some(val) = std::env::var_os(var_name) {
                return PathBuf::from(val).join(tail);
            }
        }
    }
    PathBuf::from(trimmed)
}

/// 解析生效的缓存与历史存储根目录：自定义为空时回退到应用默认数据目录
pub fn resolve_storage_root(data_dir: &Path, custom_dir: &str) -> PathBuf {
    let trimmed = custom_dir.trim();
    if trimmed.is_empty() {
        return data_dir.to_path_buf();
    }
    let candidate = expand_user_dir(trimmed);
    if candidate.is_relative() {
        data_dir.join(candidate)
    } else {
        candidate
    }
}

pub fn cache_dir_for(root: &Path) -> PathBuf {
    root.join("cache")
}

pub fn history_dir_for(root: &Path) -> PathBuf {
    root.join("history")
}

/// 校验目录可创建并具备实际读写权限（防止填写只读或非法路径）
pub fn validate_writable_dir(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir)
        .map_err(|e| format!("无法创建目标文件夹 ({}): {e}", dir.display()))?;

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let probe = dir.join(format!(".capsule_probe_{}.{nanos}", std::process::id()));
    {
        let mut f = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&probe)
            .map_err(|e| format!("目标文件夹不可写入 ({}): {e}", dir.display()))?;
        if let Err(e) = f.write_all(b"ok") {
            let _ = std::fs::remove_file(&probe);
            return Err(format!("写入目录探针失败 ({}): {e}", dir.display()));
        }
    }
    let _ = std::fs::remove_file(&probe);
    Ok(())
}

/// 切换自定义存储目录时迁移缓存与历史文件（新目录中已存在同名文件则不覆盖）
pub fn migrate_storage_files(old_root: &Path, new_root: &Path) -> Result<(), String> {
    if old_root == new_root {
        return Ok(());
    }
    let old_canon = std::fs::canonicalize(old_root).ok();
    let new_canon = std::fs::canonicalize(new_root).ok();
    if old_canon.is_some() && old_canon == new_canon {
        return Ok(());
    }

    let pairs = [
        (
            cache_dir_for(old_root).join("parse_cache.json"),
            cache_dir_for(new_root).join("parse_cache.json"),
        ),
        (
            cache_dir_for(old_root).join("countdown.json"),
            cache_dir_for(new_root).join("countdown.json"),
        ),
        (
            cache_dir_for(old_root).join("missed_digest.json"),
            cache_dir_for(new_root).join("missed_digest.json"),
        ),
        (
            history_dir_for(old_root).join("history.json"),
            history_dir_for(new_root).join("history.json"),
        ),
    ];

    for (src, dst) in pairs {
        if !src.is_file() || dst.exists() {
            continue;
        }
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("创建新存储子目录失败 ({}): {e}", parent.display()))?;
        }
        std::fs::copy(&src, &dst)
            .map_err(|e| format!("迁移文件 {} -> {} 失败: {e}", src.display(), dst.display()))?;
    }

    Ok(())
}

/// 基于本地 JSON 文件的执行与操作历史仓库
pub struct HistoryStore {
    io_lock: Mutex<()>,
}

impl Default for HistoryStore {
    fn default() -> Self {
        Self::new()
    }
}

impl HistoryStore {
    pub fn new() -> Self {
        Self {
            io_lock: Mutex::new(()),
        }
    }

    fn history_file(root: &Path) -> PathBuf {
        history_dir_for(root).join("history.json")
    }

    fn read_unlocked(root: &Path) -> Result<Vec<HistoryEntry>, String> {
        let path = Self::history_file(root);
        if !path.exists() {
            return Ok(Vec::new());
        }
        let raw = std::fs::read_to_string(&path)
            .map_err(|e| format!("读取 history.json 失败: {e}"))?;
        let trimmed = raw.trim_start_matches('\u{feff}').trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }
        serde_json::from_str(trimmed).map_err(|e| format!("解析 history.json 失败: {e}"))
    }

    /// 记录一条操作/执行历史（最新在前，上限 200 条）
    pub fn append(
        &self,
        root: &Path,
        kind: &str,
        title: &str,
        detail: &str,
        ok: bool,
    ) -> Result<HistoryEntry, String> {
        let _guard = self
            .io_lock
            .lock()
            .map_err(|_| "获取历史记录锁失败".to_string())?;

        let mut list = Self::read_unlocked(root).unwrap_or_default();
        let entry = HistoryEntry {
            id: Uuid::new_v4().to_string(),
            timestamp: Local::now().fixed_offset(),
            kind: kind.to_string(),
            title: title.to_string(),
            detail: detail.to_string(),
            ok,
        };
        list.insert(0, entry.clone());
        if list.len() > HISTORY_MAX_ENTRIES {
            list.truncate(HISTORY_MAX_ENTRIES);
        }
        atomic_write_json(&Self::history_file(root), &list)?;
        Ok(entry)
    }

    /// 列出历史记录（最新在前）
    pub fn list(&self, root: &Path, limit: usize) -> Result<Vec<HistoryEntry>, String> {
        let _guard = self
            .io_lock
            .lock()
            .map_err(|_| "获取历史记录锁失败".to_string())?;
        let mut list = Self::read_unlocked(root)?;
        if limit > 0 && list.len() > limit {
            list.truncate(limit);
        }
        Ok(list)
    }

    pub fn count(&self, root: &Path) -> usize {
        self.list(root, 0).map(|v| v.len()).unwrap_or(0)
    }

    pub fn clear(&self, root: &Path) -> Result<(), String> {
        let _guard = self
            .io_lock
            .lock()
            .map_err(|_| "获取历史记录锁失败".to_string())?;
        let empty: Vec<HistoryEntry> = Vec::new();
        atomic_write_json(&Self::history_file(root), &empty)
    }

    /// 合并外部备份历史记录（按 id 去重，按时间降序排列，截断上限 200 条）并返回新增条数
    pub fn merge_entries(&self, root: &Path, incoming: &[HistoryEntry]) -> Result<usize, String> {
        let _guard = self
            .io_lock
            .lock()
            .map_err(|_| "获取历史记录锁失败".to_string())?;
        let mut list = Self::read_unlocked(root).unwrap_or_default();
        let mut seen: std::collections::HashSet<String> =
            list.iter().map(|e| e.id.clone()).collect();
        let mut added = 0usize;
        for entry in incoming {
            if seen.insert(entry.id.clone()) {
                list.push(entry.clone());
                added += 1;
            }
        }
        list.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
        if list.len() > HISTORY_MAX_ENTRIES {
            list.truncate(HISTORY_MAX_ENTRIES);
        }
        atomic_write_json(&Self::history_file(root), &list)?;
        Ok(added)
    }

    /// 替换历史记录（按 id 去重并按时间降序排序，截断上限 200 条）并返回写入条数
    pub fn replace_entries(
        &self,
        root: &Path,
        incoming: Vec<HistoryEntry>,
    ) -> Result<usize, String> {
        let _guard = self
            .io_lock
            .lock()
            .map_err(|_| "获取历史记录锁失败".to_string())?;
        let mut seen = std::collections::HashSet::new();
        let mut cleaned = Vec::with_capacity(incoming.len());
        for entry in incoming {
            if seen.insert(entry.id.clone()) {
                cleaned.push(entry);
            }
        }
        cleaned.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
        if cleaned.len() > HISTORY_MAX_ENTRIES {
            cleaned.truncate(HISTORY_MAX_ENTRIES);
        }
        let count = cleaned.len();
        atomic_write_json(&Self::history_file(root), &cleaned)?;
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(prefix: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("capsule_hist_test_{prefix}_{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn resolves_custom_dir_and_truncates_history_at_200() {
        let base = temp_dir("cap");
        assert_eq!(resolve_storage_root(&base, "  "), base);
        let custom = temp_dir("custom");
        assert_eq!(
            resolve_storage_root(&base, &custom.to_string_lossy()),
            custom
        );

        let store = HistoryStore::new();
        for idx in 0..205 {
            store
                .append(&custom, "task_exec", &format!("任务-{idx}"), "ok", true)
                .unwrap();
        }
        assert_eq!(store.count(&custom), 200);
        let items = store.list(&custom, 10).unwrap();
        assert_eq!(items.len(), 10);
        // 最新插入的排在最前面
        assert_eq!(items[0].title, "任务-204");

        store.clear(&custom).unwrap();
        assert_eq!(store.count(&custom), 0);

        let _ = std::fs::remove_dir_all(&base);
        let _ = std::fs::remove_dir_all(&custom);
    }

    #[test]
    fn migrates_files_without_overwriting_existing_target() {
        let old_root = temp_dir("old");
        let new_root = temp_dir("new");

        std::fs::create_dir_all(cache_dir_for(&old_root)).unwrap();
        std::fs::create_dir_all(history_dir_for(&old_root)).unwrap();
        std::fs::write(cache_dir_for(&old_root).join("parse_cache.json"), "[{\"k\":1}]").unwrap();
        std::fs::write(cache_dir_for(&old_root).join("countdown.json"), "{}").unwrap();
        std::fs::write(history_dir_for(&old_root).join("history.json"), "[{\"id\":\"a\"}]").unwrap();

        // 目标目录预先放一份同名 countdown.json，迁移不应覆盖已有文件
        std::fs::create_dir_all(cache_dir_for(&new_root)).unwrap();
        std::fs::write(cache_dir_for(&new_root).join("countdown.json"), "{\"keep\":true}").unwrap();

        migrate_storage_files(&old_root, &new_root).unwrap();

        assert!(cache_dir_for(&new_root).join("parse_cache.json").is_file());
        assert!(history_dir_for(&new_root).join("history.json").is_file());
        let kept = std::fs::read_to_string(cache_dir_for(&new_root).join("countdown.json")).unwrap();
        assert!(kept.contains("keep"));

        let _ = std::fs::remove_dir_all(&old_root);
        let _ = std::fs::remove_dir_all(&new_root);
    }
}
