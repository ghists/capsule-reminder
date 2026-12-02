use crate::config::LlmConfig;
use crate::models::{
    validate_and_prepare_task, ParseStats, ParsedTaskPreview, ScheduleType, Task, TaskState,
};
use chrono::{DateTime, Duration as ChronoDuration, FixedOffset};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CacheEntry {
    key: String,
    task: Task,
    cached_at: DateTime<FixedOffset>,
}

/// 轻量级持久化 LRU 编译缓存（减少重复或重启后重新提交对大模型额度的消耗）
#[derive(Debug, Default)]
pub struct ParseCache {
    entries: VecDeque<CacheEntry>,
}

impl ParseCache {
    const MAX_ENTRIES: usize = 32;

    fn cache_file(storage_root: &Path) -> PathBuf {
        crate::history::cache_dir_for(storage_root).join("parse_cache.json")
    }

    pub fn load_from_dir(storage_root: &Path) -> Self {
        let path = Self::cache_file(storage_root);
        let Ok(raw) = std::fs::read_to_string(&path) else {
            return Self::default();
        };
        let trimmed = raw.trim_start_matches('\u{feff}').trim();
        if trimmed.is_empty() {
            return Self::default();
        }
        match serde_json::from_str::<Vec<CacheEntry>>(trimmed) {
            Ok(mut list) => {
                if list.len() > Self::MAX_ENTRIES {
                    let start = list.len() - Self::MAX_ENTRIES;
                    list = list.split_off(start);
                }
                Self {
                    entries: list.into_iter().collect(),
                }
            }
            Err(_) => Self::default(),
        }
    }

    pub fn save_to_dir(&self, storage_root: &Path) -> Result<(), String> {
        let vec: Vec<&CacheEntry> = self.entries.iter().collect();
        crate::storage::atomic_write_json(&Self::cache_file(storage_root), &vec)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn clear_and_save(&mut self, storage_root: &Path) -> Result<(), String> {
        self.entries.clear();
        self.save_to_dir(storage_root)
    }

    fn normalize_key(input: &str) -> String {
        input
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_ascii_lowercase()
    }

    /// 命中有效缓存时克隆任务并基于当前时间刷新触发计划
    pub fn get(&mut self, input: &str, now: DateTime<FixedOffset>) -> Option<ParsedTaskPreview> {
        let key = Self::normalize_key(input);
        let pos = self.entries.iter().position(|e| e.key == key)?;
        let entry = self.entries.get(pos)?.clone();

        let valid = match entry.task.schedule.schedule_type {
            ScheduleType::Cron | ScheduleType::Interval | ScheduleType::Watch => true,
            ScheduleType::Once => {
                let fresh = (now - entry.cached_at) <= ChronoDuration::seconds(120);
                let still_future = entry.task.schedule.run_at.map(|dt| dt > now).unwrap_or(false);
                fresh && still_future
            }
        };

        if !valid {
            self.entries.remove(pos);
            return None;
        }

        // 将命中项移至队列尾部（LRU 更新）
        if let Some(moved) = self.entries.remove(pos) {
            self.entries.push_back(moved);
        }

        let mut task = entry.task;
        task.id = String::new();
        task.state = TaskState::default();
        let next_runs = validate_and_prepare_task(&mut task, now).ok()?;
        let summary = super::compile::build_task_summary(&task);

        let needs_clarify = task.needs_time_clarification;
        Some(ParsedTaskPreview {
            task,
            next_runs,
            summary,
            source: "cache".to_string(),
            needs_time_clarification: needs_clarify,
            extra_tasks: Vec::new(),
        })
    }

    pub fn insert(&mut self, input: &str, task: &Task, now: DateTime<FixedOffset>) {
        let key = Self::normalize_key(input);
        if let Some(pos) = self.entries.iter().position(|e| e.key == key) {
            self.entries.remove(pos);
        }
        if self.entries.len() >= Self::MAX_ENTRIES {
            self.entries.pop_front();
        }
        let mut stored = task.clone();
        stored.id = String::new();
        stored.state = TaskState::default();
        self.entries.push_back(CacheEntry {
            key,
            task: stored,
            cached_at: now,
        });
    }
}

/// 智能省 Token 编排入口（支持持久化缓存目录）
pub async fn compile_task_smart_with_storage(
    config: &LlmConfig,
    input: &str,
    now: DateTime<FixedOffset>,
    cache: &Mutex<ParseCache>,
    stats: &Mutex<ParseStats>,
    storage_root: Option<&Path>,
) -> Result<ParsedTaskPreview, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("请输入提醒或自动化指令".to_string());
    }
    if !trimmed.starts_with('/') && trimmed.chars().count() < 2 {
        return Err("指令过短，请输入完整描述（例如：10分钟后提醒我喝水）".to_string());
    }

    if config.local_first {
        if let Some(preview) = crate::local_parser::try_parse_local(trimmed, now) {
            if let Ok(mut s) = stats.lock() {
                s.local_hits += 1;
            }
            return Ok(preview);
        }
    }

    if config.enable_cache {
        if let Ok(mut c) = cache.lock() {
            if let Some(preview) = c.get(trimmed, now) {
                if let Ok(mut s) = stats.lock() {
                    s.cache_hits += 1;
                }
                return Ok(preview);
            }
        }
    }

    let preview = super::compile::compile_natural_language(config, trimmed, now).await?;

    if let Ok(mut s) = stats.lock() {
        s.llm_calls += 1;
    }
    if config.enable_cache {
        if let Ok(mut c) = cache.lock() {
            c.insert(trimmed, &preview.task, now);
            if let Some(root) = storage_root {
                if let Err(e) = c.save_to_dir(root) {
                    eprintln!("[llm] 持久化编译缓存失败: {e}");
                }
            }
        }
    }

    Ok(preview)
}

/// 智能省 Token 编排入口：前置无效输入拦截 -> 本地零 Token 解析 -> 本地缓存 -> 大模型回退
#[cfg(test)]
pub async fn compile_task_smart(
    config: &LlmConfig,
    input: &str,
    now: DateTime<FixedOffset>,
    cache: &Mutex<ParseCache>,
    stats: &Mutex<ParseStats>,
) -> Result<ParsedTaskPreview, String> {
    compile_task_smart_with_storage(config, input, now, cache, stats, None).await
}

