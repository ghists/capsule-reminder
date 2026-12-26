use crate::config::Config;
use crate::models::{Task, TaskStatus};
use chrono::{DateTime, Duration as ChronoDuration, FixedOffset};
use serde::Serialize;
use std::collections::HashSet;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// 任务仓储抽象 Trait（MVP 采用原子 JSON 文件，预留平滑迁移至 rusqlite 的接口）
pub trait TaskRepository: Send + Sync {
    fn schedule_cache(&self) -> Result<ScheduleCache, String>;
    fn tasks_path(&self) -> Result<PathBuf, String>;
    fn restore_snapshot(&self, name: &str) -> Result<usize, String>;
    fn list_tasks(&self) -> Result<Vec<Task>, String>;
    fn get_task(&self, id: &str) -> Result<Option<Task>, String>;
    fn upsert_task(&self, task: Task) -> Result<Task, String>;
    fn replace_all(&self, tasks: Vec<Task>) -> Result<(), String>;
    fn mutate_tasks(&self, edit: &mut dyn FnMut(&mut Vec<Task>) -> Result<bool, String>) -> Result<(), String>;
    fn delete_task(&self, id: &str) -> Result<bool, String>;
    fn archive_stale_tasks(
        &self,
        _now: DateTime<FixedOffset>,
        _retention_days: i64,
    ) -> Result<usize, String> {
        Ok(0)
    }
    fn read_archived_tasks(&self) -> Vec<Task> {
        Vec::new()
    }
    fn replace_archived_tasks(&self, _tasks: Vec<Task>) -> Result<(), String> {
        Ok(())
    }
    fn set_storage_dir(&self, _new_dir: &Path) -> Result<usize, String> {
        Ok(0)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ScheduleCache {
    pub revision: u64,
    pub earliest_due_at: Option<DateTime<FixedOffset>>,
}

struct JsonStoreCache {
    backup_day: Option<chrono::NaiveDate>,
    schedule: ScheduleCache,
    tasks_path: PathBuf,
    archive_path: PathBuf,
    tasks: Option<Vec<Task>>,
    file_sig: Option<(Option<SystemTime>, u64)>,
}

impl JsonStoreCache {
    // 内部修改、外部同步及切换目录只从此处更新唤醒点。
    fn install(&mut self, tasks: Vec<Task>) {
        self.schedule.revision += 1;
        self.schedule.earliest_due_at = crate::scheduler::earliest_task_due_at(&tasks);
        self.tasks = Some(tasks);
        self.file_sig = read_file_sig(&self.tasks_path);
    }
}

/// 基于本地 JSON 文件与内存读缓存、原子写入、动态切换同步目录及 30 天归档的任务存储实现
pub struct JsonTaskStore {
    state: Mutex<JsonStoreCache>,
    on_change: Option<Arc<tokio::sync::Notify>>,
}

fn read_file_sig(path: &Path) -> Option<(Option<SystemTime>, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok(), meta.len()))
}

impl JsonTaskStore {
    #[cfg(test)]
    pub fn new(data_dir: &Path) -> Self {
        Self::new_inner(data_dir, None)
    }

    pub fn new_with_notify(data_dir: &Path, notify: Arc<tokio::sync::Notify>) -> Self {
        Self::new_inner(data_dir, Some(notify))
    }

    fn new_inner(data_dir: &Path, on_change: Option<Arc<tokio::sync::Notify>>) -> Self {
        Self {
            state: Mutex::new(JsonStoreCache {
                backup_day: None,
                schedule: ScheduleCache::default(),
                tasks_path: data_dir.join("tasks.json"),
                archive_path: data_dir.join("tasks_archive.json"),
                tasks: None,
                file_sig: None,
            }),
            on_change,
        }
    }

    fn notify_change(&self) {
        if let Some(n) = &self.on_change {
            n.notify_one();
        }
    }

    fn read_disk_tasks_at(path: &Path) -> Result<Vec<Task>, String> {
        if !path.exists() {
            let empty: Vec<Task> = Vec::new();
            atomic_write_json(path, &empty)?;
            return Ok(empty);
        }

        let raw =
            std::fs::read_to_string(path).map_err(|e| format!("读取 tasks.json 失败: {e}"))?;
        let trimmed = raw.trim_start_matches('\u{feff}').trim();
        if trimmed.is_empty() {
            return Err("tasks.json 为空，已保留原文件".into());
        }
        let mut tasks: Vec<Task> =
            serde_json::from_str(trimmed).map_err(|e| format!("解析 tasks.json 失败: {e}"))?;
        sort_tasks(&mut tasks);
        Ok(tasks)
    }

    fn ensure_loaded_inner(cache: &mut JsonStoreCache) -> Result<&Vec<Task>, String> {
        let disk_sig = read_file_sig(&cache.tasks_path);
        let cache_hit =
            cache.tasks.is_some() && disk_sig.is_some() && cache.file_sig == disk_sig;
        if !cache_hit {
            let loaded = Self::read_disk_tasks_at(&cache.tasks_path)?;
            cache.install(loaded);
        }
        let tasks = cache.tasks.as_ref().expect("任务缓存已填充");
        let today = chrono::Local::now().date_naive();
        if cache.backup_day != Some(today) {
            let dir = cache.tasks_path.with_file_name("backups");
            crate::backup::daily_snapshot(&dir, tasks, today)?;
            cache.backup_day = Some(today);
        }
        Ok(tasks)
    }

    fn write_and_sync_cache(cache: &mut JsonStoreCache, mut tasks: Vec<Task>) -> Result<(), String> {
        sort_tasks(&mut tasks);
        atomic_write_json(&cache.tasks_path, &tasks)?;
        cache.install(tasks);
        Ok(())
    }

    fn read_archive_at(path: &Path) -> Vec<Task> {
        if !path.exists() {
            return Vec::new();
        }
        let Ok(raw) = std::fs::read_to_string(path) else {
            return Vec::new();
        };
        let trimmed = raw.trim_start_matches('\u{feff}').trim();
        if trimmed.is_empty() {
            return Vec::new();
        }
        serde_json::from_str::<Vec<Task>>(trimmed).unwrap_or_default()
    }
}

/// 按下次触发时间（含延后时间）升序排列任务，未排期任务排在末尾
pub fn sort_tasks(tasks: &mut [Task]) {
    tasks.sort_by(|a, b| {
        let a_next = a.state.snooze_until.or(a.state.next_run_at);
        let b_next = b.state.snooze_until.or(b.state.next_run_at);
        match (a_next, b_next) {
            (Some(ta), Some(tb)) => ta.cmp(&tb),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => a.state.created_at.cmp(&b.state.created_at),
        }
    });
}

fn is_archivable_stale_task(task: &Task, cutoff: DateTime<FixedOffset>) -> bool {
    let stale_status = matches!(task.status, TaskStatus::Dismissed | TaskStatus::Expired)
        || (task.schedule.schedule_type == crate::models::ScheduleType::Once
            && !task.enabled
            && task.state.next_run_at.is_none()
            && task.state.snooze_until.is_none());
    if !stale_status {
        return false;
    }
    let Some(ref_time) = task.state.last_run_at.or(task.state.created_at) else {
        return false;
    };
    ref_time < cutoff
}

impl TaskRepository for JsonTaskStore {
    fn tasks_path(&self) -> Result<PathBuf, String> {
        Ok(self.state.lock().map_err(|_| "任务缓存锁异常")?.tasks_path.clone())
    }

    fn restore_snapshot(&self, name: &str) -> Result<usize, String> {
        let mut cache = self.state.lock().map_err(|_| "任务缓存锁异常")?;
        let dir = cache.tasks_path.with_file_name("backups");
        let restored = crate::backup::read_snapshot(&dir, name)?;
        let count = restored.len();
        let current = Self::ensure_loaded_inner(&mut cache)?;
        atomic_write_json(&dir.join(crate::backup::BEFORE_RESTORE), current)
            .map_err(|e| format!("无法备份当前任务，已取消回滚：{e}"))?;
        Self::write_and_sync_cache(&mut cache, restored)?;
        drop(cache);
        self.notify_change();
        Ok(count)
    }

    fn schedule_cache(&self) -> Result<ScheduleCache, String> {
        let mut cache = self.state.lock().map_err(|_| "读取调度缓存失败".to_string())?;
        Self::ensure_loaded_inner(&mut cache)?;
        Ok(cache.schedule)
    }

    fn list_tasks(&self) -> Result<Vec<Task>, String> {
        let mut cache = self
            .state
            .lock()
            .map_err(|_| "获取任务缓存锁失败".to_string())?;
        Ok(Self::ensure_loaded_inner(&mut cache)?.clone())
    }

    fn get_task(&self, id: &str) -> Result<Option<Task>, String> {
        let mut cache = self
            .state
            .lock()
            .map_err(|_| "获取任务缓存锁失败".to_string())?;
        Ok(Self::ensure_loaded_inner(&mut cache)?
            .iter()
            .find(|t| t.id == id)
            .cloned())
    }

    fn upsert_task(&self, task: Task) -> Result<Task, String> {
        {
            let mut cache = self
                .state
                .lock()
                .map_err(|_| "获取任务缓存锁失败".to_string())?;
            let mut tasks = Self::ensure_loaded_inner(&mut cache)?.clone();
            if let Some(pos) = tasks.iter().position(|t| t.id == task.id) {
                tasks[pos] = task.clone();
            } else {
                tasks.push(task.clone());
            }
            Self::write_and_sync_cache(&mut cache, tasks)?;
        }
        self.notify_change();
        Ok(task)
    }

    fn mutate_tasks(&self, edit: &mut dyn FnMut(&mut Vec<Task>) -> Result<bool, String>) -> Result<(), String> {
        let mut cache = self.state.lock().map_err(|_| "获取任务缓存锁失败".to_string())?;
        let mut tasks = Self::ensure_loaded_inner(&mut cache)?.clone();
        if edit(&mut tasks)? {
            Self::write_and_sync_cache(&mut cache, tasks)?;
        }
        Ok(())
    }

    fn replace_all(&self, tasks: Vec<Task>) -> Result<(), String> {
        {
            let mut cache = self
                .state
                .lock()
                .map_err(|_| "获取任务缓存锁失败".to_string())?;
            Self::write_and_sync_cache(&mut cache, tasks)?;
        }
        self.notify_change();
        Ok(())
    }

    fn delete_task(&self, id: &str) -> Result<bool, String> {
        let removed = {
            let mut cache = self
                .state
                .lock()
                .map_err(|_| "获取任务缓存锁失败".to_string())?;
            let mut tasks = Self::ensure_loaded_inner(&mut cache)?.clone();
            let before = tasks.len();
            tasks.retain(|t| t.id != id);
            let removed = tasks.len() != before;
            if removed {
                Self::write_and_sync_cache(&mut cache, tasks)?;
            }
            removed
        };
        if removed {
            self.notify_change();
        }
        Ok(removed)
    }

    fn archive_stale_tasks(
        &self,
        now: DateTime<FixedOffset>,
        retention_days: i64,
    ) -> Result<usize, String> {
        let cutoff = now - ChronoDuration::days(retention_days.max(1));
        let archived_count = {
            let mut cache = self
                .state
                .lock()
                .map_err(|_| "获取任务缓存锁失败".to_string())?;
            let tasks = Self::ensure_loaded_inner(&mut cache)?.clone();

            let mut keep = Vec::with_capacity(tasks.len());
            let mut to_archive = Vec::new();
            for t in tasks {
                if is_archivable_stale_task(&t, cutoff) {
                    to_archive.push(t);
                } else {
                    keep.push(t);
                }
            }
            if to_archive.is_empty() {
                return Ok(0);
            }

            let archived_count = to_archive.len();
            let mut archive = Self::read_archive_at(&cache.archive_path);
            let mut existing_ids: HashSet<String> = archive.iter().map(|t| t.id.clone()).collect();
            for item in to_archive {
                if existing_ids.insert(item.id.clone()) {
                    archive.push(item);
                }
            }
            atomic_write_json(&cache.archive_path, &archive)?;
            Self::write_and_sync_cache(&mut cache, keep)?;
            archived_count
        };
        if archived_count > 0 {
            self.notify_change();
        }
        Ok(archived_count)
    }

    fn read_archived_tasks(&self) -> Vec<Task> {
        let Ok(cache) = self.state.lock() else {
            return Vec::new();
        };
        Self::read_archive_at(&cache.archive_path)
    }

    fn replace_archived_tasks(&self, mut tasks: Vec<Task>) -> Result<(), String> {
        let cache = self
            .state
            .lock()
            .map_err(|_| "获取任务缓存锁失败".to_string())?;
        sort_tasks(&mut tasks);
        atomic_write_json(&cache.archive_path, &tasks)
    }

    fn set_storage_dir(&self, new_dir: &Path) -> Result<usize, String> {
        let mut cache = self
            .state
            .lock()
            .map_err(|_| "获取任务缓存锁失败".to_string())?;

        std::fs::create_dir_all(new_dir)
            .map_err(|e| format!("创建任务同步目录失败 ({}): {e}", new_dir.display()))?;

        let new_tasks_path = new_dir.join("tasks.json");
        let new_archive_path = new_dir.join("tasks_archive.json");

        let cur_canon = cache
            .tasks_path
            .parent()
            .and_then(|p| std::fs::canonicalize(p).ok());
        let new_canon = std::fs::canonicalize(new_dir).ok();
        let same_dir = new_tasks_path == cache.tasks_path
            || (cur_canon.is_some() && cur_canon == new_canon);
        if same_dir {
            return Ok(Self::ensure_loaded_inner(&mut cache)?.len());
        }

        let current_tasks = Self::ensure_loaded_inner(&mut cache)?.clone();
        let current_archive = Self::read_archive_at(&cache.archive_path);

        let mut merged = if new_tasks_path.exists() {
            let mut target_tasks = Self::read_disk_tasks_at(&new_tasks_path)?;
            crate::backup::daily_snapshot(&new_dir.join("backups"), &target_tasks, chrono::Local::now().date_naive())?;
            let mut seen_ids: HashSet<String> =
                target_tasks.iter().map(|t| t.id.clone()).collect();
            let mut seen_fps: HashSet<String> = target_tasks
                .iter()
                .filter(|t| t.status != TaskStatus::Dismissed)
                .filter_map(|t| {
                    t.fingerprint
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                })
                .collect();

            for item in current_tasks {
                if seen_ids.contains(&item.id) {
                    continue;
                }
                let fp_opt = item
                    .fingerprint
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                if item.status != TaskStatus::Dismissed
                    && fp_opt.is_some_and(|fp| seen_fps.contains(fp))
                {
                    continue;
                }
                seen_ids.insert(item.id.clone());
                if item.status != TaskStatus::Dismissed {
                    if let Some(fp) = fp_opt {
                        seen_fps.insert(fp.to_string());
                    }
                }
                target_tasks.push(item);
            }
            target_tasks
        } else {
            current_tasks
        };

        sort_tasks(&mut merged);
        atomic_write_json(&new_tasks_path, &merged)?;

        if !current_archive.is_empty() || new_archive_path.exists() {
            let mut merged_arch = Self::read_archive_at(&new_archive_path);
            let mut seen_arch_ids: HashSet<String> =
                merged_arch.iter().map(|t| t.id.clone()).collect();
            for item in current_archive {
                if seen_arch_ids.insert(item.id.clone()) {
                    merged_arch.push(item);
                }
            }
            if !merged_arch.is_empty() {
                sort_tasks(&mut merged_arch);
                atomic_write_json(&new_archive_path, &merged_arch)?;
            }
        }

        cache.backup_day = None;
        cache.tasks_path = new_tasks_path;
        cache.archive_path = new_archive_path;
        let count = merged.len();
        cache.install(merged);
        drop(cache);
        self.notify_change();
        Ok(count)
    }
}

/// 原子写入 JSON：先写同目录临时文件并落盘 sync，再原子重命名覆盖目标文件
pub fn atomic_write_json<T: Serialize + ?Sized>(path: &Path, value: &T) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("目标路径缺少父目录: {}", path.display()))?;
    std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败: {e}"))?;

    let payload =
        serde_json::to_vec_pretty(value).map_err(|e| format!("序列化 JSON 失败: {e}"))?;

    let file_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("data.json");
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_path = parent.join(format!(".{file_name}.tmp.{}.{nanos}", std::process::id()));

    {
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&tmp_path)
            .map_err(|e| format!("创建临时文件失败: {e}"))?;
        if let Err(e) = file.write_all(&payload).and_then(|_| file.sync_all()) {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(format!("写入临时文件失败: {e}"));
        }
    }

    // Windows 下杀毒软件偶发瞬时占用目标文件，重命名增加短重试
    let mut last_err = None;
    for attempt in 0..4 {
        match std::fs::rename(&tmp_path, path) {
            Ok(()) => return Ok(()),
            Err(e) => {
                last_err = Some(e);
                if attempt < 3 {
                    std::thread::sleep(Duration::from_millis(15));
                }
            }
        }
    }

    let _ = std::fs::remove_file(&tmp_path);
    Err(format!(
        "原子替换文件失败 ({}): {}",
        path.display(),
        last_err
            .map(|e| e.to_string())
            .unwrap_or_else(|| "未知错误".to_string())
    ))
}

/// 读取桌宠互动存档（亲密度、小鱼干、高分与解锁皇冠；文件不存在时返回 None 以便前端首次平滑迁移旧 localStorage）
pub fn load_pet_progress(data_dir: &Path) -> Option<serde_json::Value> {
    let path = data_dir.join("pet_progress.json");
    let raw = std::fs::read_to_string(&path).ok()?;
    let trimmed = raw.trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        return None;
    }
    let val: serde_json::Value = serde_json::from_str(trimmed).ok()?;
    if val.is_object() {
        Some(val)
    } else {
        None
    }
}

/// 原子保存桌宠互动存档到数据目录 pet_progress.json
pub fn save_pet_progress(data_dir: &Path, progress: &serde_json::Value) -> Result<(), String> {
    if !progress.is_object() {
        return Err("桌宠互动存档必须为 JSON 对象".to_string());
    }
    let path = data_dir.join("pet_progress.json");
    atomic_write_json(&path, progress)
}

/// 读取用户配置，不存在时使用隐私优先的首次引导默认 config.json
pub fn load_config(data_dir: &Path) -> Result<Config, String> {
    let cfg_path = data_dir.join("config.json");
    if !cfg_path.exists() {
        let mut cfg = Config::for_first_run();
        cfg.validate()?;
        atomic_write_json(&cfg_path, &cfg)?;
        return Ok(cfg);
    }

    let raw = std::fs::read_to_string(&cfg_path)
        .map_err(|e| format!("读取 config.json 失败: {e}"))?;
    let trimmed = raw.trim_start_matches('\u{feff}');
    let mut cfg: Config =
        serde_json::from_str(trimmed).map_err(|e| format!("解析 config.json 失败: {e}"))?;
    cfg.validate()?;
    Ok(cfg)
}

/// 原子保存用户配置
pub fn save_config(data_dir: &Path, config: &Config) -> Result<(), String> {
    let mut normalized = config.clone();
    normalized.validate()?;
    atomic_write_json(&data_dir.join("config.json"), &normalized)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{
        Action, HolidayMode, MissedPolicy, Schedule, ScheduleType, TaskSource, TaskState,
        TaskStatus,
    };
    use chrono::DateTime;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_test_dir(prefix: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("capsule_test_{prefix}_{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn daily_snapshot_retains_seven_and_preserves_first_write() {
        let root = temp_test_dir("daily");
        let day = chrono::NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
        for n in 0..10 {
            crate::backup::daily_snapshot(&root, &[], day + ChronoDuration::days(n)).unwrap();
        }
        let names = crate::backup::daily_names(&root).unwrap();
        assert_eq!(names.len(), 7);
        assert_eq!(names[6], "tasks-2026-01-04.json");
        crate::backup::daily_snapshot(&root, &[sample_task("a", "2027-01-01T08:00:00+08:00")], day + ChronoDuration::days(9)).unwrap();
        assert!(crate::backup::read_snapshot(&root, &names[0]).unwrap().is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn wake_cache_tracks_edits_and_external_sync() {
        let root = temp_test_dir("wake");
        let store = JsonTaskStore::new(&root);
        let task = sample_task("abc", "2027-01-02T10:00:00+08:00");
        let empty = store.schedule_cache().unwrap();
        store.upsert_task(task.clone()).unwrap();
        let first = store.schedule_cache().unwrap();
        assert!(first.revision > empty.revision);
        assert_eq!(first.earliest_due_at, task.state.next_run_at);
        assert_eq!(store.schedule_cache().unwrap(), first);
        std::fs::write(root.join("tasks.json"), "[]").unwrap();
        let last = store.schedule_cache().unwrap();
        assert!(last.revision > first.revision);
        assert_eq!(last.earliest_due_at, None);
        std::fs::remove_dir_all(root).unwrap();
    }

    fn sample_task(id: &str, next_iso: &str) -> Task {
        let dt = DateTime::parse_from_rfc3339(next_iso).unwrap();
        Task {
            id: id.to_string(),
            title: format!("任务-{id}"),
            enabled: true,
            source: TaskSource::Manual,
            status: TaskStatus::Active,
            fingerprint: None,
            schedule: Schedule {
                schedule_type: ScheduleType::Once,
                expr: None,
                run_at: Some(dt),
                timezone: "local".to_string(),
                missed_policy: MissedPolicy::Skip,
                check_interval_hours: None,
                expires_at: None,
                cooldown_hours: None,
                holiday_mode: HolidayMode::None,
                ..Default::default()
            },
            condition: None,
            actions: vec![Action::Notify {
                message: "测试消息".to_string(),
                sound: true,
            }],
            state: TaskState {
                created_at: Some(dt),
                last_run_at: None,
                next_run_at: Some(dt),
                snooze_until: None,
                paused: false,
            },
            suggest_reason: None,
            category: None,
            companion_run_at: None,
            group_id: None,
            quota_brand_key: None,
            needs_time_clarification: false,
            priority: None,
            provenance: None,
        }
    }

    #[test]
    fn json_task_store_atomic_upsert_sort_and_delete() {
        let dir = temp_test_dir("storage");
        let store = JsonTaskStore::new(&dir);

        assert!(store.list_tasks().unwrap().is_empty());

        let t2 = sample_task("b", "2026-11-20T12:00:00+08:00");
        let t1 = sample_task("a", "2026-11-20T09:00:00+08:00");
        store.upsert_task(t2).unwrap();
        store.upsert_task(t1).unwrap();

        let listed = store.list_tasks().unwrap();
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].id, "a");
        assert_eq!(listed[1].id, "b");

        assert!(store.delete_task("a").unwrap());
        assert!(!store.delete_task("missing").unwrap());
        assert_eq!(store.list_tasks().unwrap().len(), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn config_roundtrip_initializes_defaults_and_persists() {
        let dir = temp_test_dir("config");
        let mut cfg = load_config(&dir).unwrap();
        assert_eq!(cfg.ui.dock_edge, "right");
        assert!(dir.join("config.json").exists());

        cfg.ui.dock_edge = "LEFT".to_string();
        cfg.llm.model = "gpt-4.1-mini".to_string();
        save_config(&dir, &cfg).unwrap();

        let reloaded = load_config(&dir).unwrap();
        assert_eq!(reloaded.ui.dock_edge, "left");
        assert_eq!(reloaded.llm.model, "gpt-4.1-mini");

        // 验证带 Windows UTF-8 BOM 的配置文件与任务文件可正常解析
        let bom_cfg = format!("\u{feff}{}", std::fs::read_to_string(dir.join("config.json")).unwrap());
        std::fs::write(dir.join("config.json"), bom_cfg.as_bytes()).unwrap();
        assert_eq!(load_config(&dir).unwrap().ui.dock_edge, "left");

        std::fs::write(dir.join("tasks.json"), "\u{feff}[]".as_bytes()).unwrap();
        let store = JsonTaskStore::new(&dir);
        assert!(store.list_tasks().unwrap().is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn memory_cache_and_30_day_stale_task_archiving() {
        let dir = temp_test_dir("cache_archive");
        let store = JsonTaskStore::new(&dir);
        let now = DateTime::parse_from_rfc3339("2026-11-22T12:00:00+08:00").unwrap();

        let active = sample_task("keep-active", "2026-12-01T09:00:00+08:00");
        let mut recent_dismissed = sample_task("keep-recent-dismissed", "2026-11-12T09:00:00+08:00");
        recent_dismissed.status = TaskStatus::Dismissed;
        recent_dismissed.enabled = false;
        recent_dismissed.state.next_run_at = None;

        let mut old_dismissed = sample_task("old-dismissed", "2026-10-01T09:00:00+08:00");
        old_dismissed.status = TaskStatus::Dismissed;
        old_dismissed.enabled = false;
        old_dismissed.state.next_run_at = None;

        let mut old_finished = sample_task("old-finished", "2026-10-10T09:00:00+08:00");
        old_finished.enabled = false;
        old_finished.state.next_run_at = None;
        old_finished.state.last_run_at = Some(old_finished.state.created_at.unwrap());

        store
            .replace_all(vec![active, recent_dismissed, old_dismissed, old_finished])
            .unwrap();
        assert_eq!(store.list_tasks().unwrap().len(), 4);
        assert_eq!(store.get_task("old-dismissed").unwrap().unwrap().id, "old-dismissed");

        let archived_count = store.archive_stale_tasks(now, 30).unwrap();
        assert_eq!(archived_count, 2);
        let remaining_ids: Vec<String> = store
            .list_tasks()
            .unwrap()
            .into_iter()
            .map(|t| t.id)
            .collect();
        assert_eq!(remaining_ids.len(), 2);
        assert!(remaining_ids.contains(&"keep-active".to_string()));
        assert!(remaining_ids.contains(&"keep-recent-dismissed".to_string()));

        let archive_raw = std::fs::read_to_string(dir.join("tasks_archive.json")).unwrap();
        assert!(archive_raw.contains("old-dismissed"));
        assert!(archive_raw.contains("old-finished"));

        // 再次调用归档应返回 0 且幂等
        assert_eq!(store.archive_stale_tasks(now, 30).unwrap(), 0);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn set_storage_dir_migrates_merges_and_reloads_external_edits() {
        let dir_a = temp_test_dir("sync_a");
        let dir_b = temp_test_dir("sync_b");
        let store = JsonTaskStore::new(&dir_a);

        let mut local_dup = sample_task("local-1", "2026-12-01T10:00:00+08:00");
        local_dup.fingerprint = Some("fp-shared".to_string());
        let mut local_only = sample_task("local-2", "2026-12-02T10:00:00+08:00");
        local_only.fingerprint = Some("fp-local".to_string());
        store.replace_all(vec![local_dup, local_only]).unwrap();

        let mut remote_dup = sample_task("remote-1", "2026-12-01T11:00:00+08:00");
        remote_dup.fingerprint = Some("fp-shared".to_string());
        let mut remote_only = sample_task("remote-only", "2026-12-03T10:00:00+08:00");
        remote_only.fingerprint = Some("fp-remote".to_string());
        atomic_write_json(&dir_b.join("tasks.json"), &vec![remote_dup, remote_only]).unwrap();

        let merged_count = store.set_storage_dir(&dir_b).unwrap();
        assert_eq!(merged_count, 3);
        let merged_ids: Vec<String> = store.list_tasks().unwrap().into_iter().map(|t| t.id).collect();
        assert!(merged_ids.contains(&"remote-1".to_string()));
        assert!(merged_ids.contains(&"remote-only".to_string()));
        assert!(merged_ids.contains(&"local-2".to_string()));
        assert!(!merged_ids.contains(&"local-1".to_string()));

        // 模拟网盘外部同步改写 dir_b/tasks.json，检查缓存依据文件签名自动热重载
        let mut updated = store.list_tasks().unwrap();
        updated.push(sample_task("ext-cloud-task", "2026-12-04T09:00:00+08:00"));
        atomic_write_json(&dir_b.join("tasks.json"), &updated).unwrap();

        let reloaded_ids: Vec<String> = store.list_tasks().unwrap().into_iter().map(|t| t.id).collect();
        assert!(reloaded_ids.contains(&"ext-cloud-task".to_string()));

        let _ = std::fs::remove_dir_all(&dir_a);
        let _ = std::fs::remove_dir_all(&dir_b);
    }
}
